use crate::room_delay::DelayFinder;
use crate::{FRAME_SIZE, SAMPLE_RATE};
use sonora::config::EchoCanceller as EchoSettings;
use sonora::{AudioProcessing, Config, StreamConfig};
use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

const SINK_CAPACITY: usize = 64;
const I16_SCALE: f32 = 32768.0;
const MS: i64 = SAMPLE_RATE as i64 / 1000;
pub const PROGRAM_LEAD_MAX_MS: u32 = 200;
const PROGRAM_TRAVEL: i64 = 25 * MS;
const PROGRAM_MIN_DEPTH: i64 = 10 * MS;
const PROGRAM_SLACK: i64 = 15 * MS;
const PROGRAM_LOST: i64 = 500 * MS;
const PROGRAM_ROOM_AIM: i64 = 40 * MS;
const PROGRAM_ROOM_DEEPEST: i64 = 3000 * MS;
const PROGRAM_ROOM_STILL: i64 = 80 * MS;
const PROGRAM_WATCH_BATCHES: u32 = 100;
const PROGRAM_SOUNDING: f32 = 1e-3;
const PROGRAM_LEVEL_KEEP: f32 = 0.995;
const FRAMES_PER_SECOND: u32 = SAMPLE_RATE / FRAME_SIZE as u32;
const QUIET_RENDER: f32 = 1e-5;
const HEARD_NEAR: f32 = 1e-4;
const SWALLOWED: f32 = 1e-3;
const PLAYED_KEEP: usize = 8 * FRAME_SIZE;

#[derive(Debug, Default, Clone, PartialEq)]
struct Watchdog {
    quiet_render: u32,
    swallowed: u32,
}

impl Watchdog {
    fn heard_render(&mut self, power: f32) {
        self.quiet_render = if power < QUIET_RENDER { self.quiet_render.saturating_add(1) } else { 0 };
    }

    fn stuck_after(&mut self, near_power: f32, out_power: f32) -> bool {
        let silent_room = self.quiet_render >= FRAMES_PER_SECOND;
        self.swallowed = if silent_room && near_power > HEARD_NEAR && out_power < near_power * SWALLOWED { self.swallowed + 1 } else { 0 };
        self.swallowed >= FRAMES_PER_SECOND
    }
}

pub(crate) fn power(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32
}

fn sounding(samples: &[f32]) -> bool {
    samples.iter().any(|s| s.abs() > PROGRAM_SOUNDING)
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ProgramCount {
    pub pieces: u64,
    pub sounding: u64,
    pub late: u64,
    pub placed: u32,
    pub read: u64,
    pub ahead: i64,
    pub depth: i64,
    pub mic_power: f32,
    pub sent_power: f32,
    pub room: bool,
    pub found: i64,
    pub moved: i64,
    pub dialogue: u64,
    pub dropped: u64,
}

#[derive(Default)]
struct ProgramLine {
    queue: VecDeque<f32>,
    front: i64,
    depth: i64,
    placed: bool,
    deepest: i64,
    batches: u32,
    count: ProgramCount,
    sounding_now: bool,
    room: bool,
    guessed: bool,
    moved: i64,
    finder: DelayFinder,
    played_out: VecDeque<f32>,
}

impl ProgramLine {
    fn place(&mut self, newest: i64) {
        self.queue.clear();
        self.front = newest - self.depth;
        self.placed = true;
        self.deepest = 0;
        self.batches = 0;
        self.count.placed += 1;
        self.finder.forget();
    }

    fn shift(&mut self, by: i64) {
        if by > 0 {
            let dropped = (by as usize).min(self.queue.len());
            self.queue.drain(..dropped);
        } else {
            for _ in 0..-by {
                self.queue.push_front(0.0);
            }
        }
        self.front += by;
    }

    fn settle(&mut self, waiting: i64) {
        self.deepest = self.deepest.max(waiting);
        self.batches += 1;
        if self.batches < PROGRAM_WATCH_BATCHES {
            return;
        }
        let off = self.deepest - self.depth;
        if off.abs() > PROGRAM_SLACK {
            self.shift(off);
        }
        self.deepest = 0;
        self.batches = 0;
    }

    fn push(&mut self, at: i64, lead: i64, samples: &[f32]) {
        let depth = (lead - PROGRAM_TRAVEL).max(PROGRAM_MIN_DEPTH) + self.moved;
        let newest = at + samples.len() as i64;
        if !self.placed || depth != self.depth || (newest - self.front - depth).abs() > PROGRAM_LOST {
            self.depth = depth;
            self.place(newest);
        }
        let end = self.front + self.queue.len() as i64;
        for _ in end..at {
            self.queue.push_back(0.0);
        }
        let known = (end - at).clamp(0, samples.len() as i64) as usize;
        self.queue.extend(samples[known..].iter().map(|s| playable(*s)));
        self.note_piece(samples, known, newest - self.front);
        self.settle(newest - self.front);
    }

    fn note_piece(&mut self, samples: &[f32], known: usize, ahead: i64) {
        self.count.pieces += 1;
        self.count.sounding += u64::from(sounding(samples));
        self.count.late += u64::from(known > 0);
        self.count.ahead = ahead;
        self.count.depth = self.depth;
    }

    fn set_room(&mut self, room: bool) {
        if self.room != room {
            self.room = room;
            self.guessed = false;
            self.moved = 0;
            self.finder.forget();
            self.count.room = room;
            self.count.found = 0;
            self.count.moved = 0;
        }
    }

    fn guess_room(&mut self, ahead: i64) {
        if !self.room || self.guessed {
            return;
        }
        self.guessed = true;
        let ceiling = PROGRAM_ROOM_DEEPEST - (self.depth - self.moved);
        self.move_by((ahead - PROGRAM_ROOM_AIM).clamp(0, ceiling) - self.moved);
    }

    fn move_by(&mut self, by: i64) {
        if by == 0 {
            return;
        }
        self.moved += by;
        if self.placed {
            self.depth += by;
            self.shift(-by);
        }
        self.deepest = 0;
        self.batches = 0;
        self.count.moved = self.moved;
    }

    fn played(&mut self, at: i64, movie: &[f32]) {
        if self.room {
            self.finder.movie(at, movie);
            self.played_out.extend(movie.iter().copied());
            let extra = self.played_out.len().saturating_sub(PLAYED_KEEP);
            self.played_out.drain(..extra);
        }
    }

    fn take_played(&mut self) -> Vec<f32> {
        self.played_out.drain(..).collect()
    }

    fn heard_mic(&mut self, mic: &[f32]) {
        if !self.room || !self.placed {
            return;
        }
        let Some(found) = self.finder.mic(self.count.read as i64, mic) else { return };
        self.count.found = found;
        let floor = PROGRAM_MIN_DEPTH - (self.depth - self.moved);
        let ceiling = PROGRAM_ROOM_DEEPEST - (self.depth - self.moved);
        let moved = (self.moved + found - PROGRAM_ROOM_AIM).clamp(floor, ceiling);
        if (moved - self.moved).abs() > PROGRAM_ROOM_STILL {
            self.move_by(moved - self.moved);
        }
        self.finder.forget();
    }

    fn pop(&mut self) -> f32 {
        self.front += 1;
        self.count.read += 1;
        self.queue.pop_front().unwrap_or(0.0)
    }

    fn heard(&mut self, mic_power: f32, sent_power: f32) {
        if !self.sounding_now || !mic_power.is_finite() || !sent_power.is_finite() {
            return;
        }
        let fresh = 1.0 - PROGRAM_LEVEL_KEEP;
        self.count.mic_power = self.count.mic_power * PROGRAM_LEVEL_KEEP + mic_power * fresh;
        self.count.sent_power = self.count.sent_power * PROGRAM_LEVEL_KEEP + sent_power * fresh;
    }
}

#[derive(Clone, Default)]
pub struct ProgramFeed {
    line: Arc<Mutex<ProgramLine>>,
}

impl ProgramFeed {
    pub fn push(&self, at: i64, lead: i64, samples: &[f32]) {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).push(at, lead, samples);
    }

    pub fn clear(&self) {
        *self.line.lock().unwrap_or_else(|e| e.into_inner()) = ProgramLine::default();
    }

    pub fn queued(&self) -> usize {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).queue.len()
    }

    pub fn set_room(&self, room: bool) {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).set_room(room);
    }

    pub fn guess_room(&self, ahead: i64) {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).guess_room(ahead);
    }

    pub fn hear_mic(&self, mic: &[f32]) {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).heard_mic(mic);
    }

    pub fn count(&self) -> ProgramCount {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).count
    }

    pub(crate) fn in_room(&self) -> bool {
        let line = self.line.lock().unwrap_or_else(|e| e.into_inner());
        line.room && line.placed
    }

    pub(crate) fn note_gate(&self, gate: crate::dialogue_gate::GateCount) {
        let mut line = self.line.lock().unwrap_or_else(|e| e.into_inner());
        line.count.dialogue = gate.dialogue;
        line.count.dropped = gate.dropped;
    }

    pub(crate) fn take_played(&self) -> Vec<f32> {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).take_played()
    }

    fn heard(&self, mic_power: f32, sent_power: f32) {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).heard(mic_power, sent_power);
    }

    fn mixed_with(&self, pcm: &[i16]) -> Vec<i16> {
        let mut line = self.line.lock().unwrap_or_else(|e| e.into_inner());
        if !line.placed {
            return pcm.to_vec();
        }
        let at = line.count.read as i64;
        let movie: Vec<f32> = pcm.iter().map(|_| line.pop()).collect();
        line.sounding_now = sounding(&movie);
        line.played(at, &movie);
        pcm.iter()
            .zip(movie)
            .map(|(voice, movie)| {
                let sum = f32::from(*voice) + movie * I16_SCALE;
                sum.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
            })
            .collect()
    }
}

#[derive(Clone)]
pub struct FarEndSink {
    tx: SyncSender<Vec<i16>>,
    program: ProgramFeed,
}

impl FarEndSink {
    pub fn push(&self, pcm: &[i16]) -> bool {
        match self.tx.try_send(self.program.mixed_with(pcm)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
        }
    }
}

pub struct FarEndInbox {
    tx: SyncSender<Vec<i16>>,
    rx: Receiver<Vec<i16>>,
    program: ProgramFeed,
}

impl Default for FarEndInbox {
    fn default() -> Self {
        Self::new()
    }
}

impl FarEndInbox {
    pub fn new() -> Self {
        let (tx, rx) = sync_channel(SINK_CAPACITY);
        Self { tx, rx, program: ProgramFeed::default() }
    }

    pub fn sink(&self) -> FarEndSink {
        FarEndSink {
            tx: self.tx.clone(),
            program: self.program.clone(),
        }
    }

    pub fn program(&self) -> ProgramFeed {
        self.program.clone()
    }

    pub fn drain_into(&self, canceller: &mut EchoCanceller) {
        while let Ok(pcm) = self.rx.try_recv() {
            canceller.push_far_end(&pcm);
        }
    }

    pub fn discard(&self) {
        while self.rx.try_recv().is_ok() {}
    }

    pub fn heard(&self, mic_power: f32, sent_power: f32) {
        self.program.heard(mic_power, sent_power);
    }

    pub fn hear_mic(&self, mic: &[f32]) {
        self.program.hear_mic(mic);
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    frames: u32,
    far_frames: u32,
    far: f64,
    near: f64,
    out: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EchoReport {
    pub frames: u32,
    pub far_frames: u32,
    pub far_db: f64,
    pub mic_db: f64,
    pub out_db: f64,
    pub delay_ms: Option<i32>,
    pub erl_db: Option<f64>,
    pub erle_db: Option<f64>,
    pub divergent: Option<f64>,
    pub restarts: u32,
}

fn mean_db(sum: f64, frames: u32) -> f64 {
    10.0 * (sum / f64::from(frames.max(1))).max(1e-12).log10()
}

fn shown<T: std::fmt::Display>(value: Option<T>, unit: &str) -> String {
    value.map_or_else(|| "unknown".into(), |v| format!("{v:.1}{unit}"))
}

impl std::fmt::Display for EchoReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "mic {:.1} dB, sent on {:.1} dB, far end {:.1} dB, {} far-end frames for {} mic frames, delay {}, ERL {}, ERLE {}, filter divergent {}, restarts {}",
            self.mic_db,
            self.out_db,
            self.far_db,
            self.far_frames,
            self.frames,
            shown(self.delay_ms, " ms"),
            shown(self.erl_db, " dB"),
            shown(self.erle_db, " dB"),
            shown(self.divergent, ""),
            self.restarts
        )
    }
}

pub struct EchoCanceller {
    apm: AudioProcessing,
    far: Vec<f32>,
    played: Vec<f32>,
    near: Vec<f32>,
    watchdog: Watchdog,
    restarts: u32,
    tally: Tally,
}

impl Default for EchoCanceller {
    fn default() -> Self {
        Self::new()
    }
}

fn canceller() -> AudioProcessing {
    let mono = StreamConfig::new(SAMPLE_RATE, 1);
    AudioProcessing::builder()
        .config(Config {
            echo_canceller: Some(EchoSettings { transparent_mode: sonora::config::TransparentModeType::Hmm, ..EchoSettings::default() }),
            pipeline: crate::full_band_pipeline(),
            ..Default::default()
        })
        .capture_config(mono)
        .render_config(mono)
        .build()
}

impl EchoCanceller {
    pub fn new() -> Self {
        Self {
            apm: canceller(),
            far: vec![0.0; FRAME_SIZE],
            played: vec![0.0; FRAME_SIZE],
            near: vec![0.0; FRAME_SIZE],
            watchdog: Watchdog::default(),
            restarts: 0,
            tally: Tally::default(),
        }
    }

    pub fn report(&mut self) -> EchoReport {
        let tally = std::mem::take(&mut self.tally);
        let stats = self.apm.statistics();
        EchoReport {
            frames: tally.frames,
            far_frames: tally.far_frames,
            far_db: mean_db(tally.far, tally.far_frames),
            mic_db: mean_db(tally.near, tally.frames),
            out_db: mean_db(tally.out, tally.frames),
            delay_ms: stats.delay_median_ms,
            erl_db: stats.echo_return_loss,
            erle_db: stats.echo_return_loss_enhancement,
            divergent: stats.divergent_filter_fraction,
            restarts: self.restarts,
        }
    }

    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    fn restart(&mut self) {
        self.apm = canceller();
        self.watchdog = Watchdog::default();
        self.restarts = self.restarts.saturating_add(1);
    }

    pub fn push_far_end(&mut self, pcm: &[i16]) {
        if pcm.len() != FRAME_SIZE {
            return;
        }
        for (dst, src) in self.far.iter_mut().zip(pcm) {
            *dst = f32::from(*src) / I16_SCALE;
        }
        let far_power = power(&self.far);
        self.watchdog.heard_render(far_power);
        self.tally.far_frames += 1;
        self.tally.far += f64::from(far_power);
        let _ = self
            .apm
            .process_render_f32(&[&self.far], &mut [&mut self.played]);
    }

    pub fn process(&mut self, near: &[f32], out: &mut [f32]) {
        for (dst, src) in self.near.iter_mut().zip(near) {
            *dst = playable(*src);
        }
        let failed = self.apm.process_capture_f32(&[&self.near], &mut [&mut *out]).is_err();
        let broken = !failed && out.iter().any(|s| !s.is_finite());
        if failed || broken {
            out.copy_from_slice(&self.near);
        }
        if broken || self.watchdog.stuck_after(power(&self.near), power(out)) {
            out.copy_from_slice(&self.near);
            self.restart();
        }
        for s in out.iter_mut() {
            *s = playable(*s);
        }
        self.tally.frames += 1;
        self.tally.near += f64::from(power(&self.near));
        self.tally.out += f64::from(power(out));
    }
}

fn playable(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAD: i64 = 80 * MS;
    const STREAM_LEAD: i64 = 160 * MS;
    const STREAM_EARLY: i64 = 80 * MS;
    const BATCH: usize = 960;

    fn marked(at: i64, len: usize) -> Vec<f32> {
        (0..len as i64).map(|i| ((at + i) % 1000 + 1) as f32 / 2000.0).collect()
    }

    fn heard(line: &mut ProgramLine, count: usize) -> Vec<(i64, f32)> {
        (0..count).map(|_| (line.front, line.pop())).collect()
    }

    fn on_the_mark(heard: &[(i64, f32)]) -> bool {
        heard.iter().all(|(at, sample)| *sample == 0.0 || *sample == marked(*at, 1)[0])
    }

    #[test]
    fn the_copy_of_the_movie_is_read_a_fixed_time_after_it_was_tapped() {
        let mut line = ProgramLine::default();
        line.push(0, LEAD, &marked(0, BATCH));
        assert_eq!(line.front, BATCH as i64 - (LEAD - PROGRAM_TRAVEL));
        let mut all = Vec::new();
        for batch in 1..50 {
            all.extend(heard(&mut line, BATCH));
            line.push(batch * BATCH as i64, LEAD, &marked(batch * BATCH as i64, BATCH));
        }
        assert!(on_the_mark(&all));
        let silent = all.iter().filter(|(at, sample)| *at >= 0 && *sample == 0.0).count();
        assert_eq!(silent, 0, "every tapped sample is read at its own place");
    }

    #[test]
    fn a_late_piece_is_dropped_instead_of_pushing_the_rest_of_the_movie_back() {
        let mut line = ProgramLine::default();
        line.push(0, LEAD, &marked(0, BATCH));
        let mut all = heard(&mut line, 6 * BATCH);
        line.push(BATCH as i64, LEAD, &marked(BATCH as i64, BATCH));
        line.push(7 * BATCH as i64, LEAD, &marked(7 * BATCH as i64, BATCH));
        line.push(6 * BATCH as i64, LEAD, &marked(6 * BATCH as i64, BATCH));
        all.extend(heard(&mut line, 4 * BATCH));
        assert!(on_the_mark(&all), "what is read still sits at its own place");
        let read = |at: i64| all.iter().find(|(place, _)| *place == at).map(|(_, sample)| *sample);
        assert_eq!(read(BATCH as i64 + 5), Some(0.0), "the piece that came too late stays silent");
        assert_eq!(read(6 * BATCH as i64 + 5), Some(0.0), "and so does one that arrives out of order");
        assert_eq!(read(7 * BATCH as i64 + 5), Some(marked(7 * BATCH as i64 + 5, 1)[0]));
    }

    #[test]
    fn the_copy_is_moved_back_into_place_when_it_keeps_arriving_early_or_the_movie_restarts() {
        let mut line = ProgramLine::default();
        line.push(0, LEAD, &marked(0, BATCH));
        let early = 30 * MS;
        let mut at = BATCH as i64;
        for _ in 0..2 * PROGRAM_WATCH_BATCHES {
            heard(&mut line, BATCH);
            line.push(at + early, LEAD, &marked(at + early, BATCH));
            at += BATCH as i64;
        }
        let waiting = at + early - line.front;
        assert!((waiting - (LEAD - PROGRAM_TRAVEL)).abs() <= BATCH as i64, "it waits {waiting} samples");
        line.push(0, LEAD, &marked(0, BATCH));
        assert_eq!(line.front, BATCH as i64 - (LEAD - PROGRAM_TRAVEL));
    }

    #[test]
    fn the_copy_is_counted_so_a_report_can_say_what_reached_the_echo_remover() {
        let mut line = ProgramLine::default();
        line.push(0, LEAD, &vec![0.0; BATCH]);
        line.push(BATCH as i64, LEAD, &vec![0.5; BATCH]);
        heard(&mut line, 5 * BATCH);
        line.push(2 * BATCH as i64, LEAD, &vec![0.5; BATCH]);
        let count = line.count;
        assert_eq!((count.pieces, count.sounding, count.late, count.placed), (3, 2, 1, 1));
        assert_eq!(count.read, 5 * BATCH as u64);
        assert_eq!(count.depth, LEAD - PROGRAM_TRAVEL);
        assert!(count.ahead < 0, "the last piece came after its place was read");
    }

    #[test]
    fn the_mic_is_only_measured_while_the_movie_sounds() {
        let feed = ProgramFeed::default();
        feed.heard(0.25, 0.25);
        assert_eq!(feed.count().mic_power, 0.0);
        feed.push(0, LEAD, &vec![0.5; 4 * BATCH]);
        for _ in 0..3 {
            feed.mixed_with(&[0; FRAME_SIZE]);
        }
        for _ in 0..2000 {
            feed.heard(0.25, 0.0025);
        }
        let count = feed.count();
        assert!((count.mic_power - 0.25).abs() < 0.01 && (count.sent_power - 0.0025).abs() < 0.0001);
        for _ in 0..40 {
            feed.mixed_with(&[0; FRAME_SIZE]);
        }
        feed.heard(1.0, 1.0);
        assert_eq!(feed.count(), ProgramCount { read: count.read + 40 * FRAME_SIZE as u64, ..count });
    }

    #[test]
    fn the_movie_rides_along_with_what_the_speakers_play_and_loud_sums_stay_in_range() {
        let inbox = FarEndInbox::new();
        let sink = inbox.sink();
        assert!(sink.push(&vec![1000; FRAME_SIZE]));
        assert_eq!(inbox.rx.try_recv().unwrap(), vec![1000; FRAME_SIZE]);
        let depth = (LEAD - PROGRAM_TRAVEL) as usize;
        inbox.program().push(0, LEAD, &vec![0.25; depth + 10]);
        assert_eq!(inbox.program().queued(), depth);
        assert!(sink.push(&vec![1000; FRAME_SIZE]));
        assert!(inbox.rx.try_recv().unwrap().iter().all(|s| *s == 1000 + 8192));
        inbox.program().clear();
        inbox.program().push(0, PROGRAM_TRAVEL, &[0.5; 3 * FRAME_SIZE]);
        inbox.program().push(3 * FRAME_SIZE as i64, PROGRAM_TRAVEL, &[1.0, -1.0, f32::NAN, 0.0]);
        let feed = inbox.program();
        feed.mixed_with(&vec![0; 3 * FRAME_SIZE - PROGRAM_MIN_DEPTH as usize + 4]);
        assert_eq!(feed.mixed_with(&[i16::MAX, i16::MIN, 5, 7]), vec![i16::MAX, i16::MIN, 5, 7]);
        feed.clear();
        assert_eq!(feed.mixed_with(&[3]), vec![3]);
    }

    #[test]
    fn a_canceller_that_swallows_speech_in_a_silent_room_is_restarted() {
        let mut dog = Watchdog::default();
        for _ in 0..FRAMES_PER_SECOND {
            dog.heard_render(0.0);
        }
        for _ in 1..FRAMES_PER_SECOND {
            assert!(!dog.stuck_after(0.01, 0.0));
        }
        assert!(dog.stuck_after(0.01, 0.0));
    }

    #[test]
    fn the_watchdog_leaves_real_echo_and_quiet_rooms_alone() {
        let mut dog = Watchdog::default();
        for _ in 0..FRAMES_PER_SECOND * 3 {
            dog.heard_render(0.05);
            assert!(!dog.stuck_after(0.01, 0.0));
        }
        for _ in 0..FRAMES_PER_SECOND * 3 {
            dog.heard_render(0.0);
            assert!(!dog.stuck_after(1e-6, 0.0));
            assert!(!dog.stuck_after(0.01, 0.005));
        }
    }

    #[test]
    fn a_working_canceller_never_restarts_while_someone_talks_in_a_quiet_room() {
        let mut canceller = EchoCanceller::new();
        let mut out = vec![0.0f32; FRAME_SIZE];
        for frame in 0..FRAMES_PER_SECOND as usize * 4 {
            canceller.push_far_end(&[0; FRAME_SIZE]);
            let near: Vec<f32> = (0..FRAME_SIZE).map(|i| my_voice(frame * FRAME_SIZE + i)).collect();
            canceller.process(&near, &mut out);
        }
        assert_eq!(canceller.restarts(), 0);
    }

    fn loudness(samples: &[f32]) -> f32 {
        super::power(samples).sqrt()
    }

    #[test]
    fn speech_comes_back_soon_after_the_movie_stops_reaching_the_mic() {
        let seconds = FRAMES_PER_SECOND as usize;
        let mut canceller = EchoCanceller::new();
        let mut noise = Lcg(7);
        let mut smooth = 0.0f32;
        let mut played = std::collections::VecDeque::new();
        let mut out = vec![0.0f32; FRAME_SIZE];
        let mut heard = Vec::new();
        for frame in 0..seconds * 45 {
            let movie: Vec<f32> = (0..FRAME_SIZE)
                .map(|_| {
                    smooth = 0.9 * smooth + 0.1 * noise.next();
                    smooth
                })
                .collect();
            let reference: Vec<i16> = movie.iter().map(|s| (s * I16_SCALE) as i16).collect();
            canceller.push_far_end(&reference);
            played.push_back(movie);
            let echo = if played.len() > 8 { played.pop_front().unwrap_or_default() } else { vec![0.0; FRAME_SIZE] };
            let bleeding = frame < seconds * 30;
            let near: Vec<f32> = (0..FRAME_SIZE)
                .map(|i| {
                    let speech = if bleeding { 0.0 } else { my_voice(frame * FRAME_SIZE + i) };
                    speech + if bleeding { 0.5 * echo[i] } else { 0.0 }
                })
                .collect();
            canceller.process(&near, &mut out);
            if frame >= seconds * 40 {
                heard.push((loudness(&near), loudness(&out)));
            }
        }
        let near: f32 = heard.iter().map(|(n, _)| n).sum();
        let kept: f32 = heard.iter().map(|(_, o)| o).sum();
        assert!(kept > near * 0.25, "speech kept {kept} of {near}");
    }

    #[test]
    fn a_canceller_report_says_how_much_of_the_far_end_it_took_out_of_the_mic() {
        let seconds = FRAMES_PER_SECOND as usize;
        let mut canceller = EchoCanceller::new();
        let mut noise = Lcg(11);
        let mut played = std::collections::VecDeque::new();
        let mut out = vec![0.0f32; FRAME_SIZE];
        for _ in 0..seconds * 6 {
            let voice: Vec<f32> = (0..FRAME_SIZE).map(|_| 0.2 * noise.next()).collect();
            canceller.push_far_end(&voice.iter().map(|s| (s * I16_SCALE) as i16).collect::<Vec<_>>());
            played.push_back(voice);
            let echo = if played.len() > 3 { played.pop_front().unwrap_or_default() } else { vec![0.0; FRAME_SIZE] };
            let near: Vec<f32> = echo.iter().map(|s| 0.3 * s).collect();
            canceller.process(&near, &mut out);
        }
        let report = canceller.report();
        assert_eq!((report.frames, report.far_frames), (seconds as u32 * 6, seconds as u32 * 6));
        assert!(report.out_db < report.mic_db - 10.0, "{report}");
        assert!(report.far_db > report.mic_db, "{report}");
        let empty = canceller.report();
        assert_eq!((empty.frames, empty.far_frames), (0, 0));
        assert!(empty.to_string().contains("0 far-end frames for 0 mic frames"), "{empty}");
    }

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        }
    }

    fn voice(n: usize, pitch: f64, syllables_per_second: f64) -> f32 {
        let t = n as f64 / f64::from(SAMPLE_RATE);
        let pitch = pitch + 25.0 * (2.0 * std::f64::consts::PI * 2.3 * t).sin();
        let phase = 2.0 * std::f64::consts::PI * pitch * t;
        let envelope = (0.5 + 0.5 * (2.0 * std::f64::consts::PI * syllables_per_second * t).sin()).powi(2);
        let harmonics: f64 = (1..=8).map(|h| (h as f64 * phase).sin() / h as f64).sum();
        (0.2 * envelope * harmonics) as f32
    }

    fn their_voice(n: usize) -> f32 {
        voice(n, 120.0, 0.23)
    }

    fn my_voice(n: usize) -> f32 {
        voice(n, 210.0, 0.11)
    }

    struct Room {
        played: Vec<f32>,
        delay: f64,
        clock_drift: f64,
        loudness: f32,
        floor: Lcg,
    }

    impl Room {
        fn speakers() -> Self {
            Self {
                played: Vec::new(),
                delay: 4800.0,
                clock_drift: 0.0,
                loudness: 0.5,
                floor: Lcg(99),
            }
        }

        fn echo_at(&self, n: usize) -> f32 {
            let pos = n as f64 * (1.0 + self.clock_drift) - self.delay;
            if pos < 0.0 {
                return 0.0;
            }
            let at = |k: usize| self.played.get(k).copied().unwrap_or(0.0);
            let k = pos as usize;
            let frac = (pos - k as f64) as f32;
            let direct = at(k) + (at(k + 1) - at(k)) * frac;
            self.loudness * (direct + 0.4 * at(k.saturating_sub(300)))
        }

        fn mic(&mut self, frame: usize, me: impl Fn(usize) -> f32) -> Vec<f32> {
            (0..FRAME_SIZE)
                .map(|i| {
                    let n = frame * FRAME_SIZE + i;
                    self.echo_at(n) + 0.001 * self.floor.next() + me(n)
                })
                .collect()
        }

        fn play(&mut self, far: &[i16]) {
            self.played.extend(far.iter().map(|s| f32::from(*s) / I16_SCALE));
        }
    }

    fn power(samples: &[f32]) -> f64 {
        samples.iter().map(|s| f64::from(s * s)).sum()
    }

    fn db(ratio: f64) -> f64 {
        10.0 * ratio.max(1e-12).log10()
    }

    fn far_frame(frame: usize) -> Vec<i16> {
        (0..FRAME_SIZE)
            .map(|i| (their_voice(frame * FRAME_SIZE + i) * 32767.0) as i16)
            .collect()
    }

    fn removed_db(
        room: &mut Room,
        aec: &mut EchoCanceller,
        frames: std::ops::Range<usize>,
        me: impl Fn(usize) -> f32 + Copy,
        burst: usize,
    ) -> f64 {
        let mut echo = 0.0;
        let mut left = 0.0;
        let mut queued = Vec::new();
        for frame in frames {
            let far = far_frame(frame);
            room.play(&far);
            queued.push(far);
            if queued.len() >= burst {
                for far in queued.drain(..) {
                    aec.push_far_end(&far);
                }
            }
            let mic = room.mic(frame, me);
            let mut out = vec![0.0; FRAME_SIZE];
            aec.process(&mic, &mut out);
            echo += power(&mic);
            left += power(&out);
        }
        db(echo / left)
    }

    fn silent(_: usize) -> f32 {
        0.0
    }

    fn movie(n: i64) -> f32 {
        if n < 0 {
            return 0.0;
        }
        0.6 * voice(n as usize, 150.0, 0.9) + 0.4 * voice(n as usize + 7000, 330.0, 1.7)
    }

    struct Watching {
        feed: ProgramFeed,
        web_out: i64,
        app_out: i64,
        travel: fn(i64) -> i64,
        sent: i64,
        talking: bool,
        lead: i64,
        tv: i64,
        sound: fn(i64) -> f32,
    }

    impl Watching {
        fn on_a_phone_speaker(travel: fn(i64) -> i64) -> Self {
            Self { feed: ProgramFeed::default(), web_out: 30 * MS, app_out: 20 * MS, travel, sent: 0, talking: false, lead: LEAD, tv: 0, sound: movie }
        }

        fn with_a_copy_from_the_stream(travel: fn(i64) -> i64, line_up_off: i64) -> Self {
            Self { web_out: STREAM_EARLY + line_up_off, lead: STREAM_LEAD, ..Self::on_a_phone_speaker(travel) }
        }

        fn deliver(&mut self, now: i64) {
            while (self.sent + 1) * BATCH as i64 + (self.travel)(self.sent) <= now {
                let at = self.sent * BATCH as i64;
                let piece: Vec<f32> = (0..BATCH as i64).map(|i| (self.sound)(at + i)).collect();
                self.feed.push(at, self.lead, &piece);
                self.sent += 1;
            }
        }

        fn removed_db(&mut self, room: &mut Room, aec: &mut EchoCanceller, frames: std::ops::Range<usize>) -> f64 {
            let mut echo = 0.0;
            let mut left = 0.0;
            for frame in frames {
                let now = (frame * FRAME_SIZE) as i64;
                self.deliver(now);
                let voices = if self.talking { far_frame(frame) } else { vec![0; FRAME_SIZE] };
                aec.push_far_end(&self.feed.mixed_with(&voices));
                room.played.extend((0..FRAME_SIZE as i64).map(|i| {
                    let n = now + i;
                    let voice = if self.talking && n >= self.app_out { their_voice((n - self.app_out) as usize) } else { 0.0 };
                    voice + (self.sound)(n - self.lead - self.web_out - self.tv)
                }));
                let mic = room.mic(frame, silent);
                self.feed.hear_mic(&mic);
                let mut out = vec![0.0; FRAME_SIZE];
                aec.process(&mic, &mut out);
                echo += power(&mic);
                left += power(&out);
            }
            db(echo / left)
        }
    }

    fn mic_close_to_the_speaker() -> Room {
        let mut room = Room::speakers();
        room.delay = (20 * MS) as f64;
        room
    }

    fn steady(_: i64) -> i64 {
        5 * MS
    }

    fn bumpy(piece: i64) -> i64 {
        (5 + (piece * 37) % 45) * MS
    }

    #[test]
    fn the_movie_from_the_speaker_is_removed_when_its_copy_arrives_on_a_steady_road() {
        let mut room = mic_close_to_the_speaker();
        let mut aec = EchoCanceller::new();
        let mut watching = Watching::on_a_phone_speaker(steady);
        watching.removed_db(&mut room, &mut aec, 0..500);
        let removed = watching.removed_db(&mut room, &mut aec, 500..2500);
        assert!(removed > 30.0, "removed {removed:.1} dB");
    }

    #[test]
    fn the_movie_is_still_removed_when_its_copy_arrives_in_fits_and_starts() {
        let mut room = mic_close_to_the_speaker();
        let mut aec = EchoCanceller::new();
        let mut watching = Watching::on_a_phone_speaker(bumpy);
        watching.removed_db(&mut room, &mut aec, 0..500);
        let removed = watching.removed_db(&mut room, &mut aec, 500..2500);
        assert!(removed > 25.0, "removed {removed:.1} dB");
    }

    fn busy_phone(piece: i64) -> i64 {
        (5 + (piece * 37) % 110) * MS
    }

    fn android_tablet(piece: i64) -> i64 {
        (10 + (4 - piece % 5) * 20 + (piece * 53) % 60) * MS
    }

    fn removed_with_a_copy_from_the_stream(line_up_off: i64, talking: bool) -> f64 {
        removed_while_watching(Watching { talking, ..Watching::with_a_copy_from_the_stream(busy_phone, line_up_off) })
    }

    fn removed_while_watching(mut watching: Watching) -> f64 {
        let mut room = mic_close_to_the_speaker();
        let mut aec = EchoCanceller::new();
        watching.removed_db(&mut room, &mut aec, 0..500);
        watching.removed_db(&mut room, &mut aec, 500..2500)
    }

    #[test]
    fn on_an_android_tablet_only_the_copy_from_the_stream_outruns_its_late_and_clumped_delivery() {
        let from_the_player = removed_while_watching(Watching::on_a_phone_speaker(android_tablet));
        assert!(from_the_player < 15.0, "the player's copy removed {from_the_player:.1} dB");
        for speaker_later in [-50 * MS, 0, 120 * MS] {
            let removed = removed_while_watching(Watching::with_a_copy_from_the_stream(android_tablet, speaker_later));
            assert!(removed > 30.0, "the stream copy removed {removed:.1} dB with the speaker {} ms later", speaker_later / MS);
        }
        let removed = removed_while_watching(Watching { talking: true, ..Watching::with_a_copy_from_the_stream(android_tablet, 120 * MS) });
        assert!(removed > 20.0, "the stream copy removed {removed:.1} dB with voices on top");
    }

    #[test]
    fn the_movie_is_removed_with_a_copy_made_from_the_stream_even_when_its_line_up_is_a_little_off() {
        for line_up_off in [-50 * MS, -22 * MS, 0, 40 * MS] {
            let removed = removed_with_a_copy_from_the_stream(line_up_off, false);
            assert!(removed > 25.0, "removed {removed:.1} dB with the line-up off by {} ms", line_up_off / MS);
        }
        let removed = removed_with_a_copy_from_the_stream(0, true);
        assert!(removed > 20.0, "removed {removed:.1} dB with voices on top");
    }

    fn film(n: i64) -> f32 {
        if n < 0 {
            return 0.0;
        }
        let scene = n / (17 * FRAME_SIZE as i64);
        let mut pick = Lcg(scene as u64 * 2654435761 + 1);
        let loud = 0.15 + 0.85 * (pick.next() + 1.0) / 2.0;
        loud * movie(n)
    }

    fn removed_with_the_tv_as_the_screen(tv: i64, room: bool) -> (f64, i64) {
        removed_with_the_tv_and_voices(tv, room, false)
    }

    fn removed_with_the_tv_and_voices(tv: i64, room: bool, talking: bool) -> (f64, i64) {
        let mut speakers = mic_close_to_the_speaker();
        let mut aec = EchoCanceller::new();
        let mut watching = Watching { tv, talking, sound: film, ..Watching::on_a_phone_speaker(steady) };
        watching.feed.set_room(room);
        watching.removed_db(&mut speakers, &mut aec, 0..2000);
        let removed = watching.removed_db(&mut speakers, &mut aec, 2000..4000);
        (removed, watching.feed.count().moved)
    }

    #[test]
    fn the_movie_from_the_tv_is_removed_once_the_delay_of_the_tv_is_found() {
        for tv in [300 * MS, 900 * MS, 1600 * MS] {
            let (removed, moved) = removed_with_the_tv_as_the_screen(tv, true);
            assert!((moved - tv).abs() <= 80 * MS, "moved {} ms for a TV {} ms behind", moved / MS, tv / MS);
            assert!(removed > 20.0, "removed {removed:.1} dB with the TV {} ms behind", tv / MS);
        }
    }

    #[test]
    fn the_movie_from_the_tv_and_voices_from_the_phone_are_removed_together() {
        let (removed, moved) = removed_with_the_tv_and_voices(900 * MS, true, true);
        assert!((moved - 900 * MS).abs() <= 80 * MS, "moved {} ms", moved / MS);
        assert!(removed > 15.0, "removed {removed:.1} dB");
    }

    #[test]
    fn without_finding_the_delay_the_movie_from_the_tv_stays_in_the_mic() {
        let (removed, moved) = removed_with_the_tv_as_the_screen(900 * MS, false);
        assert_eq!(moved, 0);
        assert!(removed < 10.0, "removed {removed:.1} dB");
    }

    #[test]
    fn the_movie_and_the_voices_are_removed_together() {
        let mut room = mic_close_to_the_speaker();
        let mut aec = EchoCanceller::new();
        let mut watching = Watching::on_a_phone_speaker(bumpy);
        watching.talking = true;
        watching.removed_db(&mut room, &mut aec, 0..500);
        let removed = watching.removed_db(&mut room, &mut aec, 500..2500);
        assert!(removed > 25.0, "removed {removed:.1} dB");
    }

    #[test]
    fn echo_from_speakers_is_removed() {
        let mut room = Room::speakers();
        let mut aec = EchoCanceller::new();
        removed_db(&mut room, &mut aec, 0..500, silent, 1);
        let removed = removed_db(&mut room, &mut aec, 500..1500, silent, 1);
        assert!(removed > 30.0, "removed {removed:.1} dB");
    }

    #[test]
    fn echo_is_still_removed_when_the_speaker_and_mic_clocks_drift() {
        let mut room = Room::speakers();
        room.clock_drift = 0.0003;
        let mut aec = EchoCanceller::new();
        removed_db(&mut room, &mut aec, 0..1000, silent, 2);
        let removed = removed_db(&mut room, &mut aec, 1000..6000, silent, 2);
        assert!(removed > 25.0, "removed {removed:.1} dB");
    }

    #[test]
    fn echo_is_removed_again_soon_after_the_delay_changes() {
        let mut room = Room::speakers();
        let mut aec = EchoCanceller::new();
        removed_db(&mut room, &mut aec, 0..1000, silent, 3);
        room.delay = 7200.0;
        removed_db(&mut room, &mut aec, 1000..1300, silent, 3);
        let removed = removed_db(&mut room, &mut aec, 1300..2300, silent, 3);
        assert!(removed > 30.0, "removed {removed:.1} dB");
    }

    #[test]
    fn a_muted_mic_sends_nothing_of_the_other_person_back() {
        let mut room = Room::speakers();
        let mut aec = EchoCanceller::new();
        removed_db(&mut room, &mut aec, 0..1000, my_voice, 1);
        let mut sent = 0.0;
        for frame in 1000..1100 {
            let far = far_frame(frame);
            room.play(&far);
            aec.push_far_end(&far);
            let mut out = vec![0.0; FRAME_SIZE];
            aec.process(&[0.0; FRAME_SIZE], &mut out);
            sent += power(&out);
        }
        let played = power(&room.played[1000 * FRAME_SIZE..]);
        let below = db(played / sent);
        assert!(below > 50.0, "a muted mic sends something only {below:.1} dB below the other voice");
    }

    #[test]
    fn my_voice_gets_through_while_the_other_person_talks() {
        let mut room = Room::speakers();
        let mut aec = EchoCanceller::new();
        removed_db(&mut room, &mut aec, 0..500, silent, 1);
        let mut mine = 0.0;
        let mut sent = 0.0;
        for frame in 500..1500 {
            let far = far_frame(frame);
            room.play(&far);
            aec.push_far_end(&far);
            let mic = room.mic(frame, my_voice);
            let mut out = vec![0.0; FRAME_SIZE];
            aec.process(&mic, &mut out);
            mine += (0..FRAME_SIZE)
                .map(|i| f64::from(my_voice(frame * FRAME_SIZE + i).powi(2)))
                .sum::<f64>();
            sent += power(&out);
        }
        let kept = db(sent / mine);
        assert!(kept > -6.0, "my voice lost {:.1} dB", -kept);
    }

    #[test]
    fn a_headset_with_no_echo_is_left_alone() {
        let mut room = Room::speakers();
        room.loudness = 0.0;
        let mut aec = EchoCanceller::new();
        let mut mine = 0.0;
        let mut sent = 0.0;
        for frame in 0..1000 {
            aec.push_far_end(&far_frame(frame));
            let mic = room.mic(frame, my_voice);
            let mut out = vec![0.0; FRAME_SIZE];
            aec.process(&mic, &mut out);
            if frame >= 200 {
                mine += power(&mic);
                sent += power(&out);
            }
        }
        let kept = db(sent / mine);
        assert!(kept > -3.0, "my voice lost {:.1} dB", -kept);
    }

    #[test]
    fn the_top_of_the_voice_band_is_kept() {
        let mut aec = EchoCanceller::new();
        let air = |n: usize| 0.05 * (std::f64::consts::TAU * 18_000.0 * n as f64 / f64::from(SAMPLE_RATE)).sin() as f32;
        let mut kept = 0.0;
        let mut sent = 0.0;
        for frame in 0..600 {
            let mic: Vec<f32> = (0..FRAME_SIZE).map(|i| air(frame * FRAME_SIZE + i) + my_voice(frame * FRAME_SIZE + i)).collect();
            let mut out = vec![0.0; FRAME_SIZE];
            aec.process(&mic, &mut out);
            if frame >= 300 {
                let at_18k = |s: &[f32]| {
                    let (re, im) = s.iter().enumerate().fold((0.0f64, 0.0f64), |(re, im), (i, v)| {
                        let w = std::f64::consts::TAU * 18_000.0 * i as f64 / f64::from(SAMPLE_RATE);
                        (re + f64::from(*v) * w.cos(), im + f64::from(*v) * w.sin())
                    });
                    re * re + im * im
                };
                kept += at_18k(&mic);
                sent += at_18k(&out);
            }
        }
        let lost = -db(sent / kept);
        assert!(lost < 3.0, "lost {lost:.1} dB at 18 kHz");
    }

    #[test]
    fn broken_samples_never_reach_the_output() {
        let mut aec = EchoCanceller::new();
        let mut near = vec![0.1f32; FRAME_SIZE];
        near[7] = f32::NAN;
        near[8] = f32::INFINITY;
        let mut out = vec![0.0; FRAME_SIZE];
        for _ in 0..5 {
            aec.push_far_end(&[1000; FRAME_SIZE]);
            aec.process(&near, &mut out);
            assert!(out.iter().all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
        }
    }

    #[test]
    fn the_sink_drops_frames_instead_of_growing_without_bound() {
        let inbox = FarEndInbox::new();
        let sink = inbox.sink();
        let frame = vec![0i16; FRAME_SIZE];
        for _ in 0..SINK_CAPACITY {
            assert!(sink.push(&frame));
        }
        assert!(!sink.push(&frame));
        inbox.discard();
        assert!(sink.push(&frame));
    }
}
