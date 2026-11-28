use crate::device::{Device, Request};
use crate::encode::query;
use crate::library::Item;
use serde::Deserialize;

const DIRECT_CONTAINERS: [&str; 3] = ["mp4", "m4v", "mov"];
const DIRECT_AUDIO: [&str; 3] = ["aac", "mp3", "opus"];
const HLS_CLIENT_PROFILE: &str = "Generic";
const HLS_PROFILE: &str = "add-transcode-target(type=videoProfile&context=streaming&protocol=hls&container=mpegts&videoCodec=h264&audioCodec=aac,mp3)";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub hevc: bool,
    pub max_kbps: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stream {
    Direct { url: String },
    Hls { url: String, session: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    Playing,
    Paused,
    Stopped,
}

impl PlayState {
    fn name(self) -> &'static str {
        match self {
            PlayState::Playing => "playing",
            PlayState::Paused => "paused",
            PlayState::Stopped => "stopped",
        }
    }
}

fn at(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

fn lower(value: &Option<String>) -> String {
    value.as_deref().unwrap_or("").to_ascii_lowercase()
}

fn plays_directly(item: &Item, fit: Fit) -> Option<&str> {
    let media = item.media.first()?;
    let part = media.parts.first()?;
    let video = lower(&media.video_codec);
    let video_ok = video == "h264" || (fit.hevc && video == "hevc");
    let container_ok = DIRECT_CONTAINERS.contains(&lower(&media.container).as_str());
    let audio_ok = DIRECT_AUDIO.contains(&lower(&media.audio_codec).as_str());
    let rate_ok = match (fit.max_kbps, media.bitrate) {
        (Some(limit), Some(rate)) => rate <= limit,
        _ => true,
    };
    (video_ok && container_ok && audio_ok && rate_ok).then_some(part.key.as_str())
}

pub fn direct_url(base: &str, token: &str, part_key: &str) -> String {
    at(base, &format!("{part_key}?{}", query(&[("X-Plex-Token", token)])))
}

pub fn hls_url(device: &Device, base: &str, token: &str, rating_key: &str, session: &str, fit: Fit) -> String {
    let path = format!("/library/metadata/{rating_key}");
    let bitrate = fit.max_kbps.map(|kbps| kbps.to_string());
    let mut pairs = vec![
        ("path", path.as_str()),
        ("protocol", "hls"),
        ("mediaIndex", "0"),
        ("partIndex", "0"),
        ("directPlay", "0"),
        ("directStream", "1"),
        ("directStreamAudio", "1"),
        ("fastSeek", "1"),
        ("copyts", "1"),
        ("subtitles", "burn"),
        ("session", session),
        ("X-Plex-Session-Identifier", session),
        ("X-Plex-Client-Identifier", device.client_id.as_str()),
        ("X-Plex-Product", device.product.as_str()),
        ("X-Plex-Platform", device.platform.as_str()),
        ("X-Plex-Client-Profile-Name", HLS_CLIENT_PROFILE),
        ("X-Plex-Client-Profile-Extra", HLS_PROFILE),
    ];
    if let Some(kbps) = bitrate.as_deref() {
        pairs.push(("maxVideoBitrate", kbps));
    }
    pairs.push(("X-Plex-Token", token));
    at(base, &format!("/video/:/transcode/universal/start.m3u8?{}", query(&pairs)))
}

pub fn choose_stream(device: &Device, base: &str, token: &str, item: &Item, session: &str, fit: Fit) -> Stream {
    match plays_directly(item, fit) {
        Some(part) => Stream::Direct { url: direct_url(base, token, part) },
        None => Stream::Hls { url: hls_url(device, base, token, &item.rating_key, session, fit), session: session.into() },
    }
}

pub fn stop_transcode(device: &Device, base: &str, token: &str, session: &str) -> Request {
    device.get(at(base, &format!("/video/:/transcode/universal/stop?{}", query(&[("session", session)]))), Some(token))
}

pub fn device_session(device: &Device) -> Option<String> {
    let id: String = device.client_id.chars().filter(char::is_ascii_alphanumeric).take(24).collect();
    (id.len() >= 16).then_some(id)
}

pub fn now_playing(device: &Device, base: &str, token: &str) -> Request {
    device.get(at(base, "/status/sessions"), Some(token))
}

#[derive(Deserialize)]
struct Playing {
    #[serde(rename = "MediaContainer")]
    container: PlayingContainer,
}

#[derive(Deserialize, Default)]
struct PlayingContainer {
    #[serde(default, rename = "Metadata")]
    metadata: Vec<PlayingItem>,
}

#[derive(Deserialize)]
struct PlayingItem {
    #[serde(rename = "Player")]
    player: Option<Player>,
    #[serde(rename = "TranscodeSession")]
    transcode: Option<Transcode>,
}

#[derive(Deserialize)]
struct Player {
    #[serde(rename = "machineIdentifier")]
    machine: Option<String>,
}

#[derive(Deserialize)]
struct Transcode {
    key: Option<String>,
}

pub fn own_transcodes(body: &str, client_id: &str) -> Vec<String> {
    let Ok(playing) = serde_json::from_str::<Playing>(body) else { return Vec::new() };
    playing
        .container
        .metadata
        .into_iter()
        .filter(|item| item.player.as_ref().and_then(|p| p.machine.as_deref()) == Some(client_id))
        .filter_map(|item| item.transcode?.key)
        .filter_map(|key| key.rsplit('/').next().filter(|id| !id.is_empty()).map(str::to_string))
        .collect()
}

pub fn timeline(device: &Device, base: &str, token: &str, item: &Item, state: PlayState, position_ms: u64) -> Request {
    let key = format!("/library/metadata/{}", item.rating_key);
    let time = position_ms.to_string();
    let duration = item.duration.unwrap_or(0).to_string();
    let pairs = [("ratingKey", item.rating_key.as_str()), ("key", key.as_str()), ("state", state.name()), ("time", time.as_str()), ("duration", duration.as_str())];
    device.get(at(base, &format!("/:/timeline?{}", query(&pairs))), Some(token))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::sample;
    use crate::library::parse_items;

    const BASE: &str = "https://a.plex.direct:32400";

    fn film(container: &str, video: &str, audio: &str, bitrate: u32) -> Item {
        let body = format!(
            r#"{{"MediaContainer":{{"Metadata":[{{"ratingKey":"4512","type":"movie","title":"Night Train","duration":6120000,
            "Media":[{{"container":"{container}","videoCodec":"{video}","audioCodec":"{audio}","bitrate":{bitrate},"Part":[{{"key":"/library/parts/88/1/file.{container}"}}]}}]}}]}}}}"#
        );
        parse_items(&body).unwrap().remove(0)
    }

    const ANY: Fit = Fit { hevc: false, max_kbps: None };

    #[test]
    fn web_friendly_files_play_straight_from_the_server() {
        let stream = choose_stream(&sample(), BASE, "t", &film("mp4", "h264", "aac", 4000), "s1", ANY);
        assert_eq!(stream, Stream::Direct { url: "https://a.plex.direct:32400/library/parts/88/1/file.mp4?X-Plex-Token=t".into() });
    }

    #[test]
    fn everything_else_asks_the_server_for_hls() {
        let device = sample();
        for item in [film("mkv", "h264", "aac", 4000), film("mp4", "hevc", "aac", 4000), film("mp4", "h264", "eac3", 4000)] {
            assert!(matches!(choose_stream(&device, BASE, "t", &item, "s1", ANY), Stream::Hls { session, .. } if session == "s1"));
        }
        let hevc = Fit { hevc: true, max_kbps: None };
        assert!(matches!(choose_stream(&device, BASE, "t", &film("mp4", "hevc", "aac", 4000), "s1", hevc), Stream::Direct { .. }));
    }

    #[test]
    fn a_bitrate_cap_sends_big_files_through_the_transcoder() {
        let capped = Fit { hevc: false, max_kbps: Some(3000) };
        let Stream::Hls { url, .. } = choose_stream(&sample(), BASE, "t", &film("mp4", "h264", "aac", 8000), "s2", capped) else { panic!("expected hls") };
        assert!(url.starts_with("https://a.plex.direct:32400/video/:/transcode/universal/start.m3u8?path=%2Flibrary%2Fmetadata%2F4512&protocol=hls"));
        assert!(url.contains("&maxVideoBitrate=3000&"));
        assert!(url.contains("&session=s2&"));
        assert!(url.contains("&X-Plex-Client-Profile-Name=Generic&"));
        assert!(url.contains("X-Plex-Client-Profile-Extra=add-transcode-target%28type%3DvideoProfile"));
        assert!(url.ends_with("&X-Plex-Token=t"));
    }

    #[test]
    fn progress_and_stops_are_reported_to_the_viewers_own_server() {
        let item = film("mp4", "h264", "aac", 4000);
        let report = timeline(&sample(), BASE, "t", &item, PlayState::Paused, 61_000);
        assert_eq!(report.url, "https://a.plex.direct:32400/:/timeline?ratingKey=4512&key=%2Flibrary%2Fmetadata%2F4512&state=paused&time=61000&duration=6120000");
        assert!(stop_transcode(&sample(), BASE, "t", "s1").url.ends_with("/video/:/transcode/universal/stop?session=s1"));
    }

    #[test]
    fn only_this_devices_transcodes_are_picked_for_stopping() {
        let me = sample().client_id;
        let body = format!(
            r#"{{"MediaContainer":{{"size":4,"Metadata":[
            {{"ratingKey":"1","Player":{{"machineIdentifier":"{me}"}},"TranscodeSession":{{"key":"/transcode/sessions/aa11"}}}},
            {{"ratingKey":"2","Player":{{"machineIdentifier":"someone-else"}},"TranscodeSession":{{"key":"/transcode/sessions/bb22"}}}},
            {{"ratingKey":"3","Player":{{"machineIdentifier":"{me}"}}}},
            {{"ratingKey":"4","Player":{{"machineIdentifier":"{me}"}},"TranscodeSession":{{"key":"/transcode/sessions/cc33"}}}}]}}}}"#
        );
        assert_eq!(own_transcodes(&body, &me), vec!["aa11".to_string(), "cc33".to_string()]);
        assert!(own_transcodes(r#"{"MediaContainer":{"size":0}}"#, &me).is_empty());
        assert!(own_transcodes("not json", &me).is_empty());
        assert_eq!(device_session(&sample()).as_deref(), Some("c0ffee001111222233334444"));
        let mut short = sample();
        short.client_id = "abc".into();
        assert_eq!(device_session(&short), None);
        assert!(now_playing(&sample(), BASE, "t").url.starts_with("https://a.plex.direct:32400/status/sessions"));
    }
}
