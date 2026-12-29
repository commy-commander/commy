use crate::FRAME_SIZE;
use nnnoiseless::DenoiseState;
use realfft::{RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::sync::Arc;

const I16_FULL_SCALE: f32 = 32767.0;
const BAND_EDGES_HZ: [f32; 13] = [200.0, 300.0, 400.0, 550.0, 700.0, 900.0, 1150.0, 1450.0, 1800.0, 2250.0, 2800.0, 3400.0, 4000.0];
const BANDS: usize = BAND_EDGES_HZ.len() - 1;
const HZ_PER_BIN: f32 = crate::SAMPLE_RATE as f32 / FRAME_SIZE as f32;
const RECENT_MOVIE_FRAMES: usize = 15;
const MATCH_FRAMES: usize = 40;
const MATCH_LAGS: usize = 10;
const MATCH_SAYS_MOVIE: f32 = 0.6;
const LOG_FLOOR: f32 = 1e-12;
const ROOM_TAIL_KEEP: f32 = 0.85;
const DIALOGUE_VAD: f32 = 0.85;
const DIALOGUE_HOLD_FRAMES: u32 = 30;
const TALK_OVER_DB: f32 = 10.0;
const TALK_A_BIT_OVER_DB: f32 = 5.0;
const HEARD_KEEP: f32 = 0.6;
const TALK_FRAMES_OF_LAST: (u32, u32) = (2, 4);
const COUPLING_ABOVE_MEDIAN: f32 = 0.6;
const TALK_BANDS: usize = 3;
const TALK_HOLD_FRAMES: u32 = 40;
const HEARD_FLOOR: f32 = 1e-9;
const MOVIE_FLOOR: f32 = 1e-10;
const COUPLING_START_DB: f32 = -10.0;
const COUPLING_STEP_DB: f32 = 1.0;
const COUPLING_WHILE_TALKING_DB: f32 = 0.02;
const LEARN_FIRST_FRAMES: u32 = 30;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct GateCount {
    pub dialogue: u64,
    pub dropped: u64,
}

#[derive(Clone, Copy)]
struct CoupledLine {
    heard: [f32; BANDS],
    coupling_db: [f32; BANDS],
    echo: [f32; BANDS],
}

impl CoupledLine {
    fn new() -> Self {
        Self { heard: [0.0; BANDS], coupling_db: [COUPLING_START_DB; BANDS], echo: [0.0; BANDS] }
    }

    fn smooth(&mut self, now: &[f32; BANDS]) {
        for (kept, band) in self.heard.iter_mut().zip(now) {
            *kept = *kept * HEARD_KEEP + band * (1.0 - HEARD_KEEP);
        }
    }

    fn learn(&mut self, movie: &[f32; BANDS], step: f32) -> bool {
        let mut learned_any = false;
        for ((coupling_db, heard), movie) in self.coupling_db.iter_mut().zip(&self.heard).zip(movie) {
            if *movie < MOVIE_FLOOR || *heard < HEARD_FLOOR {
                continue;
            }
            let ratio_db = 10.0 * (heard / movie).log10();
            *coupling_db += if ratio_db > *coupling_db { step * COUPLING_ABOVE_MEDIAN } else { -step * (1.0 - COUPLING_ABOVE_MEDIAN) };
            learned_any = true;
        }
        learned_any
    }

    fn talking_over(&mut self, movie: &[f32; BANDS], over_db: f32) -> bool {
        let over = 10f32.powf(over_db / 10.0);
        let mut louder = 0;
        for ((echo, heard), (movie, coupling_db)) in self.echo.iter_mut().zip(&self.heard).zip(movie.iter().zip(&self.coupling_db)) {
            let coupled = movie * 10f32.powf(coupling_db / 10.0);
            *echo = coupled.max(*echo * ROOM_TAIL_KEEP);
            if *heard > HEARD_FLOOR && *heard > *echo * over {
                louder += 1;
            }
        }
        louder >= TALK_BANDS
    }
}

pub(crate) struct DialogueGate {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    dialogue_finder: Box<DenoiseState<'static>>,
    pending: Vec<f32>,
    movie: VecDeque<([f32; BANDS], f32)>,
    raw: CoupledLine,
    left: CoupledLine,
    talk_history: u32,
    movie_log: VecDeque<[f32; BANDS]>,
    mic_log: VecDeque<[f32; BANDS]>,
    learned: u32,
    dialogue_for: u32,
    talk_for: u32,
    gain: f32,
    count: GateCount,
}

impl Default for DialogueGate {
    fn default() -> Self {
        Self::new()
    }
}

fn band_of(bin: usize) -> Option<usize> {
    let hz = bin as f32 * HZ_PER_BIN;
    BAND_EDGES_HZ.windows(2).position(|edge| hz >= edge[0] && hz < edge[1])
}

fn logged(bands: &[f32; BANDS]) -> [f32; BANDS] {
    bands.map(|band| 10.0 * band.max(LOG_FLOOR).log10())
}

fn keep_last(line: &mut VecDeque<[f32; BANDS]>, frame: [f32; BANDS], most: usize) {
    line.push_back(frame);
    while line.len() > most {
        line.pop_front();
    }
}

fn likeness(mic: &[[f32; BANDS]], movie: &[[f32; BANDS]]) -> f32 {
    let frames = mic.len() as f32;
    let (mut together, mut mic_spread, mut movie_spread) = (0.0f32, 0.0f32, 0.0f32);
    for band in 0..BANDS {
        let mic_mean = mic.iter().map(|f| f[band]).sum::<f32>() / frames;
        let movie_mean = movie.iter().map(|f| f[band]).sum::<f32>() / frames;
        for (a, b) in mic.iter().zip(movie) {
            let (x, y) = (a[band] - mic_mean, b[band] - movie_mean);
            together += x * y;
            mic_spread += x * x;
            movie_spread += y * y;
        }
    }
    if mic_spread <= f32::EPSILON || movie_spread <= f32::EPSILON {
        return 0.0;
    }
    together / (mic_spread * movie_spread).sqrt()
}

fn speech_chance(finder: &mut Box<DenoiseState<'static>>, samples: &[f32]) -> f32 {
    let scaled: Vec<f32> = samples.iter().map(|s| s * I16_FULL_SCALE).collect();
    let mut clean = vec![0.0f32; FRAME_SIZE];
    let vad = finder.process_frame(&mut clean, &scaled);
    if !vad.is_finite() || clean.iter().any(|s| !s.is_finite()) {
        *finder = DenoiseState::new();
        return 0.0;
    }
    vad
}

impl DialogueGate {
    pub fn new() -> Self {
        let window = (0..FRAME_SIZE).map(|n| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / FRAME_SIZE as f32).cos()).collect();
        Self {
            fft: RealFftPlanner::<f32>::new().plan_fft_forward(FRAME_SIZE),
            window,
            dialogue_finder: DenoiseState::new(),
            pending: Vec::with_capacity(FRAME_SIZE * 2),
            movie: VecDeque::with_capacity(RECENT_MOVIE_FRAMES + 1),
            raw: CoupledLine::new(),
            left: CoupledLine::new(),
            talk_history: 0,
            movie_log: VecDeque::with_capacity(MATCH_FRAMES + MATCH_LAGS + 1),
            mic_log: VecDeque::with_capacity(MATCH_FRAMES + 1),
            learned: 0,
            dialogue_for: 0,
            talk_for: 0,
            gain: 1.0,
            count: GateCount::default(),
        }
    }

    pub fn count(&self) -> GateCount {
        self.count
    }

    fn bands(&self, samples: &[f32]) -> [f32; BANDS] {
        let mut input: Vec<f32> = samples.iter().zip(&self.window).map(|(s, w)| s * w).collect();
        let mut spectrum = self.fft.make_output_vec();
        let mut out = [0.0f32; BANDS];
        if self.fft.process(&mut input, &mut spectrum).is_err() {
            return out;
        }
        for (bin, value) in spectrum.iter().enumerate() {
            if let Some(band) = band_of(bin) {
                out[band] += value.norm_sqr();
            }
        }
        out
    }

    fn hear_movie(&mut self, played: &[f32]) {
        self.pending.extend_from_slice(played);
        while self.pending.len() >= FRAME_SIZE {
            let frame: Vec<f32> = self.pending.drain(..FRAME_SIZE).collect();
            let vad = speech_chance(&mut self.dialogue_finder, &frame);
            let bands = self.bands(&frame);
            self.movie.push_back((bands, vad));
            keep_last(&mut self.movie_log, logged(&bands), MATCH_FRAMES + MATCH_LAGS);
            while self.movie.len() > RECENT_MOVIE_FRAMES {
                self.movie.pop_front();
            }
        }
    }

    fn recent_movie(&self) -> ([f32; BANDS], bool) {
        let mut loudest = [0.0f32; BANDS];
        let mut speaking = false;
        for (frame, vad) in &self.movie {
            speaking |= *vad >= DIALOGUE_VAD;
            for (most, band) in loudest.iter_mut().zip(frame) {
                *most = most.max(*band);
            }
        }
        (loudest, speaking)
    }

    fn mic_matches_movie(&self) -> f32 {
        if self.mic_log.len() < MATCH_FRAMES || self.movie_log.len() < MATCH_FRAMES {
            return 0.0;
        }
        let mic: Vec<[f32; BANDS]> = self.mic_log.iter().copied().collect();
        let movie: Vec<[f32; BANDS]> = self.movie_log.iter().copied().collect();
        (0..=movie.len() - MATCH_FRAMES)
            .map(|start| likeness(&mic, &movie[start..start + MATCH_FRAMES]))
            .fold(0.0, f32::max)
    }

    fn talk_seen(&mut self, talking: bool) -> bool {
        let (needed, of_last) = TALK_FRAMES_OF_LAST;
        self.talk_history = ((self.talk_history << 1) | u32::from(talking)) & ((1 << of_last) - 1);
        self.talk_history.count_ones() >= needed
    }

    fn learn(&mut self, movie: &[f32; BANDS], talking: bool) {
        let step = if talking && self.learned >= LEARN_FIRST_FRAMES { COUPLING_WHILE_TALKING_DB } else { COUPLING_STEP_DB };
        self.left.learn(movie, step);
        if self.raw.learn(movie, step) {
            self.learned = self.learned.saturating_add(1);
        }
    }

    pub fn process(&mut self, mic: &[f32], played: &[f32], out: &mut [f32]) {
        self.hear_movie(played);
        let now = self.bands(mic);
        self.raw.smooth(&now);
        let left_now = self.bands(out);
        self.left.smooth(&left_now);
        keep_last(&mut self.mic_log, logged(&now), MATCH_FRAMES);
        let (movie, speaking) = self.recent_movie();
        let raw_far_over = self.raw.talking_over(&movie, TALK_OVER_DB);
        let raw_a_bit_over = self.raw.talking_over(&movie, TALK_A_BIT_OVER_DB);
        let left_over = self.left.talking_over(&movie, TALK_OVER_DB);
        let cleared_says_talk = raw_a_bit_over && left_over;
        let louder = raw_far_over || cleared_says_talk;
        let matched = speaking && self.mic_matches_movie() >= MATCH_SAYS_MOVIE;
        let talking = self.talk_seen(louder && (!matched || cleared_says_talk));
        if talking {
            self.talk_for = TALK_HOLD_FRAMES;
        } else {
            self.talk_for = self.talk_for.saturating_sub(1);
        }
        self.learn(&movie, self.talk_for > 0 && !matched);
        if speaking {
            self.dialogue_for = DIALOGUE_HOLD_FRAMES;
        }
        let dialogue_on = self.dialogue_for > 0;
        self.dialogue_for = self.dialogue_for.saturating_sub(1);
        self.count.dialogue += u64::from(dialogue_on);
        let drop = dialogue_on && self.talk_for == 0 && self.learned >= LEARN_FIRST_FRAMES;
        self.count.dropped += u64::from(drop);
        self.fade_to(if drop { 0.0 } else { 1.0 }, out);
    }

    fn fade_to(&mut self, target: f32, out: &mut [f32]) {
        let start = self.gain;
        let len = out.len().max(1) as f32;
        for (n, sample) in out.iter_mut().enumerate() {
            *sample *= start + (target - start) * (n as f32 + 1.0) / len;
        }
        self.gain = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_band_edge_lands_in_one_band() {
        assert_eq!(band_of(1), None);
        assert_eq!(band_of(2), Some(0));
        assert_eq!(band_of(39), Some(BANDS - 1));
        assert_eq!(band_of(40), None);
    }

    #[test]
    fn with_no_movie_the_mic_passes_untouched() {
        let mut gate = DialogueGate::new();
        let mic: Vec<f32> = (0..FRAME_SIZE).map(|n| (n as f32 * 0.07).sin() * 0.1).collect();
        for _ in 0..500 {
            let mut out = mic.clone();
            gate.process(&mic, &[], &mut out);
            assert_eq!(out, mic);
        }
        assert_eq!(gate.count(), GateCount::default());
    }
}
