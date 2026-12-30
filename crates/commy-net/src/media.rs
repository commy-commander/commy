use commy_core::{ChannelId, UserId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MEDIA_ALPN: &[u8] = b"commy/media/1";

pub const MAX_MEDIA_FRAME: u32 = 4 * 1024 * 1024;

pub const MAX_INK_POINTS: usize = 64;

const INK_SCALE: f32 = u16::MAX as f32;

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("media frame of {0} bytes exceeds limit")]
    FrameTooLarge(u32),
    #[error("malformed media frame")]
    Malformed,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MediaHello {
    Voice { user: UserId, channel: ChannelId },
    ScreenSubscribe {
        user: UserId,
        channel: ChannelId,
        #[serde(default, with = "commy_core::wire_layout::later::screen_video_codecs")]
        video_codecs: Vec<VideoCodec>,
    },
    CameraSubscribe { user: UserId, channel: ChannelId },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MediaPacket {
    Voice { seq: u32, pcm: Vec<i16> },
    Video {
        seq: u64,
        width: u32,
        height: u32,
        jpeg: Vec<u8>,
    },
    Opus { seq: u32, data: Vec<u8> },
    StreamAudio { seq: u32, data: Vec<u8> },
    StreamAudioWanted,
    InkReady,
    InkAllowed { on: bool },
    Ink { mark: InkMark },
    InkFrom { user: UserId, mark: InkMark },
    EncodedVideo(EncodedFrame),
    KeyframeWanted,
    PetTalk { with: Option<UserId>, over: Option<TalkOver> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkOver {
    Quiet,
    TimeUp,
    Busy,
    OutOfCredit,
    KeyRefused,
    Unavailable,
    #[serde(other)]
    NotKnownHere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoCodec {
    H264,
    #[serde(other)]
    NotKnownHere,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncodedFrame {
    pub seq: u64,
    pub codec: VideoCodec,
    pub keyframe: bool,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl MediaHello {
    pub fn screen(user: UserId, channel: ChannelId, video_codecs: Vec<VideoCodec>) -> Self {
        let video_codecs = video_codecs.into_iter().filter(|codec| *codec != VideoCodec::NotKnownHere).collect();
        MediaHello::ScreenSubscribe { user, channel, video_codecs }
    }

    pub fn video_codecs(&self) -> &[VideoCodec] {
        match self {
            MediaHello::ScreenSubscribe { video_codecs, .. } => video_codecs,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceDatagram {
    Probe,
    Opus { seq: u32, data: Vec<u8> },
}

impl VoiceDatagram {
    pub fn encode(&self) -> Option<Vec<u8>> {
        postcard::to_stdvec(self).ok()
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        postcard::from_bytes(bytes).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InkMark {
    Point { x: u16, y: u16 },
    Line { stroke: u32, points: Vec<[u16; 2]> },
    Clear,
}

impl InkMark {
    pub fn is_valid(&self) -> bool {
        match self {
            InkMark::Line { points, .. } => !points.is_empty() && points.len() <= MAX_INK_POINTS,
            InkMark::Point { .. } | InkMark::Clear => true,
        }
    }
}

impl MediaPacket {
    pub(crate) fn payload_len(&self) -> usize {
        match self {
            MediaPacket::EncodedVideo(frame) => frame.data.len(),
            MediaPacket::Video { jpeg, .. } => jpeg.len(),
            MediaPacket::StreamAudio { data, .. } | MediaPacket::Opus { data, .. } => data.len(),
            _ => 0,
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self, MediaPacket::Video { .. })
    }

    pub fn is_encoded_video(&self) -> bool {
        matches!(self, MediaPacket::EncodedVideo(_))
    }

    pub fn is_keyframe(&self) -> bool {
        matches!(self, MediaPacket::EncodedVideo(frame) if frame.keyframe)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InkMarkView {
    pub kind: &'static str,
    pub stroke: u32,
    pub points: Vec<[f32; 2]>,
}

fn to_fraction(v: u16) -> f32 {
    v as f32 / INK_SCALE
}

fn from_fraction(v: f32) -> u16 {
    if !v.is_finite() {
        return 0;
    }
    (v.clamp(0.0, 1.0) * INK_SCALE).round() as u16
}

pub fn mark_view(mark: &InkMark) -> InkMarkView {
    match mark {
        InkMark::Point { x, y } => InkMarkView { kind: "point", stroke: 0, points: vec![[to_fraction(*x), to_fraction(*y)]] },
        InkMark::Line { stroke, points } => InkMarkView {
            kind: "line",
            stroke: *stroke,
            points: points.iter().map(|[x, y]| [to_fraction(*x), to_fraction(*y)]).collect(),
        },
        InkMark::Clear => InkMarkView { kind: "clear", stroke: 0, points: Vec::new() },
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct InkMarkInput {
    pub kind: String,
    #[serde(default)]
    pub stroke: u32,
    #[serde(default)]
    pub points: Vec<[f32; 2]>,
}

pub fn mark_from(input: &InkMarkInput) -> Option<InkMark> {
    let points: Vec<[u16; 2]> = input.points.iter().map(|[x, y]| [from_fraction(*x), from_fraction(*y)]).collect();
    let mark = match input.kind.as_str() {
        "point" => {
            let [x, y] = *points.first()?;
            InkMark::Point { x, y }
        }
        "line" if points.len() <= MAX_INK_POINTS => InkMark::Line { stroke: input.stroke, points },
        "clear" => InkMark::Clear,
        _ => return None,
    };
    mark.is_valid().then_some(mark)
}

pub async fn write_frame<W, T>(writer: &mut W, value: &T) -> Result<(), MediaError>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let mut bytes = vec![0u8; 4];
    bytes.extend(commy_core::wire_layout::encode(value).map_err(|_| MediaError::Malformed)?);
    let len = (bytes.len() - 4) as u32;
    if len > MAX_MEDIA_FRAME {
        return Err(MediaError::FrameTooLarge(len));
    }
    bytes[..4].copy_from_slice(&len.to_le_bytes());
    writer.write_all(&bytes).await?;
    Ok(())
}

pub async fn read_frame<R, T>(reader: &mut R) -> Result<Option<T>, MediaError>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    read_frame_capped(reader, MAX_MEDIA_FRAME).await
}

pub(crate) async fn read_frame_capped<R, T>(reader: &mut R, max: u32) -> Result<Option<T>, MediaError>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let Some(buf) = read_frame_bytes(reader, max).await? else {
        return Ok(None);
    };
    commy_core::wire_layout::decode(&buf)
        .map(Some)
        .map_err(|_| MediaError::Malformed)
}

pub(crate) async fn read_frame_bytes<R>(reader: &mut R, max: u32) -> Result<Option<Vec<u8>>, MediaError>
where
    R: AsyncRead + Unpin,
{
    let mut len_bytes = [0u8; 4];
    match reader.read_exact(&mut len_bytes).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_le_bytes(len_bytes);
    if len > max {
        return Err(MediaError::FrameTooLarge(len));
    }
    let mut buf = vec![0u8; len as usize];
    reader.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hello_then_packets_roundtrip() {
        let (mut client, mut server) = tokio::io::duplex(64 * 1024);
        let hello = MediaHello::Voice {
            user: UserId::new(),
            channel: ChannelId::new(),
        };
        let packet = MediaPacket::Voice {
            seq: 7,
            pcm: vec![0i16; 480],
        };

        write_frame(&mut client, &hello).await.unwrap();
        write_frame(&mut client, &packet).await.unwrap();
        drop(client);

        let got_hello: MediaHello = read_frame(&mut server).await.unwrap().unwrap();
        assert_eq!(got_hello, hello);
        let got_packet: MediaPacket = read_frame(&mut server).await.unwrap().unwrap();
        assert_eq!(got_packet, packet);
        let end: Option<MediaPacket> = read_frame(&mut server).await.unwrap();
        assert!(end.is_none());
    }

    #[test]
    fn appended_variants_leave_earlier_wire_tags_unchanged() {
        let wire_tag = |bytes: Vec<u8>| bytes[0];
        let (user, channel) = (UserId::new(), ChannelId::new());
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaHello::Voice { user, channel }).unwrap()), 0);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaHello::CameraSubscribe { user, channel }).unwrap()), 2);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::Voice { seq: 0, pcm: vec![] }).unwrap()), 0);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::Opus { seq: 0, data: vec![] }).unwrap()), 2);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::StreamAudio { seq: 0, data: vec![] }).unwrap()), 3);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::StreamAudioWanted).unwrap()), 4);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::InkReady).unwrap()), 5);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::InkAllowed { on: true }).unwrap()), 6);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::Ink { mark: InkMark::Clear }).unwrap()), 7);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::InkFrom { user, mark: InkMark::Clear }).unwrap()), 8);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::EncodedVideo(h264_frame(0, true))).unwrap()), 9);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::KeyframeWanted).unwrap()), 10);
        assert_eq!(wire_tag(postcard::to_stdvec(&MediaPacket::PetTalk { with: Some(user), over: None }).unwrap()), 11);
    }

    fn h264_frame(seq: u64, keyframe: bool) -> EncodedFrame {
        EncodedFrame { seq, codec: VideoCodec::H264, keyframe, width: 3840, height: 2160, data: vec![0, 0, 0, 1, 0x65, 7] }
    }

    #[derive(Debug, PartialEq, Deserialize)]
    enum HelloBeforeCodecs {
        Voice { user: UserId, channel: ChannelId },
        ScreenSubscribe { user: UserId, channel: ChannelId },
        CameraSubscribe { user: UserId, channel: ChannelId },
    }

    #[tokio::test]
    async fn a_codec_offer_reaches_new_sharers_and_older_sharers_still_read_the_hello() {
        let (user, channel) = (UserId::new(), ChannelId::new());
        let offer = MediaHello::screen(user, channel, vec![VideoCodec::H264]);
        let (mut a, mut b) = tokio::io::duplex(4096);
        write_frame(&mut a, &offer).await.unwrap();
        write_frame(&mut a, &offer).await.unwrap();
        let new: MediaHello = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(new.video_codecs(), &[VideoCodec::H264]);
        let old: HelloBeforeCodecs = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(old, HelloBeforeCodecs::ScreenSubscribe { user, channel });
    }

    #[tokio::test]
    async fn a_hello_from_an_older_viewer_offers_no_codecs() {
        let (user, channel) = (UserId::new(), ChannelId::new());
        let (mut a, mut b) = tokio::io::duplex(4096);
        let old_bytes = postcard::to_stdvec(&(1u8, user, channel)).unwrap();
        a.write_all(&(old_bytes.len() as u32).to_le_bytes()).await.unwrap();
        a.write_all(&old_bytes).await.unwrap();
        let got: MediaHello = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(got, MediaHello::screen(user, channel, Vec::new()));
        assert!(got.video_codecs().is_empty());
    }

    #[test]
    fn codecs_this_build_does_not_know_are_skipped_without_losing_the_rest() {
        let later_codec = postcard::to_stdvec(&vec![7u8, 0]).unwrap();
        let codecs: Vec<VideoCodec> = postcard::from_bytes(&later_codec).unwrap();
        assert_eq!(codecs, vec![VideoCodec::NotKnownHere, VideoCodec::H264]);
        let hello = MediaHello::screen(UserId::new(), ChannelId::new(), codecs);
        assert_eq!(hello.video_codecs(), &[VideoCodec::H264]);
    }

    #[tokio::test]
    async fn compressed_frames_and_keyframe_asks_roundtrip() {
        let (mut a, mut b) = tokio::io::duplex(64 * 1024);
        let sent = [MediaPacket::EncodedVideo(h264_frame(1, true)), MediaPacket::EncodedVideo(h264_frame(2, false)), MediaPacket::KeyframeWanted];
        for packet in &sent {
            write_frame(&mut a, packet).await.unwrap();
        }
        for packet in sent {
            let got: MediaPacket = read_frame(&mut b).await.unwrap().unwrap();
            assert!(!got.is_video(), "compressed frames are never thinned like JPEG frames");
            assert_eq!(got, packet);
        }
        assert!(MediaPacket::EncodedVideo(h264_frame(3, true)).is_keyframe());
        assert!(!MediaPacket::EncodedVideo(h264_frame(4, false)).is_keyframe());
    }

    #[tokio::test]
    async fn an_older_viewer_rejects_compressed_frames_so_sharers_send_them_only_on_offer() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        write_frame(&mut a, &MediaPacket::EncodedVideo(h264_frame(1, true))).await.unwrap();
        let old: Result<Option<PacketBeforeStreamAudio>, _> = read_frame(&mut b).await;
        assert!(matches!(old, Err(MediaError::Malformed)));
    }

    #[test]
    fn voice_datagrams_roundtrip_and_garbage_is_ignored() {
        assert_eq!(VoiceDatagram::Probe.encode().unwrap(), vec![0]);
        let opus = VoiceDatagram::Opus { seq: 300, data: vec![0x78, 1, 2] };
        let bytes = opus.encode().unwrap();
        assert_eq!(bytes[0], 1);
        assert_eq!(VoiceDatagram::decode(&bytes), Some(opus));
        assert_eq!(VoiceDatagram::decode(&[9, 9, 9]), None);
        assert_eq!(VoiceDatagram::decode(&[]), None);
    }

    #[test]
    fn ink_lines_carry_a_bounded_number_of_points() {
        let line = |n: usize| InkMark::Line { stroke: 1, points: vec![[0, 0]; n] };
        assert!(!line(0).is_valid());
        assert!(line(1).is_valid());
        assert!(line(MAX_INK_POINTS).is_valid());
        assert!(!line(MAX_INK_POINTS + 1).is_valid());
        assert!(InkMark::Point { x: u16::MAX, y: 0 }.is_valid());
    }

    #[tokio::test]
    async fn ink_kinds_roundtrip() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        let user = UserId::new();
        let sent = [
            MediaPacket::InkReady,
            MediaPacket::InkAllowed { on: true },
            MediaPacket::Ink { mark: InkMark::Line { stroke: 7, points: vec![[1, 2], [3, 4]] } },
            MediaPacket::InkFrom { user, mark: InkMark::Point { x: 9, y: 10 } },
        ];
        for packet in &sent {
            write_frame(&mut a, packet).await.unwrap();
        }
        for packet in sent {
            let got: MediaPacket = read_frame(&mut b).await.unwrap().unwrap();
            assert_eq!(got, packet);
        }
    }

    #[derive(Debug, PartialEq, Deserialize)]
    enum PacketBeforeStreamAudio {
        Voice { seq: u32, pcm: Vec<i16> },
        Video { seq: u64, width: u32, height: u32, jpeg: Vec<u8> },
        Opus { seq: u32, data: Vec<u8> },
    }

    #[tokio::test]
    async fn a_reader_without_the_stream_audio_kinds_rejects_them_so_senders_wait_to_be_asked() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        write_frame(&mut a, &MediaPacket::Opus { seq: 1, data: vec![9] }).await.unwrap();
        write_frame(&mut a, &MediaPacket::StreamAudio { seq: 2, data: vec![8] }).await.unwrap();
        let old: PacketBeforeStreamAudio = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(old, PacketBeforeStreamAudio::Opus { seq: 1, data: vec![9] });
        let unknown: Result<Option<PacketBeforeStreamAudio>, _> = read_frame(&mut b).await;
        assert!(matches!(unknown, Err(MediaError::Malformed)));
    }

    #[tokio::test]
    async fn stream_audio_kinds_roundtrip() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        write_frame(&mut a, &MediaPacket::StreamAudioWanted).await.unwrap();
        write_frame(&mut a, &MediaPacket::StreamAudio { seq: 3, data: vec![1, 2] }).await.unwrap();
        let first: MediaPacket = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(first, MediaPacket::StreamAudioWanted);
        assert!(!first.is_video());
        let second: MediaPacket = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(second, MediaPacket::StreamAudio { seq: 3, data: vec![1, 2] });
    }

    #[tokio::test]
    async fn opus_voice_roundtrip() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        let packet = MediaPacket::Opus { seq: 42, data: vec![0x78, 1, 2, 3] };
        write_frame(&mut a, &packet).await.unwrap();
        let got: MediaPacket = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(got, packet);
    }

    #[tokio::test]
    async fn video_frame_roundtrip() {
        let (mut a, mut b) = tokio::io::duplex(64 * 1024);
        let packet = MediaPacket::Video {
            seq: 1,
            width: 1280,
            height: 720,
            jpeg: vec![0xff, 0xd8, 0xff, 0xe0, 1, 2, 3],
        };
        write_frame(&mut a, &packet).await.unwrap();
        let got: MediaPacket = read_frame(&mut b).await.unwrap().unwrap();
        assert_eq!(got, packet);
    }

    #[tokio::test]
    async fn oversized_length_prefix_is_rejected() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let bogus = (MAX_MEDIA_FRAME + 1).to_le_bytes();
        tokio::io::AsyncWriteExt::write_all(&mut a, &bogus)
            .await
            .unwrap();
        let result: Result<Option<MediaPacket>, _> = read_frame(&mut b).await;
        assert!(matches!(result, Err(MediaError::FrameTooLarge(_))));
    }

    #[tokio::test]
    async fn garbage_payload_is_malformed() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        tokio::io::AsyncWriteExt::write_all(&mut a, &4u32.to_le_bytes())
            .await
            .unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut a, &[0xde, 0xad, 0xbe, 0xef])
            .await
            .unwrap();
        let result: Result<Option<MediaHello>, _> = read_frame(&mut b).await;
        assert!(matches!(result, Err(MediaError::Malformed)));
    }

    #[test]
    fn marks_convert_between_fractions_and_the_wire() {
        let input = |kind: &str, points: Vec<[f32; 2]>| InkMarkInput { kind: kind.into(), stroke: 3, points };
        assert_eq!(mark_from(&input("point", vec![[0.0, 1.0]])), Some(InkMark::Point { x: 0, y: u16::MAX }));
        assert_eq!(mark_from(&input("point", vec![[-2.0, f32::NAN]])), Some(InkMark::Point { x: 0, y: 0 }));
        assert_eq!(mark_from(&input("point", vec![])), None);
        assert_eq!(mark_from(&input("line", vec![[0.5, 0.5]; MAX_INK_POINTS + 1])), None);
        assert_eq!(mark_from(&input("line", vec![])), None);
        assert_eq!(mark_from(&input("clear", vec![])), Some(InkMark::Clear));
        assert_eq!(mark_from(&input("scribble", vec![])), None);
        let line = mark_from(&input("line", vec![[0.25, 0.75]])).unwrap();
        let view = mark_view(&line);
        assert_eq!(view.kind, "line");
        assert_eq!(view.stroke, 3);
        assert!((view.points[0][0] - 0.25).abs() < 0.001 && (view.points[0][1] - 0.75).abs() < 0.001);
    }
}
