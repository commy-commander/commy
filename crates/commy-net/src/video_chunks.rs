use std::collections::VecDeque;

use crate::media::{EncodedFrame, VideoCodec};

pub const MAX_QUEUED_CHUNKS: usize = 180;
pub const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;
pub const CHUNK_HEADER_BYTES: usize = 1 + 8 + 4 + 4 + 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkPush {
    Queued,
    WaitingForKeyframe,
    Overflowed,
}

#[derive(Default)]
pub struct ChunkQueue {
    chunks: VecDeque<EncodedFrame>,
    queued_bytes: usize,
    awaiting_keyframe: bool,
}

impl ChunkQueue {
    pub fn push(&mut self, frame: EncodedFrame) -> ChunkPush {
        if frame.keyframe {
            self.clear();
            self.awaiting_keyframe = false;
        } else if self.awaiting_keyframe {
            return ChunkPush::WaitingForKeyframe;
        }
        self.queued_bytes += frame.data.len();
        self.chunks.push_back(frame);
        if self.chunks.len() <= MAX_QUEUED_CHUNKS && self.queued_bytes <= MAX_QUEUED_BYTES {
            return ChunkPush::Queued;
        }
        self.clear();
        self.awaiting_keyframe = true;
        ChunkPush::Overflowed
    }

    pub fn take_bytes(&mut self) -> Vec<u8> {
        let taken: Vec<EncodedFrame> = self.chunks.drain(..).collect();
        self.queued_bytes = 0;
        chunk_bytes(&taken)
    }

    fn clear(&mut self) {
        self.chunks.clear();
        self.queued_bytes = 0;
    }
}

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

pub fn codec_name(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "h264",
        VideoCodec::NotKnownHere => "unknown",
    }
}

pub fn codec_named(name: &str) -> Option<VideoCodec> {
    match name.trim().to_ascii_lowercase().as_str() {
        "h264" => Some(VideoCodec::H264),
        _ => None,
    }
}

pub fn codecs_named(names: &[String]) -> Vec<VideoCodec> {
    let mut known: Vec<VideoCodec> = names.iter().filter_map(|name| codec_named(name)).collect();
    known.dedup();
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(seq: u64, keyframe: bool) -> EncodedFrame {
        EncodedFrame { seq, codec: VideoCodec::H264, keyframe, width: 3840, height: 2160, data: vec![seq as u8; 3] }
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
    fn a_queue_hands_over_its_chunks_once() {
        let mut queue = ChunkQueue::default();
        assert_eq!(queue.push(chunk(1, true)), ChunkPush::Queued);
        assert_eq!(queue.push(chunk(2, false)), ChunkPush::Queued);
        assert_eq!(queue.take_bytes().len(), 2 * (CHUNK_HEADER_BYTES + 3));
        assert!(queue.take_bytes().is_empty());
    }

    #[test]
    fn a_queue_that_holds_too_many_bytes_drops_everything_and_waits_for_a_keyframe() {
        let mut queue = ChunkQueue::default();
        let big = |seq, keyframe| EncodedFrame { data: vec![0; 4 * 1024 * 1024], ..chunk(seq, keyframe) };
        assert_eq!(queue.push(big(1, true)), ChunkPush::Queued);
        let pushes: Vec<ChunkPush> = (2..=9).map(|seq| queue.push(big(seq, false))).collect();
        assert_eq!(pushes.last(), Some(&ChunkPush::Overflowed), "{pushes:?}");
        assert!(queue.take_bytes().is_empty());
        assert_eq!(queue.push(chunk(10, false)), ChunkPush::WaitingForKeyframe);
        assert_eq!(queue.push(chunk(11, true)), ChunkPush::Queued);
        assert_eq!(queue.take_bytes().len(), CHUNK_HEADER_BYTES + 3);
    }

    #[test]
    fn codec_names_match_what_the_viewer_page_reports() {
        assert_eq!(codec_named(" H264 "), Some(VideoCodec::H264));
        assert_eq!(codec_named("av1"), None);
        assert_eq!(codec_name(VideoCodec::H264), "h264");
        assert_eq!(codecs_named(&["h264".into(), "H264".into(), "vp9".into()]), vec![VideoCodec::H264]);
    }
}
