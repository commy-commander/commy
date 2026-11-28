use crate::{FRAME_SIZE, SAMPLE_RATE};
use sonora::config::EchoCanceller as EchoSettings;
use sonora::{AudioProcessing, Config, StreamConfig};
use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

const SINK_CAPACITY: usize = 64;
const I16_SCALE: f32 = 32768.0;
pub const PROGRAM_MAX_SAMPLES: usize = SAMPLE_RATE as usize / 4;
pub const PROGRAM_KEEP_SAMPLES: usize = SAMPLE_RATE as usize / 25;
const FRAMES_PER_SECOND: u32 = SAMPLE_RATE / FRAME_SIZE as u32;
const QUIET_RENDER: f32 = 1e-5;
const HEARD_NEAR: f32 = 1e-4;
const SWALLOWED: f32 = 1e-3;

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

fn power(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32
}

#[derive(Clone, Default)]
pub struct ProgramFeed {
    queue: Arc<Mutex<VecDeque<f32>>>,
}

impl ProgramFeed {
    pub fn push(&self, samples: &[f32]) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.extend(samples.iter().map(|s| playable(*s)));
        if queue.len() > PROGRAM_MAX_SAMPLES {
            let extra = queue.len() - PROGRAM_KEEP_SAMPLES;
            queue.drain(..extra);
        }
    }

    pub fn clear(&self) {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn queued(&self) -> usize {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    fn mixed_with(&self, pcm: &[i16]) -> Vec<i16> {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if queue.is_empty() {
            return pcm.to_vec();
        }
        pcm.iter()
            .map(|voice| {
                let program = queue.pop_front().unwrap_or(0.0);
                let sum = f32::from(*voice) + program * I16_SCALE;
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
}

pub struct EchoCanceller {
    apm: AudioProcessing,
    far: Vec<f32>,
    played: Vec<f32>,
    near: Vec<f32>,
    watchdog: Watchdog,
    restarts: u32,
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
        self.watchdog.heard_render(power(&self.far));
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

    #[test]
    fn the_movie_rides_along_with_what_the_speakers_play() {
        let inbox = FarEndInbox::new();
        let sink = inbox.sink();
        inbox.program().push(&vec![0.25; FRAME_SIZE + 10]);
        assert!(sink.push(&vec![1000; FRAME_SIZE]));
        assert!(sink.push(&vec![1000; FRAME_SIZE]));
        let first = inbox.rx.try_recv().unwrap();
        let second = inbox.rx.try_recv().unwrap();
        assert!(first.iter().all(|s| *s == 1000 + 8192));
        assert!(second[..10].iter().all(|s| *s == 1000 + 8192));
        assert!(second[10..].iter().all(|s| *s == 1000));
        assert_eq!(inbox.program().queued(), 0);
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
    fn a_movie_that_runs_ahead_is_trimmed_and_loud_sums_stay_in_range() {
        let feed = ProgramFeed::default();
        feed.push(&vec![0.1; PROGRAM_MAX_SAMPLES + 1]);
        assert_eq!(feed.queued(), PROGRAM_KEEP_SAMPLES);
        feed.clear();
        feed.push(&[1.0, -1.0, f32::NAN]);
        let mixed = feed.mixed_with(&[i16::MAX, i16::MIN, 5, 7]);
        assert_eq!(mixed, vec![i16::MAX, i16::MIN, 5, 7]);
        assert_eq!(feed.mixed_with(&[3]), vec![3]);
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
