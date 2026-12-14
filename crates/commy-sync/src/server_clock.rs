use std::sync::Mutex;

use n0_future::time::{Duration, Instant};

const TRUSTED_FOR: Duration = Duration::from_secs(10 * 60);

static KEPT: Mutex<Option<Reading>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reading {
    server_ms: i64,
    round_trip: Duration,
    heard: Instant,
}

impl Reading {
    pub(crate) fn new(stamped_ms: i64, asked: Instant, heard: Instant) -> Self {
        let round_trip = heard.saturating_duration_since(asked);
        Self { server_ms: stamped_ms + millis(round_trip / 2), round_trip, heard }
    }

    fn at(&self, now: Instant) -> i64 {
        self.server_ms + millis(now.saturating_duration_since(self.heard))
    }

    fn replaces(&self, kept: &Reading) -> bool {
        self.round_trip <= kept.round_trip || self.heard.saturating_duration_since(kept.heard) >= TRUSTED_FOR
    }
}

fn millis(span: Duration) -> i64 {
    i64::try_from(span.as_millis()).unwrap_or(i64::MAX)
}

fn kept_after(kept: Option<Reading>, heard: Reading) -> Reading {
    match kept {
        Some(kept) if !heard.replaces(&kept) => kept,
        _ => heard,
    }
}

pub(crate) fn note(heard: Reading) {
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *kept = Some(kept_after(*kept, heard));
}

pub fn server_now_ms() -> Option<i64> {
    let kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    kept.map(|reading| reading.at(Instant::now()))
}

pub fn offset_from(local_ms: i64) -> Option<i64> {
    server_now_ms().map(|server_ms| server_ms - local_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_clock_moves_on_from_the_stamp_by_half_the_round_trip() {
        let asked = Instant::now();
        let reading = Reading::new(1_000_000, asked, asked + Duration::from_millis(80));
        assert_eq!(reading.at(asked + Duration::from_millis(80)), 1_000_040);
        assert_eq!(reading.at(asked + Duration::from_millis(1_080)), 1_001_040);
    }

    #[test]
    fn a_quicker_answer_is_kept_over_a_slower_one() {
        let asked = Instant::now();
        let quick = Reading::new(5_000, asked, asked + Duration::from_millis(40));
        let slow = Reading::new(9_000, asked + Duration::from_secs(45), asked + Duration::from_millis(45_900));
        assert_eq!(kept_after(Some(quick), slow), quick);
        assert_eq!(kept_after(Some(slow), quick), quick);
        assert_eq!(kept_after(None, slow), slow);
    }

    #[test]
    fn an_old_reading_gives_way_after_ten_minutes() {
        let asked = Instant::now();
        let quick = Reading::new(5_000, asked, asked + Duration::from_millis(40));
        let later = asked + TRUSTED_FOR + Duration::from_secs(1);
        let slow = Reading::new(9_000, later, later + Duration::from_millis(300));
        assert_eq!(kept_after(Some(quick), slow), slow);
    }
}
