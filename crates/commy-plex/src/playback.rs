use crate::device::{Device, Request};
use crate::encode::query;
use crate::library::Item;
use serde::Deserialize;

const DIRECT_CONTAINERS: [&str; 3] = ["mp4", "m4v", "mov"];
const DIRECT_AUDIO: [&str; 3] = ["aac", "mp3", "opus"];
const HLS_CLIENT_PROFILE: &str = "Generic";
const HLS_PROFILE: &str = "add-transcode-target(type=videoProfile&context=streaming&protocol=hls&container=mpegts&videoCodec=h264&audioCodec=aac)+add-limitation(scope=videoCodec&scopeName=h264&type=upperBound&name=video.bitDepth&value=8)";
const MAX_DIRECT_BIT_DEPTH: u32 = 8;
const MAX_SESSION_ID_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub hevc: bool,
    pub max_kbps: Option<u32>,
    pub max_height: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Keep,
    Track(u64),
    Off,
}

fn frame_for(height: u32) -> String {
    format!("{}x{height}", height * 16 / 9)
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
    if fit.max_height.is_some() || part.picked_subtitle().is_some() || !part.picked_audio_is_first() {
        return None;
    }
    let video = lower(&media.video_codec);
    if video == "h264" && part.video().and_then(|video| video.bit_depth).is_some_and(|depth| depth > MAX_DIRECT_BIT_DEPTH) {
        return None;
    }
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

fn transcode_query(device: &Device, token: &str, rating_key: &str, session: &str, fit: Fit) -> String {
    let path = format!("/library/metadata/{rating_key}");
    let bitrate = fit.max_kbps.map(|kbps| kbps.to_string());
    let frame = fit.max_height.map(frame_for);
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
    if let Some(frame) = frame.as_deref() {
        pairs.push(("videoResolution", frame));
    }
    pairs.push(("X-Plex-Token", token));
    query(&pairs)
}

pub fn hls_url(device: &Device, base: &str, token: &str, rating_key: &str, session: &str, fit: Fit) -> String {
    at(base, &format!("/video/:/transcode/universal/start.m3u8?{}", transcode_query(device, token, rating_key, session, fit)))
}

pub fn decision(device: &Device, base: &str, token: &str, rating_key: &str, session: &str, fit: Fit) -> Request {
    device.get(at(base, &format!("/video/:/transcode/universal/decision?{}", transcode_query(device, token, rating_key, session, fit))), Some(token))
}

const REFUSED_FROM: u64 = 2000;
const TOO_LITTLE_BANDWIDTH: u64 = 2001;
const AT_STREAM_LIMIT: u64 = 2002;
const AT_TRANSCODE_LIMIT: u64 = 4010;

#[derive(Deserialize)]
struct Decision {
    #[serde(rename = "MediaContainer")]
    container: DecisionContainer,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct DecisionContainer {
    general_decision_code: Option<serde_json::Value>,
    general_decision_text: Option<String>,
    transcode_decision_code: Option<serde_json::Value>,
    transcode_decision_text: Option<String>,
}

fn decision_code(value: &Option<serde_json::Value>) -> Option<u64> {
    match value.as_ref()? {
        serde_json::Value::Number(number) => number.as_u64(),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

const PLEX_TEXT_MOST: usize = 200;

fn shown_plainly(c: char) -> bool {
    c.is_whitespace() || !(c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

fn tidy_plex_text(text: &str) -> Option<String> {
    let plain: String = text.chars().filter(|c| shown_plainly(*c)).collect();
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return None;
    }
    if words.chars().count() <= PLEX_TEXT_MOST {
        return Some(words);
    }
    let cut: String = words.chars().take(PLEX_TEXT_MOST).collect();
    Some(format!("{}…", cut.trim_end()))
}

fn names_dolby_vision(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("dovi") || text.contains("dolby vision")
}

pub fn turned_down(body: &str) -> Option<String> {
    let container = serde_json::from_str::<Decision>(body).ok()?.container;
    let general = decision_code(&container.general_decision_code)?;
    if general < REFUSED_FROM {
        return None;
    }
    let transcode = decision_code(&container.transcode_decision_code);
    let texts = [container.transcode_decision_text.as_deref(), container.general_decision_text.as_deref()];
    let codes = [Some(general), transcode];
    if texts.iter().flatten().any(|text| names_dolby_vision(text)) {
        return Some(crate::view::DOLBY_VISION.into());
    }
    if codes.contains(&Some(AT_STREAM_LIMIT)) || codes.contains(&Some(AT_TRANSCODE_LIMIT)) {
        return Some(crate::view::STREAM_LIMIT.into());
    }
    if codes.contains(&Some(TOO_LITTLE_BANDWIDTH)) {
        return Some(crate::view::TOO_SLOW.into());
    }
    let reason = transcode
        .filter(|code| *code >= REFUSED_FROM)
        .and(container.transcode_decision_text.as_deref())
        .and_then(tidy_plex_text)
        .or_else(|| container.general_decision_text.as_deref().and_then(tidy_plex_text));
    Some(match reason {
        Some(text) => format!("Plex won't play this title right now. Plex says: \"{text}\""),
        None => format!("Plex won't play this title right now (Plex code {general})."),
    })
}

pub fn choose_stream(device: &Device, base: &str, token: &str, item: &Item, session: &str, fit: Fit) -> Stream {
    match plays_directly(item, fit) {
        Some(part) => Stream::Direct { url: direct_url(base, token, part) },
        None => Stream::Hls { url: hls_url(device, base, token, &item.rating_key, session, fit), session: session.into() },
    }
}

pub fn select_tracks(device: &Device, base: &str, token: &str, part_id: u64, audio: Pick, subtitle: Pick) -> Option<Request> {
    let audio = match audio {
        Pick::Track(id) => Some(id.to_string()),
        Pick::Keep | Pick::Off => None,
    };
    let subtitle = match subtitle {
        Pick::Track(id) => Some(id.to_string()),
        Pick::Off => Some("0".to_string()),
        Pick::Keep => None,
    };
    if audio.is_none() && subtitle.is_none() {
        return None;
    }
    let mut pairs = vec![("allParts", "1")];
    if let Some(id) = audio.as_deref() {
        pairs.push(("audioStreamID", id));
    }
    if let Some(id) = subtitle.as_deref() {
        pairs.push(("subtitleStreamID", id));
    }
    Some(device.put(at(base, &format!("/library/parts/{part_id}?{}", query(&pairs))), token))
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
    #[serde(rename = "ratingKey")]
    rating_key: Option<String>,
    #[serde(rename = "Player")]
    player: Option<Player>,
    #[serde(rename = "TranscodeSession")]
    transcode: Option<Transcode>,
}

#[derive(Deserialize)]
struct Player {
    #[serde(rename = "machineIdentifier")]
    machine: Option<String>,
    state: Option<String>,
}

#[derive(Deserialize)]
struct Transcode {
    key: Option<String>,
    protocol: Option<String>,
}

impl PlayingItem {
    fn machine(&self) -> Option<&str> {
        self.player.as_ref().and_then(|p| p.machine.as_deref())
    }

    fn playing(&self) -> bool {
        self.player.as_ref().and_then(|p| p.state.as_deref()) == Some("playing")
    }

    fn hls_session(&self) -> Option<String> {
        let transcode = self.transcode.as_ref()?;
        if transcode.protocol.as_deref().is_some_and(|protocol| protocol != "hls") {
            return None;
        }
        let id = transcode.key.as_deref()?.rsplit('/').next()?;
        let plain = !id.is_empty() && id.len() <= MAX_SESSION_ID_CHARS && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        plain.then(|| id.to_string())
    }
}

fn playing_items(body: &str) -> Vec<PlayingItem> {
    serde_json::from_str::<Playing>(body).map(|playing| playing.container.metadata).unwrap_or_default()
}

pub fn own_transcodes(body: &str, client_id: &str) -> Vec<String> {
    playing_items(body)
        .into_iter()
        .filter(|item| item.machine() == Some(client_id))
        .filter_map(|item| item.transcode?.key)
        .filter_map(|key| key.rsplit('/').next().filter(|id| !id.is_empty()).map(str::to_string))
        .collect()
}

pub fn others_hls_session(body: &str, rating_key: &str, client_id: &str) -> Option<String> {
    let mut found: Vec<PlayingItem> = playing_items(body)
        .into_iter()
        .filter(|item| item.rating_key.as_deref() == Some(rating_key) && item.machine().is_some_and(|machine| machine != client_id))
        .filter(|item| item.hls_session().is_some())
        .collect();
    found.sort_by_key(|item| !item.playing());
    found.first().and_then(PlayingItem::hls_session)
}

pub fn session_playlist_url(base: &str, token: &str, session: &str) -> String {
    at(base, &format!("/video/:/transcode/universal/session/{session}/base/index.m3u8?{}", query(&[("X-Plex-Token", token)])))
}

pub fn timeline(device: &Device, base: &str, token: &str, item: &Item, state: PlayState, position_ms: u64, session: Option<&str>) -> Request {
    let key = format!("/library/metadata/{}", item.rating_key);
    let time = position_ms.to_string();
    let duration = item.duration.unwrap_or(0).to_string();
    let mut pairs = vec![("ratingKey", item.rating_key.as_str()), ("key", key.as_str()), ("state", state.name()), ("time", time.as_str()), ("duration", duration.as_str())];
    if let Some(session) = session {
        pairs.push(("X-Plex-Session-Identifier", session));
    }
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

    const ANY: Fit = Fit { hevc: false, max_kbps: None, max_height: None };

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
        let hevc = Fit { hevc: true, max_kbps: None, max_height: None };
        assert!(matches!(choose_stream(&device, BASE, "t", &film("mp4", "hevc", "aac", 4000), "s1", hevc), Stream::Direct { .. }));
    }

    #[test]
    fn a_bitrate_cap_sends_big_files_through_the_transcoder() {
        let capped = Fit { hevc: false, max_kbps: Some(3000), max_height: None };
        let Stream::Hls { url, .. } = choose_stream(&sample(), BASE, "t", &film("mp4", "h264", "aac", 8000), "s2", capped) else { panic!("expected hls") };
        assert!(url.starts_with("https://a.plex.direct:32400/video/:/transcode/universal/start.m3u8?path=%2Flibrary%2Fmetadata%2F4512&protocol=hls"));
        assert!(url.contains("&maxVideoBitrate=3000&"));
        assert!(url.contains("&session=s2&"));
        assert!(url.contains("&X-Plex-Client-Profile-Name=Generic&"));
        assert!(url.contains("X-Plex-Client-Profile-Extra=add-transcode-target%28type%3DvideoProfile"));
        assert!(url.ends_with("&X-Plex-Token=t"));
    }

    #[test]
    fn the_transcoder_is_asked_for_aac_sound_only() {
        let url = hls_url(&sample(), BASE, "t", "4512", "s2", ANY);
        assert!(url.contains("%26audioCodec%3Daac%29"));
        assert!(!url.contains("mp3"));
    }

    fn with_tracks(audio_pick: usize, subtitle_pick: Option<usize>) -> Item {
        let audio = (0..2).map(|i| format!(r#"{{"id":{},"streamType":2,"displayTitle":"Audio {i}","selected":{}}}"#, 10 + i, i == audio_pick));
        let subs = (0..2).map(|i| format!(r#"{{"id":{},"streamType":3,"extendedDisplayTitle":"Subs {i}","selected":{}}}"#, 20 + i, subtitle_pick == Some(i)));
        let tracks = audio.chain(subs).collect::<Vec<_>>().join(",");
        let body = format!(
            r#"{{"MediaContainer":{{"Metadata":[{{"ratingKey":"4512","type":"movie","title":"Night Train",
            "Media":[{{"container":"mp4","videoCodec":"h264","audioCodec":"aac","bitrate":4000,"Part":[{{"id":88,"key":"/library/parts/88/1/file.mp4","Stream":[{tracks}]}}]}}]}}]}}}}"#
        );
        parse_items(&body).unwrap().remove(0)
    }

    fn with_video_depth(depth: u32) -> Item {
        with_video("h264", depth)
    }

    fn with_video(codec: &str, depth: u32) -> Item {
        let body = format!(
            r#"{{"MediaContainer":{{"Metadata":[{{"ratingKey":"4512","type":"episode","title":"Ginza",
            "Media":[{{"container":"mp4","videoCodec":"{codec}","audioCodec":"aac","bitrate":4000,"Part":[{{"id":88,"key":"/library/parts/88/1/file.mp4","Stream":[{{"id":5,"streamType":1,"bitDepth":{depth},"displayTitle":"1080p ({codec} {depth}-bit)"}}]}}]}}]}}]}}}}"#
        );
        parse_items(&body).unwrap().remove(0)
    }

    #[test]
    fn ten_bit_video_is_converted_to_eight_bit_because_web_players_freeze_on_it() {
        let device = sample();
        assert!(matches!(choose_stream(&device, BASE, "t", &with_video_depth(8), "s", ANY), Stream::Direct { .. }));
        assert!(matches!(choose_stream(&device, BASE, "t", &with_video_depth(10), "s", ANY), Stream::Hls { .. }));
        let url = hls_url(&device, BASE, "t", "4512", "s", ANY);
        assert!(url.contains("%2Badd-limitation%28scope%3DvideoCodec%26scopeName%3Dh264%26type%3DupperBound%26name%3Dvideo.bitDepth%26value%3D8%29"));
    }

    #[test]
    fn ten_bit_hevc_still_plays_directly_where_hevc_plays_and_av1_always_converts() {
        let device = sample();
        let hevc = Fit { hevc: true, max_kbps: None, max_height: None };
        assert!(matches!(choose_stream(&device, BASE, "t", &with_video("hevc", 10), "s", hevc), Stream::Direct { .. }));
        assert!(matches!(choose_stream(&device, BASE, "t", &with_video("hevc", 10), "s", ANY), Stream::Hls { .. }));
        assert!(matches!(choose_stream(&device, BASE, "t", &with_video("av1", 10), "s", hevc), Stream::Hls { .. }));
    }

    #[test]
    fn a_second_audio_track_or_any_subtitle_goes_through_the_transcoder() {
        let device = sample();
        assert!(matches!(choose_stream(&device, BASE, "t", &with_tracks(0, None), "s", ANY), Stream::Direct { .. }));
        assert!(matches!(choose_stream(&device, BASE, "t", &with_tracks(1, None), "s", ANY), Stream::Hls { .. }));
        assert!(matches!(choose_stream(&device, BASE, "t", &with_tracks(0, Some(1)), "s", ANY), Stream::Hls { .. }));
        let part = with_tracks(1, Some(0)).first_part().cloned().unwrap();
        assert_eq!(part.id, Some(88));
        assert_eq!(part.picked_subtitle().map(|track| track.label()), Some("Subs 0".to_string()));
        assert_eq!(part.tracks_of(crate::library::TrackKind::Audio).map(|track| track.label()).collect::<Vec<_>>(), vec!["Audio 0", "Audio 1"]);
    }

    #[test]
    fn a_quality_cap_sets_the_frame_size_and_always_transcodes() {
        let fit = Fit { hevc: false, max_kbps: Some(4000), max_height: Some(720) };
        let Stream::Hls { url, .. } = choose_stream(&sample(), BASE, "t", &film("mp4", "h264", "aac", 2000), "s3", fit) else { panic!("expected hls") };
        assert!(url.contains("&maxVideoBitrate=4000&videoResolution=1280x720&"));
    }

    #[test]
    fn the_decision_asks_the_same_question_as_the_stream() {
        let request = decision(&sample(), BASE, "t", "4512", "s4", ANY);
        let stream = hls_url(&sample(), BASE, "t", "4512", "s4", ANY);
        assert!(request.url.starts_with("https://a.plex.direct:32400/video/:/transcode/universal/decision?"));
        assert_eq!(request.url.split_once('?').map(|(_, q)| q), stream.split_once('?').map(|(_, q)| q));
        assert!(request.headers.contains(&("Accept".into(), "application/json".into())));
    }

    fn decided(general: &str, transcode: &str, text: &str) -> String {
        format!(r#"{{"MediaContainer":{{"generalDecisionCode":{general},"generalDecisionText":"Cannot direct play or convert.","directPlayDecisionCode":3000,"transcodeDecisionCode":{transcode},"transcodeDecisionText":"{text}"}}}}"#)
    }

    #[test]
    fn a_dolby_vision_refusal_says_to_use_the_plex_app() {
        let body = decided("2000", "2003", "File is unplayable. DoVi (Profile 5) color space is not supported.");
        assert_eq!(turned_down(&body).as_deref(), Some(crate::view::DOLBY_VISION));
    }

    #[test]
    fn a_full_server_and_a_slow_line_get_their_own_words() {
        assert_eq!(turned_down(&decided("2002", "2002", "Number of allowed streams has been reached.")).as_deref(), Some(crate::view::STREAM_LIMIT));
        assert_eq!(turned_down(&decided("2001", "4000", "Not enough bandwidth.")).as_deref(), Some(crate::view::TOO_SLOW));
        let transcodes = decided("2000", "4010", "This item cannot be played at this time. The server has reached its configured limit for maximum simultaneous video transcodes.");
        assert_eq!(turned_down(&transcodes).as_deref(), Some(crate::view::STREAM_LIMIT));
    }

    #[test]
    fn any_other_refusal_passes_on_what_plex_said() {
        let body = decided("\"2000\"", "\"2003\"", "File is unplayable. Unknown codec.");
        assert_eq!(turned_down(&body).as_deref(), Some("Plex won't play this title right now. Plex says: \"File is unplayable. Unknown codec.\""));
        let bare = r#"{"MediaContainer":{"generalDecisionCode":2006}}"#;
        assert_eq!(turned_down(bare).as_deref(), Some("Plex won't play this title right now (Plex code 2006)."));
    }

    #[test]
    fn what_plex_said_is_shown_on_one_line_and_kept_short() {
        let long = format!("File is\\n\\tunplayable.\\u0007  \\u202e{}", "é".repeat(300));
        let said = turned_down(&decided("2000", "2003", &long)).unwrap();
        let quoted = said.strip_prefix("Plex won't play this title right now. Plex says: \"").and_then(|s| s.strip_suffix('"')).unwrap();
        assert!(quoted.starts_with("File is unplayable. é"));
        assert!(quoted.ends_with('…'));
        assert_eq!(quoted.chars().count(), PLEX_TEXT_MOST + 1);
        assert!(!quoted.chars().any(|c| c.is_control() || c == '\u{202e}'));
        let blank = decided("2000", "2003", "\\u0007 \\n ");
        assert_eq!(turned_down(&blank).as_deref(), Some("Plex won't play this title right now. Plex says: \"Cannot direct play or convert.\""));
    }

    #[test]
    fn a_yes_or_an_unreadable_answer_lets_playback_go_ahead() {
        assert_eq!(turned_down(&decided("1001", "1001", "Conversion OK")), None);
        assert_eq!(turned_down(r#"{"MediaContainer":{}}"#), None);
        assert_eq!(turned_down("<html>"), None);
    }

    #[test]
    fn track_choices_are_saved_on_the_part_for_this_viewer() {
        let device = sample();
        let request = select_tracks(&device, BASE, "t", 88, Pick::Track(11), Pick::Off).unwrap();
        assert_eq!(request.method, crate::device::Method::Put);
        assert_eq!(request.url, "https://a.plex.direct:32400/library/parts/88?allParts=1&audioStreamID=11&subtitleStreamID=0");
        assert!(request.headers.contains(&("X-Plex-Token".into(), "t".into())));
        assert!(select_tracks(&device, BASE, "t", 88, Pick::Keep, Pick::Keep).is_none());
        assert!(select_tracks(&device, BASE, "t", 88, Pick::Keep, Pick::Track(21)).unwrap().url.ends_with("?allParts=1&subtitleStreamID=21"));
    }

    #[test]
    fn progress_and_stops_are_reported_to_the_viewers_own_server() {
        let item = film("mp4", "h264", "aac", 4000);
        let report = timeline(&sample(), BASE, "t", &item, PlayState::Paused, 61_000, None);
        assert_eq!(report.url, "https://a.plex.direct:32400/:/timeline?ratingKey=4512&key=%2Flibrary%2Fmetadata%2F4512&state=paused&time=61000&duration=6120000");
        let linked = timeline(&sample(), BASE, "t", &item, PlayState::Playing, 2_000, Some("c0ffee001111222233334444"));
        assert!(linked.url.ends_with("&state=playing&time=2000&duration=6120000&X-Plex-Session-Identifier=c0ffee001111222233334444"), "the report names the conversion it belongs to");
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

    #[test]
    fn another_players_conversion_of_the_same_title_can_be_shared() {
        let me = sample().client_id;
        let body = format!(
            r#"{{"MediaContainer":{{"size":5,"Metadata":[
            {{"ratingKey":"7","Player":{{"machineIdentifier":"{me}","state":"playing"}},"TranscodeSession":{{"key":"/transcode/sessions/mine1","protocol":"hls"}}}},
            {{"ratingKey":"8","Player":{{"machineIdentifier":"living-room","state":"playing"}},"TranscodeSession":{{"key":"/transcode/sessions/other-title","protocol":"hls"}}}},
            {{"ratingKey":"7","Player":{{"machineIdentifier":"browser","state":"playing"}},"TranscodeSession":{{"key":"/transcode/sessions/dash1","protocol":"dash"}}}},
            {{"ratingKey":"7","Player":{{"machineIdentifier":"bedroom","state":"paused"}},"TranscodeSession":{{"key":"/transcode/sessions/paused1","protocol":"hls"}}}},
            {{"ratingKey":"7","Player":{{"machineIdentifier":"living-room","state":"playing"}},"TranscodeSession":{{"key":"/transcode/sessions/tv-Sess_1","protocol":"hls"}}}}]}}}}"#
        );
        assert_eq!(others_hls_session(&body, "7", &me).as_deref(), Some("tv-Sess_1"));
        assert_eq!(others_hls_session(&body, "9", &me), None);
        let odd = r#"{"MediaContainer":{"Metadata":[{"ratingKey":"7","Player":{"machineIdentifier":"tv"},"TranscodeSession":{"key":"/transcode/sessions/../x?y"}}]}}"#;
        assert_eq!(others_hls_session(odd, "7", &me), None);
        assert_eq!(others_hls_session("not json", "7", &me), None);
        assert_eq!(
            session_playlist_url(BASE, "t", "tv-Sess_1"),
            "https://a.plex.direct:32400/video/:/transcode/universal/session/tv-Sess_1/base/index.m3u8?X-Plex-Token=t"
        );
    }
}
