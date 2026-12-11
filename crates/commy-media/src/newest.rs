use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

pub struct Newest<T> {
    slot: Mutex<Option<T>>,
    arrived: Condvar,
}

pub enum Waited<T> {
    Fresh(T),
    TimedOut,
    Abandoned,
}

impl<T> Newest<T> {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self { slot: Mutex::new(None), arrived: Condvar::new() })
    }

    pub fn put(&self, value: T) -> Option<T> {
        let replaced = self.slot.lock().unwrap_or_else(PoisonError::into_inner).replace(value);
        self.arrived.notify_one();
        replaced
    }

    pub fn wait(self: &Arc<Self>, limit: Duration) -> Waited<T> {
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut slot, _) = self
            .arrived
            .wait_timeout_while(slot, limit, |slot| slot.is_none() && Arc::strong_count(self) > 1)
            .unwrap_or_else(PoisonError::into_inner);
        match slot.take() {
            Some(value) => Waited::Fresh(value),
            None if Arc::strong_count(self) > 1 => Waited::TimedOut,
            None => Waited::Abandoned,
        }
    }

    pub fn is_abandoned(self: &Arc<Self>) -> bool {
        Arc::strong_count(self) == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_newest_value() {
        let newest = Newest::shared();
        assert!(newest.put(1).is_none());
        assert_eq!(newest.put(2), Some(1));
        assert!(matches!(newest.wait(Duration::ZERO), Waited::Fresh(2)));
    }

    #[test]
    fn times_out_when_nothing_arrives() {
        let newest = Newest::<u8>::shared();
        let _producer = newest.clone();
        assert!(matches!(newest.wait(Duration::from_millis(5)), Waited::TimedOut));
    }

    #[test]
    fn wakes_up_when_a_value_arrives() {
        let newest = Newest::shared();
        let producer = newest.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            producer.put(7);
        });
        assert!(matches!(newest.wait(Duration::from_secs(5)), Waited::Fresh(7)));
        thread.join().unwrap();
    }

    #[test]
    fn notices_when_the_other_side_is_gone() {
        let newest = Newest::<u8>::shared();
        let other = newest.clone();
        assert!(!other.is_abandoned());
        drop(newest);
        assert!(other.is_abandoned());
        assert!(matches!(other.wait(Duration::from_millis(5)), Waited::Abandoned));
    }
}
