mod device;
mod encode;
mod library;
mod pin;
mod playback;
mod servers;
pub mod view;

pub use device::{Device, Method, Request};
pub use library::{choices, collections, continue_watching, children, details, image_url, item, items_in, mark_watched, parse_choices, parse_items, playlist_items, playlists, similar, Choice, Field, Filters, Listing, Person, Sort, Tag, WatchStatus, parse_sections, search, sections, Item, ItemKind, Media, Part, Section, Track, TrackKind};
pub use pin::{auth_url, check_pin, create_pin, create_short_pin, parse_pin, short_code_url, Pin};
pub use playback::{choose_stream, decision, device_session, direct_url, hls_url, now_playing, others_hls_session, own_transcodes, session_playlist_url, select_tracks, stop_transcode, timeline, turned_down, Fit, Pick, PlayState, Stream};
pub use servers::{identity, parse_servers, resources, Connection, Server};

pub const PROVIDER: &str = "plex";

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PlexError {
    #[error("Plex sent something Commy could not read")]
    Unreadable,
}

pub type PlexResult<T> = Result<T, PlexError>;
