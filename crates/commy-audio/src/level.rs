use crate::codec::soft_limit;
use crate::{level_db, FRAME_SIZE, SAMPLE_RATE};

const MAX_BOOST_DB: f32 = 30.0;
const STARTING_BOOST_DB: f32 = 10.0;
const BOOST_RISE_DB_PER_SECOND: f32 = 10.0;
const BOOST_FALL_DB_PER_SECOND: f32 = 30.0;
const SPEECH_TARGET_DBFS: f32 = -20.0;
const SPEECH_AT: f32 = 0.7;
const SPEECH_LEVEL_SECONDS: f32 = 1.0;
const FIRST_SPEECH_FRAMES: u32 = 40;
const BACKGROUND_BELOW_SPEECH_DB: f32 = 12.0;
const BACKGROUND_PULL: f32 = 0.1;
const ABOVE_FLOOR_DB: f32 = 10.0;
const FLOOR_RISE_DB_PER_SECOND: f32 = 1.0;
const QUIETEST_DBFS: f32 = -90.0;
const FRAMES_PER_SECOND: f32 = SAMPLE_RATE as f32 / FRAME_SIZE as f32;

pub struct LevelControl {
    boost_db: f32,
    speech_power: f32,
    speech_frames: u32,
    floor_db: Option<f32>,
}

impl Default for LevelControl {
    fn default() -> Self {
        Self::new()
    }
}

impl LevelControl {
    pub fn new() -> Self {
        Self { boost_db: STARTING_BOOST_DB, speech_power: 0.0, speech_frames: 0, floor_db: None }
    }

    pub fn boost_db(&self) -> f32 {
        self.boost_db
    }

    pub fn process(&mut self, samples: &mut [f32], voice_probability: Option<f32>) {
        if samples.len() != FRAME_SIZE {
            return;
        }
        for s in samples.iter_mut() {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        let frame_db = level_db(samples);
        let speech = self.is_speech(frame_db, voice_probability);
        let before = self.boost_db;
        if speech {
            self.hear_speech(frame_db);
            self.boost_db = self.next_boost();
        }
        apply_boost(samples, before, self.boost_db);
    }

    fn is_speech(&mut self, frame_db: f32, voice_probability: Option<f32>) -> bool {
        let rise = FLOOR_RISE_DB_PER_SECOND / FRAMES_PER_SECOND;
        let floor = match self.floor_db {
            Some(floor) if frame_db >= floor => floor + rise,
            _ => frame_db.max(QUIETEST_DBFS),
        };
        self.floor_db = Some(floor);
        match voice_probability {
            Some(probability) => probability >= SPEECH_AT && frame_db > QUIETEST_DBFS,
            None => frame_db > floor + ABOVE_FLOOR_DB,
        }
    }

    fn hear_speech(&mut self, frame_db: f32) {
        let power = 10f32.powf(frame_db / 10.0);
        self.speech_frames = self.speech_frames.saturating_add(1);
        let weight = if self.speech_frames <= FIRST_SPEECH_FRAMES {
            1.0 / self.speech_frames as f32
        } else if self.sounds_like_background(frame_db) {
            BACKGROUND_PULL / (SPEECH_LEVEL_SECONDS * FRAMES_PER_SECOND)
        } else {
            1.0 / (SPEECH_LEVEL_SECONDS * FRAMES_PER_SECOND)
        };
        self.speech_power += (power - self.speech_power) * weight;
    }

    fn speech_db(&self) -> f32 {
        10.0 * self.speech_power.max(1e-12).log10()
    }

    fn sounds_like_background(&self, frame_db: f32) -> bool {
        frame_db < self.speech_db() - BACKGROUND_BELOW_SPEECH_DB
    }

    fn next_boost(&self) -> f32 {
        let wanted = (SPEECH_TARGET_DBFS - self.speech_db()).clamp(0.0, MAX_BOOST_DB);
        let rise = BOOST_RISE_DB_PER_SECOND / FRAMES_PER_SECOND;
        let fall = BOOST_FALL_DB_PER_SECOND / FRAMES_PER_SECOND;
        self.boost_db + (wanted - self.boost_db).clamp(-fall, rise)
    }
}

fn apply_boost(samples: &mut [f32], from_db: f32, to_db: f32) {
    let from = 10f32.powf(from_db / 20.0);
    let to = 10f32.powf(to_db / 20.0);
    let n = samples.len() as f32;
    for (i, s) in samples.iter_mut().enumerate() {
        let gain = from + (to - from) * (i as f32 + 1.0) / n;
        *s = soft_limit(*s * gain).clamp(-1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice_frame(amplitude: f32, frame: usize) -> Vec<f32> {
        (0..FRAME_SIZE)
            .map(|i| {
                let t = (frame * FRAME_SIZE + i) as f32 / SAMPLE_RATE as f32;
                amplitude * (2.0 * std::f32::consts::PI * 180.0 * t).sin()
            })
            .collect()
    }

    fn boost_after(seconds: usize, amplitude: f32, voice_probability: Option<f32>) -> f32 {
        let mut level = LevelControl::new();
        for frame in 0..seconds * FRAMES_PER_SECOND as usize {
            let mut samples = voice_frame(amplitude, frame);
            level.process(&mut samples, voice_probability);
        }
        level.boost_db()
    }

    #[test]
    fn broken_samples_never_reach_the_output() {
        let mut level = LevelControl::new();
        let mut frame = vec![0.2f32; FRAME_SIZE];
        frame[3] = f32::NAN;
        frame[4] = f32::INFINITY;
        for _ in 0..5 {
            let mut samples = frame.clone();
            level.process(&mut samples, Some(1.0));
            assert!(samples.iter().all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
        }
    }

    #[test]
    fn a_frame_of_the_wrong_size_is_left_alone() {
        let mut level = LevelControl::new();
        let mut samples = vec![0.01f32; 100];
        level.process(&mut samples, Some(1.0));
        assert!(samples.iter().all(|s| *s == 0.01));
    }

    #[test]
    fn a_quiet_voice_is_raised_toward_the_target_but_no_further_than_the_most_boost() {
        let boost = boost_after(5, 0.01, Some(0.9));
        assert!((boost - 23.0).abs() < 1.0, "a -43 dBFS voice got {boost:.1} dB");
        let boost = boost_after(5, 0.0005, Some(0.9));
        assert!((boost - MAX_BOOST_DB).abs() < 0.01, "a -69 dBFS voice got {boost:.1} dB");
    }

    #[test]
    fn a_loud_voice_is_never_turned_up_and_never_clips() {
        let mut level = LevelControl::new();
        let mut peak = 0.0f32;
        for frame in 0..300 {
            let mut samples = voice_frame(0.8, frame);
            level.process(&mut samples, Some(0.9));
            peak = samples.iter().fold(peak, |m, s| m.max(s.abs()));
        }
        assert!(level.boost_db() < 0.01, "a loud voice kept {:.1} dB", level.boost_db());
        assert!(peak <= 1.0);
    }

    fn talk_for(level: &mut LevelControl, seconds: usize, amplitude: f32, start: usize) -> usize {
        let frames = seconds * FRAMES_PER_SECOND as usize;
        for frame in start..start + frames {
            let mut samples = voice_frame(amplitude, frame);
            level.process(&mut samples, Some(0.9));
        }
        start + frames
    }

    #[test]
    fn a_quieter_voice_in_the_background_during_a_pause_barely_moves_the_boost() {
        let mut level = LevelControl::new();
        let next = talk_for(&mut level, 3, 0.07, 0);
        let settled = level.boost_db();
        talk_for(&mut level, 6, 0.006, next);
        let raised = level.boost_db() - settled;
        assert!(raised < 3.0, "six seconds of a voice 21 dB quieter raised the boost {raised:.1} dB");
    }

    #[test]
    fn a_voice_that_really_gets_quieter_is_still_followed() {
        let mut level = LevelControl::new();
        let next = talk_for(&mut level, 3, 0.07, 0);
        talk_for(&mut level, 40, 0.006, next);
        assert!(level.boost_db() > 15.0, "a voice that stayed 21 dB quieter for 40 s only got {:.1} dB", level.boost_db());
    }

    #[test]
    fn a_loud_first_word_is_turned_down_within_half_a_second() {
        let mut level = LevelControl::new();
        let frames = FRAMES_PER_SECOND as usize / 2;
        for frame in 0..frames {
            let mut samples = voice_frame(0.4, frame);
            level.process(&mut samples, Some(0.9));
        }
        assert!(level.boost_db() < 0.5, "half a second of a loud voice left {:.1} dB of boost", level.boost_db());
    }

    #[test]
    fn the_boost_rises_no_faster_than_ten_db_a_second() {
        let boost = boost_after(1, 0.0005, Some(0.9));
        assert!((boost - (STARTING_BOOST_DB + 10.0)).abs() < 0.2, "one second moved the boost to {boost:.1} dB");
    }

    #[test]
    fn frames_that_are_not_speech_leave_the_boost_where_it_is() {
        assert_eq!(boost_after(3, 0.01, Some(0.1)), STARTING_BOOST_DB);
    }

    #[test]
    fn without_a_voice_detector_frames_well_above_the_floor_count_as_speech() {
        let mut level = LevelControl::new();
        for frame in 0..200 {
            let mut hiss: Vec<f32> = (0..FRAME_SIZE).map(|i| 1e-4 * ((frame * FRAME_SIZE + i) as f32 * 0.7).sin()).collect();
            level.process(&mut hiss, None);
        }
        assert_eq!(level.boost_db(), STARTING_BOOST_DB, "steady hiss counted as speech");
        for frame in 0..500 {
            let mut samples = voice_frame(0.01, frame);
            level.process(&mut samples, None);
        }
        assert!((level.boost_db() - 23.0).abs() < 1.0, "a voice without a detector got {:.1} dB", level.boost_db());
    }
}
