use serde::{Deserialize, Serialize};

use crate::device::{Device, Request};
use crate::library::{self, Item, ItemKind, TrackKind};
use crate::playback::{Fit, Pick, PlayState};
use crate::servers::Server;

pub const SIGNED_OUT: &str = "Sign in with Plex first";
pub const SIGN_IN_EXPIRED: &str = "Your Plex sign-in has expired. Sign in with Plex again.";
pub const NO_ACCESS: &str = "Plex won't let this account stream from that server right now. Away from the server's home network, Plex asks for the server owner's Plex Pass or your own Remote Watch Pass.";
pub const UNREACHABLE: &str = "Commy couldn't reach that Plex server. Check that it's on and online, then try again.";
pub const SLOW: &str = "Plex is taking a long time to answer. Try again in a moment.";
pub const NOT_SHARED: &str = "This Plex account can't see that server. Ask the host to share the library with you in Plex.";
pub const GONE: &str = "That title is no longer on the server. Pick another one from the library.";
pub const CANT_PLAY: &str = "Commy can't play that title. Try another one, or play it in the Plex app.";
pub const DOLBY_VISION: &str = "This movie uses a Dolby Vision format that Plex can't convert for Commy yet. Play it in the Plex app for now.";
pub const STREAM_LIMIT: &str = "The Plex server is at its stream limit. Stop another stream or wait a minute, then start this again.";
pub const TOO_SLOW: &str = "Plex says the connection to the server is too slow for this title. Pick a lower quality and start it again.";
pub const ART_WIDTH: u32 = 240;
pub const ART_HEIGHT: u32 = 360;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Poster,
    Banner,
    Still,
    Face,
}

impl Art {
    pub fn size(self) -> (u32, u32) {
        match self {
            Art::Poster => (ART_WIDTH, ART_HEIGHT),
            Art::Banner => (1280, 720),
            Art::Still => (480, 270),
            Art::Face => (160, 160),
        }
    }
}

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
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
    pub name: String,
    pub kind: &'static str,
    pub playable: bool,
    pub art: Option<String>,
    pub still: Option<String>,
    pub duration_ms: Option<u64>,
    pub offset_ms: Option<u64>,
    pub index: Option<u32>,
    pub season: Option<u32>,
    pub year: Option<u32>,
    pub summary: Option<String>,
    pub episodes: Option<u32>,
    pub show_key: Option<String>,
    pub show_title: Option<String>,
    pub watched: bool,
    pub banner: Option<String>,
    pub rating: Option<f32>,
    pub content_rating: Option<String>,
    pub resolution: Option<String>,
    pub studio: Option<String>,
    pub aired: Option<String>,
    pub genres: Vec<String>,
    pub directors: Vec<String>,
    pub cast: Vec<PersonView>,
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub watched_episodes: Option<u32>,
    pub seasons: Option<u32>,
    pub children: Option<u32>,
    pub next: Option<Box<ItemView>>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct PersonView {
    pub name: String,
    pub role: Option<String>,
    pub photo: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ChoiceView {
    pub value: String,
    pub title: String,
    pub count: Option<u32>,
}

#[derive(Debug, Serialize, Default, PartialEq)]
pub struct BrowseView {
    pub sections: Vec<SectionView>,
    pub items: Vec<ItemView>,
    pub more: bool,
    pub total: Option<u32>,
    pub choices: Vec<ChoiceView>,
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
    pub show_key: Option<String>,
    pub season_key: Option<String>,
    pub season: Option<u32>,
    pub index: Option<u32>,
    pub video: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct TrackView {
    pub id: u64,
    pub label: String,
    pub picked: bool,
}

pub fn shared_play_view(path: String, item: &Item) -> PlayView {
    PlayView { hls: true, ..play_view(path, None, item) }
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
    let episode = item.kind() == ItemKind::Episode;
    PlayView {
        path,
        hls: session.is_some(),
        session,
        title: item.display_title(),
        duration_ms: item.duration,
        audio,
        subtitles: tracks(TrackKind::Subtitle),
        show_key: item.show_key().map(str::to_string),
        season_key: item.parent_rating_key.clone().filter(|_| episode),
        season: item.parent_index.filter(|_| episode),
        index: item.index.filter(|_| episode),
        video: item.first_part().and_then(|part| part.video()).map(|video| video.label()),
    }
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
    Library {
        key: String,
        start: Option<u32>,
        #[serde(default)]
        sort: library::Sort,
        #[serde(default)]
        unwatched: bool,
        #[serde(default)]
        shows: bool,
        #[serde(default)]
        size: Option<u32>,
        #[serde(default)]
        filters: library::Filters,
    },
    Choices { key: String, field: library::Field },
    Collections { key: String },
    Playlists,
    PlaylistItems { key: String },
    Details { key: String },
    Similar { key: String },
    Continue,
    Children { key: String },
    Item { key: String },
    Search {
        text: String,
        #[serde(default)]
        sort: Option<library::Sort>,
        #[serde(default)]
        unwatched: bool,
    },
}

pub fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Movie => "movie",
        ItemKind::Show => "show",
        ItemKind::Season => "season",
        ItemKind::Episode => "episode",
        ItemKind::Collection => "collection",
        ItemKind::Playlist => "playlist",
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
        Place::Library { key, .. } => library::items_in(device, base, token, key, &listing(place)),
        Place::Choices { key, field } => library::choices(device, base, token, key, *field),
        Place::Collections { key } => library::collections(device, base, token, key),
        Place::Playlists => library::playlists(device, base, token),
        Place::PlaylistItems { key } => library::playlist_items(device, base, token, key),
        Place::Details { key } => library::details(device, base, token, key),
        Place::Similar { key } => library::similar(device, base, token, key),
        Place::Continue => library::continue_watching(device, base, token),
        Place::Children { key } => library::children(device, base, token, key),
        Place::Item { key } => library::item(device, base, token, key),
        Place::Search { text, .. } => library::search(device, base, token, text),
    }
}

fn listing(place: &Place) -> library::Listing {
    match place {
        Place::Library { start, sort, unwatched, shows, size, filters, .. } => {
            library::Listing { start: start.unwrap_or(0), size: *size, sort: *sort, unwatched: *unwatched, shows: *shows, filters: filters.clone() }
        }
        _ => library::Listing::default(),
    }
}

fn tags(found: &[library::Tag]) -> Vec<String> {
    found.iter().map(|tag| tag.tag.clone()).filter(|name| !name.trim().is_empty()).collect()
}

pub fn item_view(item: &Item, art: &impl Fn(&str, Art) -> Option<String>) -> ItemView {
    let still = if item.kind() == ItemKind::Episode { item.thumb.as_deref().and_then(|thumb| art(thumb, Art::Still)) } else { None };
    let cast = item.cast.iter().map(|person| PersonView { name: person.tag.clone(), role: person.role.clone(), photo: person.thumb.as_deref().and_then(|thumb| art(thumb, Art::Face)) }).collect();
    ItemView {
        key: item.rating_key.clone(),
        title: item.display_title(),
        name: item.title.clone(),
        kind: kind_name(item.kind()),
        playable: item.playable(),
        art: item.artwork().and_then(|thumb| art(thumb, Art::Poster)),
        still,
        duration_ms: item.duration,
        offset_ms: item.view_offset,
        index: item.index,
        season: item.parent_index,
        year: item.year,
        summary: item.summary.clone().filter(|text| !text.trim().is_empty()),
        episodes: item.leaf_count,
        show_key: item.show_key().map(str::to_string),
        show_title: item.show_title().map(str::to_string),
        watched: item.watched(),
        banner: item.banner().and_then(|thumb| art(thumb, Art::Banner)),
        rating: item.score(),
        content_rating: item.content_rating.clone().filter(|text| !text.trim().is_empty()),
        resolution: item.resolution().map(str::to_string),
        studio: item.studio.clone().filter(|text| !text.trim().is_empty()),
        aired: item.originally_available_at.clone(),
        genres: tags(&item.genres),
        directors: tags(&item.directors),
        cast,
        audio_languages: item.languages(TrackKind::Audio),
        subtitle_languages: item.languages(TrackKind::Subtitle),
        watched_episodes: item.viewed_leaf_count.filter(|_| item.leaf_count.is_some()),
        seasons: item.child_count.filter(|_| item.kind() == ItemKind::Show),
        children: item.child_count,
        next: item.next_episode().map(|next| Box::new(item_view(&next, art))),
    }
}

fn ranked_for_search(items: Vec<Item>, sort: Option<library::Sort>, unwatched: bool) -> Vec<Item> {
    let mut seen = std::collections::HashSet::new();
    let mut items: Vec<Item> = items.into_iter().filter(|item| seen.insert(item.rating_key.clone()) && !(unwatched && item.watched())).collect();
    if let Some(sort) = sort {
        items.sort_by(|a, b| a.order_by(b, sort));
    }
    items.sort_by_key(Item::search_rank);
    items
}

pub fn browse_view(body: &str, place: &Place, art: impl Fn(&str, Art) -> Option<String>) -> Result<BrowseView, String> {
    if matches!(place, Place::Libraries) {
        let sections = library::parse_sections(body).map_err(|e| e.to_string())?;
        let sections = sections.into_iter().map(|s| SectionView { key: s.key, title: s.title, kind: s.kind }).collect();
        return Ok(BrowseView { sections, ..Default::default() });
    }
    if matches!(place, Place::Choices { .. }) {
        let choices = library::parse_choices(body).map_err(|e| e.to_string())?;
        let choices = choices.into_iter().map(|c| ChoiceView { value: c.value, title: c.title, count: c.count }).collect();
        return Ok(BrowseView { choices, ..Default::default() });
    }
    let mut items = library::parse_items(body).map_err(|e| e.to_string())?;
    if let Place::Search { sort, unwatched, .. } = place {
        items = ranked_for_search(items, *sort, *unwatched);
    }
    let more = match place {
        Place::Library { .. } => {
            let listed = listing(place);
            library::parse_total(body).is_some_and(|total| listed.start + listed.page_size() < total)
        }
        _ => false,
    };
    let total = if matches!(place, Place::Library { .. }) { library::parse_total(body) } else { None };
    Ok(BrowseView { items: items.iter().map(|item| item_view(item, &art)).collect(), more, total, ..Default::default() })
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
    fn one_title_can_be_asked_for_by_its_key() {
        let place: Place = serde_json::from_str(r#"{"at":"item","key":"7"}"#).unwrap();
        assert_eq!(place, Place::Item { key: "7".into() });
        let asked = place_request(&sample(), "https://plex.example", "token", &place);
        assert_eq!(asked, library::item(&sample(), "https://plex.example", "token", "7"));
        let view = browse_view(ITEMS, &place, |thumb, _| Some(format!("art:{thumb}"))).unwrap();
        assert_eq!(view.items[0].key, "7");
        assert_eq!(view.items[0].art.as_deref(), Some("art:/library/metadata/7/thumb/1"));
        assert!(!view.more);
    }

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
        assert_eq!((view.show_key, view.season_key, view.season, view.index), (None, None, None, None));
    }

    #[test]
    fn an_episode_tells_where_it_sits_so_the_next_one_can_be_found() {
        let body = r#"{"MediaContainer":{"Metadata":[{"ratingKey":"3011","title":"Tin Harbor","type":"episode","index":2,"parentIndex":1,
          "parentRatingKey":"3001","grandparentRatingKey":"300","grandparentTitle":"Paper Moons"}]}}"#;
        let view = play_view("/x".into(), None, &first_item(body).unwrap());
        assert_eq!(view.show_key.as_deref(), Some("300"));
        assert_eq!(view.season_key.as_deref(), Some("3001"));
        assert_eq!((view.season, view.index), (Some(1), Some(2)));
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
        assert_eq!(place, Place::Library { key: "1".into(), start: Some(60), sort: library::Sort::Title, unwatched: false, shows: false, size: None, filters: Default::default() });
        let sorted: Place = serde_json::from_str(r#"{"at":"library","key":"2","start":0,"sort":"added","unwatched":true,"shows":true}"#).unwrap();
        assert_eq!(sorted, Place::Library { key: "2".into(), start: Some(0), sort: library::Sort::Added, unwatched: true, shows: true, size: None, filters: Default::default() });
        assert!(serde_json::from_str::<Place>(r#"{"at":"library","key":"2","sort":"bogus"}"#).is_err(), "only known sorts reach Plex");
        assert_eq!(serde_json::from_str::<Place>(r#"{"at":"search","text":"night"}"#).unwrap(), Place::Search { text: "night".into(), sort: None, unwatched: false });
        let filtered: Place = serde_json::from_str(r#"{"at":"search","text":"night","sort":"added","unwatched":true}"#).unwrap();
        assert_eq!(filtered, Place::Search { text: "night".into(), sort: Some(library::Sort::Added), unwatched: true });
        assert_eq!(serde_json::from_str::<Place>(r#"{"at":"continue"}"#).unwrap(), Place::Continue);
        let request = place_request(&sample(), "https://a.plex.direct:32400", "t", &place);
        assert!(request.url.starts_with("https://a.plex.direct:32400/library/sections/1/all"));
    }

    #[test]
    fn items_come_out_ready_for_the_picker_with_their_art() {
        let view = browse_view(ITEMS, &Place::Continue, |thumb, _| Some(format!("art:{thumb}"))).unwrap();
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
    fn search_results_can_be_sorted_and_left_to_unwatched_titles() {
        let body = r#"{"MediaContainer":{"Hub":[
          {"type":"movie","Metadata":[
            {"ratingKey":"1","type":"movie","title":"The Bridge","titleSort":"Bridge","addedAt":100,"originallyAvailableAt":"2019-03-01","year":2019,"viewCount":2,"lastViewedAt":900},
            {"ratingKey":"2","type":"movie","title":"Anchor","addedAt":300,"originallyAvailableAt":"2021-06-01","year":2021},
            {"ratingKey":"3","type":"movie","title":"Cove","addedAt":200,"year":2020,"lastViewedAt":500}]},
          {"type":"show","Metadata":[
            {"ratingKey":"10","type":"show","title":"Zephyr","leafCount":8,"viewedLeafCount":8,"addedAt":50},
            {"ratingKey":"11","type":"show","title":"Bay","leafCount":8,"viewedLeafCount":3,"addedAt":10}]}]}}"#;
        let keys = |sort: Option<library::Sort>, unwatched: bool| {
            let view = browse_view(body, &Place::Search { text: "x".into(), sort, unwatched }, |_, _| None).unwrap();
            view.items.iter().map(|i| i.key.clone()).collect::<Vec<_>>()
        };
        assert_eq!(keys(None, false), ["10", "11", "1", "2", "3"], "Plex's own order, shows first");
        assert_eq!(keys(Some(library::Sort::Title), false), ["11", "10", "2", "1", "3"], "titleSort leaves out The");
        assert_eq!(keys(Some(library::Sort::Added), false), ["10", "11", "2", "3", "1"]);
        assert_eq!(keys(Some(library::Sort::Released), false), ["10", "11", "2", "1", "3"]);
        assert_eq!(keys(Some(library::Sort::Watched), false), ["10", "11", "1", "3", "2"]);
        assert_eq!(keys(None, true), ["11", "2", "3"], "watched movies and fully watched shows drop out");
        let view = browse_view(body, &Place::Search { text: "x".into(), sort: None, unwatched: false }, |_, _| None).unwrap();
        assert_eq!(view.items.iter().map(|i| i.watched).collect::<Vec<_>>(), [true, false, true, false, false]);
    }

    #[test]
    fn search_puts_shows_first_then_movies_then_episodes() {
        let body = r#"{"MediaContainer":{"Hub":[
          {"type":"episode","Metadata":[{"ratingKey":"21","type":"episode","title":"Harbor Night","grandparentTitle":"Harbor Lights","grandparentRatingKey":"300","parentIndex":1,"index":4,"thumb":"/e.jpg","grandparentThumb":"/s.jpg"}]},
          {"type":"movie","Metadata":[{"ratingKey":"7","type":"movie","title":"Harbor","year":2001}]},
          {"type":"season","Metadata":[{"ratingKey":"20","type":"season","title":"Season 1","parentRatingKey":"300","parentTitle":"Harbor Lights"}]},
          {"type":"show","Metadata":[{"ratingKey":"300","type":"show","title":"Harbor Lights","leafCount":16},{"ratingKey":"7","type":"movie","title":"Harbor"}]}]}}"#;
        let place = Place::Search { text: "harbor".into(), sort: None, unwatched: false };
        let view = browse_view(body, &place, |thumb, _| Some(format!("art:{thumb}"))).unwrap();
        assert_eq!(view.items.iter().map(|i| i.kind).collect::<Vec<_>>(), ["show", "movie", "season", "episode"]);
        assert_eq!(view.items[0].episodes, Some(16));
        let episode = &view.items[3];
        assert_eq!((episode.title.as_str(), episode.name.as_str()), ("Harbor Lights S1E4: Harbor Night", "Harbor Night"));
        assert_eq!((episode.season, episode.index), (Some(1), Some(4)));
        assert_eq!((episode.art.as_deref(), episode.still.as_deref()), (Some("art:/s.jpg"), Some("art:/e.jpg")));
        assert_eq!(episode.show_key.as_deref(), Some("300"));
        assert_eq!(view.items[2].show_title.as_deref(), Some("Harbor Lights"));
        let listed = browse_view(body, &Place::Continue, |_, _| None).unwrap();
        assert_eq!(listed.items[0].kind, "episode", "only search is reordered");
    }

    #[test]
    fn a_library_page_says_when_more_titles_follow() {
        let page = |start| Place::Library { key: "1".into(), start: Some(start), sort: library::Sort::Added, unwatched: false, shows: false, size: None, filters: Default::default() };
        let body = r#"{"MediaContainer":{"size":60,"totalSize":130,"offset":0,"Metadata":[{"ratingKey":"7","title":"Night Train","type":"movie"}]}}"#;
        assert!(browse_view(body, &page(0), |_, _| None).unwrap().more);
        assert!(browse_view(body, &page(60), |_, _| None).unwrap().more);
        assert!(!browse_view(body, &page(120), |_, _| None).unwrap().more);
        assert!(!browse_view(ITEMS, &page(0), |_, _| None).unwrap().more, "no total means one page");
        assert!(!browse_view(body, &Place::Continue, |_, _| None).unwrap().more);
    }

    #[test]
    fn the_new_places_read_from_the_ui_json_and_ask_plex_the_right_thing() {
        let base = "https://a.plex.direct:32400";
        let ask = |json: &str| place_request(&sample(), base, "t", &serde_json::from_str::<Place>(json).unwrap()).url;
        let filtered = ask(r#"{"at":"library","key":"1","size":3,"filters":{"genre":"12","decade":"2010","status":"unwatched"}}"#);
        assert!(filtered.ends_with("/library/sections/1/all?X-Plex-Container-Start=0&X-Plex-Container-Size=3&sort=titleSort&unwatched=1&genre=12&decade=2010"), "{filtered}");
        assert!(ask(r#"{"at":"choices","key":"1","field":"content_rating"}"#).ends_with("/library/sections/1/contentRating"));
        assert!(ask(r#"{"at":"collections","key":"1"}"#).ends_with("/library/sections/1/collections"));
        assert!(ask(r#"{"at":"playlists"}"#).ends_with("/playlists?playlistType=video"));
        assert!(ask(r#"{"at":"playlist_items","key":"77"}"#).ends_with("/playlists/77/items"));
        assert!(ask(r#"{"at":"details","key":"7"}"#).ends_with("/library/metadata/7?includeOnDeck=1"));
        assert!(ask(r#"{"at":"similar","key":"7"}"#).ends_with("/library/metadata/7/similar?count=20"));
        assert!(serde_json::from_str::<Place>(r#"{"at":"choices","key":"1","field":"studio"}"#).is_err(), "only known filters reach Plex");
        assert!(serde_json::from_str::<Place>(r#"{"at":"library","key":"1","filters":{"status":"halfway"}}"#).is_err());
    }

    #[test]
    fn filter_choices_come_back_as_choices() {
        let body = r#"{"MediaContainer":{"Directory":[{"fastKey":"/library/sections/1/all?genre=12","key":"12","title":"Comedy"}]}}"#;
        let place = Place::Choices { key: "1".into(), field: library::Field::Genre };
        let view = browse_view(body, &place, |_, _| None).unwrap();
        assert_eq!(view.choices, vec![ChoiceView { value: "12".into(), title: "Comedy".into(), count: None }]);
        assert!(view.items.is_empty());
    }

    #[test]
    fn a_details_page_has_its_banner_people_and_next_episode_with_pictures() {
        let body = r#"{"MediaContainer":{"Metadata":[{"ratingKey":"300","type":"show","title":"Harbor Lights","year":2021,"thumb":"/p.jpg","art":"/b.jpg",
          "leafCount":18,"viewedLeafCount":12,"childCount":2,"contentRating":"TV-14","audienceRating":8.4,"Genre":[{"tag":"Drama"}],
          "Role":[{"tag":"Ines Varga","role":"June","thumb":"https://metadata-static.plex.tv/p/1.jpg"}],
          "OnDeck":{"Metadata":{"ratingKey":"325","type":"episode","title":"Dry Dock","parentIndex":2,"index":5,"duration":2700000,"thumb":"/still.jpg","grandparentThumb":"/p.jpg","grandparentTitle":"Harbor Lights"}}}]}}"#;
        let sized = |thumb: &str, art: Art| Some(format!("{thumb}@{}x{}", art.size().0, art.size().1));
        let view = browse_view(body, &Place::Details { key: "300".into() }, sized).unwrap();
        let show = &view.items[0];
        assert_eq!(show.art.as_deref(), Some("/p.jpg@240x360"));
        assert_eq!(show.banner.as_deref(), Some("/b.jpg@1280x720"));
        assert_eq!((show.watched_episodes, show.episodes, show.seasons), (Some(12), Some(18), Some(2)));
        assert_eq!((show.rating, show.content_rating.as_deref()), (Some(8.4), Some("TV-14")));
        assert_eq!(show.genres, ["Drama"]);
        assert_eq!(show.cast, vec![PersonView { name: "Ines Varga".into(), role: Some("June".into()), photo: Some("https://metadata-static.plex.tv/p/1.jpg@160x160".into()) }]);
        let next = show.next.as_deref().unwrap();
        assert_eq!((next.key.as_str(), next.season, next.index), ("325", Some(2), Some(5)));
        assert_eq!(next.still.as_deref(), Some("/still.jpg@480x270"));
        assert!(next.next.is_none());
    }

    #[test]
    fn a_filtered_page_counts_more_by_its_own_size() {
        let body = r#"{"MediaContainer":{"totalSize":5,"Metadata":[{"ratingKey":"7","title":"Night Train","type":"movie"}]}}"#;
        let place = |size| Place::Library { key: "1".into(), start: Some(0), sort: library::Sort::Title, unwatched: false, shows: false, size, filters: Default::default() };
        assert!(browse_view(body, &place(Some(3)), |_, _| None).unwrap().more);
        assert_eq!(browse_view(body, &place(Some(3)), |_, _| None).unwrap().total, Some(5));
        assert!(!browse_view(body, &place(None), |_, _| None).unwrap().more);
    }

    #[test]
    fn libraries_list_only_movies_and_shows() {
        let body = r#"{"MediaContainer":{"Directory":[{"key":"1","title":"Movies","type":"movie"},{"key":"3","title":"Music","type":"artist"}]}}"#;
        let view = browse_view(body, &Place::Libraries, |_, _| None).unwrap();
        assert_eq!(view.sections, vec![SectionView { key: "1".into(), title: "Movies".into(), kind: "movie".into() }]);
    }
}
