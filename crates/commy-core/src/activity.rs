use crate::ids::{ChannelId, UserId};
use crate::message::Attachment;
use crate::permissions::Permissions;
use crate::server::{PinnedActivity, Server};
use crate::store::ServerState;
use serde::{Deserialize, Serialize};

pub const MAX_ACTIVITY_ID_CHARS: usize = 64;
pub const MAX_WATCH_URL_CHARS: usize = 2048;
pub const BOARD_CELLS: usize = 9;
pub const MAX_PLAYERS: usize = 2;
pub const MAX_PARTICIPANTS: usize = 99;
pub const VIDEO_LINK_EXTENSIONS: [&str; 3] = ["mp4", "webm", "ogg"];
pub const YOUTUBE_VIDEO_ID_CHARS: usize = 11;
pub const MAX_QUEUE_LENGTH: usize = 50;
pub const MAX_QUEUE_TITLE_CHARS: usize = 120;
pub const MAX_MEDIA_PROVIDER_CHARS: usize = 16;
pub const MAX_MEDIA_KEY_CHARS: usize = 64;
pub const PLEX_PROVIDER: &str = "plex";
const CELL_EMPTY: u8 = 0;
const CELL_O: u8 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchSource {
    Link { url: String },
    Attachment { attachment: Attachment },
    #[serde(rename = "youtube")]
    YouTube { video: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Watch { source: WatchSource },
    TicTacToe,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub id: String,
    pub kind: ActivityKind,
    pub starter: UserId,
    pub started_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityInput {
    Join,
    Leave,
    Playback { playing: bool, position: f64, at: i64 },
    Move { cell: u8 },
    Rematch,
    Sync {
        participants: Vec<UserId>,
        players: Vec<UserId>,
        board: Vec<u8>,
        playing: bool,
        position: f64,
        at: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedWatch {
    pub slot: u32,
    pub source: WatchSource,
    pub title: String,
    pub by: UserId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueChange {
    Add { source: WatchSource, title: String },
    Remove { slot: u32 },
    Skip { run: String },
    Finished { run: String },
    Lineup { items: Vec<QueuedWatch> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    pub provider: String,
    pub library: String,
    pub item: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaWatch {
    pub id: String,
    pub media: MediaItem,
    pub starter: UserId,
    pub started_at: i64,
}

pub fn is_video_link(url: &str) -> bool {
    if url.len() > MAX_WATCH_URL_CHARS || url.chars().any(char::is_whitespace) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let Some((host, _)) = path.split_once('/') else { return false };
    if host.is_empty() {
        return false;
    }
    let file = path.rsplit('/').next().unwrap_or("");
    let Some((stem, ext)) = file.rsplit_once('.') else { return false };
    !stem.is_empty() && VIDEO_LINK_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e))
}

pub fn is_youtube_video_id(id: &str) -> bool {
    id.len() == YOUTUBE_VIDEO_ID_CHARS && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl WatchSource {
    pub fn valid(&self) -> bool {
        match self {
            WatchSource::Link { url } => is_video_link(url),
            WatchSource::Attachment { attachment } => {
                attachment.mime_type.starts_with("video/") && !attachment.blob.is_empty() && !attachment.filename.is_empty()
            }
            WatchSource::YouTube { video } => is_youtube_video_id(video),
        }
    }
}

pub(crate) fn plain_media_key(key: &str, max: usize) -> bool {
    !key.is_empty() && key.len() <= max && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl MediaItem {
    pub fn valid(&self) -> bool {
        plain_media_key(&self.provider, MAX_MEDIA_PROVIDER_CHARS)
            && self.provider.chars().all(|c| !c.is_ascii_uppercase())
            && plain_media_key(&self.library, MAX_MEDIA_KEY_CHARS)
            && plain_media_key(&self.item, MAX_MEDIA_KEY_CHARS)
            && !self.title.trim().is_empty()
            && plain_title(&self.title)
    }

    pub fn is_plex(&self) -> bool {
        self.provider == PLEX_PROVIDER
    }
}

impl MediaWatch {
    pub fn valid(&self) -> bool {
        plain_run_id(&self.id) && self.media.valid()
    }
}

impl ActivityKind {
    pub fn name(&self) -> &'static str {
        match self {
            ActivityKind::Watch { .. } => "Watch together",
            ActivityKind::TicTacToe => "Tic-tac-toe",
        }
    }

    pub fn valid(&self) -> bool {
        match self {
            ActivityKind::Watch { source } => source.valid(),
            ActivityKind::TicTacToe => true,
        }
    }
}

impl Activity {
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= MAX_ACTIVITY_ID_CHARS
            && self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && self.kind.valid()
    }
}

fn finite_position(position: f64) -> bool {
    position.is_finite() && position >= 0.0
}

impl ActivityInput {
    pub fn valid_for(&self, kind: &ActivityKind) -> bool {
        self.fits(matches!(kind, ActivityKind::Watch { .. }))
    }

    fn fits(&self, watch: bool) -> bool {
        match self {
            ActivityInput::Join | ActivityInput::Leave => true,
            ActivityInput::Playback { position, .. } => watch && finite_position(*position),
            ActivityInput::Move { cell } => !watch && (*cell as usize) < BOARD_CELLS,
            ActivityInput::Rematch => !watch,
            ActivityInput::Sync { participants, players, board, position, .. } => {
                participants.len() <= MAX_PARTICIPANTS
                    && players.len() <= MAX_PLAYERS
                    && board.len() == BOARD_CELLS
                    && board.iter().all(|c| (CELL_EMPTY..=CELL_O).contains(c))
                    && finite_position(*position)
            }
        }
    }

    pub fn starter_only(&self) -> bool {
        matches!(self, ActivityInput::Sync { .. })
    }
}

fn plain_title(title: &str) -> bool {
    title.chars().count() <= MAX_QUEUE_TITLE_CHARS && !title.chars().any(char::is_control)
}

fn plain_run_id(run: &str) -> bool {
    !run.is_empty() && run.len() <= MAX_ACTIVITY_ID_CHARS && run.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl QueuedWatch {
    pub fn valid(&self) -> bool {
        self.source.valid() && plain_title(&self.title)
    }
}

impl QueueChange {
    pub fn valid(&self) -> bool {
        match self {
            QueueChange::Add { source, title } => source.valid() && plain_title(title),
            QueueChange::Remove { .. } => true,
            QueueChange::Skip { run } | QueueChange::Finished { run } => plain_run_id(run),
            QueueChange::Lineup { items } => {
                let mut slots: Vec<u32> = items.iter().map(|item| item.slot).collect();
                slots.sort_unstable();
                slots.dedup();
                items.len() <= MAX_QUEUE_LENGTH && slots.len() == items.len() && items.iter().all(QueuedWatch::valid)
            }
        }
    }

    pub fn starter_only(&self) -> bool {
        matches!(self, QueueChange::Lineup { .. })
    }
}

pub fn moderates_voice(perms: Permissions) -> bool {
    perms.allows(Permissions::MOVE_MEMBERS) || perms.allows(Permissions::MUTE_MEMBERS) || perms.allows(Permissions::DEAFEN_MEMBERS)
}

fn may_stop(server: &Server, by: UserId, starter: UserId) -> bool {
    starter == by || moderates_voice(server.permissions_for(by))
}

pub fn may_end(server: &Server, by: UserId, running: &Activity) -> bool {
    may_stop(server, by, running.starter)
}

pub fn present(state: &ServerState, user: UserId, channel: ChannelId) -> bool {
    state.voice_states.get(&user) == Some(&channel)
}

pub fn may_end_media(server: &Server, by: UserId, running: &MediaWatch) -> bool {
    may_stop(server, by, running.starter)
}

fn may_replace_running(state: &ServerState, by: UserId, channel: ChannelId) -> bool {
    let activity = state.activities.get(&channel).is_none_or(|current| may_end(&state.server, by, current));
    let media = state.media_watches.get(&channel).is_none_or(|current| may_end_media(&state.server, by, current));
    activity && media
}

pub fn pinned(state: &ServerState, channel: ChannelId) -> Option<PinnedActivity> {
    state.server.channel(channel).and_then(|c| c.activity()).map(|a| a.kind)
}

pub fn fits_channel(state: &ServerState, channel: ChannelId, activity: &Activity) -> bool {
    match pinned(state, channel) {
        None => state.server.activities_enabled,
        Some(PinnedActivity::Watch) => matches!(activity.kind, ActivityKind::Watch { .. }),
        Some(PinnedActivity::Plex) => false,
    }
}

pub fn media_fits_channel(state: &ServerState, channel: ChannelId, watch: &MediaWatch) -> bool {
    match pinned(state, channel) {
        None => state.server.activities_enabled,
        Some(PinnedActivity::Watch) => true,
        Some(PinnedActivity::Plex) => watch.media.provider == PLEX_PROVIDER,
    }
}

pub fn admits_set(state: &ServerState, by: UserId, channel: ChannelId, activity: Option<&Activity>) -> bool {
    if !present(state, by, channel) || activity.is_some_and(|a| !fits_channel(state, channel, a)) {
        return false;
    }
    match activity {
        Some(next) => next.starter == by && next.valid() && may_replace_running(state, by, channel),
        None => state.activities.get(&channel).is_some_and(|current| may_end(&state.server, by, current)),
    }
}

pub fn admits_media_set(state: &ServerState, by: UserId, channel: ChannelId, watch: Option<&MediaWatch>) -> bool {
    if !present(state, by, channel) || watch.is_some_and(|w| !media_fits_channel(state, channel, w)) {
        return false;
    }
    match watch {
        Some(next) => next.starter == by && next.valid() && may_replace_running(state, by, channel),
        None => state.media_watches.get(&channel).is_some_and(|current| may_end_media(&state.server, by, current)),
    }
}

struct Running {
    watch: bool,
    starter: UserId,
}

fn running(state: &ServerState, channel: ChannelId) -> Option<Running> {
    if let Some(activity) = state.activities.get(&channel) {
        return Some(Running { watch: matches!(activity.kind, ActivityKind::Watch { .. }), starter: activity.starter });
    }
    state.media_watches.get(&channel).map(|media| Running { watch: true, starter: media.starter })
}

pub fn admits_input(state: &ServerState, by: UserId, channel: ChannelId, input: &ActivityInput) -> bool {
    let Some(running) = running(state, channel) else { return false };
    present(state, by, channel) && input.fits(running.watch) && (!input.starter_only() || running.starter == by)
}

pub fn admits_queue(state: &ServerState, by: UserId, channel: ChannelId, change: &QueueChange) -> bool {
    let Some(running) = running(state, channel) else { return false };
    running.watch && present(state, by, channel) && change.valid() && (!change.starter_only() || running.starter == by)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CallActivity {
    Set { activity: Option<Activity> },
    Input { seq: u64, input: ActivityInput },
    Queue { seq: u64, change: QueueChange },
}

impl Eq for CallActivity {}

impl WatchSource {
    pub fn fits_a_call(&self) -> bool {
        self.valid() && !matches!(self, WatchSource::Attachment { .. })
    }
}

impl Activity {
    pub fn fits_a_call(&self) -> bool {
        self.valid()
            && match &self.kind {
                ActivityKind::Watch { source } => source.fits_a_call(),
                ActivityKind::TicTacToe => true,
            }
    }
}

impl QueueChange {
    pub fn fits_a_call(&self) -> bool {
        self.valid()
            && match self {
                QueueChange::Add { source, .. } => source.fits_a_call(),
                QueueChange::Lineup { items } => items.iter().all(|item| item.source.fits_a_call()),
                QueueChange::Remove { .. } | QueueChange::Skip { .. } | QueueChange::Finished { .. } => true,
            }
    }
}

pub fn admits_call_activity(running: Option<&Activity>, by: UserId, step: &CallActivity) -> bool {
    match step {
        CallActivity::Set { activity: Some(next) } => next.starter == by && next.fits_a_call(),
        CallActivity::Set { activity: None } => running.is_some(),
        CallActivity::Input { input, .. } => {
            running.is_some_and(|run| input.valid_for(&run.kind) && (!input.starter_only() || run.starter == by))
        }
        CallActivity::Queue { change, .. } => running.is_some_and(|run| {
            matches!(run.kind, ActivityKind::Watch { .. }) && change.fits_a_call() && (!change.starter_only() || run.starter == by)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ServerEvent;
    use crate::test_support::{fixture, join};

    fn game(starter: UserId) -> Activity {
        Activity { id: "run-1".into(), kind: ActivityKind::TicTacToe, starter, started_at: 1_000 }
    }

    fn watch(starter: UserId, url: &str) -> Activity {
        let source = WatchSource::Link { url: url.into() };
        Activity { id: "run-2".into(), kind: ActivityKind::Watch { source }, starter, started_at: 1_000 }
    }

    fn enter_voice(state: &mut ServerState, user: UserId, channel: ChannelId) {
        let event = ServerEvent::VoiceState { user, channel: Some(channel), muted: false, deafened: false, since: None };
        assert_eq!(state.apply(event), Ok(true));
    }

    #[test]
    fn only_direct_https_video_links_count() {
        assert!(is_video_link("https://example.org/clips/final.mp4"));
        assert!(is_video_link("https://example.org/a/b.WEBM?token=1#t=10"));
        assert!(is_video_link("https://example.org/talk.ogg"));
        assert!(!is_video_link("http://example.org/final.mp4"), "plain http leaks the viewer");
        assert!(!is_video_link("https://example.org/watch?v=abc"));
        assert!(!is_video_link("https://example.org/final.mkv"));
        assert!(!is_video_link("https://example.org/.mp4"));
        assert!(!is_video_link("https://example.org"));
        assert!(!is_video_link("https:///final.mp4"));
        assert!(!is_video_link("https://example.org/a b.mp4"));
        assert!(!is_video_link(&format!("https://example.org/{}.mp4", "x".repeat(MAX_WATCH_URL_CHARS))));
    }

    #[test]
    fn attachments_must_be_videos() {
        let video = Attachment { blob: "b".into(), filename: "clip.mp4".into(), size_bytes: 1, mime_type: "video/mp4".into(), provider: None };
        assert!(WatchSource::Attachment { attachment: video.clone() }.valid());
        let image = Attachment { mime_type: "image/png".into(), ..video.clone() };
        assert!(!WatchSource::Attachment { attachment: image }.valid());
        let blank = Attachment { blob: String::new(), ..video };
        assert!(!WatchSource::Attachment { attachment: blank }.valid());
    }

    #[test]
    fn youtube_sources_carry_only_a_video_id() {
        assert!(WatchSource::YouTube { video: "dQw4w9WgXcQ".into() }.valid());
        assert!(WatchSource::YouTube { video: "a-b_c-d_e-f".into() }.valid());
        assert!(!WatchSource::YouTube { video: "short".into() }.valid());
        assert!(!WatchSource::YouTube { video: "dQw4w9WgXcQx".into() }.valid());
        assert!(!WatchSource::YouTube { video: "dQw4w9WgX/Q".into() }.valid());
        assert!(!WatchSource::YouTube { video: "https://you".into() }.valid());
    }

    #[test]
    fn youtube_keeps_earlier_wire_tags_and_has_a_plain_json_name() {
        let tag = |source: WatchSource| postcard::to_stdvec(&source).unwrap()[0];
        assert_eq!(tag(WatchSource::Link { url: "https://example.org/a.mp4".into() }), 0);
        assert_eq!(tag(WatchSource::YouTube { video: "dQw4w9WgXcQ".into() }), 2);
        let json = serde_json::to_string(&WatchSource::YouTube { video: "dQw4w9WgXcQ".into() }).unwrap();
        assert_eq!(json, r#"{"youtube":{"video":"dQw4w9WgXcQ"}}"#);
    }

    #[test]
    fn activity_ids_are_short_and_plain() {
        let user = UserId::new();
        assert!(game(user).valid());
        assert!(!Activity { id: String::new(), ..game(user) }.valid());
        assert!(!Activity { id: "x".repeat(MAX_ACTIVITY_ID_CHARS + 1), ..game(user) }.valid());
        assert!(!Activity { id: "run 1".into(), ..game(user) }.valid());
        assert!(watch(user, "https://example.org/a.mp4").valid());
        assert!(!watch(user, "https://example.org/a").valid());
    }

    #[test]
    fn inputs_match_their_activity() {
        let board = ActivityKind::TicTacToe;
        let film = ActivityKind::Watch { source: WatchSource::Link { url: "https://example.org/a.mp4".into() } };
        assert!(ActivityInput::Join.valid_for(&board) && ActivityInput::Leave.valid_for(&film));
        assert!(ActivityInput::Move { cell: 8 }.valid_for(&board));
        assert!(!ActivityInput::Move { cell: 9 }.valid_for(&board));
        assert!(!ActivityInput::Move { cell: 0 }.valid_for(&film));
        assert!(ActivityInput::Rematch.valid_for(&board) && !ActivityInput::Rematch.valid_for(&film));
        assert!(ActivityInput::Playback { playing: true, position: 12.5, at: 1 }.valid_for(&film));
        assert!(!ActivityInput::Playback { playing: true, position: -1.0, at: 1 }.valid_for(&film));
        assert!(!ActivityInput::Playback { playing: true, position: f64::NAN, at: 1 }.valid_for(&film));
        assert!(!ActivityInput::Playback { playing: true, position: 1.0, at: 1 }.valid_for(&board));
        let sync = |board: Vec<u8>, players: usize| ActivityInput::Sync {
            participants: vec![],
            players: vec![UserId::new(); players],
            board,
            playing: false,
            position: 0.0,
            at: 0,
        };
        assert!(sync(vec![0; 9], 2).valid_for(&board));
        assert!(!sync(vec![0; 8], 2).valid_for(&board));
        assert!(!sync(vec![3; 9], 2).valid_for(&board));
        assert!(!sync(vec![0; 9], 3).valid_for(&board));
        assert!(sync(vec![0; 9], 0).starter_only() && !ActivityInput::Join.starter_only());
    }

    #[test]
    fn starting_needs_voice_presence_and_one_activity_per_channel() {
        let (mut state, _, owner) = fixture();
        let voice = state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap();
        let user = join(&mut state, "user");
        let other = join(&mut state, "other");
        state.server.activities_enabled = true;
        assert!(!admits_set(&state, user, voice, Some(&game(user))), "not in the channel yet");
        enter_voice(&mut state, user, voice);
        enter_voice(&mut state, other, voice);
        enter_voice(&mut state, owner, voice);
        state.server.activities_enabled = false;
        assert!(!admits_set(&state, user, voice, Some(&game(user))), "Activities are off for this server");
        state.server.activities_enabled = true;
        assert!(admits_set(&state, user, voice, Some(&game(user))));
        assert!(!admits_set(&state, user, voice, Some(&game(other))), "a start names its own starter");
        assert!(!admits_set(&state, user, voice, None), "nothing to end yet");
        let start = ServerEvent::ActivitySet { server: state.server.id, channel: voice, activity: Some(game(user)), by: user };
        assert_eq!(state.apply(start), Ok(true));
        assert_eq!(state.activities.get(&voice), Some(&game(user)));
        assert!(!admits_set(&state, other, voice, Some(&game(other))), "one activity per channel");
        assert!(admits_set(&state, user, voice, Some(&game(user))), "the starter may re-announce its own run");
        assert!(!admits_set(&state, other, voice, None), "a participant cannot end it");
        assert!(admits_set(&state, user, voice, None));
        assert!(admits_set(&state, owner, voice, None), "a voice moderator can end it");
        assert!(admits_set(&state, owner, voice, Some(&game(owner))), "a moderator may replace it");
        assert!(admits_input(&state, other, voice, &ActivityInput::Join));
        assert!(!admits_input(&state, other, voice, &ActivityInput::Playback { playing: true, position: 0.0, at: 0 }));
        let sync = ActivityInput::Sync { participants: vec![], players: vec![], board: vec![0; 9], playing: false, position: 0.0, at: 0 };
        assert!(!admits_input(&state, other, voice, &sync), "only the starter syncs");
        assert!(admits_input(&state, user, voice, &sync));
        let stranger = UserId::new();
        assert!(!admits_input(&state, stranger, voice, &ActivityInput::Join));
    }

    #[test]
    fn the_run_ends_with_its_starter_or_when_the_starter_leaves_voice() {
        let (mut state, _, _) = fixture();
        state.server.activities_enabled = true;
        let sid = state.server.id;
        let voice = state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap();
        let user = join(&mut state, "user");
        enter_voice(&mut state, user, voice);
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(game(user)), by: user };
        assert_eq!(state.apply(start.clone()), Ok(true));
        assert_eq!(state.apply(start), Ok(false), "announcing the same run again changes nothing");
        let end = ServerEvent::ActivitySet { server: sid, channel: voice, activity: None, by: user };
        assert_eq!(state.apply(end.clone()), Ok(true));
        assert!(state.activities.is_empty());
        assert_eq!(state.apply(end), Ok(false));
        let again = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(game(user)), by: user };
        assert_eq!(state.apply(again), Ok(true));
        let leave = ServerEvent::VoiceState { user, channel: None, muted: false, deafened: false, since: None };
        assert_eq!(state.apply(leave), Ok(true));
        assert!(state.activities.is_empty(), "the starter leaving voice ends the run");
        let input = ServerEvent::ActivityInput { server: sid, channel: voice, seq: 1, input: ActivityInput::Join, by: user };
        assert_eq!(state.apply(input), Ok(false), "inputs never touch the store");
    }

    #[test]
    fn a_stranger_cannot_start_on_the_wire() {
        let (mut state, _, _) = fixture();
        let sid = state.server.id;
        let voice = state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap();
        let user = join(&mut state, "user");
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(game(user)), by: user };
        assert_eq!(state.apply(start), Ok(false), "not in voice, so nothing starts");
        enter_voice(&mut state, user, voice);
        let forged = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(game(UserId::new())), by: user };
        assert_eq!(state.apply(forged), Ok(false));
    }

    fn plex(starter: UserId, item: &str) -> MediaWatch {
        let media = MediaItem { provider: PLEX_PROVIDER.into(), library: "5f2c9e1a7b".into(), item: item.into(), title: "Night Train".into() };
        MediaWatch { id: "run-3".into(), media, starter, started_at: 1_000 }
    }

    #[test]
    fn media_items_name_a_provider_a_library_an_item_and_a_plain_title() {
        let user = UserId::new();
        assert!(plex(user, "4512").valid());
        assert!(plex(user, "4512").media.is_plex());
        let with = |change: fn(&mut MediaItem)| {
            let mut watch = plex(user, "4512");
            change(&mut watch.media);
            watch.valid()
        };
        assert!(!with(|m| m.provider = "Plex".into()), "providers are lowercase names");
        assert!(!with(|m| m.provider = String::new()));
        assert!(!with(|m| m.library = "a/b".into()));
        assert!(!with(|m| m.item = "x".repeat(MAX_MEDIA_KEY_CHARS + 1)));
        assert!(!with(|m| m.item = "../library".into()));
        assert!(!with(|m| m.title = "   ".into()));
        assert!(!with(|m| m.title = "line\nbreak".into()));
        assert!(with(|m| m.provider = "jellyfin".into()));
        assert!(!MediaWatch { id: "run 3".into(), ..plex(user, "4512") }.valid());
    }

    #[test]
    fn a_media_watch_shares_the_channel_slot_with_activities() {
        let (mut state, _, owner) = fixture();
        state.server.activities_enabled = true;
        let sid = state.server.id;
        let voice = state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap();
        let user = join(&mut state, "user");
        let other = join(&mut state, "other");
        assert!(!admits_media_set(&state, user, voice, Some(&plex(user, "1"))), "not in the channel yet");
        for who in [user, other, owner] {
            enter_voice(&mut state, who, voice);
        }
        assert!(!admits_media_set(&state, user, voice, Some(&plex(other, "1"))), "a start names its own starter");
        let start = ServerEvent::MediaWatchSet { server: sid, channel: voice, watch: Some(plex(user, "1")), by: user };
        assert_eq!(state.apply(start.clone()), Ok(true));
        assert_eq!(state.apply(start), Ok(false));
        assert!(!admits_set(&state, other, voice, Some(&game(other))), "one thing runs per channel");
        assert!(!admits_media_set(&state, other, voice, Some(&plex(other, "2"))));
        assert!(!admits_media_set(&state, other, voice, None), "a participant cannot end it");
        assert!(admits_input(&state, other, voice, &ActivityInput::Playback { playing: true, position: 4.0, at: 1 }));
        assert!(!admits_input(&state, other, voice, &ActivityInput::Move { cell: 0 }));
        assert!(admits_queue(&state, other, voice, &QueueChange::Remove { slot: 1 }));
        let next = ServerEvent::MediaWatchSet { server: sid, channel: voice, watch: Some(plex(user, "2")), by: user };
        assert_eq!(state.apply(next), Ok(true), "the starter moves on to the next episode");
        let takeover = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(game(owner)), by: owner };
        assert_eq!(state.apply(takeover), Ok(true), "a voice moderator may replace it");
        assert!(state.media_watches.is_empty());
        let back = ServerEvent::MediaWatchSet { server: sid, channel: voice, watch: Some(plex(owner, "3")), by: owner };
        assert_eq!(state.apply(back), Ok(true));
        assert!(state.activities.is_empty(), "the media watch replaced the game");
        let leave = ServerEvent::VoiceState { user: owner, channel: None, muted: false, deafened: false, since: None };
        assert_eq!(state.apply(leave), Ok(true));
        assert!(state.media_watches.is_empty(), "the starter leaving voice ends it");
    }

    fn tune(video: &str) -> WatchSource {
        WatchSource::YouTube { video: video.into() }
    }

    fn slot(slot: u32, video: &str, by: UserId) -> QueuedWatch {
        QueuedWatch { slot, source: tune(video), title: String::new(), by }
    }

    #[test]
    fn queue_changes_carry_only_real_videos_and_plain_titles() {
        let user = UserId::new();
        assert!(QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "Song".into() }.valid());
        assert!(!QueueChange::Add { source: tune("nope"), title: String::new() }.valid());
        assert!(!QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "x".repeat(MAX_QUEUE_TITLE_CHARS + 1) }.valid());
        assert!(!QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "two\nlines".into() }.valid());
        assert!(QueueChange::Add { source: WatchSource::Link { url: "https://example.org/a.mp4".into() }, title: String::new() }.valid());
        assert!(QueueChange::Skip { run: "run-1".into() }.valid());
        assert!(!QueueChange::Finished { run: "run 1".into() }.valid());
        assert!(!QueueChange::Skip { run: String::new() }.valid());
        assert!(QueueChange::Lineup { items: vec![slot(1, "dQw4w9WgXcQ", user), slot(2, "a-b_c-d_e-f", user)] }.valid());
        assert!(!QueueChange::Lineup { items: vec![slot(1, "dQw4w9WgXcQ", user), slot(1, "a-b_c-d_e-f", user)] }.valid(), "slots are unique");
        let long = (0..=MAX_QUEUE_LENGTH as u32).map(|n| slot(n, "dQw4w9WgXcQ", user)).collect();
        assert!(!QueueChange::Lineup { items: long }.valid());
        assert!(QueueChange::Lineup { items: vec![] }.starter_only() && !QueueChange::Remove { slot: 1 }.starter_only());
    }

    #[test]
    fn the_queue_belongs_to_a_running_watch_in_your_voice_channel() {
        let (mut state, _, _) = fixture();
        state.server.activities_enabled = true;
        let sid = state.server.id;
        let voice = state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap();
        let user = join(&mut state, "user");
        let other = join(&mut state, "other");
        let add = QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: String::new() };
        let lineup = QueueChange::Lineup { items: vec![slot(1, "dQw4w9WgXcQ", other)] };
        enter_voice(&mut state, user, voice);
        assert!(!admits_queue(&state, user, voice, &add), "nothing is running");
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(game(user)), by: user };
        assert_eq!(state.apply(start), Ok(true));
        assert!(!admits_queue(&state, user, voice, &add), "a game has no queue");
        let film = Activity { kind: ActivityKind::Watch { source: tune("dQw4w9WgXcQ") }, ..game(user) };
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(film), by: user };
        assert_eq!(state.apply(start), Ok(true));
        assert!(!admits_queue(&state, other, voice, &add), "not in the voice channel");
        enter_voice(&mut state, other, voice);
        assert!(admits_queue(&state, other, voice, &add));
        assert!(!admits_queue(&state, other, voice, &lineup), "only the starter sends the lineup");
        assert!(admits_queue(&state, user, voice, &lineup));
        let event = ServerEvent::ActivityQueue { server: sid, channel: voice, seq: 1, change: add, by: other };
        assert_eq!(state.apply(event), Ok(false), "queue changes never touch the store");
    }

    #[test]
    fn queue_changes_have_plain_json_names() {
        let json = serde_json::to_string(&QueueChange::Skip { run: "run-1".into() }).unwrap();
        assert_eq!(json, r#"{"skip":{"run":"run-1"}}"#);
        let add = QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "Song".into() };
        assert_eq!(serde_json::to_string(&add).unwrap(), r#"{"add":{"source":{"youtube":{"video":"dQw4w9WgXcQ"}},"title":"Song"}}"#);
    }

    fn voice_channel(state: &ServerState) -> ChannelId {
        state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap()
    }

    fn pin(state: &mut ServerState, channel: ChannelId, kind: PinnedActivity) {
        let sid = state.server.id;
        let set = ServerEvent::ChannelActivitySet { server: sid, channel, activity: Some(crate::server::ChannelActivity::new(kind)) };
        assert_eq!(state.apply(set), Ok(true));
    }

    #[test]
    fn an_activity_channel_plays_without_the_server_switch() {
        let (mut state, _, _) = fixture();
        assert!(!state.server.activities_enabled);
        let voice = voice_channel(&state);
        let user = join(&mut state, "user");
        enter_voice(&mut state, user, voice);
        assert!(!admits_media_set(&state, user, voice, Some(&plex(user, "1"))), "plain voice channels follow the switch");
        pin(&mut state, voice, PinnedActivity::Plex);
        assert!(admits_media_set(&state, user, voice, Some(&plex(user, "1"))));
        assert!(!admits_set(&state, user, voice, Some(&watch(user, "https://cdn.example/a.mp4"))), "a Plex channel only plays Plex");
        assert!(!admits_set(&state, user, voice, Some(&game(user))));
        pin(&mut state, voice, PinnedActivity::Watch);
        assert!(admits_set(&state, user, voice, Some(&watch(user, "https://cdn.example/a.mp4"))));
        assert!(admits_media_set(&state, user, voice, Some(&plex(user, "1"))), "Watch together takes Plex too");
        assert!(!admits_set(&state, user, voice, Some(&game(user))), "games stay in ordinary voice channels");
        let mut other = plex(user, "1");
        other.media.provider = "jellyfin".into();
        assert!(admits_media_set(&state, user, voice, Some(&other)));
        pin(&mut state, voice, PinnedActivity::Plex);
        assert!(!admits_media_set(&state, user, voice, Some(&other)));
    }

    #[test]
    fn only_voice_channels_become_activity_channels() {
        let (mut state, text, _) = fixture();
        let sid = state.server.id;
        let activity = Some(crate::server::ChannelActivity::new(PinnedActivity::Plex));
        assert_eq!(state.apply(ServerEvent::ChannelActivitySet { server: sid, channel: text, activity: activity.clone() }), Ok(false));
        let mut made = crate::server::Channel::new("notes", crate::server::ChannelKind::Text, 9);
        made.activity = activity.clone();
        let id = made.id;
        assert_eq!(state.apply(ServerEvent::ChannelCreate { server: sid, channel: made }), Ok(true));
        assert!(state.server.channel(id).unwrap().activity.is_none(), "a text channel drops a pinned activity");
        let mut room = crate::server::Channel::new("Movie Night", crate::server::ChannelKind::Voice, 10);
        room.activity = activity;
        let room_id = room.id;
        assert_eq!(state.apply(ServerEvent::ChannelCreate { server: sid, channel: room }), Ok(true));
        assert_eq!(pinned(&state, room_id), Some(PinnedActivity::Plex));
        let bad = crate::server::ChannelActivity {
            plex: Some(crate::server::PlexPlace { server: "a/b".into(), library: "1".into() }),
            ..crate::server::ChannelActivity::new(PinnedActivity::Plex)
        };
        assert_eq!(state.apply(ServerEvent::ChannelActivitySet { server: sid, channel: room_id, activity: Some(bad) }), Ok(false));
        let watch_with_place = crate::server::ChannelActivity {
            plex: Some(crate::server::PlexPlace { server: "9a8b7c".into(), library: "1".into() }),
            ..crate::server::ChannelActivity::new(PinnedActivity::Watch)
        };
        assert!(!watch_with_place.valid(), "only Plex channels remember a Plex library");
        assert_eq!(state.apply(ServerEvent::ChannelActivitySet { server: sid, channel: room_id, activity: None }), Ok(true));
        assert_eq!(pinned(&state, room_id), None);
    }

    #[test]
    fn auto_play_is_remembered_by_the_channel_and_survives_a_new_pin() {
        let (mut state, _, owner) = fixture();
        let sid = state.server.id;
        let voice = voice_channel(&state);
        let user = join(&mut state, "user");
        let flip = |on| ServerEvent::ChannelAutoplaySet { server: sid, channel: voice, on, by: user };
        assert!(!crate::action::authorized(&state.server, user, &flip(false)), "plain voice channels have no auto-play");
        assert_eq!(state.apply(flip(false)), Ok(false));
        pin(&mut state, voice, PinnedActivity::Plex);
        assert!(state.server.channel(voice).unwrap().activity().unwrap().autoplay(), "auto-play starts on");
        assert!(crate::action::authorized(&state.server, user, &flip(false)), "any member who can talk may flip it");
        assert!(!crate::action::authorized(&state.server, owner, &flip(false)), "a flip names its own sender");
        assert_eq!(state.apply(flip(false)), Ok(true));
        assert_eq!(state.apply(flip(false)), Ok(false));
        let place = crate::server::ChannelActivity {
            plex: Some(crate::server::PlexPlace { server: "9a8b7c".into(), library: "1".into() }),
            ..crate::server::ChannelActivity::new(PinnedActivity::Plex)
        };
        assert_eq!(state.apply(ServerEvent::ChannelActivitySet { server: sid, channel: voice, activity: Some(place) }), Ok(true));
        assert!(!state.server.channel(voice).unwrap().activity().unwrap().autoplay(), "picking a library keeps the switch");
        let set = ServerEvent::ChannelActivitySet { server: sid, channel: voice, activity: None };
        assert!(!crate::action::authorized(&state.server, user, &set), "pinning needs Manage Channels");
        assert!(crate::action::authorized(&state.server, owner, &set));
    }

    #[test]
    fn older_apps_read_an_activity_channel_as_a_voice_channel() {
        let mut room = crate::server::Channel::new("Movie Night", crate::server::ChannelKind::Voice, 3);
        let plain = crate::wire_layout::encode(&room).unwrap();
        room.activity = Some(crate::server::ChannelActivity::new(PinnedActivity::Plex));
        let bytes = crate::wire_layout::encode(&room).unwrap();
        assert!(bytes.starts_with(&plain), "the activity rides after the bytes older apps read");
        let older: crate::server::Channel = crate::wire_layout::read_as_first_layout(&bytes).unwrap();
        assert_eq!((older.kind, older.activity), (crate::server::ChannelKind::Voice, None));
        assert_eq!(crate::wire_layout::decode::<crate::server::Channel>(&bytes).unwrap(), room);
    }

    #[test]
    fn a_call_takes_links_youtube_and_games_but_not_server_files() {
        let (me, them) = (UserId::new(), UserId::new());
        let link = watch(them, "https://example.com/clip.mp4");
        let set = |activity: Activity| CallActivity::Set { activity: Some(activity) };
        assert!(admits_call_activity(None, them, &set(link.clone())));
        assert!(admits_call_activity(None, them, &set(game(them))));
        let youtube = Activity { kind: ActivityKind::Watch { source: WatchSource::YouTube { video: "dQw4w9WgXcQ".into() } }, ..game(them) };
        assert!(admits_call_activity(None, them, &set(youtube)));
        assert!(!admits_call_activity(None, me, &set(link.clone())), "only the sender can be the starter");
        let attachment = Attachment {
            blob: "b".repeat(64),
            filename: "clip.mp4".into(),
            size_bytes: 10,
            mime_type: "video/mp4".into(),
            provider: None,
        };
        let file = Activity { kind: ActivityKind::Watch { source: WatchSource::Attachment { attachment } }, ..game(them) };
        assert!(file.valid());
        assert!(!admits_call_activity(None, them, &set(file)));
        assert!(!admits_call_activity(None, them, &CallActivity::Set { activity: None }));
        assert!(admits_call_activity(Some(&link), me, &CallActivity::Set { activity: None }));
    }

    #[test]
    fn call_inputs_fit_what_is_running_and_sync_stays_with_the_starter() {
        let (me, them) = (UserId::new(), UserId::new());
        let link = watch(them, "https://example.com/clip.mp4");
        let play = CallActivity::Input { seq: 1, input: ActivityInput::Playback { playing: true, position: 3.0, at: 9 } };
        assert!(admits_call_activity(Some(&link), me, &play));
        assert!(!admits_call_activity(None, me, &play));
        assert!(!admits_call_activity(Some(&game(them)), me, &play));
        let mv = CallActivity::Input { seq: 2, input: ActivityInput::Move { cell: 4 } };
        assert!(admits_call_activity(Some(&game(them)), me, &mv));
        let sync = CallActivity::Input {
            seq: 3,
            input: ActivityInput::Sync { participants: vec![], players: vec![], board: vec![0; BOARD_CELLS], position: 0.0, playing: false, at: 0 },
        };
        assert!(admits_call_activity(Some(&link), them, &sync));
        assert!(!admits_call_activity(Some(&link), me, &sync));
        let add = |url: &str| CallActivity::Queue { seq: 4, change: QueueChange::Add { source: WatchSource::Link { url: url.into() }, title: "next".into() } };
        assert!(admits_call_activity(Some(&link), me, &add("https://example.com/next.webm")));
        assert!(!admits_call_activity(Some(&game(them)), me, &add("https://example.com/next.webm")));
        assert!(!admits_call_activity(Some(&link), me, &add("not a link")));
    }
}
