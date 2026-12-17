use std::mem::ManuallyDrop;
use std::sync::OnceLock;

use anyhow::{anyhow, bail, Context as _, Result};
use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_BOOL, VT_UI4};
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};

use super::{is_h264_keyframe, EncodedPicture, EncoderSettings, Nv12, ParameterSets, VideoEncoder};

const HUNDRED_NANOSECONDS_PER_SECOND: i64 = 10_000_000;
const MAX_SOFTWARE_PIXELS: u32 = 1920 * 1080;

struct Transform {
    mft: IMFTransform,
    codec: Option<ICodecAPI>,
    events: Option<IMFMediaEventGenerator>,
}

// SAFETY: Media Foundation encoder transforms are free-threaded COM objects created in the
// multithreaded apartment, and each encoder is only ever driven by one thread at a time.
unsafe impl Send for Transform {}

pub struct MediaFoundationH264 {
    transform: Transform,
    name: String,
    settings: EncoderSettings,
    frames_in: i64,
    inputs_wanted: u32,
    sets: ParameterSets,
}

pub fn open(settings: EncoderSettings) -> Result<Box<dyn VideoEncoder>> {
    start_media_foundation()?;
    let mut failures = Vec::new();
    for (activate, name) in encoders(MFT_ENUM_FLAG_HARDWARE)? {
        match unsafe { activate.ActivateObject::<IMFTransform>() }.map_err(anyhow::Error::from).and_then(|mft| configure(mft, settings, true)) {
            Ok(transform) => return Ok(Box::new(MediaFoundationH264::new(transform, name, settings))),
            Err(e) => failures.push(format!("{name}: {e:#}")),
        }
    }
    if settings.width * settings.height <= MAX_SOFTWARE_PIXELS {
        for (activate, name) in encoders(MFT_ENUM_FLAG_SYNCMFT)? {
            match unsafe { activate.ActivateObject::<IMFTransform>() }.map_err(anyhow::Error::from).and_then(|mft| configure(mft, settings, false)) {
                Ok(transform) => return Ok(Box::new(MediaFoundationH264::new(transform, name, settings))),
                Err(e) => failures.push(format!("{name}: {e:#}")),
            }
        }
    }
    bail!("no H.264 encoder could be opened ({})", if failures.is_empty() { "none found".into() } else { failures.join("; ") })
}

fn start_media_foundation() -> Result<()> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    STARTED
        .get_or_init(|| unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| e.to_string())
        })
        .clone()
        .map_err(|e| anyhow!("Media Foundation did not start: {e}"))
}

fn encoders(kind: MFT_ENUM_FLAG) -> Result<Vec<(IMFActivate, String)>> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            kind | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&input),
            Some(&output),
            &mut list,
            &mut count,
        )
        .context("listing H.264 encoders")?;
    }
    let found = (0..count as usize)
        .filter_map(|i| unsafe { std::ptr::read(list.add(i)) })
        .map(|activate| {
            let name = friendly_name(&activate).unwrap_or_else(|| "H.264 encoder".into());
            (activate, name)
        })
        .collect();
    if !list.is_null() {
        unsafe { CoTaskMemFree(Some(list as *const _)) };
    }
    Ok(found)
}

fn friendly_name(activate: &IMFActivate) -> Option<String> {
    let mut text = PWSTR::null();
    let mut length = 0u32;
    unsafe {
        activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut text, &mut length).ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        name
    }
}

fn packed(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | low as u64
}

fn video_type(subtype: &GUID, settings: EncoderSettings) -> Result<IMFMediaType> {
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, packed(settings.width, settings.height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, packed(settings.fps.max(1), 1))?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(media)
    }
}

fn configure(mft: IMFTransform, settings: EncoderSettings, hardware: bool) -> Result<Transform> {
    unsafe {
        if hardware {
            mft.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).context("unlocking the hardware encoder")?;
        }
        let output = video_type(&MFVideoFormat_H264, settings)?;
        output.SetUINT32(&MF_MT_AVG_BITRATE, settings.bits_per_second)?;
        output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        mft.SetOutputType(0, &output, 0).context("H.264 output type")?;
        mft.SetInputType(0, &video_type(&MFVideoFormat_NV12, settings)?, 0).context("NV12 input type")?;
        let codec = mft.cast::<ICodecAPI>().ok();
        if let Some(codec) = &codec {
            let _ = codec.SetValue(&CODECAPI_AVEncCommonRateControlMode, &whole(eAVEncCommonRateControlMode_CBR.0 as u32));
            let _ = codec.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &whole(settings.bits_per_second));
            let _ = codec.SetValue(&CODECAPI_AVEncMPVGOPSize, &whole(settings.keyframe_every()));
            let _ = codec.SetValue(&CODECAPI_AVLowLatencyMode, &flag(true));
        }
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        let events = if hardware { Some(mft.cast::<IMFMediaEventGenerator>().context("hardware encoder events")?) } else { None };
        Ok(Transform { mft, codec, events })
    }
}

fn whole(value: u32) -> VARIANT {
    variant(VT_UI4, VARIANT_0_0_0 { ulVal: value })
}

fn flag(on: bool) -> VARIANT {
    variant(VT_BOOL, VARIANT_0_0_0 { boolVal: if on { VARIANT_TRUE } else { VARIANT_FALSE } })
}

fn variant(vt: windows::Win32::System::Variant::VARENUM, value: VARIANT_0_0_0) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 { vt, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: value }),
        },
    }
}

impl MediaFoundationH264 {
    fn new(transform: Transform, name: String, settings: EncoderSettings) -> Self {
        let mut sets = ParameterSets::default();
        if let Some(header) = sequence_header(&transform.mft) {
            sets.learn(&header);
        }
        tracing::info!("screen share encoder: {name} at {}x{} {} fps {} kbps", settings.width, settings.height, settings.fps, settings.bits_per_second / 1000);
        Self { transform, name, settings, frames_in: 0, inputs_wanted: 0, sets }
    }

    fn sample(&mut self, frame: &Nv12) -> Result<IMFSample> {
        if (frame.width, frame.height) != (self.settings.width, self.settings.height) {
            bail!("frame is {}x{}, encoder expects {}x{}", frame.width, frame.height, self.settings.width, self.settings.height);
        }
        let duration = HUNDRED_NANOSECONDS_PER_SECOND / self.settings.fps.max(1) as i64;
        unsafe {
            let buffer = MFCreateMemoryBuffer(frame.bytes.len() as u32)?;
            let mut bytes: *mut u8 = std::ptr::null_mut();
            buffer.Lock(&mut bytes, None, None)?;
            std::ptr::copy_nonoverlapping(frame.bytes.as_ptr(), bytes, frame.bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(frame.bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(self.frames_in * duration)?;
            sample.SetSampleDuration(duration)?;
            self.frames_in += 1;
            Ok(sample)
        }
    }

    fn take_output(&mut self, out: &mut Vec<EncodedPicture>) -> Result<bool> {
        let mft = &self.transform.mft;
        unsafe {
            let info = mft.GetOutputStreamInfo(0)?;
            let provides = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 != 0;
            let own = if provides {
                None
            } else {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1024 * 1024))?)?;
                Some(sample)
            };
            let mut buffers = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(own), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
            let mut status = 0u32;
            let result = mft.ProcessOutput(0, &mut buffers, &mut status);
            let sample = ManuallyDrop::take(&mut buffers[0].pSample);
            drop(ManuallyDrop::take(&mut buffers[0].pEvents));
            match result {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let current = mft.GetOutputAvailableType(0, 0)?;
                    mft.SetOutputType(0, &current, 0)?;
                    return Ok(true);
                }
                Err(e) => return Err(e).context("encoder output"),
            }
            let Some(sample) = sample else { return Ok(true) };
            let data = sample_bytes(&sample)?;
            if !data.is_empty() {
                let keyframe = is_h264_keyframe(&data);
                out.push(self.sets.complete(EncodedPicture { keyframe, data }));
            }
            Ok(true)
        }
    }

    fn encode_hardware(&mut self, sample: IMFSample, events: IMFMediaEventGenerator) -> Result<Vec<EncodedPicture>> {
        let mut out = Vec::new();
        while self.inputs_wanted == 0 {
            self.handle(unsafe { events.GetEvent(MF_EVENT_FLAG_NONE)? }, &mut out)?;
        }
        unsafe { self.transform.mft.ProcessInput(0, &sample, 0).context("encoder input")? };
        self.inputs_wanted -= 1;
        if out.is_empty() {
            self.handle(unsafe { events.GetEvent(MF_EVENT_FLAG_NONE)? }, &mut out)?;
        }
        loop {
            match unsafe { events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(event) => self.handle(event, &mut out)?,
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => break,
                Err(e) => return Err(e).context("encoder events"),
            }
        }
        Ok(out)
    }

    fn handle(&mut self, event: IMFMediaEvent, out: &mut Vec<EncodedPicture>) -> Result<()> {
        let kind = unsafe { event.GetType()? };
        if kind == METransformNeedInput.0 as u32 {
            self.inputs_wanted += 1;
        } else if kind == METransformHaveOutput.0 as u32 {
            self.take_output(out)?;
        }
        Ok(())
    }

    fn encode_software(&mut self, sample: IMFSample) -> Result<Vec<EncodedPicture>> {
        unsafe { self.transform.mft.ProcessInput(0, &sample, 0).context("encoder input")? };
        let mut out = Vec::new();
        while self.take_output(&mut out)? {}
        Ok(out)
    }
}

impl VideoEncoder for MediaFoundationH264 {
    fn encode(&mut self, frame: &Nv12, force_keyframe: bool) -> Result<Vec<EncodedPicture>> {
        if force_keyframe || self.frames_in == 0 {
            if let Some(codec) = &self.transform.codec {
                let _ = unsafe { codec.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &whole(1)) };
            }
        }
        let sample = self.sample(frame)?;
        match self.transform.events.clone() {
            Some(events) => self.encode_hardware(sample, events),
            None => self.encode_software(sample),
        }
    }

    fn name(&self) -> &str {
        &self.name
    }
}

fn sample_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut bytes: *mut u8 = std::ptr::null_mut();
        let mut length = 0u32;
        buffer.Lock(&mut bytes, None, Some(&mut length))?;
        let data = std::slice::from_raw_parts(bytes, length as usize).to_vec();
        buffer.Unlock()?;
        Ok(data)
    }
}

fn sequence_header(mft: &IMFTransform) -> Option<Vec<u8>> {
    unsafe {
        let current = mft.GetOutputCurrentType(0).ok()?;
        let size = current.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).ok()?;
        let mut header = vec![0u8; size as usize];
        current.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None).ok()?;
        Some(header)
    }
}
