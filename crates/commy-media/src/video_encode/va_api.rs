use anyhow::{anyhow, Context, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;

use super::{EncodedPicture, EncoderSettings, Nv12, VideoEncoder};

const HARDWARE_H264_ENCODERS: [&str; 3] = ["vah264lpenc", "vah264enc", "vaapih264enc"];
const MAX_IN_FLIGHT: u64 = 2;
const OUTPUT_WAIT: gst::ClockTime = gst::ClockTime::from_mseconds(50);

struct VaApiEncoder {
    name: String,
    pipeline: gst::Pipeline,
    source: gst_app::AppSrc,
    sink: gst_app::AppSink,
    encoder_output: gst::Pad,
    settings: EncoderSettings,
    pushed: u64,
    pulled: u64,
}

pub fn open(settings: EncoderSettings) -> Result<Box<dyn VideoEncoder>> {
    gst::init().context("GStreamer did not start")?;
    let (name, encoder) = HARDWARE_H264_ENCODERS
        .iter()
        .find_map(|name| gst::ElementFactory::make(name).build().ok().map(|element| (name.to_string(), element)))
        .ok_or_else(|| anyhow!("no VA-API H.264 encoder (GStreamer va plugin) on this machine"))?;
    tune_for_screen_share(&encoder, &settings);
    let source = gst_app::AppSrc::builder()
        .caps(&raw_caps(&settings))
        .format(gst::Format::Time)
        .is_live(true)
        .block(false)
        .max_bytes(settings.width as u64 * settings.height as u64 * 3 / 2 * MAX_IN_FLIGHT * 2)
        .build();
    let parse = gst::ElementFactory::make("h264parse").property("config-interval", -1i32).build().context("no h264parse element")?;
    let sink = gst_app::AppSink::builder()
        .caps(&gst::Caps::builder("video/x-h264").field("stream-format", "byte-stream").field("alignment", "au").build())
        .sync(false)
        .build();
    let pipeline = gst::Pipeline::new();
    pipeline.add_many([source.upcast_ref(), &encoder, &parse, sink.upcast_ref()])?;
    gst::Element::link_many([source.upcast_ref(), &encoder, &parse, sink.upcast_ref()])?;
    let encoder_output = encoder.static_pad("src").ok_or_else(|| anyhow!("{name} has no output pad"))?;
    pipeline.set_state(gst::State::Playing).with_context(|| format!("{name} did not start"))?;
    Ok(Box::new(VaApiEncoder { name, pipeline, source, sink, encoder_output, settings, pushed: 0, pulled: 0 }))
}

fn raw_caps(settings: &EncoderSettings) -> gst::Caps {
    gst_video::VideoInfo::builder(gst_video::VideoFormat::Nv12, settings.width, settings.height)
        .fps(gst::Fraction::new(settings.fps.max(1) as i32, 1))
        .build()
        .map(|info| info.to_caps().unwrap_or_else(|_| gst::Caps::new_empty()))
        .unwrap_or_else(|_| gst::Caps::new_empty())
}

fn tune_for_screen_share(encoder: &gst::Element, settings: &EncoderSettings) {
    let kbits = settings.bits_per_second / 1000;
    set_if_known(encoder, "rate-control", "cbr");
    set_if_known(encoder, "bitrate", &kbits.to_string());
    set_if_known(encoder, "key-int-max", &settings.keyframe_every().to_string());
    set_if_known(encoder, "keyframe-period", &settings.keyframe_every().to_string());
    set_if_known(encoder, "b-frames", "0");
    set_if_known(encoder, "max-bframes", "0");
    set_if_known(encoder, "target-usage", "7");
    set_if_known(encoder, "ref-frames", "1");
}

fn set_if_known(element: &gst::Element, property: &str, value: &str) {
    if element.find_property(property).is_some() {
        element.set_property_from_str(property, value);
    }
}

impl VaApiEncoder {
    fn frame_duration(&self) -> gst::ClockTime {
        gst::ClockTime::from_nseconds(1_000_000_000 / self.settings.fps.max(1) as u64)
    }

    fn buffer_for(&self, frame: &Nv12) -> Result<gst::Buffer> {
        let (width, height) = (frame.width, frame.height);
        let luma = (width * height) as usize;
        let mut buffer = gst::Buffer::from_slice(frame.bytes.clone());
        {
            let buffer = buffer.get_mut().ok_or_else(|| anyhow!("frame buffer is shared"))?;
            let duration = self.frame_duration();
            buffer.set_pts(duration * self.pushed);
            buffer.set_duration(duration);
            gst_video::VideoMeta::add_full(
                buffer,
                gst_video::VideoFrameFlags::empty(),
                gst_video::VideoFormat::Nv12,
                width,
                height,
                &[0, luma],
                &[width as i32, width as i32],
            )?;
        }
        Ok(buffer)
    }

    fn ask_for_keyframe(&self) {
        let event = gst_video::UpstreamForceKeyUnitEvent::builder().all_headers(true).build();
        self.encoder_output.send_event(event);
    }

    fn collect(&mut self, wait: Option<gst::ClockTime>) -> Vec<EncodedPicture> {
        let mut pictures = Vec::new();
        let mut timeout = wait;
        while let Some(sample) = self.sink.try_pull_sample(timeout.unwrap_or(gst::ClockTime::ZERO)) {
            timeout = None;
            self.pulled += 1;
            let Some(buffer) = sample.buffer() else { continue };
            let Ok(map) = buffer.map_readable() else { continue };
            pictures.push(EncodedPicture { keyframe: !buffer.flags().contains(gst::BufferFlags::DELTA_UNIT), data: map.as_slice().to_vec() });
        }
        pictures
    }
}

impl VideoEncoder for VaApiEncoder {
    fn encode(&mut self, frame: &Nv12, force_keyframe: bool) -> Result<Vec<EncodedPicture>> {
        if force_keyframe {
            self.ask_for_keyframe();
        }
        let buffer = self.buffer_for(frame)?;
        self.source.push_buffer(buffer).map_err(|flow| anyhow!("{} refused a frame: {flow:?}", self.name))?;
        self.pushed += 1;
        let behind = self.pushed.saturating_sub(self.pulled) > MAX_IN_FLIGHT;
        Ok(self.collect(behind.then_some(OUTPUT_WAIT)))
    }

    fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for VaApiEncoder {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
