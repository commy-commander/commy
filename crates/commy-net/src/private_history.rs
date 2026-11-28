use commy_core::{DmMessage, UserProfile};
use commy_privacy::DeviceKey;
use commy_sync::{StreamKeys, StreamSecret};
use serde::{Deserialize, Serialize};

const MAILBOX_ROOT: &[u8; 32] = b"commy-private-history-mailbox-v1";
const MAILBOX: &str = "commy-private-history/v1";
pub const CHUNK_BYTES: usize = 40 * 1024;
pub const MAILBOX_TAIL: u32 = 2048;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryChunk {
    pub partner: UserProfile,
    pub messages: Vec<DmMessage>,
}

pub fn mailbox(device: &DeviceKey) -> StreamKeys {
    StreamSecret::derive(MAILBOX_ROOT, MAILBOX, &device.0).keys()
}

fn encoded(chunk: &HistoryChunk) -> Option<Vec<u8>> {
    commy_core::wire_layout::encode(chunk).ok()
}

pub fn chunks(partner: &UserProfile, messages: &[DmMessage]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut current = HistoryChunk { partner: partner.clone(), messages: Vec::new() };
    for message in messages {
        current.messages.push(message.clone());
        if encoded(&current).is_some_and(|bytes| bytes.len() <= CHUNK_BYTES) {
            continue;
        }
        let overflow = current.messages.pop();
        if let Some(bytes) = encoded(&current).filter(|_| !current.messages.is_empty()) {
            out.push(bytes);
        }
        current.messages = overflow.into_iter().collect();
        if encoded(&current).is_none_or(|bytes| bytes.len() > CHUNK_BYTES) {
            current.messages.clear();
        }
    }
    if let Some(bytes) = encoded(&current).filter(|_| !current.messages.is_empty()) {
        out.push(bytes);
    }
    out
}

pub fn decode(bytes: &[u8]) -> Option<HistoryChunk> {
    commy_core::wire_layout::decode(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::UserId;

    #[test]
    fn a_long_history_splits_into_chunks_that_fit_and_keep_every_message_in_order() {
        let partner = UserProfile::new("partner");
        let me = UserId::new();
        let messages: Vec<DmMessage> = (0..400).map(|n| DmMessage::new(me, partner.id, format!("message {n} {}", "x".repeat(300)))).collect();
        let parts = chunks(&partner, &messages);
        assert!(parts.len() > 1);
        let mut back = Vec::new();
        for part in &parts {
            assert!(part.len() <= CHUNK_BYTES);
            let chunk = decode(part).unwrap();
            assert_eq!(chunk.partner, partner);
            back.extend(chunk.messages);
        }
        assert_eq!(back, messages);
    }

    #[test]
    fn a_message_too_big_for_any_chunk_is_left_out() {
        let partner = UserProfile::new("partner");
        let me = UserId::new();
        let huge = DmMessage::new(me, partner.id, "y".repeat(CHUNK_BYTES * 2));
        let small = DmMessage::new(me, partner.id, "hello");
        let parts = chunks(&partner, &[small.clone(), huge, small.clone()]);
        let back: Vec<DmMessage> = parts.iter().flat_map(|part| decode(part).unwrap().messages).collect();
        assert_eq!(back, vec![small.clone(), small]);
    }

    #[test]
    fn nothing_to_copy_makes_no_chunks() {
        assert!(chunks(&UserProfile::new("partner"), &[]).is_empty());
    }

    #[test]
    fn each_device_has_its_own_mailbox() {
        assert_ne!(mailbox(&DeviceKey([1; 32])).id, mailbox(&DeviceKey([2; 32])).id);
        assert_eq!(mailbox(&DeviceKey([1; 32])).id, mailbox(&DeviceKey([1; 32])).id);
    }
}
