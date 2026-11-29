use serde::{Deserialize, Serialize};

use crate::device::{Device, Request};
use crate::library::{self, Item, ItemKind, TrackKind};
use crate::playback::{Fit, Pick, PlayState};
use crate::servers::Server;

pub const SIGNED_OUT: &str = "Sign in with Plex first";
pub const SIGN_IN_EXPIRED: &str = "Your Plex sign-in has expired. Sign in with Plex again.";
pub const NO_ACCESS: &str = "Plex won't let this account stream from that server right now. Away from the server's home network, Plex asks for the server owner's Plex Pass or your own Remote Watch Pass.";
pub const UNREACHABLE: &str = "Commy couldn't reach that Plex server";
pub const NOT_SHARED: &str = "This Plex account can't see that server. Ask the host to share the library with you in Plex.";
pub const GONE: &str = "That title is no longer on the server";
pub const CANT_PLAY: &str = "Commy can't play that title";
pub const ART_WIDTH: u32 = 240;
pub const ART_HEIGHT: u32 = 360;

pub fn failure(status: u16) -> String {
    match status {
        401 => SIGN_IN_EXPIRED.into(),
        403 => NO_ACCESS.into(),
        code => format!("Plex answered with error {code}"),
    }
}

#[derive(Debug, Serialize)]
pub struct SignInStart {
    pub pin: u64,
    pub url: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ServerView {
    pub id: String,
    pub name: String,
    pub owned: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SectionView {
    pub key: String,
    pub title: String,
    pub kind: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ItemView {
    pub key: String,
    pub title: String,
    pub kind: &'static str,
    pub playable: bool,
    pub art: Option<String>,
    pub duration_ms: Option<u64>,
    pub offset_ms: Option<u64>,
}

#[derive(Debug, Serialize, Default, PartialEq)]
pub struct BrowseView {
    pub sections: Vec<SectionView>,
    pub items: Vec<ItemView>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct PlayView {
    pub path: String,
    pub hls: bool,
    pub session: Option<String>,
    pub title: String,
    pub duration_ms: Option<u64>,
    pub audio: Vec<TrackView>,
    pub subtitles: Vec<TrackView>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct TrackView {
    pub id: u64,
    pub label: String,
    pub picked: bool,
}

pub fn play_view(path: String, session: Option<String>, item: &Item) -> PlayView {
    let tracks = |kind: TrackKind| -> Vec<TrackView> {
        item.first_part().map_or_else(Vec::new, |part| part.tracks_of(kind).map(|track| TrackView { id: track.id, label: track.label(), picked: track.selected }).collect())
    };
    let mut audio = tracks(TrackKind::Audio);
    if !audio.iter().any(|track| track.picked) {
        if let Some(first) = audio.first_mut() {
            first.picked = true;
        }
    }
    PlayView { path, hls: session.is_some(), session, title: item.display_title(), duration_ms: item.duration, audio, subtitles: tracks(TrackKind::Subtitle) }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayChoice {
    pub max_kbps: Option<u32>,
    pub max_height: Option<u32>,
    pub audio: Option<u64>,
    pub subtitle: Option<u64>,
}

impl PlayChoice {
    pub fn fit(&self, hevc: bool) -> Fit {
        Fit { hevc, max_kbps: self.max_kbps, max_height: self.max_height }
    }

    pub fn audio_pick(&self) -> Pick {
        pick(self.audio)
    }

    pub fn subtitle_pick(&self) -> Pick {
        pick(self.subtitle)
    }
}

pub fn pick(value: Option<u64>) -> Pick {
    match value {
        None => Pick::Keep,
        Some(0) => Pick::Off,
        Some(id) => Pick::Track(id),
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Place {
    Libraries,
    Library { key: String, start: Option<u32> },
    Continue,
    Children { key: String },
    Search { text: String },
}

pub fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Movie => "movie",
        ItemKind::Show => "show",
        ItemKind::Season => "season",
        ItemKind::Episode => "episode",
        ItemKind::Other => "other",
    }
}

pub fn play_state(name: &str) -> PlayState {
    match name {
        "playing" => PlayState::Playing,
        "paused" => PlayState::Paused,
        _ => PlayState::Stopped,
    }
}

pub fn server_views(servers: Vec<Server>) -> Vec<ServerView> {
    servers.into_iter().map(|s| ServerView { id: s.id, name: s.name, owned: s.owned }).collect()
}

pub fn place_request(device: &Device, base: &str, token: &str, place: &Place) -> Request {
    match place {
        Place::Libraries => library::sections(device, base, token),
        Place::Library { key, start } => library::items_in(device, base, token, key, start.unwrap_or(0)),
        Place::Continue => library::continue_watching(device, base, token),
        Place::Children { key } => library::children(device, base, token, key),
        Place::Search { text } => library::search(device, base, token, text),
    }
}

pub fn item_view(item: &Item, art: Option<String>) -> ItemView {
    ItemView {
        key: item.rating_key.clone(),
        title: item.display_title(),
        kind: kind_name(item.kind()),
        playable: item.playable(),
        art,
        duration_ms: item.duration,
        offset_ms: item.view_offset,
    }
}

pub fn browse_view(body: &str, place: &Place, art: impl Fn(&str) -> Option<String>) -> Result<BrowseView, String> {
    if matches!(place, Place::Libraries) {
        let sections = library::parse_sections(body).map_err(|e| e.to_string())?;
        let sections = sections.into_iter().map(|s| SectionView { key: s.key, title: s.title, kind: s.kind }).collect();
        return Ok(BrowseView { sections, items: Vec::new() });
    }
    let items = library::parse_items(body).map_err(|e| e.to_string())?;
    Ok(BrowseView { sections: Vec::new(), items: items.iter().map(|item| item_view(item, item.artwork().and_then(&art))).collect() })
}

pub fn first_item(body: &str) -> Result<Item, String> {
    library::parse_items(body).map_err(|e| e.to_string())?.into_iter().next().ok_or_else(|| GONE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::sample;

    const ITEMS: &str = r#"{"MediaContainer":{"Metadata":[
      {"ratingKey":"7","title":"Night Train","type":"movie","year":2019,"duration":6000000,"thumb":"/library/metadata/7/thumb/1"},
      {"ratingKey":"8","title":"Harbor","type":"show"}]}}"#;

    #[test]
    fn the_play_view_lists_tracks_and_marks_the_picked_ones() {
        let body = r#"{"MediaContainer":{"Metadata":[{"ratingKey":"9","title":"Night Train","type":"movie","duration":5,
          "Media":[{"Part":[{"id":3,"key":"/p","Stream":[{"id":1,"streamType":1},{"id":2,"streamType":2,"displayTitle":"English"},
          {"id":4,"streamType":2,"displayTitle":"French"},{"id":5,"streamType":3,"extendedDisplayTitle":"English (SRT)","selected":true}]}]}]}]}}"#;
        let view = play_view("/x".into(), Some("s".into()), &first_item(body).unwrap());
        assert!(view.hls);
        assert_eq!(view.audio, vec![TrackView { id: 2, label: "English".into(), picked: true }, TrackView { id: 4, label: "French".into(), picked: false }]);
        assert_eq!(view.subtitles, vec![TrackView { id: 5, label: "English (SRT)".into(), picked: true }]);
        assert_eq!(pick(None), Pick::Keep);
        assert_eq!(pick(Some(0)), Pick::Off);
        assert_eq!(pick(Some(4)), Pick::Track(4));
        let choice: PlayChoice = serde_json::from_str(r#"{"maxKbps":4000,"maxHeight":720,"subtitle":0}"#).unwrap();
        assert_eq!(choice.fit(false), Fit { hevc: false, max_kbps: Some(4000), max_height: Some(720) });
        assert_eq!((choice.audio_pick(), choice.subtitle_pick()), (Pick::Keep, Pick::Off));
        assert_eq!(serde_json::from_str::<PlayChoice>("{}").unwrap(), PlayChoice::default());
    }

    #[test]
    fn plex_refusals_read_as_plain_reasons() {
        assert_eq!(failure(401), SIGN_IN_EXPIRED);
        assert_eq!(failure(403), NO_ACCESS);
        assert_eq!(failure(502), "Plex answered with error 502");
        assert_eq!(play_state("paused"), PlayState::Paused);
        assert_eq!(play_state("playing"), PlayState::Playing);
        assert_eq!(play_state("anything"), PlayState::Stopped);
    }

    #[test]
    fn places_read_from_the_ui_json() {
        let place: Place = serde_json::from_str(r#"{"at":"library","key":"1","start":60}"#).unwrap();
        assert_eq!(place, Place::Library { key: "1".into(), start: Some(60) });
        assert_eq!(serde_json::from_str::<Place>(r#"{"at":"search","text":"night"}"#).unwrap(), Place::Search { text: "night".into() });
        assert_eq!(serde_json::from_str::<Place>(r#"{"at":"continue"}"#).unwrap(), Place::Continue);
        let request = place_request(&sample(), "https://a.plex.direct:32400", "t", &place);
        assert!(request.url.starts_with("https://a.plex.direct:32400/library/sections/1/all"));
    }

    #[test]
    fn items_come_out_ready_for_the_picker_with_their_art() {
        let view = browse_view(ITEMS, &Place::Continue, |thumb| Some(format!("art:{thumb}"))).unwrap();
        assert!(view.sections.is_empty());
        assert_eq!(view.items.len(), 2);
        assert_eq!(view.items[0].kind, "movie");
        assert!(view.items[0].playable);
        assert_eq!(view.items[0].art.as_deref(), Some("art:/library/metadata/7/thumb/1"));
        assert_eq!(view.items[0].duration_ms, Some(6_000_000));
        assert_eq!(view.items[1].kind, "show");
        assert!(!view.items[1].playable);
        assert_eq!(view.items[1].art, None);
        assert_eq!(first_item(ITEMS).unwrap().rating_key, "7");
        assert_eq!(first_item(r#"{"MediaContainer":{"Metadata":[]}}"#).unwrap_err(), GONE);
    }

    #[test]
    fn libraries_list_only_movies_and_shows() {
        let body = r#"{"MediaContainer":{"Directory":[{"key":"1","title":"Movies","type":"movie"},{"key":"3","title":"Music","type":"artist"}]}}"#;
        let view = browse_view(body, &Place::Libraries, |_| None).unwrap();
        assert_eq!(view.sections, vec![SectionView { key: "1".into(), title: "Movies".into(), kind: "movie".into() }]);
    }
}
