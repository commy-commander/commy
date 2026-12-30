use crate::compressed_lane::{wants_compressed, CompressedLane, EncoderOpener, ViewerLink};
use crate::lock_or_recover::LockOrRecover;
use commy_core::{ChannelId, ServerId, UserId};
use commy_media::{InputHandle, Mixer, OutputHandle, StreamGuards};
use commy_net::media::{EncodedFrame, InkMark, MediaPacket, VideoCodec};
use commy_net::node::MediaChannel;
use commy_net::pet_line::PetLine;
use commy_net::LinkFit;
use commy_view::pet::Caller;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

use crate::stream_ink::{Bucket, InkHub, InkNews, InkSink};

pub use commy_view::calls::should_dial;

pub fn mixer_key(user: UserId) -> u64 {
    let bytes = user.0.as_bytes();
    u64::from_le_bytes(bytes[..8].try_into().unwrap())
}

pub fn silenced(until_ms: &AtomicI64) -> bool {
    chrono::Utc::now().timestamp_millis() < until_ms.load(Ordering::Relaxed)
}

const STREAM_AUDIO_KEY_BIT: u64 = 1 << 63;

pub fn stream_audio_key(user: UserId) -> u64 {
    mixer_key(user) ^ STREAM_AUDIO_KEY_BIT
}

pub type PetLineSink = Arc<dyn Fn(serde_json::Value) + Send + Sync>;

pub struct VoiceSession {
    pub server: ServerId,
    pub channel: ChannelId,
    pub mixer: Arc<Mutex<Mixer>>,
    pub deafened: Arc<AtomicBool>,
    pub mic_broadcast: broadcast::Sender<(u32, Arc<Vec<u8>>)>,
    pub last_activity: Arc<std::sync::atomic::AtomicI64>,
    pub joined_ms: i64,
    me: UserId,
    own_silence: Arc<AtomicI64>,
    timeouts: HashMap<UserId, i64>,
    peer_silence: HashMap<UserId, Arc<AtomicI64>>,
    peers: HashMap<UserId, JoinHandle<()>>,
    link_loss: LinkLoss,
    links: HashMap<UserId, (commy_net::node::Connection, Arc<Mutex<JitterMeter>>)>,
    dialing: HashSet<UserId>,
    unanswered: commy_view::calls::Unanswered,
    linked_at: HashMap<UserId, std::time::Instant>,
    link_joins: HashMap<UserId, i64>,
    answered: HashMap<UserId, i64>,
    sibling_answers: HashMap<String, std::time::Instant>,
    devices: StreamGuards,
    need: commy_view::calls::DeviceNeed,
    on_speaking: SpeakingSink,
    mic_tx: mpsc::UnboundedSender<Vec<i16>>,
    pet_line: Arc<Mutex<PetLine>>,
    pet_link: Option<mpsc::UnboundedSender<MediaPacket>>,
    pub on_pet_line: PetLineSink,
    _seq_task: JoinHandle<()>,
    _keep_running: crate::call_service::CallKeeper,
}

#[derive(Debug, Clone)]
pub struct LinkStats {
    pub user: UserId,
    pub rtt_ms: f32,
    pub loss_pct: f32,
    pub lost_packets: u64,
    pub sent_packets: u64,
    pub jitter_ms: f32,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub path: commy_net::LinkPath,
    pub linked_for: Option<std::time::Duration>,
}

#[derive(Debug, Default)]
pub struct JitterMeter {
    last: Option<(u32, std::time::Instant)>,
    jitter_ms: f32,
}

impl JitterMeter {
    const RFC3550_SMOOTHING_DIVISOR: f32 = 16.0;

    pub fn arrived(&mut self, seq: u32, at: std::time::Instant) {
        if let Some((last_seq, last_at)) = self.last {
            if seq > last_seq {
                let expected = (seq - last_seq) as f32 * VOICE_FRAME_MS as f32;
                let actual = at.duration_since(last_at).as_secs_f32() * 1000.0;
                let d = (actual - expected).abs();
                self.jitter_ms += (d - self.jitter_ms) / Self::RFC3550_SMOOTHING_DIVISOR;
            }
        }
        if self.last.map_or(true, |(s, _)| seq > s) {
            self.last = Some((seq, at));
        }
    }

    pub fn jitter_ms(&self) -> f32 {
        self.jitter_ms
    }
}

pub type SpeakingSink = Arc<dyn Fn(UserId, bool) + Send + Sync>;

type LinkLoss = Arc<Mutex<HashMap<UserId, f32>>>;

const LOSS_SAMPLE_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

const ENCODER_ADAPTS_EVERY_FRAMES: u32 = 100;

#[derive(Debug, Default)]
pub struct LossTracker {
    last: Option<(u64, u64)>,
    smoothed_pct: f32,
}

impl LossTracker {
    const MIN_PACKETS_PER_SAMPLE: u64 = 20;
    const RISE: f32 = 0.5;
    const FALL: f32 = 0.1;

    pub fn sample(&mut self, lost: u64, sent: u64) -> f32 {
        match self.last {
            Some((lost_before, sent_before)) if sent >= sent_before + Self::MIN_PACKETS_PER_SAMPLE => {
                let pct = (lost.saturating_sub(lost_before) as f32 * 100.0 / (sent - sent_before) as f32).min(100.0);
                let rate = if pct > self.smoothed_pct { Self::RISE } else { Self::FALL };
                self.smoothed_pct += (pct - self.smoothed_pct) * rate;
                self.last = Some((lost, sent));
            }
            Some((_, sent_before)) if sent >= sent_before => {}
            _ => self.last = Some((lost, sent)),
        }
        self.smoothed_pct
    }
}

fn worst_loss(link_loss: &LinkLoss) -> f32 {
    link_loss.lock_or_recover().values().copied().fold(0.0, f32::max)
}

const SPEAKING_TICK: std::time::Duration = std::time::Duration::from_millis(50);

const VOICE_FRAME_MS: u32 = 10;

const SILENT_FRAMES_PER_TICK: u32 = (SPEAKING_TICK.as_millis() / VOICE_FRAME_MS as u128) as u32;

enum Heard {
    Opus(Vec<u8>),
    Pcm(Vec<i16>),
}

fn adapt_encoder(encoder: &mut commy_audio::codec::VoiceEncoder, loss_pct: f32) {
    let before = encoder.bitrate();
    encoder.adapt_to_loss(loss_pct);
    if encoder.bitrate() != before {
        tracing::info!("voice bitrate {} kbps for {loss_pct:.1}% loss", encoder.bitrate() / 1000);
    }
}

fn credit_silence(detector: &mut commy_media::SpeakingDetector) -> Option<bool> {
    let mut change = None;
    for _ in 0..SILENT_FRAMES_PER_TICK {
        if let Some(c) = detector.push_voiced(false) {
            change = Some(c);
        }
    }
    change
}

fn open_mic(
    processor: Arc<Mutex<commy_audio::VoiceProcessor>>,
    tx: mpsc::UnboundedSender<Vec<i16>>,
    input: Option<String>,
) -> Option<InputHandle> {
    commy_media::start_microphone(processor, tx, input)
        .inspect_err(|e| tracing::warn!("microphone unavailable, staying listen-only: {e}"))
        .ok()
}

fn open_speaker(mixer: Arc<Mutex<Mixer>>, output: Option<String>, far_end: commy_audio::echo::FarEndSink) -> Option<OutputHandle> {
    commy_media::start_playback(mixer, output, Some(far_end))
        .inspect_err(|e| tracing::warn!("speaker unavailable: {e}"))
        .ok()
}

impl VoiceSession {
    pub fn start(
        server: ServerId,
        channel: ChannelId,
        devices: StreamGuards,
        mic_rx: mpsc::UnboundedReceiver<Vec<i16>>,
        mic_tx: mpsc::UnboundedSender<Vec<i16>>,
        deafened: bool,
        me: UserId,
        on_speaking: SpeakingSink,
    ) -> Self {
        let (mic_broadcast, _) = broadcast::channel(64);
        let now = || chrono::Utc::now().timestamp();
        let last_activity = Arc::new(std::sync::atomic::AtomicI64::new(now()));
        let own_silence = Arc::new(AtomicI64::new(0));
        let mixer = Arc::new(Mutex::new(Mixer::new()));
        let link_loss: LinkLoss = Arc::default();
        let seq_task = {
            let link_loss = link_loss.clone();
            let mic_broadcast = mic_broadcast.clone();
            let last_activity = last_activity.clone();
            let on_speaking = on_speaking.clone();
            let own_silence = own_silence.clone();
            let mixer = mixer.clone();
            let my_key = mixer_key(me);
            tokio::spawn(async move {
                let mut mic_rx = mic_rx;
                let mut seq: u32 = 0;
                let mut encoder = commy_audio::codec::VoiceEncoder::new();
                let mut detector = commy_media::SpeakingDetector::default();
                let mut tick = tokio::time::interval(SPEAKING_TICK);
                let mut heard_since_tick = false;
                loop {
                    tokio::select! {
                        pcm = mic_rx.recv() => {
                            let Some(pcm) = pcm else { break };
                            heard_since_tick = true;
                            if commy_media::frame_has_signal(&pcm) {
                                last_activity.store(chrono::Utc::now().timestamp(), Ordering::Relaxed);
                            }
                            if silenced(&own_silence) {
                                continue;
                            }
                            if let Some(speaking) = detector.push(&pcm) {
                                mixer.lock_or_recover().set_speaking(my_key, speaking);
                                on_speaking(me, speaking);
                            }
                            if seq % ENCODER_ADAPTS_EVERY_FRAMES == 0 {
                                adapt_encoder(&mut encoder, worst_loss(&link_loss));
                            }
                            if let Some(packet) = encoder.encode(&pcm) {
                                let _ = mic_broadcast.send((seq, Arc::new(packet)));
                            }
                            seq = seq.wrapping_add(1);
                        }
                        _ = tick.tick() => {
                            if !std::mem::take(&mut heard_since_tick) {
                                if let Some(speaking) = credit_silence(&mut detector) {
                                    mixer.lock_or_recover().set_speaking(my_key, speaking);
                                    on_speaking(me, speaking);
                                }
                            }
                        }
                    }
                }
                if detector.reset() {
                    mixer.lock_or_recover().set_speaking(my_key, false);
                    on_speaking(me, false);
                }
            })
        };
        Self {
            server,
            channel,
            mixer,
            deafened: Arc::new(AtomicBool::new(deafened)),
            mic_broadcast,
            last_activity,
            joined_ms: chrono::Utc::now().timestamp_millis(),
            me,
            own_silence,
            timeouts: HashMap::new(),
            peer_silence: HashMap::new(),
            peers: HashMap::new(),
            link_loss,
            links: HashMap::new(),
            dialing: HashSet::new(),
            unanswered: commy_view::calls::Unanswered::default(),
            linked_at: HashMap::new(),
            link_joins: HashMap::new(),
            answered: HashMap::new(),
            sibling_answers: HashMap::new(),
            devices,
            need: commy_view::calls::DeviceNeed::default(),
            on_speaking,
            mic_tx,
            pet_line: Arc::default(),
            pet_link: None,
            on_pet_line: Arc::new(|_| {}),
            _seq_task: seq_task,
            _keep_running: crate::call_service::CallKeeper::hold(),
        }
    }

    pub fn me(&self) -> UserId {
        self.me
    }

    pub fn mic_open(&self) -> bool {
        self.devices.mic.is_some()
    }

    pub fn hold_devices(
        &mut self,
        need: commy_view::calls::DeviceNeed,
        processor: Arc<Mutex<commy_audio::VoiceProcessor>>,
        input: Option<String>,
        output: Option<String>,
    ) {
        if need.mic != self.need.mic {
            self.devices.mic = None;
            self.devices.mic = need.mic.then(|| open_mic(processor.clone(), self.mic_tx.clone(), input)).flatten();
            tracing::info!("call microphone {}", if need.mic { "opened" } else { "closed" });
        }
        if need.speaker != self.need.speaker {
            self.devices.speaker = None;
            let far_end = processor.lock_or_recover().far_end_sink();
            self.devices.speaker = need.speaker.then(|| open_speaker(self.mixer.clone(), output, far_end)).flatten();
            tracing::info!("call speaker {}", if need.speaker { "opened" } else { "closed" });
        }
        self.need = need;
    }

    pub fn switch_devices(
        &mut self,
        processor: Arc<Mutex<commy_audio::VoiceProcessor>>,
        input: Option<String>,
        output: Option<String>,
    ) {
        let need = std::mem::take(&mut self.need);
        self.hold_devices(commy_view::calls::DeviceNeed::default(), processor.clone(), None, None);
        self.hold_devices(need, processor, input, output);
    }

    pub fn has_peer(&self, user: UserId) -> bool {
        self.peers.get(&user).is_some_and(|task| !task.is_finished())
    }

    pub fn claim_dial(&mut self, user: UserId) -> bool {
        !self.has_peer(user) && self.dialing.insert(user)
    }

    pub fn claim_dial_to(&mut self, user: UserId, our_node: &str, their_node: &str, now_ms: i64) -> bool {
        let linked = self.has_peer(user);
        self.unanswered.dials(user, our_node, their_node, linked, now_ms) && self.claim_dial(user)
    }

    pub fn keep_unanswered(&mut self, here: impl Fn(&UserId) -> bool) {
        self.unanswered.keep_only(here);
    }

    pub fn dial_failed(&mut self, user: UserId) {
        self.dialing.remove(&user);
    }

    pub fn set_timeouts(&mut self, timeouts: HashMap<UserId, i64>) {
        let until = |user: UserId| timeouts.get(&user).copied().unwrap_or(0);
        self.own_silence.store(until(self.me), Ordering::Relaxed);
        for (user, silence) in &self.peer_silence {
            silence.store(until(*user), Ordering::Relaxed);
        }
        self.timeouts = timeouts;
    }

    pub fn peer_node(&self, user: UserId) -> Option<String> {
        let (connection, _) = self.links.get(&user)?;
        Some(data_encoding::HEXLOWER.encode(connection.remote_id().as_bytes()))
    }

    pub fn live_peers(&self) -> Vec<UserId> {
        self.peers.iter().filter(|(_, task)| !task.is_finished()).map(|(user, _)| *user).collect()
    }

    pub fn linked_users(&self) -> Vec<UserId> {
        self.peers.keys().copied().collect()
    }

    pub fn link_outlived(&mut self, user: UserId, node: &str, voice: Option<ChannelId>, since: Option<i64>) -> bool {
        let here = voice == Some(self.channel);
        let linked = self.peer_node(user).zip(self.linked_at.get(&user).map(|at| at.elapsed()));
        let link = linked.as_ref().map(|(node, age)| (node.as_str(), *age));
        let outlived = crate::devices::link_outlived(link, here, node, self.link_joins.get(&user).copied(), since);
        let adopt = !outlived && here && crate::devices::same_link(link, node);
        if let Some(since) = since.filter(|_| adopt) {
            self.link_joins.insert(user, since);
        }
        outlived
    }

    pub fn owes_answer(&mut self, user: UserId, voice: Option<ChannelId>, since: Option<i64>) -> bool {
        let here = voice == Some(self.channel);
        let owed = crate::devices::new_join(self.answered.get(&user).copied(), here, since);
        if let Some(since) = since.filter(|_| owed) {
            self.answered.insert(user, since);
        }
        owed
    }

    pub fn owes_sibling_answer(&mut self, node: &str) -> bool {
        let node = node.to_ascii_lowercase();
        let owed = commy_view::voice_links::sibling_answer_due(self.sibling_answers.get(&node).map(|at| at.elapsed()));
        if owed {
            self.sibling_answers.insert(node, std::time::Instant::now());
        }
        owed
    }

    pub fn attach_peer(&mut self, user: UserId, media: MediaChannel, caller: Caller) {
        let meter = Arc::new(Mutex::new(JitterMeter::default()));
        tracing::info!("voice link up with {user}");
        self.linked_at.insert(user, std::time::Instant::now());
        match caller.joined {
            Some(since) => self.link_joins.insert(user, since),
            None => self.link_joins.remove(&user),
        };
        self.links.insert(user, (media.connection.clone(), meter.clone()));
        let MediaChannel { incoming, outgoing, connection, .. } = media;
        self.pump_peer(user, incoming, outgoing, meter, Some(connection), caller);
    }

    fn pump_peer(
        &mut self,
        user: UserId,
        mut incoming: mpsc::UnboundedReceiver<MediaPacket>,
        outgoing: mpsc::UnboundedSender<MediaPacket>,
        meter: Arc<Mutex<JitterMeter>>,
        connection: Option<commy_net::node::Connection>,
        caller: Caller,
    ) {
        self.dialing.remove(&user);
        let key = mixer_key(user);
        if let Some(old) = self.peers.remove(&user) {
            old.abort();
            self.mixer.lock_or_recover().remove_peer(key);
        }
        let mixer = self.mixer.clone();
        let deafened = self.deafened.clone();
        let mut mic_rx = self.mic_broadcast.subscribe();
        let on_speaking = self.on_speaking.clone();
        let silence = Arc::new(AtomicI64::new(self.timeouts.get(&user).copied().unwrap_or(0)));
        self.peer_silence.insert(user, silence.clone());
        let link_loss = self.link_loss.clone();
        let (me, pet_line, on_pet_line) = (self.me, self.pet_line.clone(), self.on_pet_line.clone());
        if caller.pet {
            let _ = outgoing.send(pet_line.lock_or_recover().linked(user, me, chrono::Utc::now().timestamp_millis()));
            self.pet_link = Some(outgoing.clone());
            self.say_pet_line();
        }

        let task = tokio::spawn(async move {
            let mut decoder = commy_audio::codec::VoiceDecoder::new();
            let mut detector = commy_media::SpeakingDetector::default();
            let mut tick = tokio::time::interval(SPEAKING_TICK);
            let mut loss_tick = tokio::time::interval(LOSS_SAMPLE_EVERY);
            let mut loss = LossTracker::default();
            let mut heard_since_tick = false;
            loop {
                tokio::select! {
                    _ = loss_tick.tick(), if connection.is_some() => {
                        if let Some(stats) = connection.as_ref().map(|c| c.stats()) {
                            let pct = loss.sample(stats.lost_packets, stats.udp_tx.datagrams);
                            link_loss.lock_or_recover().insert(user, pct);
                        }
                    }
                    _ = tick.tick() => {
                        if !std::mem::take(&mut heard_since_tick) {
                            if let Some(speaking) = credit_silence(&mut detector) {
                                mixer.lock_or_recover().set_speaking(key, speaking);
                                on_speaking(user, speaking);
                            }
                        }
                    }
                    packet = incoming.recv() => {
                        if packet.is_some() && silenced(&silence) {
                            continue;
                        }
                        let (seq, heard) = match packet {
                            Some(MediaPacket::Opus { seq, data }) => (seq, Heard::Opus(data)),
                            Some(MediaPacket::Voice { seq, pcm }) => (seq, Heard::Pcm(pcm)),
                            Some(MediaPacket::PetTalk { with, over }) if caller.pet => {
                                let changed = pet_line.lock_or_recover().told(user, me, with, over);
                                if changed {
                                    on_pet_line(pet_line.lock_or_recover().view(me));
                                }
                                continue;
                            }
                            Some(_) => continue,
                            None => break,
                        };
                        heard_since_tick = true;
                        meter.lock_or_recover().arrived(seq, std::time::Instant::now());
                        let level = match &heard {
                            Heard::Opus(data) => decoder.decode(data),
                            Heard::Pcm(pcm) => pcm.clone(),
                        };
                        if let Some(speaking) = detector.push(&level) {
                            mixer.lock_or_recover().set_speaking(key, speaking);
                            on_speaking(user, speaking);
                        }
                        if !deafened.load(Ordering::Relaxed) {
                            let mut mixer = mixer.lock_or_recover();
                            match heard {
                                Heard::Opus(data) => mixer.push_opus(key, seq, data),
                                Heard::Pcm(pcm) => mixer.push(key, seq, pcm),
                            }
                        }
                    }
                    frame = mic_rx.recv() => match frame {
                        Ok(_) if caller.bot && !pet_line.lock_or_recover().hears_me(user, me) => continue,
                        Ok((seq, data)) => {
                            if outgoing.send(MediaPacket::Opus { seq, data: data.as_ref().clone() }).is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    },
                }
            }
            tracing::info!("voice link with {user} ended");
            link_loss.lock_or_recover().remove(&user);
            let lost_the_pet = pet_line.lock_or_recover().lost(user);
            if lost_the_pet {
                on_pet_line(pet_line.lock_or_recover().view(me));
            }
            mixer.lock_or_recover().remove_peer(key);
            if detector.reset() {
                mixer.lock_or_recover().set_speaking(key, false);
                on_speaking(user, false);
            }
        });

        self.peers.insert(user, task);
    }

    pub fn link_stats(&self) -> Vec<LinkStats> {
        self.links
            .iter()
            .filter(|(user, _)| self.has_peer(**user))
            .map(|(user, (conn, meter))| {
                let stats = conn.stats();
                let sent = stats.udp_tx.datagrams.max(1);
                let rtt = conn.paths().iter().find(|p| p.is_selected()).map(|p| p.rtt()).unwrap_or_default();
                LinkStats {
                    user: *user,
                    rtt_ms: rtt.as_secs_f32() * 1000.0,
                    loss_pct: stats.lost_packets as f32 * 100.0 / sent as f32,
                    lost_packets: stats.lost_packets,
                    sent_packets: stats.udp_tx.datagrams,
                    jitter_ms: meter.lock_or_recover().jitter_ms(),
                    tx_bytes: stats.udp_tx.bytes,
                    rx_bytes: stats.udp_rx.bytes,
                    path: commy_net::link_path(conn),
                    linked_for: self.linked_at.get(user).map(|at| at.elapsed()),
                }
            })
            .collect()
    }

    pub fn detach_peer(&mut self, user: UserId) {
        self.links.remove(&user);
        self.linked_at.remove(&user);
        self.link_joins.remove(&user);
        self.peer_silence.remove(&user);
        if let Some(task) = self.peers.remove(&user) {
            task.abort();
        }
        self.mixer.lock_or_recover().remove_peer(mixer_key(user));
        (self.on_speaking)(user, false);
        let lost_the_pet = self.pet_line.lock_or_recover().lost(user);
        if lost_the_pet {
            self.say_pet_line();
        }
    }

    pub fn talk_to_pet(&mut self, pet: UserId, pressed: bool) -> bool {
        let wish = {
            let mut line = self.pet_line.lock_or_recover();
            if pressed {
                line.press(pet, chrono::Utc::now().timestamp_millis());
            } else {
                line.let_go();
            }
            line.wish(self.me)
        };
        self.say_pet_line();
        self.has_peer(pet) && self.pet_link.as_ref().is_some_and(|link| link.send(wish).is_ok())
    }

    pub fn pet_line_view(&self) -> serde_json::Value {
        self.pet_line.lock_or_recover().view(self.me)
    }

    fn say_pet_line(&self) {
        (self.on_pet_line)(self.pet_line_view());
    }
}

impl Drop for VoiceSession {
    fn drop(&mut self) {
        for (_, task) in self.peers.drain() {
            task.abort();
        }
        self._seq_task.abort();
    }
}

pub struct ScreenShareSession {
    pub server: ServerId,
    pub channel: ChannelId,
    pub subscribers: Arc<Mutex<Vec<mpsc::UnboundedSender<MediaPacket>>>>,
    audio_subscribers: Option<Arc<Mutex<Vec<mpsc::UnboundedSender<MediaPacket>>>>>,
    latest: Arc<Mutex<Option<commy_media::screen::ScreenFrame>>>,
    stop: Arc<AtomicBool>,
    pipeline: Arc<AtomicBool>,
    next_seq: Arc<std::sync::atomic::AtomicU64>,
    encoded: Arc<std::sync::atomic::AtomicU64>,
    capture_size: Arc<std::sync::atomic::AtomicU64>,
    compressed: Option<CompressedLane>,
    light: Option<CompressedLane>,
    _audio_capture: Option<InputHandle>,
    audio_task: Option<JoinHandle<()>>,
    pub ink: Arc<InkHub>,
}

const ENCODERS: usize = 2;
const JPEG_QUALITY: u8 = 60;
const VIEWER_PLACEMENT_CHECK: std::time::Duration = std::time::Duration::from_secs(1);
const KEYFRAME_ASK_GAP: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Default)]
struct KeyframePacer {
    last: Option<std::time::Instant>,
    pending: bool,
}

impl KeyframePacer {
    fn ask(&mut self, now: std::time::Instant) -> bool {
        if self.last.is_some_and(|last| now < last + KEYFRAME_ASK_GAP) {
            self.pending = true;
            return false;
        }
        self.sent(now);
        true
    }

    fn sent(&mut self, now: std::time::Instant) {
        self.last = Some(now);
        self.pending = false;
    }

    fn is_pending(&self) -> bool {
        self.pending
    }

    fn next_allowed(&self) -> tokio::time::Instant {
        let at = self.last.map_or_else(std::time::Instant::now, |last| last + KEYFRAME_ASK_GAP);
        tokio::time::Instant::from_std(at)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareShape {
    pub fps: u32,
    pub max_width: u32,
    pub jpeg_fps: u32,
    pub jpeg_width: u32,
}

impl ShareShape {
    pub fn of(quality: commy_media::screen::StreamQuality) -> Self {
        Self { fps: quality.fps(), max_width: quality.max_width(), jpeg_fps: quality.jpeg_fps(), jpeg_width: quality.jpeg_width() }
    }

    #[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
    pub fn jpeg_only(fps: u32, max_width: u32) -> Self {
        Self { fps, max_width, jpeg_fps: fps, jpeg_width: max_width }
    }

    fn capture_interval(&self) -> std::time::Duration {
        std::time::Duration::from_micros(1_000_000 / self.fps.max(1) as u64)
    }

    fn light_fps(&self) -> u32 {
        self.fps.min(LIGHT_COPY_FPS)
    }

    fn light_width(&self) -> u32 {
        self.max_width.min(LIGHT_COPY_WIDTH)
    }
}

const LIGHT_COPY_FPS: u32 = 30;
const LIGHT_COPY_WIDTH: u32 = 1920;

struct CapturePace {
    interval: std::time::Duration,
    next: std::time::Instant,
}

impl CapturePace {
    fn new(interval: std::time::Duration, now: std::time::Instant) -> Self {
        Self { interval, next: now + interval }
    }

    fn wait_after(&mut self, now: std::time::Instant) -> Option<std::time::Duration> {
        if now > self.next + self.interval {
            self.next = now + self.interval;
            return None;
        }
        let wait = self.next.checked_duration_since(now);
        self.next += self.interval;
        wait
    }
}

struct FrameGate {
    every: std::time::Duration,
    slack: std::time::Duration,
    last: Option<std::time::Instant>,
}

impl FrameGate {
    fn new(fps: u32, shape: &ShareShape) -> Self {
        let every = std::time::Duration::from_micros(1_000_000 / fps.max(1) as u64);
        Self { every, slack: shape.capture_interval() / 2, last: None }
    }

    fn due(&mut self, now: std::time::Instant) -> bool {
        let due = self.last.is_none_or(|last| now.duration_since(last) + self.slack >= self.every);
        if due {
            self.last = Some(now);
        }
        due
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Captured {
    Raw(image::RgbaImage),
    Encoded(commy_media::screen::ScreenFrame),
    Unchanged,
}

impl Captured {
    fn size(&self) -> Option<(u32, u32)> {
        match self {
            Captured::Raw(image) => Some(image.dimensions()),
            Captured::Encoded(frame) => Some((frame.width, frame.height)),
            Captured::Unchanged => None,
        }
    }
}

fn pack_size(width: u32, height: u32) -> u64 {
    (u64::from(width) << 32) | u64::from(height)
}

fn unpack_size(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

pub type FrameSource = Box<dyn FnMut() -> anyhow::Result<Captured>>;
pub type FrameOpener = Box<dyn FnMut() -> anyhow::Result<FrameSource> + Send>;

pub struct SystemAudio {
    pub frames: mpsc::UnboundedReceiver<Vec<i16>>,
    pub capture: Option<InputHandle>,
}

impl SystemAudio {
    pub fn open() -> Option<Self> {
        let (tx, frames) = mpsc::unbounded_channel();
        match commy_media::start_system_audio(tx) {
            Ok(capture) => Some(Self { frames, capture: Some(capture) }),
            Err(e) => {
                tracing::warn!("sharing without audio: {e}");
                None
            }
        }
    }
}

fn hardware_h264() -> EncoderOpener {
    Box::new(commy_media::video_encode::open_h264)
}

fn capture_of(source: Option<(commy_media::screen::SourceKind, u32)>) -> FrameOpener {
    Box::new(move || {
        let mut capturer = commy_media::screen::Capturer::open(source)?;
        Ok(Box::new(move || capturer.grab().map(Captured::Raw)) as FrameSource)
    })
}

impl ScreenShareSession {
    pub fn start(
        server: ServerId,
        channel: ChannelId,
        shape: ShareShape,
        source: Option<(commy_media::screen::SourceKind, u32)>,
        share_audio: bool,
    ) -> Self {
        let audio = share_audio.then(SystemAudio::open).flatten();
        Self::start_with(server, channel, shape, capture_of(source), audio, Some(hardware_h264))
    }

    pub fn start_with(
        server: ServerId,
        channel: ChannelId,
        shape: ShareShape,
        open: FrameOpener,
        audio: Option<SystemAudio>,
        encoder: Option<fn() -> EncoderOpener>,
    ) -> Self {
        let compressed = encoder.map(|make| CompressedLane::start(shape.fps, shape.max_width, make()));
        let light = encoder.map(|make| CompressedLane::start(shape.light_fps(), shape.light_width(), make()));
        let (audio_subscribers, audio_capture, audio_task) = match audio {
            Some(SystemAudio { frames, capture }) => {
                let listeners: Arc<Mutex<Vec<mpsc::UnboundedSender<MediaPacket>>>> = Arc::default();
                let task = tokio::spawn(encode_stream_audio(frames, listeners.clone()));
                (Some(listeners), capture, Some(task))
            }
            None => (None, None, None),
        };
        let mut session = Self {
            server,
            channel,
            subscribers: Arc::default(),
            audio_subscribers,
            latest: Arc::default(),
            stop: Arc::default(),
            pipeline: Arc::default(),
            next_seq: Arc::default(),
            encoded: Arc::default(),
            capture_size: Arc::default(),
            compressed,
            light,
            _audio_capture: audio_capture,
            audio_task,
            ink: Arc::new(InkHub::new(UserId::new(), false)),
        };
        session.pipeline = session.spawn_pipeline(shape, open);
        session
    }

    pub fn switch_to(&mut self, shape: ShareShape, open: FrameOpener) {
        self.pipeline.store(true, Ordering::Relaxed);
        if let Some(lane) = &self.compressed {
            lane.retune(shape.fps, shape.max_width);
        }
        if let Some(lane) = &self.light {
            lane.retune(shape.light_fps(), shape.light_width());
        }
        self.pipeline = self.spawn_pipeline(shape, open);
    }

    pub fn switch_source(&mut self, shape: ShareShape, source: Option<(commy_media::screen::SourceKind, u32)>) {
        self.switch_to(shape, capture_of(source));
    }

    fn spawn_pipeline(&self, shape: ShareShape, mut open: FrameOpener) -> Arc<AtomicBool> {
        let pipeline = Arc::new(AtomicBool::new(false));
        let (raw_tx, raw_rx) = std::sync::mpsc::sync_channel::<(u64, Captured)>(ENCODERS);
        let raw_rx = Arc::new(Mutex::new(raw_rx));
        {
            let stopped = {
                let session = self.stop.clone();
                let pipeline = pipeline.clone();
                move || session.load(Ordering::Relaxed) || pipeline.load(Ordering::Relaxed)
            };
            let next_seq = self.next_seq.clone();
            let compressed = self.compressed.clone();
            let light = self.light.clone();
            let capture_size = self.capture_size.clone();
            std::thread::spawn(move || {
                let mut pace = CapturePace::new(shape.capture_interval(), std::time::Instant::now());
                let mut jpeg_gate = FrameGate::new(shape.jpeg_fps, &shape);
                let mut light_gate = FrameGate::new(shape.light_fps(), &shape);
                let mut capturer: Option<FrameSource> = None;
                while !stopped() {
                    let started = std::time::Instant::now();
                    if capturer.is_none() {
                        match open() {
                            Ok(c) => capturer = Some(c),
                            Err(e) => {
                                tracing::warn!("screen capture unavailable: {e}");
                                std::thread::sleep(std::time::Duration::from_secs(1));
                                continue;
                            }
                        }
                    }
                    match capturer.as_mut().map(|grab| grab()) {
                        Some(Ok(Captured::Unchanged)) | None => {}
                        Some(Ok(captured)) => {
                            if let Some((width, height)) = captured.size() {
                                capture_size.store(pack_size(width, height), Ordering::Relaxed);
                            }
                            if let (Captured::Raw(image), Some(lane)) = (&captured, &compressed) {
                                lane.offer(image);
                            }
                            if let (Captured::Raw(image), Some(lane)) = (&captured, &light) {
                                if light_gate.due(started) {
                                    lane.offer(image);
                                }
                            }
                            if jpeg_gate.due(started) {
                                let seq = next_seq.fetch_add(1, Ordering::Relaxed);
                                match raw_tx.try_send((seq, captured)) {
                                    Ok(()) | Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                                    Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break,
                                }
                            }
                        }
                        Some(Err(e)) => {
                            tracing::warn!("screen capture failed: {e}");
                            capturer = None;
                            std::thread::sleep(std::time::Duration::from_millis(500));
                        }
                    }
                    if let Some(rest) = pace.wait_after(std::time::Instant::now()) {
                        std::thread::sleep(rest);
                    }
                }
            });
        }
        for _ in 0..ENCODERS {
            let raw_rx = raw_rx.clone();
            let encoded = self.encoded.clone();
            let subscribers = self.subscribers.clone();
            let latest = self.latest.clone();
            std::thread::spawn(move || loop {
                let next = raw_rx.lock_or_recover().recv();
                let Ok((seq, captured)) = next else { break };
                let encoding = match captured {
                    Captured::Raw(image) => commy_media::screen::encode_frame(image, shape.jpeg_width, JPEG_QUALITY),
                    Captured::Encoded(frame) => Ok(frame),
                    Captured::Unchanged => continue,
                };
                let frame = match encoding {
                    Ok(frame) => frame,
                    Err(e) => {
                        tracing::warn!("screen encode failed: {e}");
                        continue;
                    }
                };
                encoded.fetch_add(1, Ordering::Relaxed);
                *latest.lock_or_recover() = Some(frame.clone());
                let packet = MediaPacket::Video { seq, width: frame.width, height: frame.height, jpeg: frame.jpeg };
                subscribers.lock_or_recover().retain(|tx| tx.send(packet.clone()).is_ok());
            });
        }
        pipeline
    }

    pub fn with_ink(mut self, owner: UserId, allowed: bool) -> Self {
        self.ink = Arc::new(InkHub::new(owner, allowed));
        self
    }

    pub fn add_subscriber(&self, tx: mpsc::UnboundedSender<MediaPacket>) {
        self.subscribers.lock_or_recover().push(tx);
    }

    pub fn add_viewer(
        &self,
        user: UserId,
        tx: mpsc::UnboundedSender<MediaPacket>,
        mut requests: mpsc::UnboundedReceiver<MediaPacket>,
        codecs: Vec<VideoCodec>,
        link: ViewerLink,
    ) {
        let mut placement = ViewerPlacement {
            user,
            tx: tx.clone(),
            jpeg: self.subscribers.clone(),
            latest: self.latest.clone(),
            lane: self.compressed.clone(),
            light: self.light.clone(),
            codecs,
            link,
            fit: LinkFit::default(),
            joined: std::time::Instant::now(),
        };
        placement.place();
        let mut listeners = self.audio_subscribers.clone();
        let ink = self.ink.clone();
        let stop = self.stop.clone();
        tokio::spawn(async move {
            let mut bucket = Bucket::new(std::time::Instant::now());
            let mut joined = false;
            let mut keyframes = KeyframePacer::default();
            let mut recheck = tokio::time::interval(VIEWER_PLACEMENT_CHECK);
            recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                let packet = tokio::select! {
                    packet = requests.recv() => packet,
                    _ = tokio::time::sleep_until(keyframes.next_allowed()), if keyframes.is_pending() => {
                        keyframes.sent(std::time::Instant::now());
                        placement.ask_keyframe();
                        continue;
                    }
                    _ = recheck.tick() => {
                        if stop.load(Ordering::Relaxed) || tx.is_closed() {
                            break;
                        }
                        placement.place();
                        continue;
                    }
                };
                let Some(packet) = packet else { break };
                match packet {
                    MediaPacket::StreamAudioWanted => {
                        if let Some(listeners) = listeners.take() {
                            listeners.lock_or_recover().push(tx.clone());
                        }
                    }
                    MediaPacket::KeyframeWanted => {
                        if keyframes.ask(std::time::Instant::now()) {
                            placement.ask_keyframe();
                        }
                    }
                    MediaPacket::InkReady if !joined => {
                        joined = true;
                        ink.join(user, tx.clone());
                    }
                    MediaPacket::Ink { mark } if joined => {
                        ink.draw(user, mark, &mut bucket, std::time::Instant::now());
                    }
                    _ => {}
                }
            }
            placement.leave();
        });
    }

    pub fn shares_audio(&self) -> bool {
        self.audio_subscribers.is_some()
    }

    pub fn frames_encoded(&self) -> u64 {
        self.encoded.load(Ordering::Relaxed)
    }

    pub fn lane_frames(&self) -> Vec<u64> {
        [&self.compressed, &self.light].into_iter().flatten().map(CompressedLane::frames_sent).collect()
    }

    pub fn capture_size(&self) -> (u32, u32) {
        unpack_size(self.capture_size.load(Ordering::Relaxed))
    }

    pub fn latest_frame(&self) -> Option<commy_media::screen::ScreenFrame> {
        self.latest.lock_or_recover().clone()
    }

    pub fn viewer_count(&self) -> usize {
        let mut subs = self.subscribers.lock_or_recover();
        subs.retain(|tx| !tx.is_closed());
        subs.len() + [&self.compressed, &self.light].into_iter().flatten().map(CompressedLane::viewer_count).sum::<usize>()
    }
}

struct ViewerPlacement {
    user: UserId,
    tx: mpsc::UnboundedSender<MediaPacket>,
    jpeg: Arc<Mutex<Vec<mpsc::UnboundedSender<MediaPacket>>>>,
    latest: Arc<Mutex<Option<commy_media::screen::ScreenFrame>>>,
    lane: Option<CompressedLane>,
    light: Option<CompressedLane>,
    codecs: Vec<VideoCodec>,
    link: ViewerLink,
    fit: LinkFit,
    joined: std::time::Instant,
}

impl ViewerPlacement {
    fn lanes(&self) -> impl Iterator<Item = &CompressedLane> {
        [&self.lane, &self.light].into_iter().flatten()
    }

    fn fit_link(&mut self) {
        let Some(light) = self.light.as_ref().filter(|light| wants_compressed(&self.codecs, light.is_ready())) else { return };
        let before = self.fit.limit();
        let limit = self.fit.observe(self.link.meter.read(), light.full_bits_per_second(), self.joined.elapsed());
        if limit != before {
            tracing::info!("screen viewer {} gets {}", self.user, limit.map_or("full quality again".to_string(), |bits| format!("at most {} kbit/s", bits / 1000)));
        }
    }

    fn fitting_lane(&self) -> Option<(&CompressedLane, &'static str)> {
        let needs_light = self.fit.limit().is_some() || (self.link.relayed)();
        let (lane, copy) = if needs_light { (&self.light, "the light copy") } else { (&self.lane, "full quality") };
        lane.as_ref().filter(|lane| wants_compressed(&self.codecs, lane.is_ready())).map(|lane| (lane, copy))
    }

    fn place(&mut self) {
        self.fit_link();
        match self.fitting_lane() {
            Some((lane, copy)) if !lane.holds(&self.tx) => {
                self.leave();
                self.leave_jpeg();
                lane.join(self.tx.clone());
                tracing::info!("screen viewer {} gets H.264, {copy}", self.user);
            }
            Some(_) => {}
            None => {
                self.leave();
                if self.join_jpeg() {
                    tracing::info!("screen viewer {} gets JPEG", self.user);
                }
            }
        }
        if let Some(light) = &self.light {
            light.limit(&self.tx, self.fit.limit());
        }
    }

    fn join_jpeg(&self) -> bool {
        let mut jpeg = self.jpeg.lock_or_recover();
        if jpeg.iter().any(|viewer| viewer.same_channel(&self.tx)) {
            return false;
        }
        if let Some(frame) = self.latest.lock_or_recover().clone() {
            let _ = self.tx.send(MediaPacket::Video { seq: 0, width: frame.width, height: frame.height, jpeg: frame.jpeg });
        }
        jpeg.push(self.tx.clone());
        true
    }

    fn leave_jpeg(&self) {
        self.jpeg.lock_or_recover().retain(|viewer| !viewer.same_channel(&self.tx));
    }

    fn ask_keyframe(&self) {
        if let Some(lane) = self.lanes().find(|lane| lane.holds(&self.tx)) {
            lane.ask_keyframe();
        }
    }

    fn leave(&self) {
        for lane in self.lanes() {
            lane.leave(&self.tx);
        }
    }
}

struct FirstPictures {
    since: std::time::Instant,
    seen: Vec<&'static str>,
}

impl FirstPictures {
    fn new() -> Self {
        Self { since: std::time::Instant::now(), seen: Vec::new() }
    }

    fn note(&mut self, user: UserId, kind: &'static str, width: u32, height: u32) {
        if self.seen.contains(&kind) {
            return;
        }
        self.seen.push(kind);
        tracing::info!("watching {user}: first {kind} picture, {width}x{height}, after {} ms", self.since.elapsed().as_millis());
    }
}

async fn encode_stream_audio(
    mut frames: mpsc::UnboundedReceiver<Vec<i16>>,
    listeners: Arc<Mutex<Vec<mpsc::UnboundedSender<MediaPacket>>>>,
) {
    let mut encoder = commy_audio::codec::VoiceEncoder::for_stream_audio();
    let mut seq: u32 = 0;
    while let Some(pcm) = frames.recv().await {
        if let Some(data) = encoder.encode(&pcm) {
            let packet = MediaPacket::StreamAudio { seq, data };
            listeners.lock_or_recover().retain(|tx| tx.send(packet.clone()).is_ok());
        }
        seq = seq.wrapping_add(1);
    }
}

impl Drop for ScreenShareSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.pipeline.store(true, Ordering::Relaxed);
        if let Some(task) = self.audio_task.take() {
            task.abort();
        }
    }
}

pub struct StreamAudioSink {
    mixer: Arc<Mutex<Mixer>>,
    key: u64,
    _speaker: Option<OutputHandle>,
}

impl StreamAudioSink {
    pub fn in_call(mixer: Arc<Mutex<Mixer>>, sharer: UserId, gain: f32) -> Self {
        let sink = Self { mixer, key: stream_audio_key(sharer), _speaker: None };
        sink.set_gain(gain);
        sink
    }

    pub fn standalone(sharer: UserId, gain: f32, master: f32, output_device: Option<String>) -> anyhow::Result<Self> {
        let mixer = Arc::new(Mutex::new(Mixer::new()));
        mixer.lock_or_recover().set_master(master);
        let speaker = commy_media::start_playback(mixer.clone(), output_device, None)?;
        let sink = Self { mixer, key: stream_audio_key(sharer), _speaker: Some(speaker) };
        sink.set_gain(gain);
        Ok(sink)
    }

    pub fn set_gain(&self, gain: f32) {
        self.mixer.lock_or_recover().set_peer_gain(self.key, gain);
    }

    pub fn set_master(&self, gain: f32) {
        self.mixer.lock_or_recover().set_master(gain);
    }

    fn push(&self, seq: u32, pcm: Vec<i16>) {
        self.mixer.lock_or_recover().push(self.key, seq, pcm);
    }
}

impl Drop for StreamAudioSink {
    fn drop(&mut self) {
        self.mixer.lock_or_recover().remove_peer(self.key);
    }
}

pub fn newest_video_with_all_audio(batch: Vec<MediaPacket>) -> Vec<MediaPacket> {
    let newest_video = batch.iter().rposition(MediaPacket::is_video);
    batch
        .into_iter()
        .enumerate()
        .filter(|(i, packet)| !packet.is_video() || Some(*i) == newest_video)
        .map(|(_, packet)| packet)
        .collect()
}

pub type EncodedSink = Box<dyn Fn(UserId, EncodedFrame) + Send + Sync>;

pub struct ScreenWatch {
    pub task: JoinHandle<()>,
    audio: Option<Arc<StreamAudioSink>>,
    channel: Option<mpsc::UnboundedSender<MediaPacket>>,
    ink_allowed: Arc<AtomicBool>,
}

impl ScreenWatch {
    pub fn start(
        user: UserId,
        media: MediaChannel,
        audio: Option<StreamAudioSink>,
        emit: impl Fn(UserId, u64, u32, u32, Vec<u8>) + Send + 'static,
        ink: Option<InkSink>,
        encoded: Option<EncodedSink>,
    ) -> Self {
        let MediaChannel { incoming, outgoing, .. } = media;
        if audio.is_some() {
            let _ = outgoing.send(MediaPacket::StreamAudioWanted);
        }
        if ink.is_some() {
            let _ = outgoing.send(MediaPacket::InkReady);
        }
        Self::from_frames(user, incoming, Some(outgoing), audio, emit, ink, encoded)
    }

    pub fn from_frames(
        user: UserId,
        mut incoming: mpsc::UnboundedReceiver<MediaPacket>,
        channel: Option<mpsc::UnboundedSender<MediaPacket>>,
        audio: Option<StreamAudioSink>,
        emit: impl Fn(UserId, u64, u32, u32, Vec<u8>) + Send + 'static,
        ink: Option<InkSink>,
        encoded: Option<EncodedSink>,
    ) -> Self {
        let audio = audio.map(Arc::new);
        let sink = audio.clone();
        let ink_allowed = Arc::new(AtomicBool::new(false));
        let allowed = ink_allowed.clone();
        let task = tokio::spawn(async move {
            let mut last_seq: Option<u64> = None;
            let mut decoder = commy_audio::codec::VoiceDecoder::new();
            let mut first_seen = FirstPictures::new();
            while let Some(first) = incoming.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = incoming.try_recv() {
                    batch.push(next);
                }
                for packet in newest_video_with_all_audio(batch) {
                    match packet {
                        MediaPacket::Video { seq, width, height, jpeg } => {
                            if last_seq.is_some_and(|last| seq <= last) {
                                continue;
                            }
                            last_seq = Some(seq);
                            first_seen.note(user, "JPEG", width, height);
                            emit(user, seq, width, height, jpeg);
                        }
                        MediaPacket::EncodedVideo(frame) => {
                            first_seen.note(user, "H.264", frame.width, frame.height);
                            if let Some(encoded) = &encoded {
                                encoded(user, frame);
                            }
                        }
                        MediaPacket::StreamAudio { seq, data } => {
                            if let Some(sink) = &sink {
                                sink.push(seq, decoder.decode(&data));
                            }
                        }
                        MediaPacket::InkAllowed { on } => {
                            if let Some(ink) = &ink {
                                allowed.store(on, Ordering::Relaxed);
                                ink(InkNews::Allowed(on));
                            }
                        }
                        MediaPacket::InkFrom { user: from, mark } if mark.is_valid() => {
                            if let Some(ink) = &ink {
                                ink(InkNews::Mark { from, mark });
                            }
                        }
                        _ => {}
                    }
                }
            }
        });
        Self { task, audio, channel, ink_allowed }
    }

    pub fn ask_keyframe(&self) -> Result<(), &'static str> {
        let channel = self.channel.as_ref().ok_or("not watching")?;
        channel.send(MediaPacket::KeyframeWanted).map_err(|_| "the stream ended")
    }

    pub fn send_ink(&self, mark: InkMark) -> Result<(), &'static str> {
        if !self.ink_allowed.load(Ordering::Relaxed) {
            return Err("drawing is not allowed on this stream");
        }
        let channel = self.channel.as_ref().ok_or("not watching")?;
        channel.send(MediaPacket::Ink { mark }).map_err(|_| "the stream ended")
    }

    pub fn set_stream_volume(&self, gain: f32) {
        if let Some(audio) = &self.audio {
            audio.set_gain(gain);
        }
    }

    pub fn set_master_volume(&self, gain: f32) {
        if let Some(audio) = &self.audio {
            audio.set_master(gain);
        }
    }

}

impl Drop for ScreenWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct CameraSession {
    pub server: ServerId,
    pub channel: ChannelId,
    subscribers: Vec<mpsc::UnboundedSender<MediaPacket>>,
    seq: u64,
}

impl CameraSession {
    pub fn new(server: ServerId, channel: ChannelId) -> Self {
        Self { server, channel, subscribers: Vec::new(), seq: 0 }
    }

    pub fn add_subscriber(&mut self, tx: mpsc::UnboundedSender<MediaPacket>) {
        self.subscribers.push(tx);
    }

    pub fn push(&mut self, width: u32, height: u32, jpeg: Vec<u8>) -> usize {
        let packet = MediaPacket::Video { seq: self.seq, width, height, jpeg };
        self.seq += 1;
        self.subscribers.retain(|tx| tx.send(packet.clone()).is_ok());
        self.subscribers.len()
    }
}

pub const MIC_TEST_KEY: u64 = u64::MAX;

pub struct MicTest {
    _devices: StreamGuards,
    task: JoinHandle<()>,
    call_mixer: Option<Arc<Mutex<Mixer>>>,
}

impl MicTest {
    pub fn start(
        processor: std::sync::Arc<Mutex<commy_audio::VoiceProcessor>>,
        input: Option<String>,
        output: Option<String>,
    ) -> anyhow::Result<Self> {
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<i16>>();
        let far_end = processor.lock_or_recover().far_end_sink();
        let mic = commy_media::start_microphone(processor, tx, input)?;
        let mixer = Arc::new(Mutex::new(Mixer::new()));
        let speaker = commy_media::start_playback(mixer.clone(), output, Some(far_end))?;
        let task = tokio::spawn(async move {
            let mut encoder = commy_audio::codec::VoiceEncoder::new();
            let mut decoder = commy_audio::codec::VoiceDecoder::new();
            let mut seq: u32 = 0;
            while let Some(pcm) = rx.recv().await {
                let pcm = match encoder.encode(&pcm) {
                    Some(packet) => decoder.decode(&packet),
                    None => pcm,
                };
                mixer.lock_or_recover().push(0, seq, pcm);
                seq = seq.wrapping_add(1);
            }
        });
        Ok(Self {
            _devices: StreamGuards {
                mic: Some(mic),
                speaker: Some(speaker),
            },
            task,
            call_mixer: None,
        })
    }

    pub fn within_call(session: &VoiceSession) -> Self {
        let mixer = session.mixer.clone();
        let mut packets = session.mic_broadcast.subscribe();
        let task = {
            let mixer = mixer.clone();
            tokio::spawn(async move {
                let mut decoder = commy_audio::codec::VoiceDecoder::new();
                loop {
                    match packets.recv().await {
                        Ok((seq, packet)) => {
                            let pcm = decoder.decode(&packet);
                            mixer.lock_or_recover().push(MIC_TEST_KEY, seq, pcm);
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            })
        };
        Self {
            _devices: StreamGuards { mic: None, speaker: None },
            task,
            call_mixer: Some(mixer),
        }
    }
}

impl Drop for MicTest {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(mixer) = &self.call_mixer {
            mixer.lock_or_recover().remove_peer(MIC_TEST_KEY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dial_rule_is_asymmetric_and_total() {
        let a = "0a".to_string();
        let b = "ff".to_string();
        assert!(should_dial(&a, &b));
        assert!(!should_dial(&b, &a));
        assert!(!should_dial(&a, &a));
    }

    #[test]
    fn jitter_is_zero_for_steady_frames_and_grows_with_spread() {
        let start = std::time::Instant::now();
        let mut steady = JitterMeter::default();
        for i in 0..50u32 {
            steady.arrived(i, start + std::time::Duration::from_millis(i as u64 * 10));
        }
        assert!(steady.jitter_ms() < 0.01);
        let mut bumpy = JitterMeter::default();
        for i in 0..50u32 {
            let wobble = if i % 2 == 0 { 0 } else { 8 };
            bumpy.arrived(i, start + std::time::Duration::from_millis(i as u64 * 10 + wobble));
        }
        assert!(bumpy.jitter_ms() > 3.0, "{}", bumpy.jitter_ms());
    }

    fn silent_call() -> (VoiceSession, mpsc::UnboundedSender<Vec<i16>>) {
        let (mic_tx, mic_rx) = mpsc::unbounded_channel();
        let session = VoiceSession::start(
            ServerId::new(),
            ChannelId::new(),
            StreamGuards { mic: None, speaker: None },
            mic_rx,
            mic_tx.clone(),
            false,
            UserId::new(),
            Arc::new(|_, _| {}),
        );
        (session, mic_tx)
    }

    async fn wait_for_sources(mixer: &Arc<Mutex<Mixer>>, count: usize) {
        for _ in 0..200 {
            if mixer.lock().unwrap().peer_count() == count {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("mixer never reached {count} sources");
    }

    #[tokio::test]
    async fn mic_test_during_a_call_plays_the_call_mic_through_the_call_speaker() {
        let (session, mic) = silent_call();
        let test = MicTest::within_call(&session);
        for _ in 0..5 {
            mic.send(vec![1000; commy_audio::FRAME_SIZE]).unwrap();
        }
        wait_for_sources(&session.mixer, 1).await;
        drop(test);
        assert_eq!(session.mixer.lock().unwrap().peer_count(), 0);
    }

    #[test]
    fn mixer_key_is_stable_and_distinct() {
        let u1 = UserId::new();
        let u2 = UserId::new();
        assert_eq!(mixer_key(u1), mixer_key(u1));
        assert_ne!(mixer_key(u1), mixer_key(u2));
    }

    #[test]
    fn stream_audio_mixes_as_its_own_source_beside_the_sharers_voice() {
        let sharer = UserId::new();
        assert_eq!(stream_audio_key(sharer), stream_audio_key(sharer));
        assert_ne!(stream_audio_key(sharer), mixer_key(sharer));
        assert_ne!(stream_audio_key(sharer), MIC_TEST_KEY);
        assert_eq!(stream_audio_key(sharer) ^ STREAM_AUDIO_KEY_BIT, mixer_key(sharer));
    }

    #[test]
    fn a_stream_audio_sink_takes_its_own_volume_and_leaves_the_mixer_when_dropped() {
        let mixer = Arc::new(Mutex::new(Mixer::new()));
        let sharer = UserId::new();
        for seq in 0..3 {
            mixer.lock().unwrap().push(mixer_key(sharer), seq, vec![100; commy_audio::FRAME_SIZE]);
        }
        let sink = StreamAudioSink::in_call(mixer.clone(), sharer, 0.5);
        sink.push(0, vec![1000; commy_audio::FRAME_SIZE]);
        sink.push(1, vec![1000; commy_audio::FRAME_SIZE]);
        assert_eq!(mixer.lock().unwrap().next_frame()[0], 600);
        sink.set_gain(0.0);
        sink.push(2, vec![1000; commy_audio::FRAME_SIZE]);
        mixer.lock().unwrap().set_peer_gain(mixer_key(sharer), 0.0);
        assert_eq!(mixer.lock().unwrap().next_frame()[0], 0);
        assert_eq!(mixer.lock().unwrap().peer_count(), 2);
        drop(sink);
        assert_eq!(mixer.lock().unwrap().peer_count(), 1);
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    fn session() -> VoiceSession {
        let (mic_tx, mic_rx) = mpsc::unbounded_channel();
        VoiceSession::start(
            ServerId::new(),
            ChannelId::new(),
            StreamGuards { mic: None, speaker: None },
            mic_rx,
            mic_tx,
            false,
            UserId::new(),
            Arc::new(|_, _| {}),
        )
    }

    fn link(session: &mut VoiceSession, user: UserId) -> mpsc::UnboundedSender<MediaPacket> {
        let (in_tx, in_rx) = mpsc::unbounded_channel();
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        std::mem::forget(out_rx);
        session.pump_peer(user, in_rx, out_tx, Default::default(), None, Caller::default());
        in_tx
    }

    #[tokio::test]
    async fn a_bot_gets_no_microphone_sound_unless_it_is_the_pet_i_talk_to() {
        let mut session = session();
        let (person, music, pet) = (UserId::new(), UserId::new(), UserId::new());
        let mut join = |user, caller| {
            let (in_tx, in_rx) = mpsc::unbounded_channel();
            let (out_tx, out_rx) = mpsc::unbounded_channel();
            session.pump_peer(user, in_rx, out_tx, Default::default(), None, caller);
            (in_tx, out_rx)
        };
        let (_person_in, mut to_person) = join(person, Caller::default());
        let (_music_in, mut to_music) = join(music, Caller { bot: true, ..Default::default() });
        let (from_pet, mut to_pet) = join(pet, Caller { bot: true, pet: true, ..Default::default() });
        let me = session.me();
        assert_eq!(to_pet.try_recv().unwrap(), MediaPacket::PetTalk { with: None, over: None });
        let mic = session.mic_broadcast.clone();
        let say = |seq: u32| mic.send((seq, Arc::new(vec![1]))).unwrap();
        let opus = |seq: u32| MediaPacket::Opus { seq, data: vec![1] };

        say(0);
        assert_eq!(to_person.recv().await.unwrap(), opus(0));
        assert!(session.talk_to_pet(pet, true));
        assert_eq!(to_pet.recv().await.unwrap(), MediaPacket::PetTalk { with: Some(me), over: None });
        say(1);
        assert_eq!(to_person.recv().await.unwrap(), opus(1));
        from_pet.send(MediaPacket::PetTalk { with: Some(me), over: None }).unwrap();
        until(|| session.pet_line_view()["step"] == "listening").await;
        say(2);
        assert_eq!(to_pet.recv().await.unwrap(), opus(2), "only what I say while it listens");
        assert_eq!(to_person.recv().await.unwrap(), opus(2));
        session.talk_to_pet(pet, false);
        assert_eq!(to_pet.recv().await.unwrap(), MediaPacket::PetTalk { with: None, over: None });
        say(3);
        assert_eq!(to_person.recv().await.unwrap(), opus(3));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(to_pet.try_recv().is_err() && to_music.try_recv().is_err());
    }

    async fn until(mut done: impl FnMut() -> bool) {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        while !done() {
            assert!(tokio::time::Instant::now() < deadline, "timed out waiting");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    fn voice(seq: u32, level: i16) -> MediaPacket {
        MediaPacket::Voice { seq, pcm: vec![level; commy_audio::FRAME_SIZE] }
    }

    #[tokio::test]
    async fn a_failed_dial_can_be_retried() {
        let mut session = session();
        let friend = UserId::new();
        assert!(session.claim_dial(friend));
        assert!(!session.claim_dial(friend), "one dial at a time");
        session.dial_failed(friend);
        assert!(session.claim_dial(friend));
    }

    #[tokio::test]
    async fn a_dropped_link_frees_the_peer_for_a_redial() {
        let mut session = session();
        let friend = UserId::new();
        assert!(session.claim_dial(friend));
        let wire = link(&mut session, friend);
        assert!(session.has_peer(friend));
        assert!(!session.claim_dial(friend));
        drop(wire);
        until(|| !session.has_peer(friend)).await;
        assert!(session.claim_dial(friend));
    }

    #[tokio::test]
    async fn a_timed_out_peer_is_not_heard_until_the_timeout_runs_out() {
        let mut session = session();
        let loud = UserId::new();
        let far = chrono::Utc::now().timestamp_millis() + 60_000;
        session.set_timeouts(HashMap::from([(loud, far)]));
        let wire = link(&mut session, loud);
        for seq in 0..5 {
            wire.send(voice(seq, 100)).unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let mixer = session.mixer.clone();
        assert_eq!(mixer.lock().unwrap().peer_count(), 0, "their frames are dropped");
        session.set_timeouts(HashMap::new());
        wire.send(voice(5, 200)).unwrap();
        wire.send(voice(6, 200)).unwrap();
        until(|| mixer.lock().unwrap().peer_count() == 1).await;
        until(|| mixer.lock().unwrap().next_frame()[0] == 200).await;
        let past = chrono::Utc::now().timestamp_millis() - 1;
        session.set_timeouts(HashMap::from([(loud, past)]));
        wire.send(voice(7, 150)).unwrap();
        wire.send(voice(8, 150)).unwrap();
        until(|| mixer.lock().unwrap().next_frame()[0] == 150).await;
    }

    #[tokio::test]
    async fn our_own_mic_stays_quiet_while_we_are_timed_out() {
        let (mic_tx, mic_rx) = mpsc::unbounded_channel();
        let me = UserId::new();
        let mut session = VoiceSession::start(
            ServerId::new(),
            ChannelId::new(),
            StreamGuards { mic: None, speaker: None },
            mic_rx,
            mic_tx.clone(),
            false,
            me,
            Arc::new(|_, _| {}),
        );
        let mut heard = session.mic_broadcast.subscribe();
        session.set_timeouts(HashMap::from([(me, chrono::Utc::now().timestamp_millis() + 60_000)]));
        assert!(silenced(&session.own_silence));
        for _ in 0..3 {
            mic_tx.send(vec![1000; commy_audio::FRAME_SIZE]).unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(matches!(heard.try_recv(), Err(broadcast::error::TryRecvError::Empty)), "nothing was encoded");
        session.set_timeouts(HashMap::new());
        assert!(!silenced(&session.own_silence));
        for _ in 0..3 {
            mic_tx.send(vec![1000; commy_audio::FRAME_SIZE]).unwrap();
        }
        until(|| !matches!(heard.try_recv(), Err(broadcast::error::TryRecvError::Empty))).await;
    }

    #[tokio::test]
    async fn a_replaced_link_is_heard_from_its_first_frame() {
        let mut session = session();
        let friend = UserId::new();
        let old = link(&mut session, friend);
        for seq in 5_000..5_005 {
            old.send(voice(seq, 100)).unwrap();
        }
        let mixer = session.mixer.clone();
        until(|| mixer.lock().unwrap().peer_count() == 1).await;
        let new = link(&mut session, friend);
        assert_eq!(mixer.lock().unwrap().peer_count(), 0, "the old link's audio is gone");
        new.send(voice(0, 200)).unwrap();
        new.send(voice(1, 200)).unwrap();
        until(|| mixer.lock().unwrap().peer_count() == 1).await;
        until(|| mixer.lock().unwrap().next_frame()[0] == 200).await;
    }

    #[test]
    fn loss_rises_quickly_and_settles_slowly() {
        let mut loss = LossTracker::default();
        assert_eq!(loss.sample(0, 100), 0.0);
        assert_eq!(loss.sample(5, 105), 0.0, "too few packets to judge");
        let risen = loss.sample(20, 200);
        assert!((risen - 10.0).abs() < 0.01, "{risen}");
        let settled = loss.sample(20, 300);
        assert!(settled > 8.0 && settled < risen, "{settled}");
        assert_eq!(loss.sample(0, 0), settled, "restarted counters start a new baseline");
        assert!(loss.sample(100, 20) <= 100.0);
    }

    #[test]
    fn the_worst_link_sets_the_protection_for_everyone() {
        let link_loss: LinkLoss = Arc::default();
        assert_eq!(worst_loss(&link_loss), 0.0);
        link_loss.lock().unwrap().insert(UserId::new(), 2.0);
        link_loss.lock().unwrap().insert(UserId::new(), 12.0);
        assert_eq!(worst_loss(&link_loss), 12.0);
        let mut encoder = commy_audio::codec::VoiceEncoder::new();
        adapt_encoder(&mut encoder, worst_loss(&link_loss));
        assert_eq!(encoder.bitrate(), commy_audio::codec::LOSSY_VOICE_BITRATE);
    }

    #[tokio::test]
    async fn a_lossy_friend_is_heard_through_concealment() {
        let mut session = session();
        let friend = UserId::new();
        let wire = link(&mut session, friend);
        let mut enc = commy_audio::codec::VoiceEncoder::new();
        let tone = |seq: u32| -> Vec<i16> {
            (0..commy_audio::FRAME_SIZE)
                .map(|i| ((((seq as usize * commy_audio::FRAME_SIZE + i) as f32) / 48_000.0 * 220.0 * std::f32::consts::TAU).sin() * 8_000.0) as i16)
                .collect()
        };
        for seq in 0..12u32 {
            let data = enc.encode(&tone(seq)).unwrap();
            if seq != 8 {
                wire.send(MediaPacket::Opus { seq, data }).unwrap();
            }
        }
        let mixer = session.mixer.clone();
        until(|| mixer.lock().unwrap().peer_count() == 1).await;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let quiet_frames = (0..11)
            .map(|_| mixer.lock().unwrap().next_frame())
            .skip(3)
            .filter(|pcm| pcm.iter().map(|s| s.unsigned_abs()).max().unwrap() < 500)
            .count();
        assert_eq!(quiet_frames, 0, "the lost frame is filled in, not dropped to silence");
    }
}

#[cfg(test)]
mod share_tests {
    use super::*;
    use commy_net::LinkMeter;
    use std::sync::atomic::AtomicU64;

    fn synthetic() -> FrameOpener {
        Box::new(|| {
            let mut n: u8 = 0;
            Ok(Box::new(move || {
                n = n.wrapping_add(1);
                Ok(Captured::Raw(image::RgbaImage::from_pixel(64, 48, image::Rgba([n, 0, 0, 255]))))
            }) as FrameSource)
        })
    }

    fn never_relayed() -> ViewerLink {
        ViewerLink { relayed: Arc::new(|| false), meter: LinkMeter::default() }
    }

    struct KeyframeOnAsk;

    impl commy_media::video_encode::VideoEncoder for KeyframeOnAsk {
        fn encode(&mut self, _: &commy_media::video_encode::Nv12, force_keyframe: bool) -> anyhow::Result<Vec<commy_media::video_encode::EncodedPicture>> {
            Ok(vec![commy_media::video_encode::EncodedPicture { keyframe: force_keyframe, data: vec![0, 0, 0, 1] }])
        }

        fn name(&self) -> &str {
            "keyframe on ask"
        }
    }

    async fn until_placed(mut done: impl FnMut() -> bool) {
        let deadline = tokio::time::Instant::now() + VIEWER_PLACEMENT_CHECK * 2;
        while !done() {
            assert!(tokio::time::Instant::now() < deadline, "viewer was not moved");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    fn keyframe_on_ask() -> EncoderOpener {
        Box::new(|_| Ok(Box::new(KeyframeOnAsk) as Box<dyn commy_media::video_encode::VideoEncoder>))
    }

    #[derive(Default, Debug)]
    struct Received {
        jpeg: usize,
        keyframes: Vec<bool>,
    }

    async fn receive_for(rx: &mut mpsc::UnboundedReceiver<MediaPacket>, millis: u64) -> Received {
        let mut got = Received::default();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(millis);
        while let Ok(Some(packet)) = tokio::time::timeout_at(deadline, rx.recv()).await {
            match packet {
                MediaPacket::Video { .. } => got.jpeg += 1,
                MediaPacket::EncodedVideo(frame) => got.keyframes.push(frame.keyframe),
                _ => {}
            }
        }
        got
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn direct_viewers_that_decode_h264_get_compressed_video_and_the_rest_keep_jpeg() {
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), ShareShape::jpeg_only(30, 64), synthetic(), None, Some(keyframe_on_ask));
        until(|| session.compressed.as_ref().is_some_and(CompressedLane::is_ready)).await;
        let relayed = Arc::new(AtomicBool::new(false));
        let link = {
            let relayed = relayed.clone();
            ViewerLink { relayed: Arc::new(move || relayed.load(Ordering::Relaxed)), meter: LinkMeter::default() }
        };
        let (new_tx, mut new_rx) = mpsc::unbounded_channel();
        let (new_req_tx, new_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), new_tx.clone(), new_req_rx, vec![VideoCodec::H264], link);
        let (old_tx, mut old_rx) = mpsc::unbounded_channel();
        let (_old_req_tx, old_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), old_tx, old_req_rx, Vec::new(), never_relayed());

        let (modern, old) = tokio::join!(receive_for(&mut new_rx, 500), receive_for(&mut old_rx, 500));
        assert_eq!(modern.jpeg, 0, "{modern:?}");
        assert!(modern.keyframes.len() >= 5, "{modern:?}");
        assert!(modern.keyframes[0], "a new viewer starts on a keyframe");
        assert!(modern.keyframes[1..].iter().all(|keyframe| !keyframe), "{modern:?}");
        assert!(old.keyframes.is_empty(), "{old:?}");
        assert!(old.jpeg >= 5, "{old:?}");
        assert_eq!(session.viewer_count(), 2);

        new_req_tx.send(MediaPacket::KeyframeWanted).unwrap();
        let asked = receive_for(&mut new_rx, 300).await;
        assert!(asked.keyframes.contains(&true), "a keyframe ask is answered: {asked:?}");

        relayed.store(true, Ordering::Relaxed);
        let light = session.light.clone().unwrap();
        until_placed(|| light.holds(&new_tx)).await;
        assert!(!session.compressed.as_ref().unwrap().holds(&new_tx), "a viewer whose link falls back to a relay leaves the full lane");
        let moved = receive_for(&mut new_rx, 400).await;
        let moved = Received { keyframes: moved.keyframes.into_iter().skip_while(|keyframe| !keyframe).collect(), ..moved };
        assert_eq!(moved.jpeg, 0, "{moved:?}");
        assert!(moved.keyframes.len() >= 3, "the light copy starts on a keyframe and keeps coming: {moved:?}");
        assert_eq!(session.viewer_count(), 2);

        relayed.store(false, Ordering::Relaxed);
        until_placed(|| session.compressed.as_ref().unwrap().holds(&new_tx)).await;
        assert!(!light.holds(&new_tx), "a link that turns direct again goes back to the full lane");
        drop(session);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_viewer_whose_connection_cannot_keep_up_gets_a_smaller_stream_and_the_others_keep_theirs() {
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), ShareShape::jpeg_only(30, 64), synthetic(), None, Some(keyframe_on_ask));
        until(|| session.compressed.as_ref().is_some_and(CompressedLane::is_ready)).await;
        let meter = LinkMeter::default();
        let slow_link = ViewerLink { relayed: Arc::new(|| false), meter: meter.clone() };
        let (slow, mut slow_rx) = mpsc::unbounded_channel();
        let (_slow_req_tx, slow_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), slow.clone(), slow_req_rx, vec![VideoCodec::H264], slow_link);
        let (quick, _quick_rx) = mpsc::unbounded_channel();
        let (_quick_req_tx, quick_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), quick.clone(), quick_req_rx, vec![VideoCodec::H264], never_relayed());
        let (full, light) = (session.compressed.clone().unwrap(), session.light.clone().unwrap());
        until_placed(|| full.holds(&slow) && full.holds(&quick)).await;

        meter.held_for(VIEWER_PLACEMENT_CHECK * 3);
        until_placed(|| light.holds(&slow)).await;
        assert!(full.holds(&quick), "a viewer with a good connection keeps full quality");
        assert!(!full.holds(&slow));
        assert_eq!(light.tightest_limit(), Some(commy_net::link_fit::LEAST_VIDEO_BITS_PER_SECOND));
        let got = receive_for(&mut slow_rx, 400).await;
        assert!(got.keyframes.iter().any(|keyframe| *keyframe), "{got:?}");
    }

    #[test]
    fn the_light_copy_for_relayed_viewers_is_at_most_1080p30() {
        let ultra = ShareShape::of(commy_media::screen::StreamQuality::Uhd60);
        assert_eq!((ultra.light_fps(), ultra.light_width()), (30, 1920));
        let sharp = ShareShape::jpeg_only(15, 1280);
        assert_eq!((sharp.light_fps(), sharp.light_width()), (15, 1280));
    }

    #[test]
    fn capture_keeps_its_rate_when_each_sleep_runs_long() {
        let interval = std::time::Duration::from_micros(16_667);
        let start = std::time::Instant::now();
        let mut pace = CapturePace::new(interval, start);
        let mut now = start;
        let oversleep = std::time::Duration::from_micros(1_200);
        let mut frames = 0u32;
        while now < start + std::time::Duration::from_secs(10) {
            now += std::time::Duration::from_millis(4);
            if let Some(wait) = pace.wait_after(now) {
                now += wait + oversleep;
            }
            frames += 1;
        }
        assert!((598..=602).contains(&frames), "{frames} frames in 10 s at 60 fps");
    }

    #[test]
    fn capture_that_falls_far_behind_starts_a_fresh_schedule_instead_of_bursting() {
        let interval = std::time::Duration::from_millis(10);
        let start = std::time::Instant::now();
        let mut pace = CapturePace::new(interval, start);
        assert_eq!(pace.wait_after(start + std::time::Duration::from_millis(500)), None);
        assert_eq!(pace.wait_after(start + std::time::Duration::from_millis(501)), Some(std::time::Duration::from_millis(9)));
    }

    #[test]
    fn the_jpeg_fallback_takes_every_other_frame_of_a_60_fps_share_capped_at_30() {
        let shape = ShareShape::of(commy_media::screen::StreamQuality::Uhd60);
        assert_eq!(shape, ShareShape { fps: 60, max_width: 3840, jpeg_fps: 30, jpeg_width: 1600 });
        let mut gate = FrameGate::new(shape.jpeg_fps, &shape);
        let start = std::time::Instant::now();
        let taken = (0..60u64).filter(|n| gate.due(start + shape.capture_interval() * *n as u32)).count();
        assert_eq!(taken, 30);
        let mut every = FrameGate::new(30, &ShareShape::jpeg_only(30, 1600));
        let interval = ShareShape::jpeg_only(30, 1600).capture_interval();
        assert!((0..30u32).all(|n| every.due(start + interval * n)), "JPEG-only shares keep every frame");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_compressed_preset_sends_full_rate_video_while_jpeg_viewers_get_half() {
        let shape = ShareShape { fps: 60, max_width: 64, jpeg_fps: 30, jpeg_width: 32 };
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), shape, synthetic(), None, Some(keyframe_on_ask));
        until(|| session.compressed.as_ref().is_some_and(CompressedLane::is_ready)).await;
        let (new_tx, mut new_rx) = mpsc::unbounded_channel();
        let (_new_req_tx, new_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), new_tx, new_req_rx, vec![VideoCodec::H264], never_relayed());
        let (old_tx, mut old_rx) = mpsc::unbounded_channel();
        let (_old_req_tx, old_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), old_tx, old_req_rx, Vec::new(), never_relayed());
        let (modern, old) = tokio::join!(receive_for(&mut new_rx, 1000), receive_for(&mut old_rx, 1000));
        assert!(modern.keyframes.len() >= 40, "{} compressed frames in a second", modern.keyframes.len());
        assert!((15..=33).contains(&old.jpeg), "{} JPEG frames in a second", old.jpeg);
        assert_eq!(session.latest_frame().map(|frame| frame.width), Some(32), "JPEG uses the fallback width");
        drop(session);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_sharer_counts_compressed_frames_apart_from_the_jpeg_copy_and_knows_the_capture_size() {
        let shape = ShareShape { fps: 60, max_width: 64, jpeg_fps: 30, jpeg_width: 32 };
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), shape, synthetic(), None, Some(keyframe_on_ask));
        until(|| session.compressed.as_ref().is_some_and(CompressedLane::is_ready)).await;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (_req_tx, req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), tx, req_rx, vec![VideoCodec::H264], never_relayed());
        until(|| session.lane_frames().first().is_some_and(|&sent| sent > 0)).await;
        let (lane_before, jpeg_before) = (session.lane_frames()[0], session.frames_encoded());
        let got = receive_for(&mut rx, 1000).await;
        let (lane_sent, jpeg_sent) = (session.lane_frames()[0] - lane_before, session.frames_encoded() - jpeg_before);
        assert!(lane_sent >= 40, "{lane_sent} compressed frames counted in a second");
        assert!(lane_sent + 2 >= got.keyframes.len() as u64, "{lane_sent} counted, {} received", got.keyframes.len());
        assert!(jpeg_sent <= 33, "{jpeg_sent} JPEG frames counted in a second");
        assert_eq!(session.capture_size(), (64, 48), "the capture size, not the JPEG width");
        assert_eq!(session.latest_frame().map(|frame| frame.width), Some(32));
        drop(session);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn own_preview_and_viewers_see_frames_at_stream_rate() {
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), ShareShape::jpeg_only(30, 64), synthetic(), None, None);
        let (preview_tx, preview_rx) = mpsc::unbounded_channel();
        let (viewer_tx, mut viewer_rx) = mpsc::unbounded_channel();
        session.add_subscriber(preview_tx);
        session.add_subscriber(viewer_tx);
        let shown = Arc::new(AtomicU64::new(0));
        let counter = shown.clone();
        let _preview = ScreenWatch::from_frames(UserId::new(), preview_rx, None, None, move |_, _, w, h, jpeg| {
            assert_eq!((w, h), (64, 48));
            assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
            counter.fetch_add(1, Ordering::Relaxed);
        }, None, None);
        let mut viewer_frames = 0u64;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        while let Ok(Some(packet)) = tokio::time::timeout_at(deadline, viewer_rx.recv()).await {
            if matches!(packet, MediaPacket::Video { .. }) {
                viewer_frames += 1;
            }
        }
        drop(viewer_rx);
        let previewed = shown.load(Ordering::Relaxed);
        assert!(viewer_frames >= 8, "viewer got {viewer_frames} frames in a second");
        assert!(previewed >= 8, "own preview showed {previewed} frames in a second");
        assert_eq!(session.viewer_count(), 1, "the dropped viewer is no longer counted");
        assert!(!session.shares_audio());
        drop(session);
    }

    fn video(seq: u64) -> MediaPacket {
        MediaPacket::Video { seq, width: 1, height: 1, jpeg: vec![] }
    }

    fn audio(seq: u32) -> MediaPacket {
        MediaPacket::StreamAudio { seq, data: vec![] }
    }

    #[test]
    fn a_backlog_keeps_every_audio_packet_but_only_the_newest_frame() {
        let kept = newest_video_with_all_audio(vec![video(1), audio(1), video(2), audio(2), video(3), audio(3)]);
        assert_eq!(kept, vec![audio(1), audio(2), video(3), audio(3)]);
        assert_eq!(newest_video_with_all_audio(vec![]), vec![]);
        assert_eq!(newest_video_with_all_audio(vec![audio(1)]), vec![audio(1)]);
    }

    async fn until(mut done: impl FnMut() -> bool) {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while !done() {
            assert!(tokio::time::Instant::now() < deadline, "timed out waiting");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn sizes_for(rx: &mut mpsc::UnboundedReceiver<MediaPacket>, millis: u64) -> (Vec<(u64, u32)>, Vec<(bool, u32)>) {
        let (mut jpeg, mut encoded) = (Vec::new(), Vec::new());
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(millis);
        while let Ok(Some(packet)) = tokio::time::timeout_at(deadline, rx.recv()).await {
            match packet {
                MediaPacket::Video { seq, width, .. } => jpeg.push((seq, width)),
                MediaPacket::EncodedVideo(frame) => encoded.push((frame.keyframe, frame.width)),
                _ => {}
            }
        }
        (jpeg, encoded)
    }

    #[test]
    fn keyframe_asks_closer_than_the_gap_wait_for_it_instead_of_being_lost() {
        let start = std::time::Instant::now();
        let mut pacer = KeyframePacer::default();
        assert!(pacer.ask(start));
        assert!(!pacer.ask(start + std::time::Duration::from_millis(10)));
        assert!(!pacer.ask(start + std::time::Duration::from_millis(20)));
        assert!(pacer.is_pending());
        assert_eq!(pacer.next_allowed(), tokio::time::Instant::from_std(start + KEYFRAME_ASK_GAP));
        pacer.sent(start + KEYFRAME_ASK_GAP);
        assert!(!pacer.is_pending());
        assert!(pacer.ask(start + KEYFRAME_ASK_GAP * 2));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_viewer_asking_for_keyframes_nonstop_gets_about_two_a_second() {
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), ShareShape::jpeg_only(30, 64), synthetic(), None, Some(keyframe_on_ask));
        until(|| session.compressed.as_ref().is_some_and(CompressedLane::is_ready)).await;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (req_tx, req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), tx, req_rx, vec![VideoCodec::H264], never_relayed());
        let asking = tokio::spawn(async move {
            for _ in 0..100 {
                if req_tx.send(MediaPacket::KeyframeWanted).is_err() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });
        let got = receive_for(&mut rx, 1200).await;
        asking.abort();
        let keyframes = got.keyframes.iter().filter(|&&keyframe| keyframe).count();
        assert!(got.keyframes.len() >= 20, "{got:?}");
        assert!((2..=5).contains(&keyframes), "{keyframes} keyframes in {got:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn switching_the_share_keeps_every_viewer_and_moves_them_to_the_new_size() {
        let mut session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), ShareShape::jpeg_only(30, 64), synthetic(), None, Some(keyframe_on_ask));
        until(|| session.compressed.as_ref().is_some_and(CompressedLane::is_ready)).await;
        let (jpeg_tx, mut jpeg_rx) = mpsc::unbounded_channel();
        let (_jpeg_req, jpeg_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), jpeg_tx.clone(), jpeg_req_rx, Vec::new(), never_relayed());
        let (h264_tx, mut h264_rx) = mpsc::unbounded_channel();
        let (_h264_req, h264_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), h264_tx.clone(), h264_req_rx, vec![VideoCodec::H264], never_relayed());
        let ((jpeg_before, _), (_, encoded_before)) = tokio::join!(sizes_for(&mut jpeg_rx, 400), sizes_for(&mut h264_rx, 400));
        assert!(jpeg_before.iter().all(|&(_, width)| width == 64), "{jpeg_before:?}");
        assert!(encoded_before.iter().all(|&(_, width)| width == 64), "{encoded_before:?}");

        session.switch_to(ShareShape::jpeg_only(30, 32), synthetic());
        let ((jpeg_after, _), (_, encoded_after)) = tokio::join!(sizes_for(&mut jpeg_rx, 600), sizes_for(&mut h264_rx, 600));
        let jpeg_new: Vec<_> = jpeg_after.iter().skip_while(|&&(_, width)| width == 64).collect();
        let encoded_new: Vec<_> = encoded_after.iter().skip_while(|&&(_, width)| width == 64).collect();

        assert!(!jpeg_tx.is_closed() && !h264_tx.is_closed(), "nobody is dropped");
        assert_eq!(session.viewer_count(), 2);
        assert!(jpeg_new.len() >= 5 && jpeg_new.iter().all(|&&(_, width)| width == 32), "{jpeg_after:?}");
        assert!(jpeg_new[0].0 > jpeg_before.last().unwrap().0, "frame numbers carry on");
        assert!(encoded_new.len() >= 5 && encoded_new.iter().all(|&&(_, width)| width == 32), "{encoded_after:?}");
        assert!(encoded_new[0].0, "the new size starts on a keyframe");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stream_audio_reaches_only_viewers_who_asked_for_it() {
        let (pcm_tx, frames) = mpsc::unbounded_channel();
        let audio = SystemAudio { frames, capture: None };
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), ShareShape::jpeg_only(30, 64), synthetic(), Some(audio), None);
        assert!(session.shares_audio());
        let (old_tx, mut old_rx) = mpsc::unbounded_channel();
        let (old_req_tx, old_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), old_tx, old_req_rx, Vec::new(), never_relayed());
        let (new_tx, new_rx) = mpsc::unbounded_channel();
        let (new_req_tx, new_req_rx) = mpsc::unbounded_channel();
        session.add_viewer(UserId::new(), new_tx, new_req_rx, Vec::new(), never_relayed());
        let mixer = Arc::new(Mutex::new(Mixer::new()));
        let sharer = UserId::new();
        let sink = StreamAudioSink::in_call(mixer.clone(), sharer, 1.0);
        let _watch = ScreenWatch::from_frames(sharer, new_rx, Some(new_req_tx.clone()), Some(sink), |_, _, _, _, _| {}, None, None);
        new_req_tx.send(MediaPacket::StreamAudioWanted).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        for frame in 0..20usize {
            let tone: Vec<i16> = (0..commy_audio::FRAME_SIZE)
                .map(|i| {
                    let t = (frame * commy_audio::FRAME_SIZE + i) as f32 / commy_audio::SAMPLE_RATE as f32;
                    ((t * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16
                })
                .collect();
            pcm_tx.send(tone).unwrap();
        }
        until(|| mixer.lock().unwrap().peer_count() == 1).await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let loudest = (0..30).flat_map(|_| mixer.lock().unwrap().next_frame()).map(|s| s.abs()).max().unwrap();
        assert!(loudest > 1000, "viewer who asked hears the stream, peak {loudest}");
        drop(old_req_tx);
        let mut old_audio = 0;
        while let Ok(packet) = old_rx.try_recv() {
            old_audio += usize::from(matches!(packet, MediaPacket::StreamAudio { .. }));
        }
        assert_eq!(old_audio, 0, "a viewer who never asked gets no audio packets");
        drop(session);
    }

    #[tokio::test]
    async fn a_watch_hands_every_compressed_frame_on_in_order_and_asks_for_keyframes() {
        let (tx, rx) = mpsc::unbounded_channel();
        let (req_tx, mut req_rx) = mpsc::unbounded_channel();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let got = seen.clone();
        let encoded: EncodedSink = Box::new(move |_, frame: EncodedFrame| got.lock().unwrap().push(frame.seq));
        let watch = ScreenWatch::from_frames(UserId::new(), rx, Some(req_tx), None, |_, _, _, _, _| panic!("no JPEG sent"), None, Some(encoded));
        for seq in 1..=5u64 {
            tx.send(MediaPacket::EncodedVideo(EncodedFrame {
                seq,
                codec: commy_net::VideoCodec::H264,
                keyframe: seq == 1,
                width: 1920,
                height: 1080,
                data: vec![0, 0, 0, 1],
            }))
            .unwrap();
        }
        until(|| seen.lock().unwrap().len() == 5).await;
        assert_eq!(*seen.lock().unwrap(), vec![1, 2, 3, 4, 5]);
        watch.ask_keyframe().unwrap();
        assert_eq!(req_rx.recv().await, Some(MediaPacket::KeyframeWanted));
    }

    fn ink_watch(
        sharer: UserId,
        session: &ScreenShareSession,
        viewer: UserId,
    ) -> (ScreenWatch, Arc<Mutex<Vec<InkNews>>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let (req_tx, req_rx) = mpsc::unbounded_channel();
        session.add_viewer(viewer, tx, req_rx, Vec::new(), never_relayed());
        let news = Arc::new(Mutex::new(Vec::new()));
        let seen = news.clone();
        let sink: InkSink = Arc::new(move |item| seen.lock().unwrap().push(item));
        req_tx.send(MediaPacket::InkReady).unwrap();
        (ScreenWatch::from_frames(sharer, rx, Some(req_tx), None, |_, _, _, _, _| {}, Some(sink), None), news)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn viewers_draw_once_the_streamer_allows_it_and_everyone_else_sees_it() {
        let sharer = UserId::new();
        let session = ScreenShareSession::start_with(ServerId::new(), ChannelId::new(), ShareShape::jpeg_only(30, 64), synthetic(), None, None)
            .with_ink(sharer, false);
        let local = Arc::new(Mutex::new(Vec::new()));
        let streamer_saw = local.clone();
        session.ink.set_local(Arc::new(move |item| streamer_saw.lock().unwrap().push(item)));
        let (sam, lee) = (UserId::new(), UserId::new());
        let (sam_watch, _) = ink_watch(sharer, &session, sam);
        let (_lee_watch, lee_news) = ink_watch(sharer, &session, lee);
        until(|| lee_news.lock().unwrap().contains(&InkNews::Allowed(false))).await;
        assert!(sam_watch.send_ink(InkMark::Clear).is_err(), "nothing is sent before the streamer allows it");
        session.ink.set_allowed(true);
        until(|| sam_watch.send_ink(InkMark::Point { x: 1, y: 2 }).is_ok()).await;
        let point = InkNews::Mark { from: sam, mark: InkMark::Point { x: 1, y: 2 } };
        until(|| lee_news.lock().unwrap().contains(&point)).await;
        until(|| local.lock().unwrap().contains(&point)).await;
        drop(session);
    }
}

#[cfg(test)]
mod camera_tests {
    use super::*;

    #[test]
    fn frames_reach_viewers_in_order_and_dead_viewers_drop() {
        let mut cam = CameraSession::new(ServerId::new(), ChannelId::new());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (gone_tx, gone_rx) = mpsc::unbounded_channel();
        cam.add_subscriber(tx);
        cam.add_subscriber(gone_tx);
        drop(gone_rx);
        assert_eq!(cam.push(640, 360, vec![1]), 1);
        assert_eq!(cam.push(640, 360, vec![2]), 1);
        for expected in 0..2u64 {
            match rx.try_recv().unwrap() {
                MediaPacket::Video { seq, width, .. } => {
                    assert_eq!((seq, width), (expected, 640));
                }
                other => panic!("unexpected packet {other:?}"),
            }
        }
    }
}
