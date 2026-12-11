use anyhow::{bail, Context as _, Result};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    kCMSampleAttachmentKey_NotSync, kCMTimeInvalid, kCMVideoCodecType_H264, CMBlockBuffer, CMFormatDescription,
    CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
};
use objc2_core_video::{
    kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVReturnSuccess, CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool, CVPixelBufferUnlockBaseAddress,
};
use objc2_video_toolbox::{
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ColorPrimaries, kVTCompressionPropertyKey_ExpectedFrameRate,
    kVTCompressionPropertyKey_MaxKeyFrameInterval, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTCompressionPropertyKey_TransferFunction,
    kVTCompressionPropertyKey_YCbCrMatrix, kVTEncodeFrameOptionKey_ForceKeyFrame, kVTProfileLevel_H264_High_AutoLevel,
    kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
    kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder, VTCompressionSession, VTEncodeInfoFlags,
    VTSessionSetProperty,
};
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::{Mutex, PoisonError};

use super::{annex_b_from_length_prefixed, EncodedPicture, EncoderSettings, Nv12, VideoEncoder};

const NAL_LENGTH_SIZE: usize = 4;

#[derive(Default)]
struct Output {
    pictures: Mutex<Vec<EncodedPicture>>,
    failure: Mutex<Option<i32>>,
}

impl Output {
    fn take(&self) -> Result<Vec<EncodedPicture>> {
        if let Some(status) = self.failure.lock().unwrap_or_else(PoisonError::into_inner).take() {
            bail!("VideoToolbox encode failed ({status})");
        }
        Ok(std::mem::take(&mut *self.pictures.lock().unwrap_or_else(PoisonError::into_inner)))
    }
}

pub struct VideoToolboxEncoder {
    session: CFRetained<VTCompressionSession>,
    output: Box<Output>,
    settings: EncoderSettings,
    frames: i64,
    name: String,
}

// SAFETY: the session is only used from the thread that owns the encoder, and VideoToolbox
// sessions may be driven from any one thread at a time.
unsafe impl Send for VideoToolboxEncoder {}

pub fn open(settings: EncoderSettings) -> Result<Box<dyn VideoEncoder>> {
    let encoder = VideoToolboxEncoder::open(settings, true)
        .or_else(|low_latency_error| {
            tracing::info!("low-latency VideoToolbox encoder unavailable: {low_latency_error:#}");
            VideoToolboxEncoder::open(settings, false)
        })?;
    Ok(Box::new(encoder))
}

impl VideoToolboxEncoder {
    fn open(settings: EncoderSettings, low_latency: bool) -> Result<Self> {
        let output = Box::<Output>::default();
        let session = create_session(settings, low_latency, &output)?;
        configure(&session, settings)?;
        // SAFETY: the session is valid and fully configured.
        unsafe { session.prepare_to_encode_frames() };
        let name = if low_latency { "VideoToolbox H.264 (low latency)" } else { "VideoToolbox H.264" };
        Ok(Self { session, output, settings, frames: 0, name: name.into() })
    }

    fn pool(&self) -> Result<CFRetained<CVPixelBufferPool>> {
        // SAFETY: the session is valid for the lifetime of self.
        unsafe { self.session.pixel_buffer_pool() }.context("VideoToolbox gave no pixel buffer pool")
    }
}

impl VideoEncoder for VideoToolboxEncoder {
    fn encode(&mut self, frame: &Nv12, force_keyframe: bool) -> Result<Vec<EncodedPicture>> {
        if (frame.width, frame.height) != (self.settings.width, self.settings.height) {
            bail!("frame is {}x{}, encoder expects {}x{}", frame.width, frame.height, self.settings.width, self.settings.height);
        }
        let pool = self.pool()?;
        let buffer = filled_pixel_buffer(&pool, frame)?;
        let options = force_keyframe.then(keyframe_options);
        // SAFETY: CMTime::new only builds a value.
        let at = unsafe { CMTime::new(self.frames, self.settings.fps.max(1) as i32) };
        self.frames += 1;
        let mut flags = VTEncodeInfoFlags(0);
        // SAFETY: the buffer and options outlive the call, and the session copies what it keeps.
        let status = unsafe {
            self.session.encode_frame(
                &buffer,
                at,
                kCMTimeInvalid,
                options.as_deref().map(|o| o.as_opaque()),
                ptr::null_mut(),
                &mut flags,
            )
        };
        if status != 0 {
            bail!("VideoToolbox rejected the frame ({status})");
        }
        // SAFETY: the session is valid; kCMTimeInvalid flushes every pending frame.
        let status = unsafe { self.session.complete_frames(kCMTimeInvalid) };
        if status != 0 {
            bail!("VideoToolbox could not finish the frame ({status})");
        }
        self.output.take()
    }

    fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for VideoToolboxEncoder {
    fn drop(&mut self) {
        // SAFETY: invalidating stops callbacks before the boxed output is freed.
        unsafe { self.session.invalidate() };
    }
}

fn number(value: i32) -> CFRetained<CFNumber> {
    CFNumber::new_i32(value)
}

fn encoder_specification(low_latency: bool) -> CFRetained<CFDictionary<CFString, CFType>> {
    // SAFETY: the keys are framework constants.
    let (hardware, latency) = unsafe {
        (kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder, kVTVideoEncoderSpecification_EnableLowLatencyRateControl)
    };
    let yes: &CFType = CFBoolean::new(true);
    if low_latency {
        CFDictionary::from_slices(&[hardware, latency], &[yes, yes])
    } else {
        CFDictionary::from_slices(&[hardware], &[yes])
    }
}

fn source_attributes(settings: EncoderSettings) -> CFRetained<CFDictionary<CFString, CFType>> {
    let format = number(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange as i32);
    let width = number(settings.width as i32);
    let height = number(settings.height as i32);
    let surface = CFDictionary::<CFString, CFType>::empty();
    // SAFETY: the keys are framework constants.
    let keys = unsafe {
        [kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey]
    };
    let values: [&CFType; 4] = [&format, &width, &height, &surface];
    CFDictionary::from_slices(&keys, &values)
}

fn keyframe_options() -> CFRetained<CFDictionary<CFString, CFType>> {
    // SAFETY: the key is a framework constant.
    let key = unsafe { kVTEncodeFrameOptionKey_ForceKeyFrame };
    CFDictionary::from_slices(&[key], &[CFBoolean::new(true) as &CFType])
}

fn create_session(settings: EncoderSettings, low_latency: bool, output: &Output) -> Result<CFRetained<VTCompressionSession>> {
    let specification = encoder_specification(low_latency);
    let attributes = source_attributes(settings);
    let mut session: *mut VTCompressionSession = ptr::null_mut();
    // SAFETY: every pointer is valid for the call, and the refcon points at the boxed output,
    // which the encoder keeps alive until it invalidates the session.
    let status = unsafe {
        VTCompressionSession::create(
            None,
            settings.width as i32,
            settings.height as i32,
            kCMVideoCodecType_H264,
            Some(specification.as_opaque()),
            Some(attributes.as_opaque()),
            None,
            Some(on_encoded),
            output as *const Output as *mut c_void,
            NonNull::from(&mut session),
        )
    };
    let session = NonNull::new(session).filter(|_| status == 0);
    let Some(session) = session else { bail!("no hardware H.264 encoder ({status})") };
    // SAFETY: a successful create returns a session we own.
    Ok(unsafe { CFRetained::from_raw(session) })
}

fn set(session: &VTCompressionSession, key: &CFString, value: &CFType) -> Result<()> {
    // SAFETY: the session, key and value are valid CF objects.
    let status = unsafe { VTSessionSetProperty(session, key, Some(value)) };
    if status != 0 {
        bail!("VideoToolbox refused {key} ({status})");
    }
    Ok(())
}

fn configure(session: &VTCompressionSession, settings: EncoderSettings) -> Result<()> {
    let yes: &CFType = CFBoolean::new(true);
    let no: &CFType = CFBoolean::new(false);
    // SAFETY: the keys and values are framework constants.
    unsafe {
        set(session, kVTCompressionPropertyKey_RealTime, yes)?;
        set(session, kVTCompressionPropertyKey_AllowFrameReordering, no)?;
        let _ = set(session, kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel);
        set(session, kVTCompressionPropertyKey_AverageBitRate, &number(settings.bits_per_second as i32))?;
        set(session, kVTCompressionPropertyKey_ExpectedFrameRate, &number(settings.fps as i32))?;
        set(session, kVTCompressionPropertyKey_MaxKeyFrameInterval, &number(settings.keyframe_every() as i32))?;
        let _ = set(session, kVTCompressionPropertyKey_ColorPrimaries, kCVImageBufferColorPrimaries_ITU_R_709_2);
        let _ = set(session, kVTCompressionPropertyKey_TransferFunction, kCVImageBufferTransferFunction_ITU_R_709_2);
        let _ = set(session, kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2);
    }
    Ok(())
}

fn filled_pixel_buffer(pool: &CVPixelBufferPool, frame: &Nv12) -> Result<CFRetained<CVPixelBuffer>> {
    let mut buffer: *mut CVPixelBuffer = ptr::null_mut();
    // SAFETY: the pool is valid and the out pointer is writable.
    let status = unsafe { CVPixelBufferPool::create_pixel_buffer(None, pool, NonNull::from(&mut buffer)) };
    let buffer = NonNull::new(buffer).filter(|_| status == kCVReturnSuccess);
    let Some(buffer) = buffer else { bail!("no pixel buffer from VideoToolbox ({status})") };
    // SAFETY: a successful create returns a buffer we own.
    let buffer = unsafe { CFRetained::from_raw(buffer) };
    let (width, height) = (frame.width as usize, frame.height as usize);
    let (luma, chroma) = frame.bytes.split_at(width * height);
    // SAFETY: the buffer is locked while its planes are written.
    unsafe {
        if CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) != kCVReturnSuccess {
            bail!("could not lock the pixel buffer");
        }
        copy_plane(&buffer, 0, luma, width, height);
        copy_plane(&buffer, 1, chroma, width, height / 2);
        CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
    }
    Ok(buffer)
}

unsafe fn copy_plane(buffer: &CVPixelBuffer, plane: usize, source: &[u8], row_bytes: usize, rows: usize) {
    let base = CVPixelBufferGetBaseAddressOfPlane(buffer, plane).cast::<u8>();
    let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane);
    if base.is_null() || stride < row_bytes {
        return;
    }
    for (row, line) in source.chunks_exact(row_bytes).take(rows).enumerate() {
        // SAFETY: the locked plane holds `rows` rows of `stride` bytes, and stride >= row_bytes.
        unsafe { ptr::copy_nonoverlapping(line.as_ptr(), base.add(row * stride), row_bytes) };
    }
}

unsafe extern "C-unwind" fn on_encoded(
    refcon: *mut c_void,
    _frame: *mut c_void,
    status: i32,
    flags: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // SAFETY: refcon is the boxed Output that outlives the session.
    let output = unsafe { &*(refcon as *const Output) };
    if status != 0 {
        *output.failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(status);
        return;
    }
    if flags.contains(VTEncodeInfoFlags::FrameDropped) || sample.is_null() {
        return;
    }
    // SAFETY: VideoToolbox passes a valid sample buffer for the duration of the callback.
    if let Some(picture) = unsafe { picture_from(&*sample) } {
        output.pictures.lock().unwrap_or_else(PoisonError::into_inner).push(picture);
    }
}

unsafe fn picture_from(sample: &CMSampleBuffer) -> Option<EncodedPicture> {
    let keyframe = unsafe { !is_not_sync(sample) };
    let block = unsafe { sample.data_buffer()? };
    let data = unsafe { block_bytes(&block)? };
    let mut annex_b = Vec::with_capacity(data.len() + 64);
    if keyframe {
        let format = unsafe { sample.format_description()? };
        for set in unsafe { parameter_sets(&format) } {
            annex_b.extend_from_slice(&super::START_CODE);
            annex_b.extend_from_slice(&set);
        }
    }
    annex_b.extend_from_slice(&annex_b_from_length_prefixed(&data, NAL_LENGTH_SIZE));
    Some(EncodedPicture { keyframe, data: annex_b })
}

unsafe fn is_not_sync(sample: &CMSampleBuffer) -> bool {
    let Some(attachments) = (unsafe { sample.sample_attachments_array(false) }) else { return false };
    if attachments.count() == 0 {
        return false;
    }
    let first = unsafe { attachments.value_at_index(0) }.cast::<CFDictionary>();
    if first.is_null() {
        return false;
    }
    let key: *const CFString = unsafe { kCMSampleAttachmentKey_NotSync };
    unsafe { (*first).contains_ptr_key(key.cast()) }
}

unsafe fn block_bytes(block: &CMBlockBuffer) -> Option<Vec<u8>> {
    let length = unsafe { block.data_length() };
    let mut bytes = vec![0u8; length];
    let destination = NonNull::new(bytes.as_mut_ptr().cast::<c_void>())?;
    let status = unsafe { block.copy_data_bytes(0, length, destination) };
    (status == 0).then_some(bytes)
}

unsafe fn parameter_sets(format: &CMFormatDescription) -> Vec<Vec<u8>> {
    let mut count = 0usize;
    let status = unsafe {
        CMVideoFormatDescriptionGetH264ParameterSetAtIndex(format, 0, ptr::null_mut(), ptr::null_mut(), &mut count, ptr::null_mut())
    };
    if status != 0 {
        return Vec::new();
    }
    (0..count)
        .filter_map(|index| {
            let (mut pointer, mut size): (*const u8, usize) = (ptr::null(), 0);
            let status = unsafe {
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(format, index, &mut pointer, &mut size, ptr::null_mut(), ptr::null_mut())
            };
            (status == 0 && !pointer.is_null()).then(|| unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec())
        })
        .collect()
}
