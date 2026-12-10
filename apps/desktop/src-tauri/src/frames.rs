use crate::lock_or_recover::LockOrRecover;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use commy_core::UserId;
use commy_net::EncodedFrame;

pub const MAX_QUEUED_CHUNKS: usize = 180;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkPush {
    Queued,
    WaitingForKeyframe,
    Overflowed,
}

#[derive(Default)]
struct ChunkQueue {
    chunks: VecDeque<EncodedFrame>,
    awaiting_keyframe: bool,
}

impl ChunkQueue {
    fn push(&mut self, frame: EncodedFrame) -> ChunkPush {
        if frame.keyframe {
            self.chunks.clear();
            self.awaiting_keyframe = false;
        } else if self.awaiting_keyframe {
            return ChunkPush::WaitingForKeyframe;
        }
        self.chunks.push_back(frame);
        if self.chunks.len() <= MAX_QUEUED_CHUNKS {
            return ChunkPush::Queued;
        }
        self.chunks.clear();
        self.awaiting_keyframe = true;
        ChunkPush::Overflowed
    }
}

#[derive(Default)]
pub struct FrameStore {
    latest: Mutex<HashMap<String, Vec<u8>>>,
    chunks: Mutex<HashMap<String, ChunkQueue>>,
}

impl FrameStore {
    pub fn put(&self, key: String, jpeg: Vec<u8>) {
        self.latest.lock_or_recover().insert(key, jpeg);
    }

    pub fn take(&self, key: &str) -> Option<Vec<u8>> {
        self.latest.lock_or_recover().remove(key)
    }

    pub fn push_chunk(&self, key: String, frame: EncodedFrame) -> ChunkPush {
        self.chunks.lock_or_recover().entry(key).or_default().push(frame)
    }

    pub fn take_chunks(&self, key: &str) -> Vec<u8> {
        let taken: Vec<EncodedFrame> = self
            .chunks
            .lock_or_recover()
            .get_mut(key)
            .map(|queue| queue.chunks.drain(..).collect())
            .unwrap_or_default();
        chunk_bytes(&taken)
    }

    pub fn forget(&self, key: &str) {
        self.latest.lock_or_recover().remove(key);
        self.chunks.lock_or_recover().remove(key);
    }
}

const CHUNK_HEADER_BYTES: usize = 1 + 8 + 4 + 4 + 4;

pub fn chunk_bytes(frames: &[EncodedFrame]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames.iter().map(|f| CHUNK_HEADER_BYTES + f.data.len()).sum());
    for frame in frames {
        out.push(u8::from(frame.keyframe));
        out.extend_from_slice(&frame.seq.to_le_bytes());
        out.extend_from_slice(&frame.width.to_le_bytes());
        out.extend_from_slice(&frame.height.to_le_bytes());
        out.extend_from_slice(&(frame.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&frame.data);
    }
    out
}

pub fn screen_key(user: UserId) -> String {
    format!("screen:{user}")
}

pub fn camera_key(user: UserId) -> String {
    format!("camera:{user}")
}

pub fn encoded_ready_payload(user: UserId, key: &str, frame: &EncodedFrame) -> serde_json::Value {
    let mut payload = ready_payload(user, key, Some(frame.seq), frame.width, frame.height);
    payload["codec"] = serde_json::json!(codec_name(frame.codec));
    payload
}

pub fn codec_name(codec: commy_net::VideoCodec) -> &'static str {
    match codec {
        commy_net::VideoCodec::H264 => "h264",
        commy_net::VideoCodec::NotKnownHere => "unknown",
    }
}

pub fn codec_named(name: &str) -> Option<commy_net::VideoCodec> {
    match name.trim().to_ascii_lowercase().as_str() {
        "h264" => Some(commy_net::VideoCodec::H264),
        _ => None,
    }
}

pub fn ready_payload(user: UserId, key: &str, seq: Option<u64>, width: u32, height: u32) -> serde_json::Value {
    let mut payload = serde_json::json!({
        "user": user.to_string(),
        "key": key,
        "width": width,
        "height": height,
    });
    if let Some(seq) = seq {
        payload["seq"] = serde_json::json!(seq);
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_frame_waits_and_each_is_taken_once() {
        let store = FrameStore::default();
        store.put("screen:a".into(), vec![1]);
        store.put("screen:a".into(), vec![2]);
        store.put("camera:a".into(), vec![9]);
        assert_eq!(store.take("screen:a"), Some(vec![2]));
        assert_eq!(store.take("screen:a"), None);
        assert_eq!(store.take("camera:a"), Some(vec![9]));
    }

    fn chunk(seq: u64, keyframe: bool) -> EncodedFrame {
        EncodedFrame { seq, codec: commy_net::VideoCodec::H264, keyframe, width: 3840, height: 2160, data: vec![seq as u8; 3] }
    }

    fn seqs_in(bytes: &[u8]) -> Vec<u64> {
        let mut seqs = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            seqs.push(u64::from_le_bytes(bytes[at + 1..at + 9].try_into().unwrap()));
            let len = u32::from_le_bytes(bytes[at + 17..at + 21].try_into().unwrap()) as usize;
            at += CHUNK_HEADER_BYTES + len;
        }
        seqs
    }

    #[test]
    fn compressed_frames_are_all_kept_in_order_until_taken() {
        let store = FrameStore::default();
        for (seq, key) in [(1, true), (2, false), (3, false)] {
            assert_eq!(store.push_chunk("screen:a".into(), chunk(seq, key)), ChunkPush::Queued);
        }
        assert_eq!(seqs_in(&store.take_chunks("screen:a")), vec![1, 2, 3]);
        assert!(store.take_chunks("screen:a").is_empty());
        assert!(store.take_chunks("screen:b").is_empty());
    }

    #[test]
    fn a_keyframe_replaces_frames_the_viewer_has_not_drawn_yet() {
        let store = FrameStore::default();
        store.push_chunk("screen:a".into(), chunk(1, true));
        store.push_chunk("screen:a".into(), chunk(2, false));
        store.push_chunk("screen:a".into(), chunk(3, true));
        assert_eq!(seqs_in(&store.take_chunks("screen:a")), vec![3]);
    }

    #[test]
    fn a_viewer_that_falls_far_behind_waits_for_the_next_keyframe() {
        let store = FrameStore::default();
        store.push_chunk("screen:a".into(), chunk(0, true));
        let pushes: Vec<ChunkPush> = (1..=MAX_QUEUED_CHUNKS as u64).map(|seq| store.push_chunk("screen:a".into(), chunk(seq, false))).collect();
        assert_eq!(pushes.last(), Some(&ChunkPush::Overflowed));
        assert!(store.take_chunks("screen:a").is_empty());
        assert_eq!(store.push_chunk("screen:a".into(), chunk(500, false)), ChunkPush::WaitingForKeyframe);
        assert_eq!(store.push_chunk("screen:a".into(), chunk(501, true)), ChunkPush::Queued);
        assert_eq!(store.push_chunk("screen:a".into(), chunk(502, false)), ChunkPush::Queued);
        assert_eq!(seqs_in(&store.take_chunks("screen:a")), vec![501, 502]);
    }

    #[test]
    fn chunks_carry_their_keyframe_flag_size_and_bytes() {
        let bytes = chunk_bytes(&[chunk(7, true)]);
        assert_eq!(bytes.len(), CHUNK_HEADER_BYTES + 3);
        assert_eq!(bytes[0], 1);
        assert_eq!(u32::from_le_bytes(bytes[9..13].try_into().unwrap()), 3840);
        assert_eq!(u32::from_le_bytes(bytes[13..17].try_into().unwrap()), 2160);
        assert_eq!(&bytes[21..], &[7, 7, 7]);
    }

    #[test]
    fn forgetting_a_stream_drops_its_picture_and_chunks() {
        let store = FrameStore::default();
        store.put("screen:a".into(), vec![1]);
        store.push_chunk("screen:a".into(), chunk(1, true));
        store.forget("screen:a");
        assert_eq!(store.take("screen:a"), None);
        assert!(store.take_chunks("screen:a").is_empty());
    }

    #[test]
    fn codec_names_match_what_the_viewer_page_reports() {
        assert_eq!(codec_named(" H264 "), Some(commy_net::VideoCodec::H264));
        assert_eq!(codec_named("av1"), None);
        let user = UserId::new();
        let payload = encoded_ready_payload(user, &screen_key(user), &chunk(4, false));
        assert_eq!(payload["codec"], "h264");
        assert_eq!(payload["seq"], 4);
        assert!(payload.get("jpeg").is_none());
    }

    #[test]
    fn the_ready_event_carries_no_picture() {
        let user = UserId::new();
        let payload = ready_payload(user, &screen_key(user), Some(7), 1600, 900);
        assert!(payload.get("jpeg").is_none());
        assert_eq!(payload["key"], format!("screen:{user}"));
        assert_eq!(payload["seq"], 7);
        assert_eq!(camera_key(user), format!("camera:{user}"));
    }
}
