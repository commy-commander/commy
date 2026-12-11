
#![deny(unsafe_op_in_unsafe_fn)]

mod dsp;
mod net;
mod ramp;
mod simd;
mod weights;

pub use weights::{Model, ModelError, WEIGHTS_SIZE};

use dsp::{BINS, Features, HOP, Stft};
use net::{DF_ORDER, NB_DF, NB_ERB, Network};
use ramp::Ramp;
use realfft::num_complex::Complex32;
use std::time::Duration;

pub const SAMPLE_RATE: u32 = 48_000;
pub const FRAME_SIZE: usize = HOP;
pub const ALGORITHM_DELAY: usize = dsp::FFT - HOP + 2 * HOP;
const LOOKAHEAD: usize = 2;
const TAIL_FRAMES: usize = DF_ORDER + 1;
const RESUME_FADE_SAMPLES: usize = 2 * FRAME_SIZE;
const QUIET_INPUT_LIFT: f32 = 16.0;

enum State {
    Running,
    Sleeping,
    Warming { remaining: usize },
}

pub struct Denoiser {
    stft: Stft,
    features: Features,
    net: Box<Network>,
    spectra: [[Complex32; BINS]; DF_ORDER],
    enhanced: [Complex32; BINS],
    gains: [f32; NB_ERB],
    coefs: [f32; NB_DF * DF_ORDER * 2],
    attenuation: Ramp,
    recovery: Ramp,
    dry: [f32; ALGORITHM_DELAY],
    dry_position: usize,
    state: State,
    thresholds: [f32; 3],
    zero_frames: usize,
}

#[cfg(feature = "embedded-model")]
impl Default for Denoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Denoiser {
    #[cfg(feature = "embedded-model")]
    pub fn new() -> Self {
        Self::with_model(Model::embedded())
    }

    pub fn with_model(model: Model) -> Self {
        Self {
            stft: Stft::new(),
            features: Features::new(),
            net: Box::new(Network::new(model)),
            spectra: [[Complex32::default(); BINS]; DF_ORDER],
            enhanced: [Complex32::default(); BINS],
            gains: [0.0; NB_ERB],
            coefs: [0.0; NB_DF * DF_ORDER * 2],
            attenuation: Ramp::new(1.0),
            recovery: Ramp::new(1.0),
            dry: [0.0; ALGORITHM_DELAY],
            dry_position: 0,
            state: State::Running,
            thresholds: [-10.0, 30.0, 20.0],
            zero_frames: 0,
        }
    }

    pub fn reset(&mut self) {
        self.reset_model();
        self.dry.fill(0.0);
        self.dry_position = 0;
        self.zero_frames = 0;
        self.attenuation.reset(self.attenuation.target);
        self.recovery.reset(1.0);
        self.state = State::Running;
    }

    fn reset_model(&mut self) {
        self.stft.reset();
        self.features.reset();
        self.net.reset();
        self.spectra = [[Complex32::default(); BINS]; DF_ORDER];
    }

    pub fn set_attenuation_limit(&mut self, db: f32) {
        self.attenuation.reset(wet_mix(db));
    }

    pub fn set_attenuation_limit_smooth(&mut self, db: f32, duration: Duration) {
        let samples = (duration.as_secs_f64() * f64::from(SAMPLE_RATE)).ceil() as usize;
        self.attenuation.set_target(wet_mix(db), samples);
    }

    pub fn set_thresholds(&mut self, min: f32, max_erb: f32, max_df: f32) {
        self.thresholds = [min, max_erb, max_df];
    }

    pub fn process_frame(&mut self, frame: &mut [f32; FRAME_SIZE]) -> f32 {
        let input = *frame;
        self.process(&input, frame)
    }

    pub fn process(&mut self, input: &[f32; FRAME_SIZE], output: &mut [f32; FRAME_SIZE]) -> f32 {
        let silent = input.iter().all(|&sample| sample == 0.0);
        self.zero_frames = if silent {
            self.zero_frames.saturating_add(1)
        } else {
            0
        };
        if self.attenuation.is_zero() || self.zero_frames > TAIL_FRAMES {
            if !matches!(self.state, State::Sleeping) {
                self.reset_model();
                self.recovery.reset(0.0);
                self.state = State::Sleeping;
            }
        } else if matches!(self.state, State::Sleeping) && self.attenuation.target > 0.0 && !silent
        {
            self.state = State::Warming {
                remaining: ALGORITHM_DELAY / FRAME_SIZE,
            };
        }

        let (lsnr, ready) = match self.state {
            State::Sleeping => (-15.0, false),
            State::Warming { remaining } => {
                let lsnr = self.process_enhanced(input, output);
                self.state = if remaining == 1 {
                    self.recovery.set_target(1.0, RESUME_FADE_SAMPLES);
                    State::Running
                } else {
                    State::Warming {
                        remaining: remaining - 1,
                    }
                };
                (lsnr, false)
            }
            State::Running => (self.process_enhanced(input, output), true),
        };
        for (&sample, enhanced) in input.iter().zip(output) {
            let dry = std::mem::replace(&mut self.dry[self.dry_position], sample);
            self.dry_position = (self.dry_position + 1) % ALGORITHM_DELAY;
            let strength = self.attenuation.next();
            let wet = if ready {
                strength * self.recovery.next()
            } else {
                0.0
            };
            *enhanced = if wet == 0.0 {
                dry
            } else {
                dry * (1.0 - wet) + *enhanced * wet
            };
        }
        lsnr
    }

    fn process_enhanced(
        &mut self,
        input: &[f32; FRAME_SIZE],
        output: &mut [f32; FRAME_SIZE],
    ) -> f32 {
        self.spectra.copy_within(1.., 0);
        let newest = &mut self.spectra[DF_ORDER - 1];
        self.stft.analyze(&input.map(|s| s * QUIET_INPUT_LIFT), newest);
        self.features.compute(newest);
        let f = &self.features;
        let lsnr = self.net.encode(&f.erb, &f.re, &f.im);

        let [min, max_erb, max_df] = self.thresholds;
        let target = &self.spectra[DF_ORDER - 1 - LOOKAHEAD];
        let mask = lsnr >= min && lsnr <= max_erb;
        let deep_filter = mask && lsnr <= max_df;
        if mask {
            self.net.erb_decode(&mut self.gains);
            let mut bins = self.enhanced.iter_mut().zip(target);
            for (&n, &g) in f.erb_widths.iter().zip(&self.gains) {
                bins.by_ref().take(n).for_each(|(e, &x)| *e = x * g);
            }
        } else if lsnr < min {
            self.enhanced.fill(Complex32::default());
        } else {
            self.enhanced.copy_from_slice(target);
        }
        if deep_filter {
            self.net.df_decode(&mut self.coefs);
            for (f, e) in self.enhanced[..NB_DF].iter_mut().enumerate() {
                let c = &self.coefs[f * DF_ORDER * 2..];
                *e = (0..DF_ORDER).fold(Complex32::default(), |sum, o| {
                    sum + self.spectra[o][f] * Complex32::new(c[o * 2], c[o * 2 + 1])
                });
            }
        }
        self.stft.synthesize(&mut self.enhanced, output);
        output.iter_mut().for_each(|s| *s /= QUIET_INPUT_LIFT);
        lsnr
    }
}

fn wet_mix(db: f32) -> f32 {
    assert!(db.is_finite(), "attenuation limit must be finite");
    if db.abs() >= 100.0 {
        1.0
    } else {
        1.0 - 10f32.powf(-db.abs() / 20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDED_NOISY_SPEECH: &[u8] = include_bytes!("../testdata/noisy-speech-48k-s16le.pcm");
    const SETTLE_SAMPLES: usize = SAMPLE_RATE as usize / 2;

    fn recorded_noisy_speech_at(level_db: f32) -> Vec<f32> {
        let samples: Vec<f32> = RECORDED_NOISY_SPEECH
            .chunks_exact(2)
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
            .collect();
        let gain = 10f32.powf((level_db - power_db(&samples)) / 20.0);
        samples.iter().map(|s| s * gain).collect()
    }

    fn power_db(samples: &[f32]) -> f32 {
        let mean = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / samples.len().max(1) as f64;
        (10.0 * mean.max(1e-30).log10()) as f32
    }

    fn cleaned_level_db(level_db: f32) -> f32 {
        let mut denoiser = Denoiser::new();
        denoiser.set_thresholds(-15.0, 35.0, 35.0);
        let input = recorded_noisy_speech_at(level_db);
        let mut output = Vec::with_capacity(input.len());
        for frame in input.chunks_exact(FRAME_SIZE) {
            let mut out = [0.0; FRAME_SIZE];
            denoiser.process(frame.try_into().unwrap(), &mut out);
            output.extend(out);
        }
        power_db(&output[SETTLE_SAMPLES + ALGORITHM_DELAY..]) - power_db(&input[SETTLE_SAMPLES..input.len() - ALGORITHM_DELAY])
    }

    #[test]
    fn loud_and_quiet_microphones_keep_their_voice() {
        let loud = cleaned_level_db(-12.0);
        assert!(loud > -6.0, "a loud mic lost {:.1} dB", -loud);
        for level in [-6.0, -24.0, -40.0, -54.0, -64.0] {
            let kept = cleaned_level_db(level);
            assert!((kept - loud).abs() < 2.0, "a mic at {level} dBFS kept {kept:.1} dB against {loud:.1} dB for a loud one");
        }
    }

    fn speechy(frames: usize) -> Vec<[f32; FRAME_SIZE]> {
        let mut state = 9u32;
        (0..frames)
            .map(|f| {
                std::array::from_fn(|i| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let t = (f * FRAME_SIZE + i) as f32 / SAMPLE_RATE as f32;
                    0.2 * (std::f32::consts::TAU * 180.0 * t).sin() + 0.02 * ((state >> 8) as f32 / (1u32 << 24) as f32 - 0.5)
                })
            })
            .collect()
    }

    #[test]
    fn zero_attenuation_returns_the_input_delayed() {
        let mut denoiser = Denoiser::new();
        denoiser.set_attenuation_limit(0.0);
        let input: Vec<f32> = speechy(20).concat();
        let mut output = Vec::new();
        for frame in input.chunks_exact(FRAME_SIZE) {
            let mut out = [0.0; FRAME_SIZE];
            denoiser.process(frame.try_into().unwrap(), &mut out);
            output.extend(out);
        }
        assert!(output[..ALGORITHM_DELAY].iter().all(|s| *s == 0.0));
        assert_eq!(&output[ALGORITHM_DELAY..], &input[..input.len() - ALGORITHM_DELAY]);
    }

    #[test]
    fn enhancement_stays_finite_and_reports_a_local_snr() {
        let mut denoiser = Denoiser::new();
        for frame in speechy(300) {
            let mut out = [0.0; FRAME_SIZE];
            let snr = denoiser.process(&frame, &mut out);
            assert!(snr.is_finite());
            assert!(out.iter().all(|s| s.is_finite()));
        }
    }

    #[test]
    fn digital_silence_puts_the_model_to_sleep_and_stays_silent() {
        let mut denoiser = Denoiser::new();
        for frame in speechy(50) {
            denoiser.process(&frame, &mut [0.0; FRAME_SIZE]);
        }
        let mut last = [1.0; FRAME_SIZE];
        let mut snr = 0.0;
        for _ in 0..20 {
            snr = denoiser.process(&[0.0; FRAME_SIZE], &mut last);
        }
        assert_eq!(snr, -15.0);
        assert!(last.iter().all(|s| *s == 0.0));
    }
}
