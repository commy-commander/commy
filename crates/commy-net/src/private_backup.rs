use commy_core::DmMessage;
use commy_sync::{StreamKeys, StreamSecret};
use data_encoding::BASE32_NOPAD;
use serde::{Deserialize, Serialize};

const BACKUP_ROOT: &[u8; 32] = b"commy-private-backup-stream-v1!!";
const BACKUP: &str = "commy-private-backup/v1";
const GROUP: usize = 4;
pub const FULL_EVERY_MS: i64 = 30 * 24 * 60 * 60 * 1000;
pub const ADD_EVERY_MS: i64 = 6 * 60 * 60 * 1000;
pub const READ_TAIL: u32 = 20_000;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupKey(pub [u8; 32]);

impl std::fmt::Debug for BackupKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BackupKey(..)")
    }
}

impl BackupKey {
    pub fn generate() -> Self {
        Self(rand::random())
    }

    pub fn to_text(&self) -> String {
        let plain = BASE32_NOPAD.encode(&self.0);
        plain.as_bytes().chunks(GROUP).map(|group| std::str::from_utf8(group).unwrap_or_default()).collect::<Vec<_>>().join("-")
    }

    pub fn from_text(text: &str) -> Option<Self> {
        let cleaned: String = text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| match c.to_ascii_uppercase() {
                '0' => 'O',
                '1' => 'I',
                '8' => 'B',
                other => other,
            })
            .collect();
        let bytes = BASE32_NOPAD.decode(cleaned.as_bytes()).ok()?;
        Some(Self(bytes.try_into().ok()?))
    }

    pub fn stream(&self) -> StreamKeys {
        StreamSecret::derive(BACKUP_ROOT, BACKUP, &self.0).keys()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupState {
    pub key: BackupKey,
    pub full_ms: Option<i64>,
    pub done_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupDue {
    Nothing,
    Full,
    Since(i64),
}

impl BackupState {
    pub fn new(key: BackupKey) -> Self {
        Self { key, full_ms: None, done_ms: None }
    }

    pub fn due(&self, now_ms: i64) -> BackupDue {
        match (self.full_ms, self.done_ms) {
            (None, _) => BackupDue::Full,
            (Some(full), _) if now_ms - full >= FULL_EVERY_MS => BackupDue::Full,
            (Some(_), Some(done)) if now_ms - done >= ADD_EVERY_MS => BackupDue::Since(done),
            (Some(full), None) if now_ms - full >= ADD_EVERY_MS => BackupDue::Since(full),
            _ => BackupDue::Nothing,
        }
    }

    pub fn written(&mut self, due: BackupDue, now_ms: i64) {
        if due == BackupDue::Full {
            self.full_ms = Some(now_ms);
        }
        if due != BackupDue::Nothing {
            self.done_ms = Some(now_ms);
        }
    }
}

const OVERLAP_MS: i64 = 5 * 60 * 1000;

pub fn written_since(messages: &[DmMessage], since_ms: i64) -> Vec<DmMessage> {
    messages.iter().filter(|message| message.created_at.timestamp_millis() >= since_ms - OVERLAP_MS).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::{UserId, UserProfile};

    #[test]
    fn a_backup_key_reads_back_from_its_text_even_typed_loosely() {
        let key = BackupKey::generate();
        let text = key.to_text();
        assert_eq!(text.split('-').count(), 13);
        assert_eq!(BackupKey::from_text(&text), Some(key.clone()));
        assert_eq!(BackupKey::from_text(&text.to_lowercase().replace('-', " ")), Some(key.clone()));
        assert_eq!(BackupKey::from_text("not a key"), None);
        assert_eq!(format!("{key:?}"), "BackupKey(..)");
    }

    #[test]
    fn each_key_has_its_own_stream() {
        let one = BackupKey([1; 32]);
        assert_eq!(one.stream().id, BackupKey([1; 32]).stream().id);
        assert_ne!(one.stream().id, BackupKey([2; 32]).stream().id);
    }

    #[test]
    fn a_full_copy_comes_first_then_additions_then_a_full_copy_again() {
        let mut state = BackupState::new(BackupKey([3; 32]));
        assert_eq!(state.due(1_000), BackupDue::Full);
        state.written(BackupDue::Full, 1_000);
        assert_eq!(state.due(1_000 + ADD_EVERY_MS - 1), BackupDue::Nothing);
        assert_eq!(state.due(1_000 + ADD_EVERY_MS), BackupDue::Since(1_000));
        state.written(BackupDue::Since(1_000), 1_000 + ADD_EVERY_MS);
        assert_eq!(state.due(1_000 + 2 * ADD_EVERY_MS), BackupDue::Since(1_000 + ADD_EVERY_MS));
        assert_eq!(state.due(1_000 + FULL_EVERY_MS), BackupDue::Full);
    }

    #[test]
    fn additions_take_what_was_written_since_with_a_little_overlap() {
        let partner = UserProfile::new("partner");
        let me = UserId::new();
        let old = DmMessage::new(me, partner.id, "old");
        let new = DmMessage::new(me, partner.id, "new");
        let at = new.created_at.timestamp_millis();
        let mut older = old.clone();
        older.created_at = chrono::DateTime::from_timestamp_millis(at - 60 * 60 * 1000).unwrap();
        assert_eq!(written_since(&[older, new.clone()], at), vec![new]);
    }
}
