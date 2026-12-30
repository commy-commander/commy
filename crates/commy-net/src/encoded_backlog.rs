use crate::media::MediaPacket;
use std::collections::VecDeque;
use tokio::sync::mpsc;

pub(crate) const MAX_QUEUED_ENCODED_FRAMES: usize = 30;

#[derive(Default)]
pub(crate) struct EncodedBacklog {
    awaiting_keyframe: bool,
}

impl EncodedBacklog {
    pub(crate) fn thin(
        &mut self,
        mut batch: VecDeque<MediaPacket>,
        queue: &mut mpsc::UnboundedReceiver<MediaPacket>,
        ask_for_keyframe: impl FnOnce(),
    ) -> VecDeque<MediaPacket> {
        while let Ok(next) = queue.try_recv() {
            batch.push_back(next);
        }
        if let Some(newest_key) = batch.iter().rposition(MediaPacket::is_keyframe) {
            self.awaiting_keyframe = false;
            return drop_encoded_before(batch, newest_key);
        }
        let queued = batch.iter().filter(|packet| packet.is_encoded_video()).count();
        if queued > MAX_QUEUED_ENCODED_FRAMES && !self.awaiting_keyframe {
            self.awaiting_keyframe = true;
            ask_for_keyframe();
        }
        if self.awaiting_keyframe {
            batch.retain(|packet| !packet.is_encoded_video());
        }
        batch
    }
}

fn drop_encoded_before(batch: VecDeque<MediaPacket>, keep_from: usize) -> VecDeque<MediaPacket> {
    batch
        .into_iter()
        .enumerate()
        .filter(|(i, packet)| *i >= keep_from || !packet.is_encoded_video())
        .map(|(_, packet)| packet)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{EncodedFrame, VideoCodec};

    fn frame(seq: u64, keyframe: bool) -> MediaPacket {
        MediaPacket::EncodedVideo(EncodedFrame { seq, codec: VideoCodec::H264, keyframe, width: 3840, height: 2160, data: vec![seq as u8] })
    }

    fn audio(seq: u32) -> MediaPacket {
        MediaPacket::StreamAudio { seq, data: vec![1] }
    }

    fn queued(packets: Vec<MediaPacket>) -> mpsc::UnboundedReceiver<MediaPacket> {
        let (tx, rx) = mpsc::unbounded_channel();
        for packet in packets {
            tx.send(packet).unwrap();
        }
        rx
    }

    fn seqs(batch: &VecDeque<MediaPacket>) -> Vec<u64> {
        batch
            .iter()
            .map(|packet| match packet {
                MediaPacket::EncodedVideo(frame) => frame.seq,
                MediaPacket::StreamAudio { seq, .. } => 1000 + *seq as u64,
                _ => u64::MAX,
            })
            .collect()
    }

    #[test]
    fn a_short_backlog_of_frames_is_sent_whole_because_each_builds_on_the_last() {
        let mut backlog = EncodedBacklog::default();
        let mut queue = queued(vec![frame(2, false), audio(1), frame(3, false)]);
        let batch = backlog.thin(VecDeque::from([frame(1, false)]), &mut queue, || panic!("no keyframe needed"));
        assert_eq!(seqs(&batch), vec![1, 2, 1001, 3]);
    }

    #[test]
    fn a_queued_keyframe_lets_the_frames_before_it_go_but_keeps_the_sound() {
        let mut backlog = EncodedBacklog::default();
        let mut queue = queued(vec![frame(2, false), audio(1), frame(3, true), frame(4, false), audio(2), frame(5, true), frame(6, false)]);
        let batch = backlog.thin(VecDeque::from([frame(1, false)]), &mut queue, || panic!("a keyframe is already queued"));
        assert_eq!(seqs(&batch), vec![1001, 1002, 5, 6]);
    }

    #[test]
    fn a_long_backlog_without_a_keyframe_is_dropped_and_frames_wait_for_the_next_keyframe() {
        let mut backlog = EncodedBacklog::default();
        let mut asks = 0;
        let mut queue = queued((2..=MAX_QUEUED_ENCODED_FRAMES as u64 + 1).map(|seq| frame(seq, false)).chain([audio(1)]).collect());
        let batch = backlog.thin(VecDeque::from([frame(1, false)]), &mut queue, || asks += 1);
        assert_eq!(seqs(&batch), vec![1001]);
        assert_eq!(asks, 1);

        let batch = backlog.thin(VecDeque::from([frame(40, false)]), &mut queued(vec![]), || asks += 1);
        assert!(batch.is_empty(), "a frame that builds on a dropped one is useless to the viewer");
        assert_eq!(asks, 1, "one ask per gap");

        let batch = backlog.thin(VecDeque::from([frame(41, true)]), &mut queued(vec![frame(42, false)]), || asks += 1);
        assert_eq!(seqs(&batch), vec![41, 42]);
        let batch = backlog.thin(VecDeque::from([frame(43, false)]), &mut queued(vec![]), || asks += 1);
        assert_eq!(seqs(&batch), vec![43]);
        assert_eq!(asks, 1);
    }
}
