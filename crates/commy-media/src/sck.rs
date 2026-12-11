use anyhow::{bail, Context as _, Result};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use image::RgbaImage;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{available, define_class, msg_send, AllocAnyThread, DefinedClass};
use objc2_core_foundation::{CFDictionary, CFNumber};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    kCVPixelFormatType_32BGRA, CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCFrameStatus, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamFrameInfoStatus,
    SCStreamOutput, SCStreamOutputType,
};
use std::sync::mpsc::sync_channel;
use std::sync::Arc;
use std::time::Duration;

use crate::newest::{Newest, Waited};

#[derive(Debug, Clone, Copy)]
pub enum Target {
    Display(u32),
    Window(u32),
}

struct RawFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

type Frames = Arc<Newest<RawFrame>>;

const ANSWER_WAIT: Duration = Duration::from_secs(5);
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(2);
const REPEAT_AFTER: Duration = Duration::from_millis(250);
const QUEUE_DEPTH: isize = 4;
const MAX_FPS: i32 = 120;

struct OutputState {
    frames: Frames,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "CommyScreenFrames"]
    #[ivars = OutputState]
    struct FrameOutput;

    unsafe impl NSObjectProtocol for FrameOutput {}

    unsafe impl SCStreamOutput for FrameOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn stream_did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            // SAFETY: ScreenCaptureKit hands over a valid sample buffer for the duration of the call.
            if let Some(frame) = unsafe { complete_frame(sample) } {
                self.ivars().frames.put(frame);
            }
        }
    }
);

impl FrameOutput {
    fn new(frames: Frames) -> Retained<Self> {
        let this = Self::alloc().set_ivars(OutputState { frames });
        // SAFETY: NSObject's init on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

unsafe fn frame_is_complete(sample: &CMSampleBuffer) -> bool {
    let Some(attachments) = (unsafe { sample.sample_attachments_array(false) }) else { return false };
    if attachments.count() == 0 {
        return false;
    }
    let first = unsafe { attachments.value_at_index(0) }.cast::<CFDictionary>();
    if first.is_null() {
        return false;
    }
    let key = unsafe { SCStreamFrameInfoStatus } as *const _ as *const std::ffi::c_void;
    let status = unsafe { (*first).value(key) }.cast::<CFNumber>();
    if status.is_null() {
        return false;
    }
    let status = unsafe { (*status).as_i64() };
    status == Some(SCFrameStatus::Complete.0 as i64)
}

unsafe fn complete_frame(sample: &CMSampleBuffer) -> Option<RawFrame> {
    if !unsafe { frame_is_complete(sample) } {
        return None;
    }
    let image = unsafe { sample.image_buffer()? };
    unsafe { rgba_of(&image) }
}

unsafe fn rgba_of(buffer: &CVPixelBuffer) -> Option<RawFrame> {
    if unsafe { CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) } != 0 {
        return None;
    }
    let (width, height) = (CVPixelBufferGetWidth(buffer), CVPixelBufferGetHeight(buffer));
    let stride = CVPixelBufferGetBytesPerRow(buffer);
    let base = CVPixelBufferGetBaseAddress(buffer).cast::<u8>();
    let frame = (!base.is_null() && stride >= width * 4).then(|| {
        // SAFETY: the locked buffer holds `height` rows of `stride` bytes.
        let bgra = unsafe { std::slice::from_raw_parts(base, stride * height) };
        RawFrame { width: width as u32, height: height as u32, pixels: bgra_rows_to_rgba(bgra, stride, width, height) }
    });
    unsafe { CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly) };
    frame
}

pub fn bgra_rows_to_rgba(bgra: &[u8], stride: usize, width: usize, height: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in bgra.chunks(stride).take(height) {
        for pixel in row[..width * 4].chunks_exact(4) {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
    }
    rgba
}

fn shareable_content() -> Result<Retained<SCShareableContent>> {
    let (tx, rx) = sync_channel(1);
    let handler = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        // SAFETY: ScreenCaptureKit passes either a content object or an error, each valid for the call.
        let answer = match unsafe { (Retained::retain(content), error.as_ref()) } {
            (Some(content), _) => Ok(content),
            (None, Some(error)) => Err(error.localizedDescription().to_string()),
            (None, None) => Err("no shareable content".to_string()),
        };
        let _ = tx.try_send(answer);
    });
    // SAFETY: the handler is a valid block that outlives the call.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
    match rx.recv_timeout(ANSWER_WAIT) {
        Ok(Ok(content)) => Ok(content),
        Ok(Err(reason)) => bail!("screen recording is not allowed: {reason}"),
        Err(_) => bail!("ScreenCaptureKit did not answer"),
    }
}

fn filter_for(target: Target) -> Result<Retained<SCContentFilter>> {
    let content = shareable_content()?;
    // SAFETY: the content object is valid, and the filter takes its own references.
    unsafe {
        match target {
            Target::Display(id) => {
                let display = content.displays().iter().find(|d| d.displayID() == id).context("display is gone")?;
                Ok(SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &display, &NSArray::new()))
            }
            Target::Window(id) => {
                let window = content.windows().iter().find(|w| w.windowID() == id).context("window is gone or closed")?;
                Ok(SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window))
            }
        }
    }
}

fn configuration(filter: &SCContentFilter) -> Retained<SCStreamConfiguration> {
    // SAFETY: plain property reads and writes on objects we own.
    unsafe {
        let rect = filter.contentRect();
        let scale = filter.pointPixelScale() as f64;
        let config = SCStreamConfiguration::new();
        config.setWidth(((rect.size.width * scale).round() as usize).max(2));
        config.setHeight(((rect.size.height * scale).round() as usize).max(2));
        config.setPixelFormat(kCVPixelFormatType_32BGRA);
        config.setMinimumFrameInterval(CMTime::new(1, MAX_FPS));
        config.setQueueDepth(QUEUE_DEPTH);
        config.setShowsCursor(true);
        config
    }
}

fn started(stream: &SCStream) -> Result<()> {
    let (tx, rx) = sync_channel(1);
    let handler = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: the error, when present, is valid for the call.
        let answer = unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
        let _ = tx.try_send(answer);
    });
    // SAFETY: the handler is a valid block that outlives the call.
    unsafe { stream.startCaptureWithCompletionHandler(Some(&handler)) };
    match rx.recv_timeout(ANSWER_WAIT) {
        Ok(None) => Ok(()),
        Ok(Some(reason)) => bail!("screen capture did not start: {reason}"),
        Err(_) => bail!("screen capture did not start in time"),
    }
}

pub struct Capture {
    stream: Retained<SCStream>,
    _output: Retained<FrameOutput>,
    _queue: DispatchRetained<DispatchQueue>,
    frames: Frames,
    last: Option<RgbaImage>,
}

// SAFETY: SCStream and the output object are thread-safe Objective-C objects; the capture is
// driven from one thread at a time.
unsafe impl Send for Capture {}

impl Capture {
    pub fn start(target: Target) -> Result<Self> {
        if !available!(macos = 14.0) {
            bail!("ScreenCaptureKit capture needs macOS 14");
        }
        let filter = filter_for(target)?;
        let config = configuration(&filter);
        let frames = Newest::shared();
        let output = FrameOutput::new(frames.clone());
        let queue = DispatchQueue::new("chat.commy.screen-frames", DispatchQueueAttr::SERIAL);
        // SAFETY: the filter, configuration, output and queue are valid and kept alive by Capture.
        let stream = unsafe {
            let stream = SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &config, None);
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Screen,
                    Some(&queue),
                )
                .map_err(|e| anyhow::anyhow!("screen capture output: {}", e.localizedDescription()))?;
            stream
        };
        started(&stream)?;
        Ok(Self { stream, _output: output, _queue: queue, frames, last: None })
    }

    pub fn grab(&mut self) -> Result<RgbaImage> {
        let wait = if self.last.is_some() { REPEAT_AFTER } else { FIRST_FRAME_WAIT };
        match self.frames.wait(wait) {
            Waited::Fresh(raw) => {
                let image = RgbaImage::from_raw(raw.width, raw.height, raw.pixels).context("frame size mismatch")?;
                self.remember(&image);
                Ok(image)
            }
            Waited::TimedOut => self.last.clone().context("no frame arrived from ScreenCaptureKit"),
            Waited::Abandoned => bail!("screen capture ended"),
        }
    }

    fn remember(&mut self, image: &RgbaImage) {
        match &mut self.last {
            Some(last) if last.dimensions() == image.dimensions() => last.copy_from_slice(image),
            _ => self.last = Some(image.clone()),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: stopping a started stream; the completion is not needed.
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padded_bgra_rows_become_tight_rgba() {
        let bgra = [1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 9, 10, 11, 12, 13, 14, 15, 16, 0, 0];
        assert_eq!(bgra_rows_to_rgba(&bgra, 10, 2, 2), [3, 2, 1, 255, 7, 6, 5, 255, 11, 10, 9, 255, 15, 14, 13, 255]);
    }
}
