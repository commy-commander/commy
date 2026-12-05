use chrono::{DateTime, Utc};
use crate::kit::JsonFile;
use commy_core::{ChannelId, ServerId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const KEPT_PER_SERVER: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseKind {
    Warn,
    Timeout,
    EndTimeout,
    Kick,
    Ban,
    Unban,
}

impl CaseKind {
    pub fn label(self) -> &'static str {
        match self {
            CaseKind::Warn => "Warning",
            CaseKind::Timeout => "Timeout",
            CaseKind::EndTimeout => "Timeout ended",
            CaseKind::Kick => "Kick",
            CaseKind::Ban => "Ban",
            CaseKind::Unban => "Unban",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    pub number: u32,
    pub kind: CaseKind,
    pub user: UserId,
    pub by: UserId,
    #[serde(default)]
    pub reason: Option<String>,
    pub at: DateTime<Utc>,
    #[serde(default)]
    pub until: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerCases {
    #[serde(default)]
    pub cases: Vec<Case>,
    #[serde(default)]
    pub next: u32,
    #[serde(default)]
    pub log_channel: Option<ChannelId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseBook {
    #[serde(default)]
    servers: BTreeMap<String, ServerCases>,
}

pub struct NewCase {
    pub kind: CaseKind,
    pub user: UserId,
    pub by: UserId,
    pub reason: Option<String>,
    pub at: DateTime<Utc>,
    pub until: Option<DateTime<Utc>>,
}

impl CaseBook {
    pub fn server(&self, server: ServerId) -> Option<&ServerCases> {
        self.servers.get(&server.to_string())
    }

    pub fn forget(&mut self, server: ServerId) -> bool {
        self.servers.remove(&server.to_string()).is_some()
    }

    fn server_mut(&mut self, server: ServerId) -> &mut ServerCases {
        self.servers.entry(server.to_string()).or_default()
    }

    pub fn record(&mut self, server: ServerId, case: NewCase) -> Case {
        let book = self.server_mut(server);
        book.next = book.next.max(book.cases.last().map_or(0, |c| c.number)) + 1;
        let case = Case {
            number: book.next,
            kind: case.kind,
            user: case.user,
            by: case.by,
            reason: case.reason,
            at: case.at,
            until: case.until,
        };
        book.cases.push(case.clone());
        let extra = book.cases.len().saturating_sub(KEPT_PER_SERVER);
        book.cases.drain(..extra);
        case
    }

    pub fn case(&self, server: ServerId, number: u32) -> Option<&Case> {
        self.server(server)?.cases.iter().find(|c| c.number == number)
    }

    pub fn latest_for(&self, server: ServerId, user: UserId, count: usize) -> Vec<&Case> {
        let Some(book) = self.server(server) else { return Vec::new() };
        let mut found: Vec<&Case> = book.cases.iter().rev().filter(|c| c.user == user).take(count).collect();
        found.reverse();
        found
    }

    pub fn log_channel(&self, server: ServerId) -> Option<ChannelId> {
        self.server(server)?.log_channel
    }

    pub fn set_log_channel(&mut self, server: ServerId, channel: Option<ChannelId>) {
        self.server_mut(server).log_channel = channel;
    }
}

pub type CaseFile = JsonFile<CaseBook>;

#[cfg(test)]
mod tests {
    use super::*;

    fn warn(user: UserId, by: UserId) -> NewCase {
        NewCase { kind: CaseKind::Warn, user, by, reason: Some("spam".into()), at: Utc::now(), until: None }
    }

    #[test]
    fn cases_count_up_per_server_and_survive_a_reload() {
        let (one, two) = (ServerId::new(), ServerId::new());
        let (user, by) = (UserId::new(), UserId::new());
        let mut book = CaseBook::default();
        assert_eq!(book.record(one, warn(user, by)).number, 1);
        assert_eq!(book.record(one, warn(user, by)).number, 2);
        assert_eq!(book.record(two, warn(user, by)).number, 1);
        book.set_log_channel(one, Some(ChannelId::new()));

        let dir = std::env::temp_dir().join(format!("commy-crew-cases-{}", UserId::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = CaseFile::new(dir.join("cases.json"));
        assert_eq!(file.load().unwrap(), CaseBook::default());
        file.save(&book).unwrap();
        let loaded = file.load().unwrap();
        assert_eq!(loaded, book);
        assert_eq!(loaded.case(one, 2).unwrap().reason.as_deref(), Some("spam"));
        assert_eq!(loaded.latest_for(one, user, 10).len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_newest_cases_are_kept_and_numbers_never_repeat() {
        let server = ServerId::new();
        let (user, by) = (UserId::new(), UserId::new());
        let mut book = CaseBook::default();
        for _ in 0..KEPT_PER_SERVER + 3 {
            book.record(server, warn(user, by));
        }
        let kept = &book.server(server).unwrap().cases;
        assert_eq!(kept.len(), KEPT_PER_SERVER);
        assert_eq!(kept[0].number, 4);
        assert_eq!(book.record(server, warn(user, by)).number, KEPT_PER_SERVER as u32 + 4);
        assert!(book.case(server, 1).is_none());
    }
}
