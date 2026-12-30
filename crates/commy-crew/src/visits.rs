use commy_core::{ChannelId, ServerId, UserId};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub const VISIT_GOOD_FOR_MS: i64 = 30 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visit {
    pub by: UserId,
    pub channel: ChannelId,
    pub at: i64,
}

#[derive(Default)]
pub struct Visits {
    waiting: Mutex<BTreeMap<ServerId, Visit>>,
}

impl Visits {
    fn waiting(&self) -> MutexGuard<'_, BTreeMap<ServerId, Visit>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ask(&self, server: ServerId, visit: Visit) {
        self.waiting().insert(server, visit);
    }

    pub fn servers(&self) -> Vec<ServerId> {
        self.waiting().keys().copied().collect()
    }

    pub fn take(&self, server: ServerId, now: i64) -> Option<Visit> {
        self.waiting().remove(&server).filter(|visit| (now - visit.at).abs() <= VISIT_GOOD_FOR_MS)
    }

    pub fn tidy(&self, now: i64) {
        self.waiting().retain(|_, visit| (now - visit.at).abs() <= VISIT_GOOD_FOR_MS);
    }
}
