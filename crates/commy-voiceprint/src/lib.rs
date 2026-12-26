mod fbank;
mod net;

pub use net::{EMBEDDING_SIZE, ModelError};
use std::sync::{Arc, OnceLock};

pub const SAMPLE_RATE: u32 = 16_000;
pub const MIN_SAMPLES: usize = SAMPLE_RATE as usize / 4;

#[cfg(not(target_endian = "little"))]
compile_error!("commy-voiceprint weights require little-endian storage");

static WEIGHTS: &[u8] = include_bytes!("../weights/campplus.bin");
static MODEL: OnceLock<Arc<net::Model>> = OnceLock::new();

fn shared_model() -> Arc<net::Model> {
    MODEL.get_or_init(|| Arc::new(net::Model::parse(WEIGHTS).expect("the embedded CAM++ weights parse"))).clone()
}

pub type Embedding = [f32; EMBEDDING_SIZE];

pub struct VoicePrinter {
    model: Arc<net::Model>,
    fbank: fbank::Fbank,
}

impl Default for VoicePrinter {
    fn default() -> Self {
        Self::new()
    }
}

impl VoicePrinter {
    pub fn new() -> Self {
        Self { model: shared_model(), fbank: fbank::Fbank::new() }
    }

    pub fn embed(&mut self, samples: &[f32]) -> Option<Embedding> {
        if samples.len() < MIN_SAMPLES {
            return None;
        }
        let features = self.fbank.features(samples);
        let frames = fbank::frame_count(samples.len());
        Some(unit(self.model.embed(&features, frames)))
    }

    #[cfg(test)]
    fn embed_features(&self, features: &[f32], frames: usize) -> Embedding {
        self.model.embed(features, frames)
    }
}

pub fn unit(mut e: Embedding) -> Embedding {
    let norm = e.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in &mut e {
            *v /= norm;
        }
    }
    e
}

pub fn similarity(a: &Embedding, b: &Embedding) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floats(bytes: &[u8]) -> Vec<f32> {
        bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    #[test]
    fn the_network_matches_the_published_model() {
        let features = floats(include_bytes!("../testdata/features-98x80-f32le.bin"));
        let expected: Embedding = floats(include_bytes!("../testdata/embedding-512-f32le.bin")).try_into().unwrap();
        let got = VoicePrinter::new().embed_features(&features, 98);
        let error = got.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        let peak = expected.iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(error < 0.02 * peak, "largest difference {error} against a peak of {peak}");
        assert!(similarity(&unit(got), &unit(expected)) > 0.9995);
    }

    #[test]
    fn too_little_sound_gives_no_print() {
        assert!(VoicePrinter::new().embed(&vec![0.01; MIN_SAMPLES - 1]).is_none());
    }

    #[test]
    fn prints_are_unit_length() {
        let speech = speech_16k();
        let e = VoicePrinter::new().embed(&speech).unwrap();
        assert!((similarity(&e, &e) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn two_pieces_of_one_voice_agree_more_than_that_voice_and_a_tone() {
        let speech = speech_16k();
        let mut printer = VoicePrinter::new();
        let first = printer.embed(&speech[..speech.len() / 2]).unwrap();
        let second = printer.embed(&speech[speech.len() / 2..]).unwrap();
        let hum: Vec<f32> = (0..speech.len() / 2).map(|i| (i as f32 * 0.05).sin() * 0.05 + (i as f32 * 0.013).sin() * 0.05).collect();
        let tone = printer.embed(&hum).unwrap();
        assert!(similarity(&first, &second) > similarity(&first, &tone) + 0.2);
    }

    fn speech_16k() -> Vec<f32> {
        let pcm: Vec<f32> = include_bytes!("../../commy-dfn3/testdata/noisy-speech-48k-s16le.pcm")
            .chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
            .collect();
        pcm.chunks_exact(3).map(|c| c.iter().sum::<f32>() / 3.0).collect()
    }
}
