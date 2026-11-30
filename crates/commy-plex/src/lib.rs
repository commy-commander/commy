mod device;
mod encode;
mod library;
mod pin;
mod playback;
mod servers;
pub mod view;

pub use device::{Device, Method, Request};
pub use library::{continue_watching, children, image_url, item, items_in, parse_items, Listing, Sort, parse_sections, search, sections, Item, ItemKind, Media, Part, Section, Track, TrackKind};
pub use pin::{auth_url, check_pin, create_pin, parse_pin, short_code_url, Pin};
pub use playback::{choose_stream, device_session, direct_url, hls_url, now_playing, own_transcodes, select_tracks, stop_transcode, timeline, Fit, Pick, PlayState, Stream};
pub use servers::{identity, parse_servers, resources, Connection, Server};

pub const PROVIDER: &str = "plex";

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PlexError {
    #[error("Plex sent something Commy could not read")]
    Unreadable,
}

pub type PlexResult<T> = Result<T, PlexError>;
