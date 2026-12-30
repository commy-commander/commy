use thiserror::Error;

pub use noise::NoiseEngine;

pub const FRAME_SIZE: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
pub const SAMPLE_RATE: u32 = 48_000;

pub mod codec;
mod dialogue_gate;
pub mod echo;
mod room_delay;
pub mod filters;
pub mod level;
pub mod noise;
pub mod ogg;
pub mod speaking;
#[cfg(feature = "your-voice")]
pub mod your_voice;

#[derive(Debug, Error, PartialEq)]
pub enum AudioError {
    #[error("expected a frame of {FRAME_SIZE} samples, got {0}")]
    BadFrameSize(usize),
}

pub const SILENCE_DB: f32 = -100.0;

fn full_band_pipeline() -> sonora::config::Pipeline {
    sonora::config::Pipeline {
        maximum_internal_processing_rate: sonora::config::MaxProcessingRate::Rate48kHz,
        ..Default::default()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessedFrame {
    pub samples: Vec<f32>,
    pub voice_probability: f32,
    pub should_transmit: bool,
    pub input_level_db: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sensitivity {
    Automatic,
    Threshold(f32),
}

pub struct VoiceProcessor {
    denoiser: noise::NoiseSuppressor,
    noise_cancellation: bool,
    echo: Option<echo::EchoCanceller>,
    far_end: echo::FarEndInbox,
    dialogue_gate: dialogue_gate::DialogueGate,
    level: Option<level::LevelControl>,
    muted: bool,
    push_to_talk: bool,
    talk_key_down: bool,
    input_gain: f32,
    sensitivity: Sensitivity,
    last_level_db: f32,
    gate: VoiceGate,
    changer: filters::VoiceChanger,
    was_held: bool,
    tv_in_room: bool,
    #[cfg(feature = "your-voice")]
    your_voice: Option<your_voice::YourVoiceGate>,
}

pub fn level_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return SILENCE_DB;
    }
    let mean_square = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    if mean_square <= 0.0 {
        return SILENCE_DB;
    }
    (10.0 * mean_square.log10()).max(SILENCE_DB)
}

impl Default for VoiceProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceProcessor {
    pub fn new() -> Self {
        Self {
            denoiser: noise::NoiseSuppressor::new(),
            noise_cancellation: true,
            echo: Some(echo::EchoCanceller::new()),
            far_end: echo::FarEndInbox::new(),
            dialogue_gate: dialogue_gate::DialogueGate::new(),
            level: Some(level::LevelControl::new()),
            muted: false,
            push_to_talk: false,
            talk_key_down: false,
            input_gain: 1.0,
            sensitivity: Sensitivity::Automatic,
            last_level_db: SILENCE_DB,
            gate: VoiceGate::default(),
            changer: filters::VoiceChanger::new(),
            was_held: false,
            tv_in_room: false,
            #[cfg(feature = "your-voice")]
            your_voice: None,
        }
    }

    pub fn set_noise_cancellation(&mut self, enabled: bool) {
        if enabled && !self.noise_cancellation {
            self.denoiser.start_fresh();
            self.gate = VoiceGate::default();
        }
        self.noise_cancellation = enabled;
    }

    pub fn noise_cancellation(&self) -> bool {
        self.noise_cancellation
    }

    pub fn noise_engine(&self) -> NoiseEngine {
        self.denoiser.engine()
    }

    pub fn set_noise_engine(&mut self, engine: NoiseEngine) {
        let before = self.denoiser.engine();
        self.denoiser.use_engine(engine);
        if self.denoiser.engine() != before {
            self.gate = VoiceGate::default();
        }
    }

    pub fn noise_engine_fell_back(&self) -> bool {
        self.denoiser.gave_up_on_neural()
    }

    pub fn set_echo_cancellation(&mut self, enabled: bool) {
        if enabled && self.echo.is_none() {
            self.echo = Some(echo::EchoCanceller::new());
        } else if !enabled {
            self.echo = None;
        }
    }

    pub fn echo_report(&mut self) -> Option<echo::EchoReport> {
        self.echo.as_mut().map(echo::EchoCanceller::report)
    }

    pub fn set_auto_level(&mut self, enabled: bool) {
        if enabled && self.level.is_none() {
            self.level = Some(level::LevelControl::new());
        } else if !enabled {
            self.level = None;
        }
    }

    pub fn auto_level(&self) -> bool {
        self.level.is_some()
    }

    pub fn start_fresh(&mut self) {
        self.far_end.discard();
        self.dialogue_gate = dialogue_gate::DialogueGate::new();
        if self.echo.is_some() {
            self.echo = Some(echo::EchoCanceller::new());
        }
        if self.level.is_some() {
            self.level = Some(level::LevelControl::new());
        }
        self.denoiser.start_fresh();
        self.gate = VoiceGate::default();
        self.changer.clear();
    }

    #[cfg(feature = "your-voice")]
    pub fn set_your_voice(&mut self, gate: Option<your_voice::YourVoiceGate>) {
        self.your_voice = gate;
    }

    #[cfg(feature = "your-voice")]
    pub fn your_voice_count(&self) -> Option<your_voice::YourVoiceCount> {
        self.your_voice.as_ref().map(your_voice::YourVoiceGate::count)
    }

    #[cfg(feature = "your-voice")]
    fn listen_for_your_voice(&mut self, mic: &[f32]) {
        if let Some(gate) = &mut self.your_voice {
            gate.listen(mic);
        }
    }

    #[cfg(not(feature = "your-voice"))]
    fn listen_for_your_voice(&mut self, _mic: &[f32]) {}

    #[cfg(feature = "your-voice")]
    fn keep_only_your_voice(&mut self, samples: &mut [f32], vad: Option<f32>, level_db: f32) -> (Option<f32>, f32) {
        let Some(gate) = &mut self.your_voice else { return (vad, level_db) };
        let sent = gate.apply(samples, vad, level_db);
        (if sent.open { sent.vad } else { sent.vad.map(|_| 0.0) }, sent.level_db)
    }

    #[cfg(not(feature = "your-voice"))]
    fn keep_only_your_voice(&mut self, _samples: &mut [f32], vad: Option<f32>, level_db: f32) -> (Option<f32>, f32) {
        (vad, level_db)
    }

    pub fn set_voice_filter(&mut self, filter: filters::VoiceFilter) {
        self.changer.set(filter);
    }

    pub fn voice_filter(&self) -> filters::VoiceFilter {
        self.changer.filter()
    }

    pub fn echo_cancellation(&self) -> bool {
        self.echo.is_some()
    }

    pub fn far_end_sink(&self) -> echo::FarEndSink {
        self.far_end.sink()
    }

    pub fn program_feed(&self) -> echo::ProgramFeed {
        self.far_end.program()
    }

    fn cancel_echo(&mut self, gained: &mut [f32; FRAME_SIZE]) {
        match &mut self.echo {
            Some(canceller) => {
                self.far_end.hear_mic(gained);
                self.far_end.drain_into(canceller);
                let mut cleared = [0.0f32; FRAME_SIZE];
                canceller.process(gained, &mut cleared);
                let program = self.far_end.program();
                self.tv_in_room = program.in_room();
                if self.tv_in_room {
                    self.dialogue_gate.process(gained, &program.take_played(), &mut cleared);
                    program.note_gate(self.dialogue_gate.count());
                }
                self.far_end.heard(echo::power(gained), echo::power(&cleared));
                gained.copy_from_slice(&cleared);
            }
            None => {
                self.tv_in_room = false;
                self.far_end.discard();
            }
        }
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn set_input_gain(&mut self, gain: f32) {
        self.input_gain = gain.clamp(0.0, 4.0);
    }

    pub fn set_push_to_talk(&mut self, enabled: bool) {
        self.push_to_talk = enabled;
        if !enabled {
            self.talk_key_down = false;
        }
    }

    pub fn push_to_talk(&self) -> bool {
        self.push_to_talk
    }

    pub fn set_talk_key_down(&mut self, down: bool) {
        self.talk_key_down = down;
    }

    pub fn set_sensitivity(&mut self, sensitivity: Sensitivity) {
        self.sensitivity = sensitivity;
    }

    pub fn sensitivity(&self) -> Sensitivity {
        self.sensitivity
    }

    pub fn last_level_db(&self) -> f32 {
        self.last_level_db
    }

    fn held_closed(&self) -> bool {
        self.muted || (self.push_to_talk && !self.talk_key_down)
    }

    fn gate_opens(&self, level: f32, vad: Option<f32>) -> bool {
        match (self.sensitivity, vad) {
            (Sensitivity::Threshold(db), _) => level >= db,
            (Sensitivity::Automatic, Some(vad)) => vad >= VoiceGate::OPEN_AT,
            (Sensitivity::Automatic, None) => true,
        }
    }

    pub fn process(&mut self, input: &[f32]) -> Result<ProcessedFrame, AudioError> {
        if input.len() != FRAME_SIZE {
            return Err(AudioError::BadFrameSize(input.len()));
        }

        let mut gained = [0.0f32; FRAME_SIZE];
        for (raw, src) in gained.iter_mut().zip(input) {
            *raw = if src.is_finite() { (src * self.input_gain).clamp(-1.0, 1.0) } else { 0.0 };
        }
        self.cancel_echo(&mut gained);
        self.listen_for_your_voice(&gained);
        let input_level_db = level_db(&gained);
        self.last_level_db = input_level_db;

        let held = self.held_closed();
        if held && !self.was_held {
            self.changer.clear();
        }
        self.was_held = held;
        if held {
            return Ok(ProcessedFrame {
                samples: vec![0.0; FRAME_SIZE],
                voice_probability: 0.0,
                should_transmit: false,
                input_level_db,
            });
        }

        let (mut samples, vad) = if self.noise_cancellation {
            self.denoiser.step_neural_aside(self.tv_in_room);
            let clean = self.denoiser.process(&gained);
            (clean.samples, Some(clean.voice_probability))
        } else {
            (gained.to_vec(), None)
        };
        let (vad, sent_level_db) = self.keep_only_your_voice(&mut samples, vad, input_level_db);
        if let Some(level) = &mut self.level {
            level.process(&mut samples, vad);
        }
        let open = self.gate_opens(sent_level_db, vad);
        if vad.is_some() || self.sensitivity != Sensitivity::Automatic {
            self.gate.apply(&mut samples, open);
        }
        self.changer.process(&mut samples);
        Ok(ProcessedFrame {
            samples,
            voice_probability: vad.unwrap_or(0.0),
            should_transmit: true,
            input_level_db,
        })
    }
}

#[derive(Debug, Clone)]
pub struct VoiceGate {
    gain: f32,
    hold: u32,
}

impl Default for VoiceGate {
    fn default() -> Self {
        Self { gain: 1.0, hold: Self::HOLD_FRAMES }
    }
}

impl VoiceGate {
    const OPEN_AT: f32 = 0.7;
    const HOLD_FRAMES: u32 = 30;
    const RELEASE_PER_FRAME: f32 = 0.25;

    pub fn apply(&mut self, samples: &mut [f32], open: bool) {
        if open {
            self.hold = Self::HOLD_FRAMES;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        let target = if self.hold > 0 { 1.0 } else { 0.0 };
        let end = if target > self.gain { target } else { (self.gain - Self::RELEASE_PER_FRAME).max(target) };
        let start = self.gain;
        let n = samples.len().max(1) as f32;
        for (i, s) in samples.iter_mut().enumerate() {
            *s *= start + (end - start) * (i as f32 + 1.0) / n;
        }
        self.gain = end;
    }

    pub fn is_open(&self) -> bool {
        self.gain > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_holds_then_fades_to_silence() {
        let mut gate = VoiceGate::default();
        let frame = || vec![0.1f32; FRAME_SIZE];
        let mut f = frame();
        gate.apply(&mut f, true);
        assert!(f.iter().all(|s| (*s - 0.1).abs() < 1e-6));
        for _ in 0..VoiceGate::HOLD_FRAMES - 1 {
            let mut f = frame();
            gate.apply(&mut f, false);
            assert!((f[FRAME_SIZE - 1] - 0.1).abs() < 1e-6);
        }
        let mut faded = Vec::new();
        for _ in 0..6 {
            let mut f = frame();
            gate.apply(&mut f, false);
            faded.extend(f);
        }
        assert!(faded.windows(2).all(|w| (w[0] - w[1]).abs() < 0.001), "no clicks");
        assert_eq!(*faded.last().unwrap(), 0.0);
        assert!(!gate.is_open());
        let mut f = frame();
        gate.apply(&mut f, true);
        assert!((f[FRAME_SIZE - 1] - 0.1).abs() < 1e-6);
    }

    #[test]
    fn push_to_talk_sends_only_while_the_key_is_down() {
        let mut p = VoiceProcessor::new();
        p.set_noise_cancellation(false);
        p.set_echo_cancellation(false);
        p.set_push_to_talk(true);
        let frame = sine_frame(440.0, 0.5);
        let held = p.process(&frame).unwrap();
        assert!(!held.should_transmit);
        assert!(held.input_level_db > -20.0, "the meter still reads while the key is up");
        p.set_talk_key_down(true);
        assert!(p.process(&frame).unwrap().should_transmit);
        p.set_talk_key_down(false);
        assert!(!p.process(&frame).unwrap().should_transmit);
        p.set_push_to_talk(false);
        assert!(p.process(&frame).unwrap().should_transmit);
    }

    #[test]
    fn a_manual_threshold_gates_on_level_even_without_noise_cancellation() {
        let mut p = VoiceProcessor::new();
        p.set_noise_cancellation(false);
        p.set_echo_cancellation(false);
        p.set_sensitivity(Sensitivity::Threshold(-20.0));
        let quiet = sine_frame(440.0, 0.01);
        let loud = sine_frame(440.0, 0.5);
        for _ in 0..(VoiceGate::HOLD_FRAMES + 10) {
            p.process(&quiet).unwrap();
        }
        let out = p.process(&quiet).unwrap();
        assert!(out.should_transmit);
        assert!(out.samples.iter().all(|s| *s == 0.0), "below the threshold the gate is shut");
        assert!(out.input_level_db < -30.0);
        let out = p.process(&loud).unwrap();
        assert!(out.samples.iter().any(|s| s.abs() > 0.1), "above the threshold voice passes");
        assert!(p.last_level_db() > -15.0);
        p.set_sensitivity(Sensitivity::Automatic);
        let out = p.process(&quiet).unwrap();
        assert!(out.samples.iter().any(|s| *s != 0.0), "automatic without noise cancellation passes everything");
    }

    #[test]
    fn level_is_in_decibels_full_scale() {
        assert_eq!(level_db(&[0.0; 10]), SILENCE_DB);
        assert_eq!(level_db(&[]), SILENCE_DB);
        assert!((level_db(&[1.0; 10]) - 0.0).abs() < 1e-4);
        assert!((level_db(&[0.1; 10]) + 20.0).abs() < 1e-3);
    }

    fn sine_frame(freq: f32, amplitude: f32) -> Vec<f32> {
        (0..FRAME_SIZE)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                amplitude * (2.0 * std::f32::consts::PI * freq * t).sin()
            })
            .collect()
    }

    fn talking(amplitude: f32) -> impl FnMut() -> Vec<f32> {
        let mut n = 0usize;
        move || {
            let frame = (0..FRAME_SIZE)
                .map(|i| {
                    let t = (n * FRAME_SIZE + i) as f64 / f64::from(SAMPLE_RATE);
                    let pitch = 160.0 + 25.0 * (std::f64::consts::TAU * 2.3 * t).sin();
                    let envelope = (0.5 + 0.5 * (std::f64::consts::TAU * 0.4 * t).sin()).powi(2);
                    let harmonics: f64 = (1..=8).map(|h| (h as f64 * std::f64::consts::TAU * pitch * t).sin() / h as f64).sum();
                    (f64::from(amplitude) * envelope * harmonics) as f32
                })
                .collect();
            n += 1;
            frame
        }
    }

    fn sent_level_db(auto_level: bool, amplitude: f32) -> (f32, f32) {
        let mut p = VoiceProcessor::new();
        p.set_auto_level(auto_level);
        let mut speech = talking(amplitude);
        let (mut power, mut peak) = (0.0f64, 0.0f32);
        for frame in 0..1500 {
            let out = p.process(&speech()).unwrap();
            if frame >= 1000 {
                power += out.samples.iter().map(|s| f64::from(s * s)).sum::<f64>();
                peak = out.samples.iter().fold(peak, |m, s| m.max(s.abs()));
            }
        }
        ((10.0 * (power / (500 * FRAME_SIZE) as f64).log10()) as f32, peak)
    }

    #[test]
    fn automatic_level_is_on_by_default_and_brings_a_quiet_mic_up() {
        assert!(VoiceProcessor::new().auto_level());
        let (plain, _) = sent_level_db(false, 0.01);
        let (levelled, peak) = sent_level_db(true, 0.01);
        assert!(levelled - plain > 8.0, "a quiet mic only came up {:.1} dB", levelled - plain);
        assert!(peak < 1.0);
    }

    #[test]
    fn automatic_level_does_not_push_a_loud_mic_into_clipping() {
        let (plain, _) = sent_level_db(false, 0.4);
        let (levelled, peak) = sent_level_db(true, 0.4);
        assert!((levelled - plain).abs() < 3.0, "a loud mic moved {:.1} dB", levelled - plain);
        assert!(peak <= 1.0);
    }

    #[test]
    fn automatic_level_can_be_turned_off_and_survives_a_fresh_start() {
        let mut p = VoiceProcessor::new();
        p.set_auto_level(false);
        p.start_fresh();
        assert!(!p.auto_level());
        p.set_auto_level(true);
        p.start_fresh();
        assert!(p.auto_level());
    }

    #[test]
    fn rejects_wrong_frame_size() {
        let mut p = VoiceProcessor::new();
        assert_eq!(p.process(&[0.0; 100]), Err(AudioError::BadFrameSize(100)));
    }

    #[test]
    fn bypass_preserves_signal() {
        let mut p = VoiceProcessor::new();
        p.set_noise_cancellation(false);
        p.set_echo_cancellation(false);
        p.set_auto_level(false);
        let frame = sine_frame(440.0, 0.5);
        let out = p.process(&frame).unwrap();
        assert!(out.should_transmit);
        assert_eq!(out.samples.len(), FRAME_SIZE);
        for (a, b) in frame.iter().zip(&out.samples) {
            assert!((a - b).abs() < 1e-3, "bypass altered the signal");
        }
    }

    #[test]
    fn denoised_output_is_sane() {
        let mut p = VoiceProcessor::new();
        assert!(p.noise_cancellation());
        let frame = sine_frame(300.0, 0.4);
        let mut out = p.process(&frame).unwrap();
        for _ in 0..20 {
            out = p.process(&frame).unwrap();
        }
        assert_eq!(out.samples.len(), FRAME_SIZE);
        assert!(out.samples.iter().all(|s| s.is_finite()));
        assert!(out.samples.iter().all(|s| (-1.0..=1.0).contains(s)));
        assert!((0.0..=1.0).contains(&out.voice_probability));
    }

    #[test]
    fn mute_outputs_silence() {
        let mut p = VoiceProcessor::new();
        p.set_muted(true);
        let out = p.process(&sine_frame(440.0, 0.5)).unwrap();
        assert!(!out.should_transmit);
        assert!(out.samples.iter().all(|s| *s == 0.0));
        p.set_muted(false);
        assert!(p.process(&sine_frame(440.0, 0.5)).unwrap().should_transmit);
    }

    #[test]
    fn gain_is_clamped() {
        let mut p = VoiceProcessor::new();
        p.set_noise_cancellation(false);
        p.set_echo_cancellation(false);
        p.set_input_gain(100.0);
        let out = p.process(&sine_frame(440.0, 1.0)).unwrap();
        assert!(out.samples.iter().all(|s| (-1.0..=1.0).contains(s)));
    }

    #[test]
    fn echo_cancellation_is_on_by_default_and_cancels_what_the_speakers_play() {
        let mut p = VoiceProcessor::new();
        assert!(p.echo_cancellation());
        p.set_noise_cancellation(false);
        p.set_auto_level(false);
        let sink = p.far_end_sink();
        let mut rng = 12345u64;
        let mut noise = move || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((rng >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        const HISTORY: usize = 8192;
        let mut history = vec![0.0f32; HISTORY];
        let mut written = 0usize;
        let mut echo_power = 0.0f64;
        let mut out_power = 0.0f64;
        for frame in 0..700 {
            let far: Vec<f32> = (0..FRAME_SIZE).map(|_| 0.3 * noise()).collect();
            let near: Vec<f32> = far
                .iter()
                .map(|x| {
                    history[written % HISTORY] = *x;
                    let echo = 0.5 * history[(written + HISTORY - 2400) % HISTORY];
                    written += 1;
                    echo
                })
                .collect();
            let pcm: Vec<i16> = far.iter().map(|s| (s * 32767.0) as i16).collect();
            sink.push(&pcm);
            let out = p.process(&near).unwrap();
            if frame >= 500 {
                echo_power += near.iter().map(|s| f64::from(s * s)).sum::<f64>();
                out_power += out.samples.iter().map(|s| f64::from(s * s)).sum::<f64>();
            }
        }
        let erle = 10.0 * (echo_power / out_power.max(1e-12)).log10();
        assert!(erle > 25.0, "ERLE through the processor {erle:.1} dB");
        p.set_echo_cancellation(false);
        assert!(!p.echo_cancellation());
        let out = p.process(&vec![0.1; FRAME_SIZE]).unwrap();
        assert!(out.samples.iter().all(|s| (s - 0.1).abs() < 1e-3), "off means untouched");
        p.set_echo_cancellation(true);
        assert!(p.echo_cancellation());
    }

    #[test]
    fn broken_mic_samples_do_not_silence_the_mic_for_good() {
        let mut p = VoiceProcessor::new();
        p.set_sensitivity(Sensitivity::Threshold(-60.0));
        let mut broken = sine_frame(300.0, 0.4);
        broken[3] = f32::NAN;
        broken[4] = f32::INFINITY;
        for _ in 0..5 {
            let out = p.process(&broken).unwrap();
            assert!(out.samples.iter().all(|s| s.is_finite()));
        }
        let frame = sine_frame(300.0, 0.4);
        let mut out = p.process(&frame).unwrap();
        for _ in 0..50 {
            out = p.process(&frame).unwrap();
        }
        assert!(out.samples.iter().all(|s| s.is_finite()));
        assert!(out.input_level_db > -20.0, "the meter still reads the mic");
    }

    #[test]
    fn starting_fresh_drops_queued_playback_and_keeps_the_settings() {
        let mut p = VoiceProcessor::new();
        p.set_noise_cancellation(false);
        let sink = p.far_end_sink();
        for _ in 0..10 {
            sink.push(&[8000; FRAME_SIZE]);
        }
        p.start_fresh();
        assert!(p.echo_cancellation());
        assert!(!p.noise_cancellation());
        let frame = sine_frame(440.0, 0.3);
        let mut out = p.process(&frame).unwrap();
        for _ in 0..20 {
            out = p.process(&frame).unwrap();
        }
        assert!(out.should_transmit);
        assert!(level_db(&out.samples) > -20.0, "the voice passes after a fresh start");
    }

    #[test]
    fn a_voice_filter_changes_what_is_sent_and_off_brings_the_plain_voice_back() {
        let plain = |p: &mut VoiceProcessor| {
            p.set_noise_cancellation(false);
            p.set_echo_cancellation(false);
            p.set_auto_level(false);
        };
        let mut p = VoiceProcessor::new();
        plain(&mut p);
        assert_eq!(p.voice_filter(), filters::VoiceFilter::Off);
        let frame = sine_frame(440.0, 0.3);
        p.set_voice_filter(filters::VoiceFilter::Radio);
        let mut out = p.process(&frame).unwrap();
        for _ in 0..10 {
            out = p.process(&frame).unwrap();
        }
        assert!(out.samples.iter().zip(&frame).any(|(a, b)| (a - b).abs() > 0.01), "the radio filter left the voice alone");
        p.set_voice_filter(filters::VoiceFilter::Off);
        let out = p.process(&frame).unwrap();
        for (a, b) in frame.iter().zip(&out.samples) {
            assert!((a - b).abs() < 1e-3, "off should send the plain voice");
        }
    }

    #[test]
    fn a_cave_echo_stops_when_you_mute_and_does_not_replay_after() {
        let mut p = VoiceProcessor::new();
        p.set_noise_cancellation(false);
        p.set_echo_cancellation(false);
        p.set_auto_level(false);
        p.set_voice_filter(filters::VoiceFilter::Cave);
        p.start_fresh();
        assert_eq!(p.voice_filter(), filters::VoiceFilter::Cave, "a fresh start keeps the filter");
        let frame = sine_frame(300.0, 0.4);
        for _ in 0..30 {
            p.process(&frame).unwrap();
        }
        p.set_muted(true);
        assert!(p.process(&frame).unwrap().samples.iter().all(|s| *s == 0.0));
        p.set_muted(false);
        let out = p.process(&vec![0.0; FRAME_SIZE]).unwrap();
        assert!(out.samples.iter().all(|s| *s == 0.0), "echo from before the mute came back");
    }

    #[test]
    fn toggle_resets_cleanly() {
        let mut p = VoiceProcessor::new();
        let frame = sine_frame(200.0, 0.3);
        p.process(&frame).unwrap();
        p.set_noise_cancellation(false);
        p.process(&frame).unwrap();
        p.set_noise_cancellation(true);
        let out = p.process(&frame).unwrap();
        assert!(out.samples.iter().all(|s| s.is_finite()));
    }

    #[cfg(feature = "neural-noise")]
    const RECORDED_NOISY_SPEECH: &[u8] = include_bytes!("../../commy-dfn3/testdata/noisy-speech-48k-s16le.pcm");

    #[cfg(feature = "neural-noise")]
    fn recorded_noisy_speech_at(level_db: f32) -> Vec<f32> {
        let samples: Vec<f32> = RECORDED_NOISY_SPEECH
            .chunks_exact(2)
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
            .collect();
        let gain = 10f32.powf((level_db - level_db_of(&samples)) / 20.0);
        samples.iter().map(|s| s * gain).collect()
    }

    #[cfg(feature = "neural-noise")]
    fn level_db_of(samples: &[f32]) -> f32 {
        let mean = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / samples.len().max(1) as f64;
        (10.0 * mean.max(1e-30).log10()) as f32
    }

    #[cfg(feature = "neural-noise")]
    fn voice_sent_db(engine: NoiseEngine, speech: &[f32]) -> f32 {
        let mut p = VoiceProcessor::new();
        p.denoiser = noise::NoiseSuppressor::with_engine(engine);
        assert_eq!(p.noise_engine(), engine);
        let settle_frames = SAMPLE_RATE as usize / FRAME_SIZE;
        let sent: Vec<f32> = speech
            .chunks_exact(FRAME_SIZE)
            .map(|frame| p.process(frame).unwrap())
            .skip(settle_frames)
            .flat_map(|out| out.samples)
            .collect();
        level_db_of(&sent)
    }

    #[cfg(feature = "neural-noise")]
    #[test]
    fn the_neural_filter_sends_as_much_voice_as_the_classic_one_at_every_mic_level() {
        for mic_db in [-20.0, -35.0, -45.0, -54.0, -62.0] {
            let speech = recorded_noisy_speech_at(mic_db);
            let classic = voice_sent_db(NoiseEngine::Classic, &speech);
            let neural = voice_sent_db(NoiseEngine::Neural, &speech);
            assert!(
                neural > classic - 4.0,
                "a mic at {mic_db} dBFS sent {neural:.1} dB through the neural filter against {classic:.1} dB through the classic one"
            );
        }
    }
}


#[cfg(test)]
mod speech_after_a_pause {
    use super::*;

    const RECORDED_SPEECH: &[u8] = include_bytes!("../../commy-dfn3/testdata/noisy-speech-48k-s16le.pcm");
    const FRAMES_PER_SECOND: usize = SAMPLE_RATE as usize / FRAME_SIZE;

    fn power_db(samples: &[f32]) -> f32 {
        let mean = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / samples.len().max(1) as f64;
        (10.0 * mean.max(1e-30).log10()) as f32
    }

    fn speech_at(level_db: f32) -> Vec<f32> {
        let samples: Vec<f32> = RECORDED_SPEECH
            .chunks_exact(2)
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
            .collect();
        let gain = 10f32.powf((level_db - power_db(&samples)) / 20.0);
        samples.iter().map(|s| s * gain).collect()
    }

    fn room_hiss(count: usize, level_db: f32) -> Vec<f32> {
        let mut seed = 0x5eed_u64;
        let amplitude = 10f32.powf(level_db / 20.0) * 3f32.sqrt();
        (0..count)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (((seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    fn talk_pause_talk(mic_db: f32) -> (Vec<f32>, usize, usize) {
        let mut input = speech_at(mic_db);
        let settled_words_start = input.len() / FRAME_SIZE;
        input.extend(speech_at(mic_db));
        let background_talk: Vec<f32> = speech_at(mic_db - 22.0).iter().zip(room_hiss(RECORDED_SPEECH.len() / 2, mic_db - 45.0)).map(|(talk, hiss)| talk + hiss).collect();
        input.extend(&background_talk);
        input.extend(&background_talk);
        let words_after_the_pause = input.len() / FRAME_SIZE;
        input.extend(speech_at(mic_db));
        (input, settled_words_start, words_after_the_pause)
    }

    fn engines() -> Vec<NoiseEngine> {
        let mut engines = vec![NoiseEngine::Classic];
        if NoiseEngine::neural_built_in() {
            engines.push(NoiseEngine::Neural);
        }
        engines
    }

    #[test]
    fn the_first_words_after_a_pause_full_of_background_talk_are_not_turned_up() {
        let first_words = 0..2 * FRAMES_PER_SECOND;
        for engine in engines() {
            for mic_db in [-25.0, -40.0] {
                let mut p = VoiceProcessor::new();
                p.set_noise_engine(engine);
                let (input, settled, start) = talk_pause_talk(mic_db);
                let sent: Vec<Vec<f32>> = input.chunks_exact(FRAME_SIZE).map(|frame| p.process(frame).unwrap().samples).collect();
                let before = power_db(&sent[settled + first_words.start..settled + first_words.end].concat());
                let after = power_db(&sent[start + first_words.start..start + first_words.end].concat());
                assert!(
                    after < before + 3.0,
                    "{} filter, mic at {mic_db} dBFS: the same words came out at {after:.1} dB after the pause against {before:.1} dB before it",
                    engine.label()
                );
            }
        }
    }
}
