use crate::lock_or_recover::LockOrRecover;
use commy_media::video_encode::{rgba_to_nv12, EncodedPicture, EncoderSettings, VideoEncoder};
use commy_net::media::{EncodedFrame, MediaPacket, VideoCodec};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;

pub type EncoderOpener = Box<dyn FnMut(EncoderSettings) -> anyhow::Result<Box<dyn VideoEncoder>> + Send>;
pub type RelayProbe = Arc<dyn Fn() -> bool + Send + Sync>;

pub const PROBE_WIDTH: u32 = 1280;
pub const PROBE_HEIGHT: u32 = 720;

#[derive(Default)]
struct LaneState {
    viewers: Mutex<Vec<UnboundedSender<MediaPacket>>>,
    wants_keyframe: AtomicBool,
    ready: AtomicBool,
    fps: AtomicU32,
    max_width: AtomicU32,
    sent: AtomicU64,
}

impl LaneState {
    fn send(&self, packet: MediaPacket) {
        self.viewers.lock_or_recover().retain(|tx| tx.send(packet.clone()).is_ok());
    }
}

#[derive(Clone)]
pub struct CompressedLane {
    state: Arc<LaneState>,
    frames: SyncSender<image::RgbaImage>,
}

impl CompressedLane {
    pub fn start(fps: u32, max_width: u32, open: EncoderOpener) -> Self {
        let (frames, incoming) = sync_channel(1);
        let state = Arc::new(LaneState::default());
        state.wants_keyframe.store(true, Ordering::Relaxed);
        let lane = Self { state, frames };
        lane.retune(fps, max_width);
        let worker = lane.state.clone();
        std::thread::spawn(move || encode_lane(&worker, incoming, open));
        lane
    }

    pub fn retune(&self, fps: u32, max_width: u32) {
        self.state.fps.store(fps, Ordering::Relaxed);
        self.state.max_width.store(max_width, Ordering::Relaxed);
    }

    pub fn is_ready(&self) -> bool {
        self.state.ready.load(Ordering::Relaxed)
    }

    pub fn viewer_count(&self) -> usize {
        let mut viewers = self.state.viewers.lock_or_recover();
        viewers.retain(|tx| !tx.is_closed());
        viewers.len()
    }

    pub fn frames_sent(&self) -> u64 {
        self.state.sent.load(Ordering::Relaxed)
    }

    pub fn has_viewers(&self) -> bool {
        self.viewer_count() > 0
    }

    pub fn offer(&self, image: &image::RgbaImage) {
        if !self.is_ready() || !self.has_viewers() {
            return;
        }
        match self.frames.try_send(image.clone()) {
            Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
        }
    }

    pub fn ask_keyframe(&self) {
        self.state.wants_keyframe.store(true, Ordering::Relaxed);
    }

    pub fn holds(&self, tx: &UnboundedSender<MediaPacket>) -> bool {
        self.state.viewers.lock_or_recover().iter().any(|viewer| viewer.same_channel(tx))
    }

    pub fn join(&self, tx: UnboundedSender<MediaPacket>) {
        let mut viewers = self.state.viewers.lock_or_recover();
        if !viewers.iter().any(|viewer| viewer.same_channel(&tx)) {
            viewers.push(tx);
        }
        self.ask_keyframe();
    }

    pub fn leave(&self, tx: &UnboundedSender<MediaPacket>) {
        self.state.viewers.lock_or_recover().retain(|viewer| !viewer.same_channel(tx));
    }
}

fn encode_lane(state: &LaneState, incoming: Receiver<image::RgbaImage>, mut open: EncoderOpener) {
    match open(EncoderSettings::for_size(PROBE_WIDTH, PROBE_HEIGHT, state.fps.load(Ordering::Relaxed))) {
        Ok(encoder) => {
            tracing::info!("compressed screen share ready with {}", encoder.name());
            state.ready.store(true, Ordering::Relaxed);
        }
        Err(e) => {
            tracing::info!("screen share stays on JPEG: {e:#}");
            return;
        }
    }
    let mut encoder: Option<(EncoderSettings, Box<dyn VideoEncoder>)> = None;
    let mut seq = 0u64;
    while let Ok(image) = incoming.recv() {
        let image = commy_media::screen::downscale(image, state.max_width.load(Ordering::Relaxed));
        let settings = EncoderSettings::for_size(image.width(), image.height(), state.fps.load(Ordering::Relaxed));
        if encoder.as_ref().map(|(open_with, _)| *open_with) != Some(settings) {
            match open(settings) {
                Ok(fresh) => encoder = Some((settings, fresh)),
                Err(e) => {
                    tracing::warn!("compressed screen share stopped: {e:#}");
                    state.ready.store(false, Ordering::Relaxed);
                    return;
                }
            }
            state.wants_keyframe.store(true, Ordering::Relaxed);
        }
        let Some((_, active)) = encoder.as_mut() else { continue };
        let force = state.wants_keyframe.swap(false, Ordering::Relaxed);
        let pictures = match active.encode(&rgba_to_nv12(&image), force) {
            Ok(pictures) => pictures,
            Err(e) => {
                tracing::warn!("screen encode failed: {e:#}");
                encoder = None;
                continue;
            }
        };
        if !pictures.is_empty() {
            state.sent.fetch_add(1, Ordering::Relaxed);
        }
        for EncodedPicture { keyframe, data } in pictures {
            seq += 1;
            let (width, height) = (settings.width, settings.height);
            state.send(MediaPacket::EncodedVideo(EncodedFrame { seq, codec: VideoCodec::H264, keyframe, width, height, data }));
        }
    }
}

pub fn wants_compressed(offered: &[VideoCodec], lane_ready: bool) -> bool {
    lane_ready && offered.contains(&VideoCodec::H264)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_media::video_encode::Nv12;
    use std::time::Duration;

    struct CountingEncoder {
        frames: u32,
    }

    impl VideoEncoder for CountingEncoder {
        fn encode(&mut self, frame: &Nv12, force_keyframe: bool) -> anyhow::Result<Vec<EncodedPicture>> {
            self.frames += 1;
            Ok(vec![EncodedPicture { keyframe: force_keyframe || self.frames == 1, data: vec![frame.width as u8] }])
        }

        fn name(&self) -> &str {
            "counting"
        }
    }

    fn counting_opener(sizes: Arc<Mutex<Vec<(u32, u32)>>>) -> EncoderOpener {
        Box::new(move |settings| {
            sizes.lock().unwrap().push((settings.width, settings.height));
            Ok(Box::new(CountingEncoder { frames: 0 }) as Box<dyn VideoEncoder>)
        })
    }

    async fn until(mut done: impl FnMut() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out");
    }

    fn frames_of(rx: &mut tokio::sync::mpsc::UnboundedReceiver<MediaPacket>) -> Vec<EncodedFrame> {
        let mut out = Vec::new();
        while let Ok(MediaPacket::EncodedVideo(frame)) = rx.try_recv() {
            out.push(frame);
        }
        out
    }

    #[test]
    fn only_viewers_that_decode_h264_get_compressed_video() {
        assert!(wants_compressed(&[VideoCodec::H264], true));
        assert!(!wants_compressed(&[VideoCodec::H264], false), "no encoder on this machine");
        assert!(!wants_compressed(&[], true), "older or WebCodecs-less viewers");
    }

    #[tokio::test]
    async fn a_joining_viewer_starts_on_a_keyframe_at_the_share_size() {
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let lane = CompressedLane::start(60, 1280, counting_opener(sizes.clone()));
        until(|| lane.is_ready()).await;
        let picture = image::RgbaImage::new(2560, 1440);
        lane.offer(&picture);
        assert_eq!(sizes.lock().unwrap().len(), 1, "nothing is encoded while nobody watches compressed");

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        lane.join(tx.clone());
        assert!(lane.holds(&tx));
        lane.offer(&picture);
        until(|| !rx.is_empty()).await;
        let first = frames_of(&mut rx);
        assert!(first[0].keyframe);
        assert_eq!((first[0].width, first[0].height), (1280, 720));
        assert_eq!(*sizes.lock().unwrap(), vec![(1280, 720), (1280, 720)]);

        lane.offer(&picture);
        until(|| !rx.is_empty()).await;
        let second = frames_of(&mut rx);
        assert!(!second[0].keyframe);
        assert_eq!(second[0].seq, first[0].seq + 1);

        lane.ask_keyframe();
        lane.offer(&picture);
        until(|| !rx.is_empty()).await;
        assert!(frames_of(&mut rx)[0].keyframe, "a viewer's keyframe ask is answered");

        lane.leave(&tx);
        assert!(!lane.has_viewers());
    }

    #[tokio::test]
    async fn a_retuned_lane_keeps_its_viewers_and_restarts_on_a_keyframe_at_the_new_size() {
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let lane = CompressedLane::start(60, 1920, counting_opener(sizes.clone()));
        until(|| lane.is_ready()).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        lane.join(tx.clone());
        let picture = image::RgbaImage::new(2560, 1440);
        let mut before = Vec::new();
        for _ in 0..2 {
            lane.offer(&picture);
            until(|| !rx.is_empty()).await;
            before.extend(frames_of(&mut rx));
        }

        lane.retune(30, 1280);
        lane.offer(&picture);
        until(|| !rx.is_empty()).await;
        let after = frames_of(&mut rx);
        assert!(lane.holds(&tx), "the viewer stays on the lane");
        assert!(after[0].keyframe);
        assert_eq!((after[0].width, after[0].height), (1280, 720));
        assert_eq!(after[0].seq, before.last().unwrap().seq + 1, "the frame count carries on");
        assert_eq!(sizes.lock().unwrap().last(), Some(&(1280, 720)));
    }

    #[tokio::test]
    async fn a_machine_without_an_encoder_never_gets_ready() {
        let lane = CompressedLane::start(60, 1280, Box::new(|_| anyhow::bail!("no encoder")));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!lane.is_ready());
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        lane.join(tx);
        lane.offer(&image::RgbaImage::new(64, 64));
    }
}
