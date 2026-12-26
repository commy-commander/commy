use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const MELS: usize = 80;
const WINDOW: usize = 400;
const SHIFT: usize = 160;
const FFT: usize = 512;
const BINS: usize = FFT / 2 + 1;
const PREEMPHASIS: f32 = 0.97;
const LOW_HZ: f32 = 20.0;
const HIGH_HZ: f32 = 8000.0;
const FLOOR: f32 = f32::EPSILON;

pub struct Fbank {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    banks: Vec<(usize, Vec<f32>)>,
    frame: Vec<f32>,
    spectrum: Vec<realfft::num_complex::Complex<f32>>,
    scratch: Vec<realfft::num_complex::Complex<f32>>,
}

fn mel(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

fn povey_window() -> Vec<f32> {
    (0..WINDOW)
        .map(|n| {
            let hann = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / (WINDOW - 1) as f32).cos();
            hann.powf(0.85)
        })
        .collect()
}

fn mel_banks() -> Vec<(usize, Vec<f32>)> {
    let low = mel(LOW_HZ);
    let step = (mel(HIGH_HZ) - low) / (MELS + 1) as f32;
    let bin_mel: Vec<f32> = (0..BINS).map(|b| mel(b as f32 * 16_000.0 / FFT as f32)).collect();
    (0..MELS)
        .map(|m| {
            let (left, center, right) = (low + m as f32 * step, low + (m + 1) as f32 * step, low + (m + 2) as f32 * step);
            let weights: Vec<f32> = bin_mel.iter().map(|&b| ((b - left) / (center - left)).min((right - b) / (right - center)).max(0.0)).collect();
            let first = weights.iter().position(|w| *w > 0.0).unwrap_or(0);
            let last = weights.iter().rposition(|w| *w > 0.0).unwrap_or(first);
            (first, weights[first..=last].to_vec())
        })
        .collect()
}

pub fn frame_count(samples: usize) -> usize {
    if samples < WINDOW { 0 } else { 1 + (samples - WINDOW) / SHIFT }
}

impl Fbank {
    pub fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
        let spectrum = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        Self { fft, window: povey_window(), banks: mel_banks(), frame: vec![0.0; FFT], spectrum, scratch }
    }

    pub fn features(&mut self, samples: &[f32]) -> Vec<f32> {
        let frames = frame_count(samples.len());
        let mut out = vec![0.0f32; frames * MELS];
        for (f, row) in out.chunks_exact_mut(MELS).enumerate() {
            self.analyse(&samples[f * SHIFT..f * SHIFT + WINDOW], row);
        }
        subtract_mean(&mut out, frames);
        out
    }

    fn analyse(&mut self, piece: &[f32], row: &mut [f32]) {
        let mean = piece.iter().sum::<f32>() / WINDOW as f32;
        let frame = &mut self.frame;
        for (dst, src) in frame.iter_mut().zip(piece) {
            *dst = src - mean;
        }
        for i in (1..WINDOW).rev() {
            frame[i] -= PREEMPHASIS * frame[i - 1];
        }
        frame[0] -= PREEMPHASIS * frame[0];
        for (s, w) in frame.iter_mut().zip(&self.window) {
            *s *= w;
        }
        frame[WINDOW..].fill(0.0);
        self.fft.process_with_scratch(frame, &mut self.spectrum, &mut self.scratch).expect("the buffers fit the plan");
        for (value, (first, weights)) in row.iter_mut().zip(&self.banks) {
            let energy: f32 = weights.iter().zip(&self.spectrum[*first..]).map(|(w, c)| w * c.norm_sqr()).sum();
            *value = energy.max(FLOOR).ln();
        }
    }
}

fn subtract_mean(features: &mut [f32], frames: usize) {
    if frames == 0 {
        return;
    }
    let mut mean = [0.0f32; MELS];
    for row in features.chunks_exact(MELS) {
        for (m, v) in mean.iter_mut().zip(row) {
            *m += v;
        }
    }
    for m in &mut mean {
        *m /= frames as f32;
    }
    for row in features.chunks_exact_mut(MELS) {
        for (v, m) in row.iter_mut().zip(&mean) {
            *v -= m;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_the_kaldi_edge_rule() {
        assert_eq!(frame_count(399), 0);
        assert_eq!(frame_count(400), 1);
        assert_eq!(frame_count(16_000), 98);
    }

    #[test]
    fn each_band_averages_to_zero_over_the_window() {
        let tone: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.07).sin() * 0.1 + (i as f32 * 0.31).sin() * 0.02).collect();
        let f = Fbank::new().features(&tone);
        for m in 0..MELS {
            let sum: f32 = f.chunks_exact(MELS).map(|row| row[m]).sum();
            assert!(sum.abs() < 1e-2, "band {m} sums to {sum}");
        }
    }

    #[test]
    fn a_tone_lights_the_band_that_holds_it() {
        let hz = 1000.0;
        let tone: Vec<f32> = (0..4000).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / 16_000.0).sin() * 0.3).collect();
        let mut fbank = Fbank::new();
        let mut row = [0.0f32; MELS];
        fbank.analyse(&tone[..WINDOW], &mut row);
        let loudest = (0..MELS).max_by(|a, b| row[*a].total_cmp(&row[*b])).unwrap();
        let (first, weights) = &fbank.banks[loudest];
        let peak = first + weights.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert!((peak as f32 * 16_000.0 / FFT as f32 - hz).abs() < 100.0);
    }
}
