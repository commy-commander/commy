use crate::{level_db, FRAME_SIZE, SILENCE_DB};
use commy_voiceprint::{similarity, unit, Embedding, VoicePrinter, EMBEDDING_SIZE};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

const DECIMATION: usize = 3;
const SLICE: usize = FRAME_SIZE / DECIMATION;
const TAPS: usize = 63;
const CUTOFF: f32 = 7_200.0 / 48_000.0;
const ABOVE_FLOOR_DB: f32 = 8.0;
const FLOOR_RISE_DB_PER_FRAME: f32 = 0.01;
const QUIETEST_DBFS: f32 = -80.0;
const WINDOW_FRAMES: usize = 100;
const MIN_FRAMES: usize = 40;
const LOOKBACK_FRAMES: usize = 200;
const HOP_FRAMES: u32 = 25;
const HOLD_FRAMES: u32 = 200;
const RELEASE_PER_FRAME: f32 = 0.2;
const INLINE_DELAY_FRAMES: u32 = 3;
const STALE_FRAMES: u32 = HOP_FRAMES * 5;
const CATCH_UP_FRAMES: usize = 250;
const LONGEST_BACKLOG_FRAMES: usize = 300;
const QUIET_UNDER_PEAK_DB: f32 = 12.0;
const PEAK_FALL_DB_PER_FRAME: f32 = 0.05;
const SPLICE: usize = 96;
const PRE_ROLL_FRAMES: usize = 8;
pub const MATCH_AT: f32 = 0.42;
const STAY_OPEN_AT: f32 = 0.25;
const ENROL_PIECE_FRAMES: usize = 300;
const ENROL_STEP_FRAMES: usize = 100;
const ENROL_MIN_SPEECH_FRAMES: usize = 1_000;
const ENROL_STEADY_AT: f32 = 0.5;
const PRINT_MAGIC: &[u8; 4] = b"CVP1";

#[derive(Clone, Debug, PartialEq)]
pub struct VoicePrint {
    centroid: Embedding,
}

#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum EnrolError {
    #[error("heard {heard_seconds:.0} s of speech, needs {needed_seconds:.0} s")]
    TooLittleSpeech { heard_seconds: f32, needed_seconds: f32 },
    #[error("the voice changed too much while recording; record again somewhere quiet with only you talking")]
    Unsteady,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YourVoiceCount {
    pub replayed_frames: u64,
    pub skipped_pause_frames: u64,
    pub speech_frames: u64,
    pub held_frames: u64,
    pub checks: u64,
}

struct Downsampler {
    taps: [f32; TAPS],
    history: VecDeque<f32>,
}

impl Downsampler {
    fn new() -> Self {
        let mut taps = [0.0f32; TAPS];
        let middle = (TAPS / 2) as f32;
        for (i, t) in taps.iter_mut().enumerate() {
            let x = i as f32 - middle;
            let sinc = if x == 0.0 { 2.0 * CUTOFF } else { (2.0 * std::f32::consts::PI * CUTOFF * x).sin() / (std::f32::consts::PI * x) };
            let blackman = 0.42 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (TAPS - 1) as f32).cos()
                + 0.08 * (4.0 * std::f32::consts::PI * i as f32 / (TAPS - 1) as f32).cos();
            *t = sinc * blackman;
        }
        let sum: f32 = taps.iter().sum();
        for t in &mut taps {
            *t /= sum;
        }
        Self { taps, history: VecDeque::from(vec![0.0; TAPS]) }
    }

    fn slice(&mut self, frame: &[f32]) -> [f32; SLICE] {
        let mut out = [0.0f32; SLICE];
        for (o, three) in out.iter_mut().zip(frame.chunks_exact(DECIMATION)) {
            for s in three {
                self.history.pop_front();
                self.history.push_back(*s);
            }
            *o = self.history.iter().zip(self.taps.iter().rev()).map(|(h, t)| h * t).sum();
        }
        out
    }
}

struct Activity {
    floor_db: f32,
}

impl Activity {
    fn new() -> Self {
        Self { floor_db: SILENCE_DB }
    }

    fn hears(&mut self, slice: &[f32]) -> bool {
        let db = level_db(slice);
        self.floor_db = if db < self.floor_db || self.floor_db == SILENCE_DB { db } else { self.floor_db + FLOOR_RISE_DB_PER_FRAME };
        db > QUIETEST_DBFS && db > self.floor_db + ABOVE_FLOOR_DB
    }
}

pub struct SpeechClock {
    down: Downsampler,
    activity: Activity,
    speech_frames: usize,
}

impl Default for SpeechClock {
    fn default() -> Self {
        Self { down: Downsampler::new(), activity: Activity::new(), speech_frames: 0 }
    }
}

impl SpeechClock {
    pub fn listen(&mut self, frame_48k: &[f32]) {
        for frame in frame_48k.chunks_exact(FRAME_SIZE) {
            let slice = self.down.slice(frame);
            if self.activity.hears(&slice) {
                self.speech_frames += 1;
            }
        }
    }

    pub fn speech_seconds(&self) -> f32 {
        self.speech_frames as f32 / 100.0
    }
}

impl VoicePrint {
    pub fn enrol(samples_48k: &[f32]) -> Result<Self, EnrolError> {
        let mut down = Downsampler::new();
        let mut activity = Activity::new();
        let mut speech: Vec<f32> = Vec::new();
        for frame in samples_48k.chunks_exact(FRAME_SIZE) {
            let slice = down.slice(frame);
            if activity.hears(&slice) {
                speech.extend_from_slice(&slice);
            }
        }
        let frames = speech.len() / SLICE;
        if frames < ENROL_MIN_SPEECH_FRAMES {
            return Err(EnrolError::TooLittleSpeech {
                heard_seconds: frames as f32 / 100.0,
                needed_seconds: ENROL_MIN_SPEECH_FRAMES as f32 / 100.0,
            });
        }
        let mut printer = VoicePrinter::new();
        let pieces: Vec<Embedding> = (0..=frames - ENROL_PIECE_FRAMES)
            .step_by(ENROL_STEP_FRAMES)
            .filter_map(|start| printer.embed(&speech[start * SLICE..(start + ENROL_PIECE_FRAMES) * SLICE]))
            .collect();
        let mut sum = [0.0f32; EMBEDDING_SIZE];
        for p in &pieces {
            for (s, v) in sum.iter_mut().zip(p) {
                *s += v;
            }
        }
        let centroid = unit(sum);
        let mut agreement: Vec<f32> = pieces.iter().map(|p| similarity(p, &centroid)).collect();
        agreement.sort_by(f32::total_cmp);
        if agreement[agreement.len() / 2] < ENROL_STEADY_AT {
            return Err(EnrolError::Unsteady);
        }
        Ok(Self { centroid })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = PRINT_MAGIC.to_vec();
        for v in &self.centroid {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let body = bytes.strip_prefix(PRINT_MAGIC)?;
        if body.len() != EMBEDDING_SIZE * 4 {
            return None;
        }
        let mut centroid = [0.0f32; EMBEDDING_SIZE];
        for (c, b) in centroid.iter_mut().zip(body.chunks_exact(4)) {
            *c = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            if !c.is_finite() {
                return None;
            }
        }
        Some(Self { centroid: unit(centroid) })
    }

    pub fn matches(&self, printer: &mut VoicePrinter, samples_16k: &[f32]) -> Option<f32> {
        printer.embed(samples_16k).map(|e| similarity(&e, &self.centroid))
    }
}

struct Worker {
    jobs: mpsc::SyncSender<Vec<f32>>,
    busy: Arc<AtomicBool>,
    result: Arc<AtomicU64>,
    seen: u32,
}

const NO_RESULT: u64 = u64::MAX;

impl Worker {
    fn start(print: VoicePrint) -> Option<Self> {
        let (jobs, inbox) = mpsc::sync_channel::<Vec<f32>>(1);
        let busy = Arc::new(AtomicBool::new(false));
        let result = Arc::new(AtomicU64::new(NO_RESULT));
        let (worker_busy, worker_result) = (busy.clone(), result.clone());
        std::thread::Builder::new()
            .name("commy-your-voice".into())
            .spawn(move || {
                let mut printer = VoicePrinter::new();
                let mut sequence = 0u32;
                while let Ok(window) = inbox.recv() {
                    let score = print.matches(&mut printer, &window).unwrap_or(-1.0);
                    sequence = sequence.wrapping_add(1);
                    worker_result.store((u64::from(sequence) << 32) | u64::from(score.to_bits()), Ordering::Release);
                    worker_busy.store(false, Ordering::Release);
                }
            })
            .ok()?;
        Some(Self { jobs, busy, result, seen: 0 })
    }

    fn submit(&self, window: Vec<f32>) -> bool {
        if self.busy.swap(true, Ordering::AcqRel) {
            return false;
        }
        if self.jobs.try_send(window).is_err() {
            self.busy.store(false, Ordering::Release);
            return false;
        }
        true
    }

    fn fresh_score(&mut self) -> Option<f32> {
        let packed = self.result.load(Ordering::Acquire);
        if packed == NO_RESULT {
            return None;
        }
        let sequence = (packed >> 32) as u32;
        if sequence == self.seen {
            return None;
        }
        self.seen = sequence;
        Some(f32::from_bits(packed as u32))
    }
}

struct Inline {
    print: VoicePrint,
    printer: VoicePrinter,
    pending: VecDeque<(u32, f32)>,
}

enum Scorer {
    Worker(Worker),
    Inline(Box<Inline>),
}

impl Scorer {
    fn submit(&mut self, window: Vec<f32>, frame: u32) -> bool {
        match self {
            Scorer::Worker(worker) => worker.submit(window),
            Scorer::Inline(inline) => {
                let score = inline.print.matches(&mut inline.printer, &window).unwrap_or(-1.0);
                inline.pending.push_back((frame + INLINE_DELAY_FRAMES, score));
                true
            }
        }
    }

    fn fresh_score(&mut self, frame: u32) -> Option<f32> {
        match self {
            Scorer::Worker(worker) => worker.fresh_score(),
            Scorer::Inline(inline) => match inline.pending.front() {
                Some((ready, _)) if *ready <= frame => inline.pending.pop_front().map(|(_, s)| s),
                _ => None,
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Held {
    samples: [f32; FRAME_SIZE],
    active: bool,
    vad: Option<f32>,
    level_db: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sent {
    pub open: bool,
    pub vad: Option<f32>,
    pub level_db: f32,
}

fn send(frame: &mut [f32; FRAME_SIZE], held: Held) -> Sent {
    *frame = held.samples;
    Sent { open: true, vad: held.vad, level_db: held.level_db }
}

pub struct YourVoiceGate {
    scorer: Scorer,
    down: Downsampler,
    activity: Activity,
    recent: VecDeque<([f32; SLICE], bool)>,
    frame: u32,
    since_hop: u32,
    since_score: u32,
    open_by_score: bool,
    window_ready: bool,
    hold: u32,
    gain: f32,
    withheld: VecDeque<Held>,
    backlog: VecDeque<Held>,
    backlog_peak_db: f32,
    skipped_last: bool,
    count: YourVoiceCount,
}

impl YourVoiceGate {
    pub fn new(print: VoicePrint) -> Self {
        match Worker::start(print.clone()) {
            Some(worker) => Self::with(Scorer::Worker(worker)),
            None => Self::inline(print),
        }
    }

    pub fn inline(print: VoicePrint) -> Self {
        Self::with(Scorer::Inline(Box::new(Inline { print, printer: VoicePrinter::new(), pending: VecDeque::new() })))
    }

    fn with(scorer: Scorer) -> Self {
        Self {
            scorer,
            down: Downsampler::new(),
            activity: Activity::new(),
            recent: VecDeque::with_capacity(LOOKBACK_FRAMES + 1),
            frame: 0,
            since_hop: 0,
            since_score: STALE_FRAMES,
            open_by_score: false,
            window_ready: false,
            hold: 0,
            gain: 0.0,
            withheld: VecDeque::with_capacity(CATCH_UP_FRAMES + 1),
            backlog: VecDeque::with_capacity(LONGEST_BACKLOG_FRAMES + 1),
            backlog_peak_db: SILENCE_DB,
            skipped_last: false,
            count: YourVoiceCount::default(),
        }
    }

    pub fn count(&self) -> YourVoiceCount {
        self.count
    }

    pub fn listen(&mut self, mic: &[f32]) {
        let slice = self.down.slice(mic);
        let active = self.activity.hears(&slice);
        self.recent.push_back((slice, active));
        if self.recent.len() > LOOKBACK_FRAMES {
            self.recent.pop_front();
        }
        self.frame = self.frame.wrapping_add(1);
        self.since_hop += 1;
        let window = self.speech_window();
        let onset = window.is_some() && !self.window_ready && self.hold == 0;
        self.window_ready = window.is_some();
        if self.since_hop >= HOP_FRAMES || onset {
            self.since_hop = 0;
            match window {
                Some(window) => {
                    if self.scorer.submit(window, self.frame) {
                        self.count.checks += 1;
                    }
                }
                None => self.open_by_score = false,
            }
        }
        match self.scorer.fresh_score(self.frame) {
            Some(score) => {
                self.open_by_score = score >= if self.hold > 0 { STAY_OPEN_AT } else { MATCH_AT };
                self.since_score = 0;
            }
            None => self.since_score = self.since_score.saturating_add(1),
        }
        if self.since_score >= STALE_FRAMES {
            self.open_by_score = false;
        }
        self.hold = if self.open_by_score { HOLD_FRAMES } else { self.hold.saturating_sub(1) };
        if active {
            self.count.speech_frames += 1;
        }
    }

    fn speech_window(&self) -> Option<Vec<f32>> {
        let active: Vec<&[f32; SLICE]> = self.recent.iter().filter(|(_, a)| *a).map(|(s, _)| s).collect();
        if active.len() < MIN_FRAMES {
            return None;
        }
        let start = active.len().saturating_sub(WINDOW_FRAMES);
        Some(active[start..].iter().flat_map(|s| s.iter().copied()).collect())
    }

    pub fn apply(&mut self, samples: &mut [f32], vad: Option<f32>, level_db: f32) -> Sent {
        let Ok(frame) = <&mut [f32; FRAME_SIZE]>::try_from(&mut *samples) else {
            return Sent { open: self.fade(samples), vad, level_db };
        };
        let active = self.recent.back().is_some_and(|(_, active)| *active);
        let now = Held { samples: *frame, active, vad, level_db };
        if self.hold > 0 {
            self.bring_back_withheld();
            self.backlog.push_back(now);
            if self.backlog.len() > LONGEST_BACKLOG_FRAMES {
                self.backlog.pop_front();
            }
            self.gain = 1.0;
            let next = self.next_sent();
            return send(frame, next);
        }
        if !self.backlog.is_empty() {
            self.remember_withheld(now);
            let next = self.next_sent();
            return send(frame, next);
        }
        self.remember_withheld(now);
        Sent { open: self.fade(samples), vad, level_db }
    }

    fn remember_withheld(&mut self, held: Held) {
        self.withheld.push_back(held);
        if self.withheld.len() > CATCH_UP_FRAMES {
            self.withheld.pop_front();
        }
    }

    fn bring_back_withheld(&mut self) {
        if self.withheld.is_empty() {
            return;
        }
        if self.backlog.is_empty() {
            self.catch_up_from_onset();
        } else {
            self.count.replayed_frames += self.withheld.len() as u64;
            self.backlog.extend(self.withheld.drain(..));
        }
    }

    fn catch_up_from_onset(&mut self) {
        let onset = self.withheld.iter().position(|held| held.active).unwrap_or(self.withheld.len());
        self.withheld.drain(..onset.saturating_sub(PRE_ROLL_FRAMES));
        for held in self.withheld.iter_mut().take_while(|held| !held.active) {
            held.active = true;
        }
        self.backlog_peak_db = SILENCE_DB;
        self.count.replayed_frames += self.withheld.len() as u64;
        self.backlog.extend(self.withheld.drain(..));
    }

    fn next_sent(&mut self) -> Held {
        let mut skipped = None;
        while self.backlog.len() > 1 && self.backlog.front().is_some_and(|held| !held.active || (!self.skipped_last && self.quiet_in_backlog(&held.samples))) {
            skipped = self.backlog.pop_front().map(|held| held.samples);
            self.skipped_last = true;
            self.count.skipped_pause_frames += 1;
        }
        if skipped.is_none() {
            self.skipped_last = false;
        }
        let Some(mut sent) = self.backlog.pop_front() else {
            return Held { samples: [0.0; FRAME_SIZE], active: false, vad: None, level_db: SILENCE_DB };
        };
        self.backlog_peak_db = level_db(&sent.samples).max(self.backlog_peak_db - PEAK_FALL_DB_PER_FRAME);
        if let Some(gone) = skipped {
            for (i, (s, g)) in sent.samples.iter_mut().zip(gone).take(SPLICE).enumerate() {
                let w = (i as f32 + 0.5) / SPLICE as f32;
                *s = g * (1.0 - w) + *s * w;
            }
        }
        sent
    }

    fn quiet_in_backlog(&self, frame: &[f32; FRAME_SIZE]) -> bool {
        level_db(frame) < self.backlog_peak_db - QUIET_UNDER_PEAK_DB
    }

    fn fade(&mut self, samples: &mut [f32]) -> bool {
        let target = if self.hold > 0 { 1.0 } else { 0.0 };
        let start = self.gain;
        let end = if target > start { target } else { (start - RELEASE_PER_FRAME).max(target) };
        let n = samples.len().max(1) as f32;
        for (i, s) in samples.iter_mut().enumerate() {
            *s *= start + (end - start) * (i as f32 + 1.0) / n;
        }
        self.gain = end;
        let held = end == 0.0;
        if held && self.recent.back().is_some_and(|(_, active)| *active) {
            self.count.held_frames += 1;
        }
        !held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEECH: &[u8] = include_bytes!("../../commy-dfn3/testdata/noisy-speech-48k-s16le.pcm");

    fn speech() -> Vec<f32> {
        SPEECH.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
    }

    fn print_of_speech() -> VoicePrint {
        let s = speech();
        let mut printer = VoicePrinter::new();
        let mut down = Downsampler::new();
        let slices: Vec<f32> = s.chunks_exact(FRAME_SIZE).flat_map(|f| down.slice(f)).collect();
        VoicePrint { centroid: printer.embed(&slices).unwrap() }
    }

    #[test]
    fn the_downsampler_keeps_speech_tones_and_removes_aliases() {
        let tone = |hz: f32| -> f32 {
            let mut down = Downsampler::new();
            let input: Vec<f32> = (0..48_000).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / 48_000.0).sin() * 0.5).collect();
            let out: Vec<f32> = input.chunks_exact(FRAME_SIZE).flat_map(|f| down.slice(f)).collect();
            level_db(&out[1600..]) - level_db(&input)
        };
        assert!(tone(1_000.0).abs() < 0.5);
        assert!(tone(5_000.0).abs() < 1.0);
        assert!(tone(12_000.0) < -40.0);
    }

    #[test]
    fn the_speech_clock_counts_talking_and_not_silence() {
        let mut clock = SpeechClock::default();
        clock.listen(&vec![0.0f32; FRAME_SIZE * 300]);
        assert_eq!(clock.speech_seconds(), 0.0);
        let talk = speech();
        clock.listen(&talk);
        let talked = talk.len() as f32 / 48_000.0;
        assert!(clock.speech_seconds() > talked * 0.3 && clock.speech_seconds() <= talked, "{} of {talked}", clock.speech_seconds());
    }

    #[test]
    fn enrolment_needs_enough_speech() {
        let short = speech();
        match VoicePrint::enrol(&short) {
            Err(EnrolError::TooLittleSpeech { heard_seconds, needed_seconds }) => {
                assert!(heard_seconds < needed_seconds);
            }
            other => panic!("expected too little speech, got {other:?}"),
        }
    }

    #[test]
    fn a_print_survives_storage_and_refuses_damage() {
        let print = print_of_speech();
        let bytes = print.to_bytes();
        let back = VoicePrint::from_bytes(&bytes).unwrap();
        assert!(similarity(&back.centroid, &print.centroid) > 0.9999);
        assert!(VoicePrint::from_bytes(&bytes[..bytes.len() - 1]).is_none());
        assert!(VoicePrint::from_bytes(b"nope").is_none());
        let mut bad = bytes.clone();
        bad[4..8].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(VoicePrint::from_bytes(&bad).is_none());
    }

    #[test]
    fn the_enrolled_voice_passes_and_other_sound_is_held() {
        let print = print_of_speech();
        let s = speech();
        let mut gate = YourVoiceGate::inline(print.clone());
        let mut passed = 0usize;
        for frame in s.chunks_exact(FRAME_SIZE).cycle().take(800) {
            gate.listen(frame);
            let mut out = frame.to_vec();
            if gate.apply(&mut out, None, 0.0).open {
                passed += 1;
            }
        }
        assert!(passed > 500, "the enrolled voice passed only {passed} of 800 frames");

        let mut gate = YourVoiceGate::inline(print);
        let mut leaked = 0usize;
        let chirp: Vec<f32> = (0..FRAME_SIZE * 800)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                ((2.0 * std::f32::consts::PI * (200.0 + 300.0 * (t * 0.7).sin()) * t).sin() * 0.2) * (1.0 + (t * 3.0).sin()) * 0.5
            })
            .collect();
        for frame in chirp.chunks_exact(FRAME_SIZE) {
            gate.listen(frame);
            let mut out = frame.to_vec();
            if gate.apply(&mut out, None, 0.0).open {
                leaked += 1;
            }
        }
        assert_eq!(leaked, 0, "other sound leaked for {leaked} frames");
        assert!(gate.count().held_frames > 0);
    }

    fn sent_through(gate: &mut YourVoiceGate, input: &[f32]) -> Vec<f32> {
        let mut sent = Vec::with_capacity(input.len());
        for frame in input.chunks_exact(FRAME_SIZE) {
            gate.listen(frame);
            let mut out = frame.to_vec();
            if !gate.apply(&mut out, None, 0.0).open {
                out.fill(0.0);
            }
            sent.extend(out);
        }
        sent
    }

    fn quiet_then_speech() -> Vec<f32> {
        let mut input = vec![0.0f32; FRAME_SIZE * 200];
        input.extend(speech().iter().cycle().take(FRAME_SIZE * 600));
        input
    }

    #[test]
    fn the_first_words_are_sent_once_the_voice_is_recognised() {
        let input = quiet_then_speech();
        let mut gate = YourVoiceGate::inline(print_of_speech());
        let sent = sent_through(&mut gate, &input);
        let first_heard = input.chunks_exact(FRAME_SIZE).position(|f| level_db(f) > -50.0).unwrap();
        let first_sent = sent.chunks_exact(FRAME_SIZE).position(|f| level_db(f) > -50.0).expect("the voice is sent");
        assert!(first_sent > first_heard, "the gate cannot know the voice before it hears it");
        let opening = &sent[first_sent * FRAME_SIZE..(first_sent + 1) * FRAME_SIZE];
        let came_from = input.chunks_exact(FRAME_SIZE).position(|f| f == opening);
        assert!(came_from.is_some_and(|n| n <= first_heard + 5), "first sent frame came from {came_from:?}, speech began at {first_heard}, sent at {first_sent}");
        assert!(gate.count().replayed_frames > 0);
    }

    #[test]
    fn a_late_start_catches_up_in_the_pauses() {
        let input = quiet_then_speech();
        let mut gate = YourVoiceGate::inline(print_of_speech());
        let sent = sent_through(&mut gate, &input);
        let tail = |x: &[f32]| x[x.len() - FRAME_SIZE * 100..].to_vec();
        let (sent_tail, heard_tail) = (tail(&sent), tail(&input));
        assert!(gate.count().skipped_pause_frames > 0);
        assert_eq!(sent_tail, heard_tail, "after a few seconds the voice is sent live again");
    }

    #[test]
    fn a_voice_that_returns_while_catching_up_loses_nothing() {
        let mut gate = YourVoiceGate::inline(print_of_speech());
        let holds = [(0, 50), (HOLD_FRAMES, 30), (0, 20), (HOLD_FRAMES, 200)];
        let mut marker = 0u32;
        let mut sent = Vec::new();
        for (hold, frames) in holds {
            for _ in 0..frames {
                marker += 1;
                gate.recent.push_back(([0.0; SLICE], true));
                gate.hold = hold;
                let mut frame = [0.1 + marker as f32 * 1e-5; FRAME_SIZE];
                let out = gate.apply(&mut frame, Some(marker as f32), marker as f32);
                if out.open {
                    let from = ((frame[0] - 0.1) / 1e-5).round();
                    assert_eq!(out.vad, Some(from), "the sent frame carries its own voice reading");
                    assert_eq!(out.level_db, from);
                    sent.push(from as u32);
                }
            }
        }
        let first = sent[0];
        let expected: Vec<u32> = (first..first + sent.len() as u32).collect();
        assert_eq!(sent, expected, "every frame after the voice was recognised is sent once, in order");
    }

    #[test]
    fn the_worker_thread_scores_like_the_inline_path() {
        let print = print_of_speech();
        let s = speech();
        let mut gate = YourVoiceGate::new(print);
        let mut opened = false;
        for frame in s.chunks_exact(FRAME_SIZE).cycle().take(600) {
            gate.listen(frame);
            let mut out = frame.to_vec();
            opened |= gate.apply(&mut out, None, 0.0).open;
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(opened);
        assert!(gate.count().checks > 0);
    }
}
