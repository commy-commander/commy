use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const LEAST_VIDEO_BITS_PER_SECOND: u32 = 500_000;

const RATE_WINDOW: Duration = Duration::from_millis(250);
const LONGEST_UNSENT: Duration = Duration::from_millis(400);
const ALWAYS_ROOM_FOR_BYTES: u64 = 64 * 1024;

const CROWDED_SHARE: f64 = 0.5;
const SETTLE_AFTER_CUT: Duration = Duration::from_secs(3);
const FIRST_RAISE_AFTER: Duration = Duration::from_secs(20);
const LAST_RAISE_AFTER: Duration = Duration::from_secs(120);
const CUT_TO: f64 = 0.7;
const RAISE_TO: f64 = 1.25;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkReading {
    pub held: Duration,
    pub sent_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct LinkMeter {
    held_micros: Arc<AtomicU64>,
    sent_bytes: Arc<AtomicU64>,
}

impl LinkMeter {
    pub fn read(&self) -> LinkReading {
        LinkReading {
            held: Duration::from_micros(self.held_micros.load(Ordering::Relaxed)),
            sent_bytes: self.sent_bytes.load(Ordering::Relaxed),
        }
    }

    pub fn held_for(&self, time: Duration) {
        self.held_micros.fetch_add(time.as_micros() as u64, Ordering::Relaxed);
    }

    fn sent(&self, total: u64) {
        self.sent_bytes.store(total, Ordering::Relaxed);
    }
}

#[derive(Debug)]
pub(crate) struct SendGauge {
    meter: LinkMeter,
    unsent: u64,
    sent_total: u64,
    window_started: Duration,
    window_sent: u64,
    bytes_per_second: u64,
}

impl SendGauge {
    pub(crate) fn new(meter: LinkMeter) -> Self {
        Self { meter, unsent: 0, sent_total: 0, window_started: Duration::ZERO, window_sent: 0, bytes_per_second: 0 }
    }

    pub(crate) fn wrote(&mut self, bytes: usize) {
        self.unsent += bytes as u64;
    }

    pub(crate) fn sent(&mut self, total: u64, now: Duration) {
        let fresh = total.saturating_sub(self.sent_total);
        self.sent_total = total;
        self.meter.sent(total);
        self.unsent = self.unsent.saturating_sub(fresh);
        self.window_sent += fresh;
        let elapsed = now.saturating_sub(self.window_started);
        if elapsed >= RATE_WINDOW {
            self.bytes_per_second = (self.window_sent as f64 / elapsed.as_secs_f64()) as u64;
            self.window_started = now;
            self.window_sent = 0;
        }
    }

    pub(crate) fn is_full(&self) -> bool {
        let room = (self.bytes_per_second as f64 * LONGEST_UNSENT.as_secs_f64()) as u64;
        self.unsent > room.max(ALWAYS_ROOM_FOR_BYTES)
    }
}

#[derive(Debug)]
pub struct LinkFit {
    limit: Option<u32>,
    raise_after: Duration,
    calm_since: Duration,
    settled_at: Duration,
    raised: bool,
    last: (Duration, LinkReading),
}

impl Default for LinkFit {
    fn default() -> Self {
        Self {
            limit: None,
            raise_after: FIRST_RAISE_AFTER,
            calm_since: Duration::ZERO,
            settled_at: Duration::ZERO,
            raised: false,
            last: (Duration::ZERO, LinkReading::default()),
        }
    }
}

impl LinkFit {
    pub fn limit(&self) -> Option<u32> {
        self.limit
    }

    pub fn observe(&mut self, reading: LinkReading, full_bits_per_second: u32, now: Duration) -> Option<u32> {
        let (before, earlier) = std::mem::replace(&mut self.last, (now, reading));
        let elapsed = now.saturating_sub(before).as_secs_f64();
        if elapsed <= 0.0 {
            return self.limit;
        }
        let crowded = reading.held.saturating_sub(earlier.held).as_secs_f64() / elapsed > CROWDED_SHARE;
        let carried = reading.sent_bytes.saturating_sub(earlier.sent_bytes) as f64 * 8.0 / elapsed;
        if crowded {
            self.calm_since = now;
            if now >= self.settled_at {
                self.cut(carried, now);
            }
        } else if self.limit.is_some() && now.saturating_sub(self.calm_since) >= self.raise_after {
            self.calm_since = now;
            self.raise(full_bits_per_second);
        }
        self.limit
    }

    fn cut(&mut self, carried: f64, now: Duration) {
        let from = self.limit.map_or(carried, |limit| carried.min(limit as f64));
        self.limit = Some(((from * CUT_TO).round() as u32).max(LEAST_VIDEO_BITS_PER_SECOND));
        self.settled_at = now + SETTLE_AFTER_CUT;
        if std::mem::take(&mut self.raised) {
            self.raise_after = (self.raise_after * 2).min(LAST_RAISE_AFTER);
        }
    }

    fn raise(&mut self, full_bits_per_second: u32) {
        self.raised = true;
        self.limit = self.limit.map(|limit| (limit as f64 * RAISE_TO) as u32).filter(|limit| *limit < full_bits_per_second);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: u32 = 3_600_000;

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    struct Link {
        fit: LinkFit,
        carries: u32,
        reading: LinkReading,
        now: u64,
        cuts: u32,
    }

    impl Link {
        fn carrying(bits_per_second: u32) -> Self {
            Self { fit: LinkFit::default(), carries: bits_per_second, reading: LinkReading::default(), now: 0, cuts: 0 }
        }

        fn run(&mut self, for_seconds: u64) -> Option<u32> {
            for _ in 0..for_seconds {
                self.now += 1;
                let before = self.fit.limit();
                let wanted = before.unwrap_or(FULL);
                self.reading.sent_bytes += u64::from(wanted.min(self.carries)) / 8;
                if wanted > self.carries {
                    self.reading.held += Duration::from_millis(900);
                }
                let after = self.fit.observe(self.reading, FULL, seconds(self.now));
                self.cuts += u32::from(after.unwrap_or(FULL) < wanted);
            }
            self.fit.limit()
        }
    }

    #[test]
    fn a_link_with_room_keeps_full_quality() {
        assert_eq!(Link::carrying(20_000_000).run(600), None);
    }

    #[test]
    fn a_crowded_link_gets_a_stream_smaller_than_it_carries() {
        let mut link = Link::carrying(2_000_000);
        assert_eq!(link.run(1), Some(1_400_000));
    }

    #[test]
    fn an_encoder_that_overshoots_is_cut_again_after_it_settles() {
        let mut fit = LinkFit::default();
        let mut reading = LinkReading::default();
        let mut limits = Vec::new();
        for now in 1..=7 {
            reading.held += seconds(1);
            reading.sent_bytes += 250_000;
            limits.push(fit.observe(reading, FULL, seconds(now)).unwrap());
        }
        assert_eq!(limits, vec![1_400_000, 1_400_000, 1_400_000, 980_000, 980_000, 980_000, 686_000]);
    }

    #[test]
    fn the_stream_never_shrinks_below_a_watchable_floor() {
        assert_eq!(Link::carrying(100_000).run(120), Some(LEAST_VIDEO_BITS_PER_SECOND));
    }

    #[test]
    fn full_quality_comes_back_once_the_link_recovers() {
        let mut link = Link::carrying(2_000_000);
        link.run(2);
        link.carries = 20_000_000;
        assert_eq!(link.run(120), None);
    }

    #[test]
    fn failed_raises_get_rarer() {
        let mut link = Link::carrying(2_000_000);
        link.run(600);
        assert!(link.cuts <= 8, "{} cuts in ten minutes", link.cuts);
        assert!(link.fit.limit().unwrap() >= 1_400_000);
    }

    #[test]
    fn a_gauge_is_full_when_the_link_needs_longer_than_the_limit_to_drain_it() {
        let mut gauge = SendGauge::new(LinkMeter::default());
        gauge.sent(0, seconds(0));
        gauge.wrote(1_000_000);
        gauge.sent(250_000, seconds(1));
        assert!(gauge.is_full(), "750 KB at 250 KB a second is three seconds behind");
        gauge.sent(950_000, seconds(2));
        assert!(!gauge.is_full());
        assert_eq!(gauge.meter.read().sent_bytes, 950_000);
    }

    #[test]
    fn a_quiet_link_always_takes_one_big_frame() {
        let mut gauge = SendGauge::new(LinkMeter::default());
        gauge.sent(100, seconds(10));
        gauge.wrote(60_000);
        assert!(!gauge.is_full());
        gauge.wrote(60_000);
        assert!(gauge.is_full());
    }
}
