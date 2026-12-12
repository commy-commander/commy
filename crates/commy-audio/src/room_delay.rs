use crate::FRAME_SIZE;
use std::collections::BTreeMap;
use std::collections::VecDeque;

pub(crate) const BIN: i64 = FRAME_SIZE as i64;
const KEEP_BINS: usize = 1000;
const WINDOW_BINS: usize = 600;
const LOOK_EVERY_BINS: u32 = 100;
const EARLIEST_BINS: i64 = -50;
const LATEST_BINS: i64 = 300;
const CLEAR: f64 = 0.25;
const STANDS_OUT: f64 = 1.6;
const NEAR_BINS: i64 = 20;
const AGREE_BINS: i64 = 2;
const FLOOR: f64 = 1e-8;
const SMOOTH_BINS: i64 = 5;
const CHANGE_SPAN_BINS: i64 = 10;

#[derive(Default)]
pub(crate) struct DelayFinder {
    movie: VecDeque<(i64, f64)>,
    mic: VecDeque<(i64, f64)>,
    since_look: u32,
    last: Option<i64>,
}

fn level(samples: &[f32]) -> f64 {
    let power = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / samples.len().max(1) as f64;
    (power + FLOOR).log10()
}

fn keep(line: &mut VecDeque<(i64, f64)>, bin: i64, heard: f64) {
    line.push_back((bin, heard));
    while line.len() > KEEP_BINS {
        line.pop_front();
    }
}

impl DelayFinder {
    pub fn movie(&mut self, at: i64, samples: &[f32]) {
        keep(&mut self.movie, at.div_euclid(BIN), level(samples));
    }

    pub fn mic(&mut self, at: i64, samples: &[f32]) -> Option<i64> {
        keep(&mut self.mic, at.div_euclid(BIN), level(samples));
        self.since_look += 1;
        if self.since_look < LOOK_EVERY_BINS {
            return None;
        }
        self.since_look = 0;
        let found = self.best();
        let agreed = matches!((found, self.last), (Some(now), Some(before)) if (now - before).abs() <= AGREE_BINS);
        self.last = found;
        if agreed {
            self.last = None;
            found.map(|bins| bins * BIN)
        } else {
            None
        }
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }

    fn best(&self) -> Option<i64> {
        if self.mic.len() < WINDOW_BINS {
            return None;
        }
        let movie: BTreeMap<i64, f64> = self.movie.iter().copied().collect();
        let mut mic: BTreeMap<i64, (f64, u32)> = BTreeMap::new();
        for (bin, heard) in self.mic.iter().skip(self.mic.len() - WINDOW_BINS) {
            let slot = mic.entry(*bin).or_insert((0.0, 0));
            slot.0 += heard;
            slot.1 += 1;
        }
        let mic: BTreeMap<i64, f64> = mic.into_iter().map(|(bin, (sum, n))| (bin, sum / f64::from(n))).collect();
        [Scale::Frame, Scale::Spread].into_iter().find_map(|scale| standout_lag(&scale.changes(&mic), &scale.changes(&movie)))
    }
}

enum Scale {
    Frame,
    Spread,
}

impl Scale {
    fn changes(&self, line: &BTreeMap<i64, f64>) -> BTreeMap<i64, f64> {
        match self {
            Scale::Frame => changes(line, 1, 1),
            Scale::Spread => changes(line, SMOOTH_BINS, CHANGE_SPAN_BINS),
        }
    }
}

fn standout_lag(mic: &BTreeMap<i64, f64>, movie: &BTreeMap<i64, f64>) -> Option<i64> {
    let mic: Vec<(i64, f64)> = mic.iter().map(|(bin, change)| (*bin, *change)).collect();
    let scores: Vec<(i64, f64)> = (EARLIEST_BINS..=LATEST_BINS)
        .filter_map(|lag| alike(&mic, movie, lag).map(|score| (lag, score)))
        .collect();
    let &(lag, top) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let rival = scores
        .iter()
        .filter(|(other, _)| (other - lag).abs() > NEAR_BINS)
        .map(|(_, score)| *score)
        .fold(f64::NEG_INFINITY, f64::max);
    (top >= CLEAR && top >= rival * STANDS_OUT).then_some(lag)
}

fn smoothed(line: &BTreeMap<i64, f64>, bin: i64, over: i64) -> Option<f64> {
    let mut sum = 0.0;
    for back in 0..over {
        sum += line.get(&(bin - back))?;
    }
    Some(sum / over as f64)
}

fn changes(line: &BTreeMap<i64, f64>, over: i64, span: i64) -> BTreeMap<i64, f64> {
    line.keys()
        .filter_map(|&bin| Some((bin, smoothed(line, bin, over)? - smoothed(line, bin - span, over)?)))
        .collect()
}

fn alike(mic: &[(i64, f64)], movie: &BTreeMap<i64, f64>, lag: i64) -> Option<f64> {
    let pairs: Vec<(f64, f64)> = mic.iter().filter_map(|(bin, heard)| movie.get(&(bin - lag)).map(|played| (*heard, *played))).collect();
    if pairs.len() < WINDOW_BINS / 2 {
        return None;
    }
    let n = pairs.len() as f64;
    let (mean_a, mean_b) = pairs.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x / n, b + y / n));
    let (mut both, mut only_a, mut only_b) = (0.0, 0.0, 0.0);
    for (x, y) in &pairs {
        both += (x - mean_a) * (y - mean_b);
        only_a += (x - mean_a).powi(2);
        only_b += (y - mean_b).powi(2);
    }
    let spread = (only_a * only_b).sqrt();
    (spread > 1e-9).then(|| both / spread)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        }
    }

    fn scenes(bins: usize, seed: u64) -> Vec<f32> {
        let mut pick = Lcg(seed);
        let mut loud = 0.3;
        (0..bins)
            .map(|bin| {
                if bin % 17 == 0 {
                    loud = 0.02 + 0.5 * (pick.next() + 1.0) / 2.0;
                }
                loud
            })
            .collect()
    }

    fn frame(loud: f32, noise: &mut Lcg) -> Vec<f32> {
        (0..FRAME_SIZE).map(|_| loud * noise.next()).collect()
    }

    fn found_after(lag_bins: i64, mic_skips: bool) -> Option<i64> {
        let movie = scenes(3000, 7);
        let mut finder = DelayFinder::default();
        let mut noise = Lcg(3);
        let mut found = None;
        for bin in 0..3000i64 {
            finder.movie(bin * BIN, &frame(movie[bin as usize], &mut noise));
            let echo = movie.get((bin - lag_bins).max(0) as usize).copied().unwrap_or(0.0) * 0.3;
            let wobble = if mic_skips && bin % 7 == 0 { BIN / 2 } else { 0 };
            let heard: Vec<f32> = frame(echo, &mut noise).iter().map(|s| s + 0.002 * noise.next()).collect();
            if let Some(lag) = finder.mic(bin * BIN + wobble, &heard) {
                found = Some(lag);
                break;
            }
        }
        found
    }

    #[test]
    fn the_delay_of_the_tv_is_found_from_how_loud_the_movie_and_the_mic_are() {
        for lag_bins in [4, 37, 95, 210, -20] {
            assert_eq!(found_after(lag_bins, false), Some(lag_bins * BIN), "lag {lag_bins}");
        }
        assert_eq!(found_after(95, true), Some(95 * BIN));
    }

    #[test]
    fn nothing_is_found_while_the_mic_only_hears_someone_talking() {
        let movie = scenes(3000, 7);
        let mut finder = DelayFinder::default();
        let mut syllables = Lcg(11);
        let talking: Vec<f32> = (0..3000).map(|bin| 0.1 * (1.2 + (bin as f32 * 0.9).sin()) * (1.0 + 0.5 * syllables.next())).collect();
        let mut noise = Lcg(5);
        for bin in 0..3000i64 {
            finder.movie(bin * BIN, &frame(movie[bin as usize], &mut noise));
            let talk = talking[bin as usize];
            assert_eq!(finder.mic(bin * BIN, &frame(talk, &mut noise)), None, "bin {bin}");
        }
    }
}
