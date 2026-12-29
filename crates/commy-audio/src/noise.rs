use std::time::Duration;

use web_time::Instant;

use nnnoiseless::DenoiseState;

use crate::FRAME_SIZE;

const RNNOISE_I16_FULL_SCALE: f32 = 32767.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseEngine {
    Classic,
    Neural,
}

impl NoiseEngine {
    pub fn label(self) -> &'static str {
        match self {
            NoiseEngine::Classic => "classic",
            NoiseEngine::Neural => "neural",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        [NoiseEngine::Classic, NoiseEngine::Neural].into_iter().find(|engine| engine.label() == label)
    }

    pub fn neural_built_in() -> bool {
        NeuralStage::available()
    }
}

pub struct CleanFrame {
    pub samples: Vec<f32>,
    pub voice_probability: f32,
}

pub struct NoiseSuppressor {
    classic: Box<DenoiseState<'static>>,
    neural: Option<NeuralStage>,
    gave_up_on_neural: bool,
    neural_stepped_aside: bool,
}

impl Default for NoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseSuppressor {
    pub fn new() -> Self {
        Self::with_engine(NoiseEngine::Classic)
    }

    pub fn with_engine(engine: NoiseEngine) -> Self {
        Self {
            classic: DenoiseState::new(),
            neural: match engine {
                NoiseEngine::Neural => NeuralStage::new(),
                NoiseEngine::Classic => None,
            },
            gave_up_on_neural: false,
            neural_stepped_aside: false,
        }
    }

    pub fn engine(&self) -> NoiseEngine {
        if self.neural.is_some() {
            NoiseEngine::Neural
        } else {
            NoiseEngine::Classic
        }
    }

    pub fn gave_up_on_neural(&self) -> bool {
        self.gave_up_on_neural
    }

    pub fn use_engine(&mut self, engine: NoiseEngine) {
        let too_slow_here = engine == NoiseEngine::Neural && self.gave_up_on_neural;
        if engine == self.engine() || too_slow_here {
            return;
        }
        let gave_up = self.gave_up_on_neural;
        *self = Self::with_engine(engine);
        self.gave_up_on_neural = gave_up;
    }

    pub fn start_fresh(&mut self) {
        let engine = self.engine();
        let gave_up = self.gave_up_on_neural;
        *self = Self::with_engine(engine);
        self.gave_up_on_neural = gave_up;
    }

    pub fn step_neural_aside(&mut self, aside: bool) {
        self.neural_stepped_aside = aside;
    }

    pub fn process(&mut self, input: &[f32; FRAME_SIZE]) -> CleanFrame {
        let mut cleaned = *input;
        if let Some(neural) = self.neural.as_mut().filter(|_| !self.neural_stepped_aside) {
            match neural.process(input, &mut cleaned) {
                NeuralOutcome::Kept => {}
                NeuralOutcome::TooSlow => self.fall_back_to_classic(&mut cleaned, input),
                NeuralOutcome::Broken => self.fall_back_to_classic(&mut cleaned, input),
            }
        }
        let classic_voice_only = self.neural.is_some() && !self.neural_stepped_aside;
        let (samples, voice_probability) = self.run_classic(&cleaned);
        CleanFrame {
            samples: if classic_voice_only { cleaned.to_vec() } else { samples },
            voice_probability,
        }
    }

    fn fall_back_to_classic(&mut self, cleaned: &mut [f32; FRAME_SIZE], input: &[f32; FRAME_SIZE]) {
        self.neural = None;
        self.gave_up_on_neural = true;
        self.classic = DenoiseState::new();
        *cleaned = *input;
    }

    fn run_classic(&mut self, input: &[f32; FRAME_SIZE]) -> (Vec<f32>, f32) {
        let mut scaled = [0.0f32; FRAME_SIZE];
        for (dst, src) in scaled.iter_mut().zip(input) {
            *dst = src * RNNOISE_I16_FULL_SCALE;
        }
        let mut denoised = [0.0f32; FRAME_SIZE];
        let mut vad = self.classic.process_frame(&mut denoised, &scaled);
        if !vad.is_finite() || denoised.iter().any(|s| !s.is_finite()) {
            self.classic = DenoiseState::new();
            denoised = [0.0; FRAME_SIZE];
            vad = 0.0;
        }
        let samples = denoised
            .iter()
            .map(|s| (s / RNNOISE_I16_FULL_SCALE).clamp(-1.0, 1.0))
            .collect();
        (samples, vad.clamp(0.0, 1.0))
    }
}

enum NeuralOutcome {
    Kept,
    TooSlow,
    Broken,
}

struct NeuralStage {
    model: neural::Model,
    pace: PaceWatch,
}

impl NeuralStage {
    fn available() -> bool {
        neural::AVAILABLE
    }

    fn new() -> Option<Self> {
        Some(Self { model: neural::Model::new()?, pace: PaceWatch::default() })
    }

    fn process(&mut self, input: &[f32; FRAME_SIZE], output: &mut [f32; FRAME_SIZE]) -> NeuralOutcome {
        let started = Instant::now();
        self.model.process(input, output);
        let took = started.elapsed();
        if output.iter().any(|s| !s.is_finite()) {
            return NeuralOutcome::Broken;
        }
        for s in output.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
        if self.pace.keeps_up(took) {
            NeuralOutcome::Kept
        } else {
            NeuralOutcome::TooSlow
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PaceWatch {
    frames: u32,
    slow: u32,
}

impl PaceWatch {
    pub const FRAME_BUDGET: Duration = Duration::from_millis(4);
    pub const WINDOW_FRAMES: u32 = 200;
    pub const SLOW_FRAMES_ALLOWED: u32 = 20;

    pub fn keeps_up(&mut self, took: Duration) -> bool {
        self.frames += 1;
        if took > Self::FRAME_BUDGET {
            self.slow += 1;
        }
        if self.slow > Self::SLOW_FRAMES_ALLOWED {
            return false;
        }
        if self.frames >= Self::WINDOW_FRAMES {
            *self = Self::default();
        }
        true
    }
}

#[cfg(feature = "neural-noise")]
mod neural {
    use crate::FRAME_SIZE;

    pub const AVAILABLE: bool = true;
    const NO_ATTENUATION_LIMIT_DB: f32 = 100.0;
    const SKIP_BELOW_SNR_DB: f32 = -15.0;
    const SKIP_SPECTRAL_GAINS_ABOVE_SNR_DB: f32 = 35.0;
    const SKIP_DEEP_FILTER_ABOVE_SNR_DB: f32 = 35.0;

    pub struct Model(Box<commy_dfn3::Denoiser>);

    impl Model {
        pub fn new() -> Option<Self> {
            let mut denoiser = Box::new(commy_dfn3::Denoiser::new());
            denoiser.set_attenuation_limit(NO_ATTENUATION_LIMIT_DB);
            denoiser.set_thresholds(SKIP_BELOW_SNR_DB, SKIP_SPECTRAL_GAINS_ABOVE_SNR_DB, SKIP_DEEP_FILTER_ABOVE_SNR_DB);
            Some(Self(denoiser))
        }

        pub fn process(&mut self, input: &[f32; FRAME_SIZE], output: &mut [f32; FRAME_SIZE]) {
            self.0.process(input, output);
        }
    }
}

#[cfg(not(feature = "neural-noise"))]
mod neural {
    use crate::FRAME_SIZE;

    pub const AVAILABLE: bool = false;

    pub enum Model {}

    impl Model {
        pub fn new() -> Option<Self> {
            None
        }

        pub fn process(&mut self, _input: &[f32; FRAME_SIZE], _output: &mut [f32; FRAME_SIZE]) {
            match *self {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talking_frames(count: usize, amplitude: f32, noise: f32) -> Vec<[f32; FRAME_SIZE]> {
        let mut rng = 0x5eed_u64;
        let mut hiss = move || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((rng >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        (0..count)
            .map(|n| {
                std::array::from_fn(|i| {
                    let t = (n * FRAME_SIZE + i) as f32 / crate::SAMPLE_RATE as f32;
                    let pitch = 150.0 + 20.0 * (std::f32::consts::TAU * 2.0 * t).sin();
                    let voice: f32 = (1..=10).map(|h| (h as f32 * std::f32::consts::TAU * pitch * t).sin() / h as f32).sum();
                    amplitude * voice + noise * hiss()
                })
            })
            .collect()
    }

    #[cfg(feature = "neural-noise")]
    fn power(samples: &[f32]) -> f64 {
        samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / samples.len().max(1) as f64
    }

    #[test]
    fn pace_watch_keeps_a_model_that_stays_inside_its_budget() {
        let mut pace = PaceWatch::default();
        for _ in 0..10_000 {
            assert!(pace.keeps_up(Duration::from_micros(300)));
        }
    }

    #[test]
    fn pace_watch_forgives_a_few_slow_frames_in_each_window() {
        let mut pace = PaceWatch::default();
        for round in 0..20 {
            for frame in 0..PaceWatch::WINDOW_FRAMES {
                let took = if frame < PaceWatch::SLOW_FRAMES_ALLOWED { Duration::from_millis(9) } else { Duration::from_micros(200) };
                assert!(pace.keeps_up(took), "gave up in round {round} frame {frame}");
            }
        }
    }

    #[test]
    fn pace_watch_gives_up_on_a_model_that_cannot_keep_up() {
        let mut pace = PaceWatch::default();
        let kept = (0..PaceWatch::WINDOW_FRAMES).take_while(|_| pace.keeps_up(Duration::from_millis(6))).count();
        assert_eq!(kept as u32, PaceWatch::SLOW_FRAMES_ALLOWED);
    }

    #[test]
    fn classic_engine_reports_voice_and_keeps_samples_in_range() {
        let mut suppressor = NoiseSuppressor::with_engine(NoiseEngine::Classic);
        assert_eq!(suppressor.engine(), NoiseEngine::Classic);
        let mut last = None;
        for frame in talking_frames(100, 0.2, 0.01) {
            last = Some(suppressor.process(&frame));
        }
        let last = last.unwrap();
        assert_eq!(last.samples.len(), FRAME_SIZE);
        assert!(last.samples.iter().all(|s| (-1.0..=1.0).contains(s)));
        assert!((0.0..=1.0).contains(&last.voice_probability));
    }

    #[test]
    fn engine_label_names_each_engine() {
        assert_eq!(NoiseEngine::Classic.label(), "classic");
        assert_eq!(NoiseEngine::Neural.label(), "neural");
    }

    #[test]
    fn a_fresh_start_keeps_the_engine() {
        let mut suppressor = NoiseSuppressor::with_engine(NoiseEngine::Classic);
        suppressor.start_fresh();
        assert_eq!(suppressor.engine(), NoiseEngine::Classic);
        assert!(!suppressor.gave_up_on_neural());
    }

    #[cfg(not(feature = "neural-noise"))]
    #[test]
    fn without_the_neural_model_built_in_the_classic_engine_runs() {
        assert!(!NoiseEngine::neural_built_in());
        assert_eq!(NoiseSuppressor::new().engine(), NoiseEngine::Classic);
        assert_eq!(NoiseSuppressor::with_engine(NoiseEngine::Neural).engine(), NoiseEngine::Classic);
        let mut suppressor = NoiseSuppressor::new();
        suppressor.use_engine(NoiseEngine::Neural);
        assert_eq!(suppressor.engine(), NoiseEngine::Classic);
    }

    #[test]
    fn engines_round_trip_through_their_labels() {
        for engine in [NoiseEngine::Classic, NoiseEngine::Neural] {
            assert_eq!(NoiseEngine::from_label(engine.label()), Some(engine));
        }
        assert_eq!(NoiseEngine::from_label("loud"), None);
    }

    #[cfg(feature = "neural-noise")]
    mod neural_model {
        use super::*;

        #[test]
        #[ignore = "prints the model's cost per frame on this machine"]
        fn neural_frame_cost() {
            let mut model = neural::Model::new().unwrap();
            let frames = talking_frames(3000, 0.2, 0.05);
            let mut output = [0.0f32; FRAME_SIZE];
            let mut costs: Vec<Duration> = frames
                .iter()
                .map(|frame| {
                    let started = Instant::now();
                    model.process(frame, &mut output);
                    started.elapsed()
                })
                .collect();
            costs.sort();
            let mean = costs.iter().sum::<Duration>() / costs.len() as u32;
            println!("neural frame cost mean {:?} p99 {:?} worst {:?} budget {:?}", mean, costs[costs.len() * 99 / 100], costs[costs.len() - 1], PaceWatch::FRAME_BUDGET);
        }

        #[test]
        fn the_classic_engine_runs_until_the_neural_one_is_chosen() {
            let mut suppressor = NoiseSuppressor::new();
            assert_eq!(suppressor.engine(), NoiseEngine::Classic);
            assert!(NoiseEngine::neural_built_in());
            suppressor.use_engine(NoiseEngine::Neural);
            assert_eq!(suppressor.engine(), NoiseEngine::Neural);
            suppressor.use_engine(NoiseEngine::Classic);
            assert_eq!(suppressor.engine(), NoiseEngine::Classic);
        }

        #[test]
        fn a_neural_engine_stepped_aside_cleans_like_the_classic_one_and_stays_chosen() {
            let mut neural = NoiseSuppressor::with_engine(NoiseEngine::Neural);
            neural.step_neural_aside(true);
            let mut classic = NoiseSuppressor::with_engine(NoiseEngine::Classic);
            for frame in talking_frames(100, 0.2, 0.05) {
                assert_eq!(neural.process(&frame).samples, classic.process(&frame).samples);
            }
            assert_eq!(neural.engine(), NoiseEngine::Neural);
            neural.step_neural_aside(false);
            let frame = talking_frames(1, 0.2, 0.05)[0];
            assert_ne!(neural.process(&frame).samples, classic.process(&frame).samples, "the neural engine runs again once it steps back in");
        }

        #[test]
        fn a_device_too_slow_for_the_neural_engine_stays_classic_when_it_is_chosen_again() {
            let mut suppressor = NoiseSuppressor::new();
            suppressor.gave_up_on_neural = true;
            suppressor.use_engine(NoiseEngine::Neural);
            assert_eq!(suppressor.engine(), NoiseEngine::Classic);
            assert!(suppressor.gave_up_on_neural());
        }

        #[test]
        fn the_neural_model_takes_hiss_down() {
            let mut model = neural::Model::new().unwrap();
            let noisy = talking_frames(400, 0.0, 0.05);
            let mut hiss_out = Vec::new();
            let mut output = [0.0f32; FRAME_SIZE];
            for frame in &noisy {
                model.process(frame, &mut output);
                hiss_out.extend(output);
            }
            let reduction = 10.0 * (power(&noisy.concat()[FRAME_SIZE * 200..]) / power(&hiss_out[FRAME_SIZE * 200..]).max(1e-12)).log10();
            assert!(reduction > 15.0, "hiss only came down {reduction:.1} dB");
        }

        #[test]
        fn the_neural_engine_keeps_samples_and_voice_probability_in_range() {
            let mut suppressor = NoiseSuppressor::with_engine(NoiseEngine::Neural);
            for frame in talking_frames(200, 0.3, 0.05) {
                let out = suppressor.process(&frame);
                assert!(out.samples.iter().all(|s| (-1.0..=1.0).contains(s)));
                assert!((0.0..=1.0).contains(&out.voice_probability));
            }
        }
    }
}
