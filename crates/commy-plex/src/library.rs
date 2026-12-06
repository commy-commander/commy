use serde::Deserialize;

use crate::device::{Device, Request};
use crate::encode::{component, query};
use crate::{PlexError, PlexResult};

pub const PAGE_SIZE: u32 = 60;
const SEARCH_LIMIT: &str = "40";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Section {
    pub key: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
}

impl Section {
    pub fn holds_video(&self) -> bool {
        matches!(self.kind.as_str(), "movie" | "show")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Movie,
    Show,
    Season,
    Episode,
    Collection,
    Playlist,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: u64,
    #[serde(default)]
    stream_type: u8,
    #[serde(default)]
    pub display_title: Option<String>,
    #[serde(default)]
    pub extended_display_title: Option<String>,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub bit_depth: Option<u32>,
    #[serde(default)]
    pub language: Option<String>,
}

impl Track {
    pub fn kind(&self) -> TrackKind {
        match self.stream_type {
            1 => TrackKind::Video,
            2 => TrackKind::Audio,
            3 => TrackKind::Subtitle,
            _ => TrackKind::Other,
        }
    }

    pub fn label(&self) -> String {
        self.extended_display_title.clone().or_else(|| self.display_title.clone()).unwrap_or_else(|| format!("#{}", self.id))
    }

    pub fn language_name(&self) -> Option<String> {
        self.language.clone().or_else(|| self.display_title.clone()).filter(|name| !name.trim().is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Part {
    #[serde(default)]
    pub id: Option<u64>,
    pub key: String,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default, rename = "Stream")]
    pub tracks: Vec<Track>,
}

impl Part {
    pub fn tracks_of(&self, kind: TrackKind) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(move |track| track.kind() == kind)
    }

    pub fn video(&self) -> Option<&Track> {
        self.tracks_of(TrackKind::Video).next()
    }

    pub fn picked_subtitle(&self) -> Option<&Track> {
        self.tracks_of(TrackKind::Subtitle).find(|track| track.selected)
    }

    pub fn picked_audio_is_first(&self) -> bool {
        let mut audio = self.tracks_of(TrackKind::Audio);
        let first = audio.next();
        match self.tracks_of(TrackKind::Audio).find(|track| track.selected) {
            Some(picked) => first.is_some_and(|first| first.id == picked.id),
            None => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub video_codec: Option<String>,
    #[serde(default)]
    pub audio_codec: Option<String>,
    #[serde(default)]
    pub bitrate: Option<u32>,
    #[serde(default)]
    pub video_resolution: Option<String>,
    #[serde(default, rename = "Part")]
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub rating_key: String,
    #[serde(rename = "type", default)]
    kind_name: String,
    pub title: String,
    #[serde(default)]
    pub grandparent_title: Option<String>,
    #[serde(default)]
    pub parent_index: Option<u32>,
    #[serde(default)]
    pub index: Option<u32>,
    #[serde(default)]
    pub year: Option<u32>,
    #[serde(default)]
    pub duration: Option<u64>,
    #[serde(default)]
    pub view_offset: Option<u64>,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub grandparent_thumb: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub leaf_count: Option<u32>,
    #[serde(default)]
    pub parent_rating_key: Option<String>,
    #[serde(default)]
    pub grandparent_rating_key: Option<String>,
    #[serde(default)]
    pub parent_title: Option<String>,
    #[serde(default)]
    pub title_sort: Option<String>,
    #[serde(default)]
    pub added_at: Option<i64>,
    #[serde(default)]
    pub last_viewed_at: Option<i64>,
    #[serde(default)]
    pub originally_available_at: Option<String>,
    #[serde(default)]
    pub view_count: Option<u32>,
    #[serde(default)]
    pub viewed_leaf_count: Option<u32>,
    #[serde(default)]
    pub child_count: Option<u32>,
    #[serde(default)]
    pub art: Option<String>,
    #[serde(default)]
    pub composite: Option<String>,
    #[serde(default)]
    pub rating: Option<f32>,
    #[serde(default)]
    pub audience_rating: Option<f32>,
    #[serde(default)]
    pub content_rating: Option<String>,
    #[serde(default)]
    pub studio: Option<String>,
    #[serde(default, rename = "Genre")]
    pub genres: Vec<Tag>,
    #[serde(default, rename = "Director")]
    pub directors: Vec<Tag>,
    #[serde(default, rename = "Role")]
    pub cast: Vec<Person>,
    #[serde(default, rename = "OnDeck")]
    on_deck: Option<serde_json::Value>,
    #[serde(default, rename = "Media")]
    pub media: Vec<Media>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Tag {
    pub tag: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Person {
    pub tag: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub thumb: Option<String>,
}

impl Item {
    pub fn kind(&self) -> ItemKind {
        match self.kind_name.as_str() {
            "movie" => ItemKind::Movie,
            "show" => ItemKind::Show,
            "season" => ItemKind::Season,
            "episode" => ItemKind::Episode,
            "collection" => ItemKind::Collection,
            "playlist" => ItemKind::Playlist,
            _ => ItemKind::Other,
        }
    }

    pub fn playable(&self) -> bool {
        matches!(self.kind(), ItemKind::Movie | ItemKind::Episode)
    }

    pub fn display_title(&self) -> String {
        match (self.kind(), &self.grandparent_title, self.parent_index, self.index) {
            (ItemKind::Episode, Some(show), Some(season), Some(episode)) => format!("{show} S{season}E{episode}: {}", self.title),
            (ItemKind::Episode, Some(show), _, _) => format!("{show}: {}", self.title),
            (ItemKind::Movie, _, _, _) => self.year.map_or_else(|| self.title.clone(), |year| format!("{} ({year})", self.title)),
            _ => self.title.clone(),
        }
    }

    pub fn first_part(&self) -> Option<&Part> {
        self.media.first().and_then(|media| media.parts.first())
    }

    pub fn show_key(&self) -> Option<&str> {
        match self.kind() {
            ItemKind::Show => Some(&self.rating_key),
            ItemKind::Season => self.parent_rating_key.as_deref(),
            ItemKind::Episode => self.grandparent_rating_key.as_deref(),
            _ => None,
        }
    }

    pub fn show_title(&self) -> Option<&str> {
        match self.kind() {
            ItemKind::Show => Some(&self.title),
            ItemKind::Season => self.parent_title.as_deref(),
            ItemKind::Episode => self.grandparent_title.as_deref(),
            _ => None,
        }
    }

    pub fn search_rank(&self) -> u8 {
        match self.kind() {
            ItemKind::Show => 0,
            ItemKind::Movie => 1,
            ItemKind::Season => 2,
            ItemKind::Episode => 3,
            ItemKind::Collection => 4,
            ItemKind::Playlist => 5,
            ItemKind::Other => 6,
        }
    }

    pub fn watched(&self) -> bool {
        match self.kind() {
            ItemKind::Show | ItemKind::Season | ItemKind::Collection | ItemKind::Playlist => self.leaf_count.is_some_and(|all| all > 0 && self.viewed_leaf_count.unwrap_or(0) >= all),
            _ => self.view_count.unwrap_or(0) > 0,
        }
    }

    pub fn order_by(&self, other: &Item, sort: Sort) -> std::cmp::Ordering {
        match sort {
            Sort::Title => self.sort_title().cmp(&other.sort_title()),
            Sort::Added => other.added_at.cmp(&self.added_at),
            Sort::Released => (&other.originally_available_at, other.year).cmp(&(&self.originally_available_at, self.year)),
            Sort::Watched => other.last_viewed_at.cmp(&self.last_viewed_at),
            Sort::Rating => other.score().partial_cmp(&self.score()).unwrap_or(std::cmp::Ordering::Equal),
            Sort::Runtime => self.duration.cmp(&other.duration),
        }
    }

    pub fn score(&self) -> Option<f32> {
        self.audience_rating.or(self.rating).filter(|score| *score > 0.0)
    }

    pub fn resolution(&self) -> Option<&str> {
        self.media.first().and_then(|media| media.video_resolution.as_deref())
    }

    pub fn languages(&self, kind: TrackKind) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in self.first_part().into_iter().flat_map(|part| part.tracks_of(kind)).filter_map(Track::language_name) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    pub fn next_episode(&self) -> Option<Item> {
        let found = self.on_deck.as_ref()?.get("Metadata")?;
        let entry = found.as_array().map_or(Some(found), |all| all.first())?;
        serde_json::from_value(entry.clone()).ok()
    }

    fn sort_title(&self) -> String {
        self.title_sort.as_deref().unwrap_or(&self.title).to_lowercase()
    }

    pub fn artwork(&self) -> Option<&str> {
        match self.kind() {
            ItemKind::Episode => self.grandparent_thumb.as_deref().or(self.thumb.as_deref()),
            ItemKind::Playlist => self.composite.as_deref().or(self.thumb.as_deref()),
            _ => self.thumb.as_deref(),
        }
    }

    pub fn banner(&self) -> Option<&str> {
        self.art.as_deref()
    }
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(rename = "MediaContainer")]
    container: Container,
}

#[derive(Deserialize, Default)]
struct Container {
    #[serde(default, rename = "totalSize")]
    total_size: Option<u32>,
    #[serde(default, rename = "Directory")]
    directories: Vec<serde_json::Value>,
    #[serde(default, rename = "Metadata")]
    metadata: Vec<serde_json::Value>,
    #[serde(default, rename = "Hub")]
    hubs: Vec<Hub>,
}

#[derive(Deserialize, Default)]
struct Hub {
    #[serde(default, rename = "Directory")]
    directories: Vec<serde_json::Value>,
    #[serde(default, rename = "Metadata")]
    metadata: Vec<serde_json::Value>,
}

fn container(body: &str) -> PlexResult<Container> {
    serde_json::from_str::<Envelope>(body).map(|e| e.container).map_err(|_| PlexError::Unreadable)
}

fn readable<T: serde::de::DeserializeOwned>(entries: Vec<serde_json::Value>) -> impl Iterator<Item = T> {
    entries.into_iter().filter_map(|entry| serde_json::from_value(entry).ok())
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct ChoiceEntry {
    key: String,
    title: String,
    #[serde(default, rename = "fastKey")]
    fast_key: Option<String>,
    #[serde(default)]
    size: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub value: String,
    pub title: String,
    pub count: Option<u32>,
}

fn choice_value(key: &str) -> &str {
    key.rsplit_once('=').map_or(key, |(_, value)| value)
}

pub fn parse_choices(body: &str) -> PlexResult<Vec<Choice>> {
    Ok(readable::<ChoiceEntry>(container(body)?.directories)
        .map(|entry| {
            let key = entry.fast_key.as_deref().filter(|fast| fast.contains('=')).unwrap_or(&entry.key);
            Choice { value: choice_value(key).to_string(), title: entry.title, count: entry.size }
        })
        .filter(|choice| !choice.value.is_empty() && !choice.title.trim().is_empty())
        .collect())
}

pub fn parse_sections(body: &str) -> PlexResult<Vec<Section>> {
    Ok(readable(container(body)?.directories).filter(Section::holds_video).collect())
}

pub fn parse_total(body: &str) -> Option<u32> {
    container(body).ok()?.total_size
}

pub fn parse_items(body: &str) -> PlexResult<Vec<Item>> {
    let found = container(body)?;
    let entries = found.metadata.into_iter().chain(found.directories).chain(found.hubs.into_iter().flat_map(|hub| hub.metadata.into_iter().chain(hub.directories)));
    Ok(readable::<Item>(entries.collect()).filter(|item| item.kind() != ItemKind::Other).collect())
}

fn at(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

pub fn sections(device: &Device, base: &str, token: &str) -> Request {
    device.get(at(base, "/library/sections"), Some(token))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Title,
    Added,
    Released,
    Watched,
    Rating,
    Runtime,
}

impl Sort {
    fn param(self) -> &'static str {
        match self {
            Sort::Title => "titleSort",
            Sort::Added => "addedAt:desc",
            Sort::Released => "originallyAvailableAt:desc",
            Sort::Watched => "lastViewedAt:desc",
            Sort::Rating => "audienceRating:desc",
            Sort::Runtime => "duration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchStatus {
    #[default]
    All,
    Unwatched,
    InProgress,
    Watched,
}

impl WatchStatus {
    fn term(self, shows: bool) -> Option<(&'static str, &'static str)> {
        let unwatched = if shows { "unwatchedLeaves" } else { "unwatched" };
        match self {
            WatchStatus::All => None,
            WatchStatus::Unwatched => Some((unwatched, "1")),
            WatchStatus::InProgress => Some(("inProgress", "1")),
            WatchStatus::Watched => Some((unwatched, "0")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Genre,
    Decade,
    ContentRating,
    Resolution,
}

impl Field {
    fn param(self) -> &'static str {
        match self {
            Field::Genre => "genre",
            Field::Decade => "decade",
            Field::ContentRating => "contentRating",
            Field::Resolution => "resolution",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Filters {
    pub genre: Option<String>,
    pub decade: Option<String>,
    pub content_rating: Option<String>,
    pub resolution: Option<String>,
    pub collection: Option<String>,
    pub status: WatchStatus,
}

impl Filters {
    fn terms(&self) -> Vec<(&'static str, &str)> {
        let picked = [(Field::Genre.param(), &self.genre), (Field::Decade.param(), &self.decade), (Field::ContentRating.param(), &self.content_rating), (Field::Resolution.param(), &self.resolution), ("collection", &self.collection)];
        picked.into_iter().filter_map(|(name, value)| value.as_deref().filter(|v| !v.is_empty()).map(|v| (name, v))).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    pub start: u32,
    pub size: Option<u32>,
    pub sort: Sort,
    pub unwatched: bool,
    pub shows: bool,
    pub filters: Filters,
}

impl Listing {
    pub fn page_size(&self) -> u32 {
        self.size.unwrap_or(PAGE_SIZE).clamp(1, PAGE_SIZE)
    }

    fn status(&self) -> WatchStatus {
        match (self.filters.status, self.unwatched) {
            (WatchStatus::All, true) => WatchStatus::Unwatched,
            (status, _) => status,
        }
    }
}

pub fn items_in(device: &Device, base: &str, token: &str, section: &str, listing: &Listing) -> Request {
    let start = listing.start.to_string();
    let size = listing.page_size().to_string();
    let mut terms = vec![("X-Plex-Container-Start", start.as_str()), ("X-Plex-Container-Size", size.as_str()), ("sort", listing.sort.param())];
    terms.extend(listing.status().term(listing.shows));
    terms.extend(listing.filters.terms());
    device.get(at(base, &format!("/library/sections/{}/all?{}", component(section), query(&terms))), Some(token))
}

pub fn choices(device: &Device, base: &str, token: &str, section: &str, field: Field) -> Request {
    device.get(at(base, &format!("/library/sections/{}/{}", component(section), field.param())), Some(token))
}

pub fn collections(device: &Device, base: &str, token: &str, section: &str) -> Request {
    device.get(at(base, &format!("/library/sections/{}/collections", component(section))), Some(token))
}

pub fn playlists(device: &Device, base: &str, token: &str) -> Request {
    device.get(at(base, "/playlists?playlistType=video"), Some(token))
}

pub fn playlist_items(device: &Device, base: &str, token: &str, rating_key: &str) -> Request {
    device.get(at(base, &format!("/playlists/{}/items", component(rating_key))), Some(token))
}

pub fn details(device: &Device, base: &str, token: &str, rating_key: &str) -> Request {
    device.get(at(base, &format!("/library/metadata/{}?includeOnDeck=1", component(rating_key))), Some(token))
}

pub fn similar(device: &Device, base: &str, token: &str, rating_key: &str) -> Request {
    device.get(at(base, &format!("/library/metadata/{}/similar?count=20", component(rating_key))), Some(token))
}

pub fn mark_watched(device: &Device, base: &str, token: &str, rating_key: &str, watched: bool) -> Request {
    let verb = if watched { "scrobble" } else { "unscrobble" };
    let terms = query(&[("identifier", "com.plexapp.plugins.library"), ("key", rating_key)]);
    device.get(at(base, &format!("/:/{verb}?{terms}")), Some(token))
}

pub fn continue_watching(device: &Device, base: &str, token: &str) -> Request {
    device.get(at(base, "/hubs/continueWatching/items"), Some(token))
}

pub fn children(device: &Device, base: &str, token: &str, rating_key: &str) -> Request {
    device.get(at(base, &format!("/library/metadata/{}/children", component(rating_key))), Some(token))
}

pub fn item(device: &Device, base: &str, token: &str, rating_key: &str) -> Request {
    device.get(at(base, &format!("/library/metadata/{}", component(rating_key))), Some(token))
}

pub fn search(device: &Device, base: &str, token: &str, text: &str) -> Request {
    let terms = query(&[("query", text), ("limit", SEARCH_LIMIT)]);
    device.get(at(base, &format!("/hubs/search?{terms}")), Some(token))
}

pub fn image_url(base: &str, token: &str, thumb: &str, width: u32, height: u32) -> String {
    let (width, height) = (width.to_string(), height.to_string());
    let terms = query(&[("width", &width), ("height", &height), ("minSize", "1"), ("upscale", "1"), ("url", thumb), ("X-Plex-Token", token)]);
    at(base, &format!("/photo/:/transcode?{terms}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::sample;

    const SECTIONS: &str = r#"{"MediaContainer":{"size":3,"Directory":[
      {"key":"1","title":"Movies","type":"movie"},
      {"key":"2","title":"TV Shows","type":"show"},
      {"key":"3","title":"Music","type":"artist"}]}}"#;

    const ITEMS: &str = r#"{"MediaContainer":{"size":3,"Metadata":[
      {"ratingKey":"4512","key":"/library/metadata/4512","type":"movie","title":"Night Train","year":2019,"duration":6120000,"thumb":"/library/metadata/4512/thumb/1",
       "Media":[{"container":"mp4","videoCodec":"h264","audioCodec":"aac","bitrate":4200,"Part":[{"key":"/library/parts/88/1/file.mp4","container":"mp4"}]}]},
      {"ratingKey":"901","type":"episode","title":"The Bridge","grandparentTitle":"Harbor Lights","parentIndex":2,"index":5,"viewOffset":60000,"thumb":"/e.jpg","grandparentThumb":"/show.jpg"},
      {"ratingKey":"77","type":"track","title":"A Song"}]}}"#;

    #[test]
    fn only_movie_and_show_libraries_are_offered() {
        let sections = parse_sections(SECTIONS).unwrap();
        assert_eq!(sections.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Movies", "TV Shows"]);
        assert_eq!(parse_sections("[]"), Err(PlexError::Unreadable));
    }

    #[test]
    fn items_read_their_kind_media_and_titles() {
        let items = parse_items(ITEMS).unwrap();
        assert_eq!(items.len(), 2, "music is left out");
        let movie = &items[0];
        assert_eq!(movie.kind(), ItemKind::Movie);
        assert!(movie.playable());
        assert_eq!(movie.display_title(), "Night Train (2019)");
        assert_eq!(movie.media[0].parts[0].key, "/library/parts/88/1/file.mp4");
        assert_eq!(movie.media[0].video_codec.as_deref(), Some("h264"));
        let episode = &items[1];
        assert_eq!(episode.display_title(), "Harbor Lights S2E5: The Bridge");
        assert_eq!(episode.view_offset, Some(60000));
        assert_eq!(episode.artwork(), Some("/show.jpg"));
    }

    #[test]
    fn search_results_come_out_of_their_hubs() {
        let body = r#"{"MediaContainer":{"Hub":[{"type":"movie","Metadata":[{"ratingKey":"1","type":"movie","title":"A"}]},{"type":"show","Metadata":[{"ratingKey":"2","type":"show","title":"B"}]}]}}"#;
        let found = parse_items(body).unwrap();
        assert_eq!(found.iter().map(|i| i.rating_key.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert!(!found[1].playable(), "a show opens its seasons");
    }

    #[test]
    fn a_show_with_an_all_episodes_entry_still_lists_its_seasons() {
        let body = r#"{"MediaContainer":{"size":3,"key":"300","title1":"TV Shows","title2":"Arrested Development",
          "Directory":[{"leafCount":68,"thumb":"/library/metadata/300/thumb/1","viewedLeafCount":0,"key":"/library/metadata/300/allLeaves","title":"All episodes"}],
          "Metadata":[
            {"ratingKey":"301","key":"/library/metadata/301/children","parentRatingKey":"300","type":"season","title":"Season 1","parentTitle":"Arrested Development","index":1,"leafCount":22,"thumb":"/s1.jpg","addedAt":1600000000,"Guid":[{"id":"tvdb://1"}]},
            {"ratingKey":"302","type":"season","title":"Season 2","index":2,"leafCount":18,"weird":{"nested":[1,2]}},
            {"type":"season","title":"Broken entry without a key"}]}}"#;
        let seasons = parse_items(body).unwrap();
        assert_eq!(seasons.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Season 1", "Season 2"]);
        assert_eq!(seasons[0].leaf_count, Some(22));
        assert_eq!(parse_sections(body).unwrap(), Vec::<Section>::new());
        let hub = r#"{"MediaContainer":{"Hub":[{"type":"show","Directory":[{"ratingKey":"300","type":"show","title":"Arrested Development","thumb":"/show.jpg"}]}]}}"#;
        assert_eq!(parse_items(hub).unwrap()[0].artwork(), Some("/show.jpg"));
    }

    #[test]
    fn seasons_and_episodes_know_their_show() {
        let body = r#"{"MediaContainer":{"Metadata":[
          {"ratingKey":"20","type":"season","title":"Season 2","index":2,"leafCount":8,"parentRatingKey":"300","parentTitle":"Harbor Lights"},
          {"ratingKey":"21","type":"episode","title":"Low Tide","summary":"The boats come in.","grandparentRatingKey":"300","grandparentTitle":"Harbor Lights"},
          {"ratingKey":"300","type":"show","title":"Harbor Lights","leafCount":16}]}}"#;
        let found = parse_items(body).unwrap();
        assert_eq!(found.iter().map(Item::show_key).collect::<Vec<_>>(), [Some("300"); 3]);
        assert_eq!(found.iter().map(Item::show_title).collect::<Vec<_>>(), [Some("Harbor Lights"); 3]);
        assert_eq!(found[0].leaf_count, Some(8));
        assert_eq!(found[1].summary.as_deref(), Some("The boats come in."));
        assert_eq!(found.iter().map(Item::search_rank).collect::<Vec<_>>(), [2, 3, 0]);
    }

    #[test]
    fn library_requests_point_at_the_chosen_server() {
        let device = sample();
        let base = "https://192-168-1-9.5f2c.plex.direct:32400/";
        assert_eq!(sections(&device, base, "t").url, "https://192-168-1-9.5f2c.plex.direct:32400/library/sections");
        let page = items_in(&device, base, "t", "1", &Listing { start: 60, ..Default::default() }).url;
        assert!(page.ends_with("/library/sections/1/all?X-Plex-Container-Start=60&X-Plex-Container-Size=60&sort=titleSort"));
        let newest = items_in(&device, base, "t", "1", &Listing { sort: Sort::Added, unwatched: true, ..Default::default() }).url;
        assert!(newest.ends_with("/all?X-Plex-Container-Start=0&X-Plex-Container-Size=60&sort=addedAt%3Adesc&unwatched=1"), "{newest}");
        let shows = items_in(&device, base, "t", "2", &Listing { sort: Sort::Released, unwatched: true, shows: true, ..Default::default() }).url;
        assert!(shows.ends_with("&sort=originallyAvailableAt%3Adesc&unwatchedLeaves=1"), "{shows}");
        let watched = items_in(&device, base, "t", "2", &Listing { sort: Sort::Watched, ..Default::default() }).url;
        assert!(watched.ends_with("&sort=lastViewedAt%3Adesc"), "{watched}");
        assert!(children(&device, base, "t", "901").url.ends_with("/library/metadata/901/children"));
        assert!(item(&device, base, "t", "../x").url.ends_with("/library/metadata/..%2Fx"));
        assert!(search(&device, base, "t", "night train").url.ends_with("/hubs/search?query=night%20train&limit=40"));
        assert!(continue_watching(&device, base, "t").url.ends_with("/hubs/continueWatching/items"));
    }

    #[test]
    fn filters_and_watch_status_reach_the_library_listing() {
        let device = sample();
        let base = "https://a.plex.direct:32400";
        let filters = Filters { genre: Some("12".into()), decade: Some("2010".into()), content_rating: Some("PG-13".into()), resolution: Some("4k".into()), collection: None, status: WatchStatus::InProgress };
        let url = items_in(&device, base, "t", "1", &Listing { sort: Sort::Rating, filters, ..Default::default() }).url;
        assert!(url.ends_with("&sort=audienceRating%3Adesc&inProgress=1&genre=12&decade=2010&contentRating=PG-13&resolution=4k"), "{url}");
        let watched = Filters { status: WatchStatus::Watched, collection: Some("55".into()), ..Default::default() };
        let url = items_in(&device, base, "t", "2", &Listing { shows: true, size: Some(3), sort: Sort::Runtime, filters: watched, ..Default::default() }).url;
        assert!(url.ends_with("/all?X-Plex-Container-Start=0&X-Plex-Container-Size=3&sort=duration&unwatchedLeaves=0&collection=55"), "{url}");
        let both = Listing { unwatched: true, filters: Filters { status: WatchStatus::Watched, ..Default::default() }, ..Default::default() };
        assert!(items_in(&device, base, "t", "1", &both).url.ends_with("&unwatched=0"), "the newer status wins over the old switch");
        assert_eq!(Listing { size: Some(500), ..Default::default() }.page_size(), PAGE_SIZE);
    }

    #[test]
    fn libraries_list_their_filter_choices() {
        let device = sample();
        let base = "https://a.plex.direct:32400";
        assert!(choices(&device, base, "t", "1", Field::Genre).url.ends_with("/library/sections/1/genre"));
        assert!(choices(&device, base, "t", "1", Field::ContentRating).url.ends_with("/library/sections/1/contentRating"));
        let body = r#"{"MediaContainer":{"Directory":[
          {"fastKey":"/library/sections/1/all?genre=12","key":"12","title":"Comedy","type":"genre"},
          {"key":"/library/sections/1/all?decade=2010","title":"2010s","size":44},
          {"key":"PG-13","title":"PG-13"},
          {"key":"","title":"Empty"}]}}"#;
        let found = parse_choices(body).unwrap();
        assert_eq!(found.iter().map(|c| (c.value.as_str(), c.title.as_str())).collect::<Vec<_>>(), [("12", "Comedy"), ("2010", "2010s"), ("PG-13", "PG-13")]);
        assert_eq!(found[1].count, Some(44));
    }

    #[test]
    fn collections_playlists_and_details_have_their_own_requests() {
        let device = sample();
        let base = "https://a.plex.direct:32400";
        assert!(collections(&device, base, "t", "1").url.ends_with("/library/sections/1/collections"));
        assert!(playlists(&device, base, "t").url.ends_with("/playlists?playlistType=video"));
        assert!(playlist_items(&device, base, "t", "77").url.ends_with("/playlists/77/items"));
        assert!(details(&device, base, "t", "7").url.ends_with("/library/metadata/7?includeOnDeck=1"));
        assert!(similar(&device, base, "t", "7").url.ends_with("/library/metadata/7/similar?count=20"));
        assert!(mark_watched(&device, base, "t", "7", true).url.ends_with("/:/scrobble?identifier=com.plexapp.plugins.library&key=7"));
        assert!(mark_watched(&device, base, "t", "7", false).url.ends_with("/:/unscrobble?identifier=com.plexapp.plugins.library&key=7"));
    }

    #[test]
    fn details_read_ratings_people_languages_and_the_next_episode() {
        let movie = r#"{"MediaContainer":{"Metadata":[{"ratingKey":"7","type":"movie","title":"Copper Moon","year":2022,"duration":6120000,
          "art":"/library/metadata/7/art/1","audienceRating":7.8,"rating":6.1,"contentRating":"PG-13","studio":"Lantern Pictures",
          "Genre":[{"tag":"Comedy"},{"tag":"Family"}],"Director":[{"tag":"Mara Lindqvist"}],
          "Role":[{"tag":"Ines Varga","role":"June","thumb":"https://metadata-static.plex.tv/p/1.jpg"},{"tag":"Theo Marsh"}],
          "Media":[{"videoResolution":"4k","Part":[{"key":"/p","Stream":[{"id":1,"streamType":1},{"id":2,"streamType":2,"language":"English"},{"id":3,"streamType":2,"language":"English"},{"id":4,"streamType":2,"displayTitle":"Spanish"},{"id":5,"streamType":3,"language":"English"}]}]}]}]}}"#;
        let item = &parse_items(movie).unwrap()[0];
        assert_eq!(item.score(), Some(7.8));
        assert_eq!(item.banner(), Some("/library/metadata/7/art/1"));
        assert_eq!(item.content_rating.as_deref(), Some("PG-13"));
        assert_eq!(item.genres.iter().map(|g| g.tag.as_str()).collect::<Vec<_>>(), ["Comedy", "Family"]);
        assert_eq!(item.cast[0].role.as_deref(), Some("June"));
        assert_eq!(item.resolution(), Some("4k"));
        assert_eq!(item.languages(TrackKind::Audio), ["English", "Spanish"]);
        assert_eq!(item.languages(TrackKind::Subtitle), ["English"]);
        assert_eq!(item.next_episode(), None);
        let show = r#"{"MediaContainer":{"Metadata":[{"ratingKey":"300","type":"show","title":"Harbor Lights","leafCount":18,"viewedLeafCount":12,"childCount":2,
          "OnDeck":{"Metadata":{"ratingKey":"325","type":"episode","title":"Dry Dock","parentIndex":2,"index":5,"grandparentTitle":"Harbor Lights"}}}]}}"#;
        let item = &parse_items(show).unwrap()[0];
        assert_eq!(item.child_count, Some(2));
        assert!(!item.watched());
        assert_eq!(item.next_episode().unwrap().display_title(), "Harbor Lights S2E5: Dry Dock");
        let listed = r#"{"MediaContainer":{"Metadata":[{"ratingKey":"300","type":"show","title":"H","OnDeck":{"Metadata":[{"ratingKey":"326","type":"episode","title":"North Light"}]}}]}}"#;
        assert_eq!(parse_items(listed).unwrap()[0].next_episode().unwrap().rating_key, "326");
    }

    #[test]
    fn collections_and_playlists_are_kept_and_use_their_own_pictures() {
        let body = r#"{"MediaContainer":{"Metadata":[
          {"ratingKey":"55","type":"collection","title":"The Comet Trilogy","childCount":3,"thumb":"/c.jpg"},
          {"ratingKey":"77","type":"playlist","title":"Friday movie night","leafCount":8,"viewedLeafCount":8,"duration":48000000,"composite":"/playlists/77/composite/1","playlistType":"video"}]}}"#;
        let found = parse_items(body).unwrap();
        assert_eq!(found.iter().map(Item::kind).collect::<Vec<_>>(), [ItemKind::Collection, ItemKind::Playlist]);
        assert_eq!(found[0].artwork(), Some("/c.jpg"));
        assert_eq!(found[1].artwork(), Some("/playlists/77/composite/1"));
        assert!(found[1].watched());
        assert!(!found.iter().any(Item::playable));
    }

    #[test]
    fn rating_and_runtime_order_titles() {
        let body = r#"{"MediaContainer":{"Metadata":[
          {"ratingKey":"1","type":"movie","title":"A","audienceRating":6.0,"duration":200},
          {"ratingKey":"2","type":"movie","title":"B","rating":8.5,"duration":100},
          {"ratingKey":"3","type":"movie","title":"C","duration":300}]}}"#;
        let mut found = parse_items(body).unwrap();
        found.sort_by(|a, b| a.order_by(b, Sort::Rating));
        assert_eq!(found.iter().map(|i| i.rating_key.as_str()).collect::<Vec<_>>(), ["2", "1", "3"]);
        found.sort_by(|a, b| a.order_by(b, Sort::Runtime));
        assert_eq!(found.iter().map(|i| i.rating_key.as_str()).collect::<Vec<_>>(), ["2", "1", "3"]);
    }

    #[test]
    fn artwork_is_resized_by_the_server() {
        let url = image_url("https://a.plex.direct:32400", "t", "/library/metadata/4512/thumb/1", 200, 300);
        assert_eq!(url, "https://a.plex.direct:32400/photo/:/transcode?width=200&height=300&minSize=1&upscale=1&url=%2Flibrary%2Fmetadata%2F4512%2Fthumb%2F1&X-Plex-Token=t");
    }
}
