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
pub const VIDEO_LINK_EXTENSIONS: [&str; 4] = ["mp4", "webm", "ogg", "m3u8"];
pub const AUDIO_LINK_EXTENSIONS: [&str; 8] = ["mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "wav"];
pub const MAX_TRIVIA_ROUNDS: u8 = 30;
pub const MIN_TRIVIA_SECONDS: u8 = 5;
pub const MAX_TRIVIA_SECONDS: u8 = 60;
pub const MAX_TRIVIA_QUESTION_CHARS: usize = 300;
pub const MAX_TRIVIA_CHOICE_CHARS: usize = 120;
pub const MIN_TRIVIA_CHOICES: usize = 2;
pub const MAX_TRIVIA_CHOICES: usize = 4;
pub const YOUTUBE_VIDEO_ID_CHARS: usize = 11;
pub const MAX_QUEUE_LENGTH: usize = 50;
pub const MAX_QUEUE_TITLE_CHARS: usize = 120;
pub const MAX_MEDIA_PROVIDER_CHARS: usize = 16;
pub const MAX_MEDIA_KEY_CHARS: usize = 64;
pub const PLEX_PROVIDER: &str = "plex";
pub const MAX_MEDIA_SUBTITLE_CHARS: usize = 120;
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
#[serde(rename_all = "snake_case")]
pub enum ActivityMore {
    Listen,
    Trivia { pack: String, rounds: u8, seconds: u8 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub id: String,
    pub kind: ActivityKind,
    pub starter: UserId,
    pub started_at: i64,
    #[serde(default, with = "crate::wire_layout::later::activity_more")]
    pub more: Option<ActivityMore>,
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
#[serde(rename_all = "snake_case")]
pub enum QuizInput {
    Ask { round: u8, question: String, choices: Vec<String>, ends_at: i64, scores: Vec<TriviaScore> },
    Answer { round: u8, choice: u8 },
    Reveal { round: u8, correct: u8, scores: Vec<TriviaScore> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AnyInput {
    Activity(ActivityInput),
    Quiz(QuizInput),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriviaScore {
    pub user: UserId,
    pub points: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedWatch {
    pub slot: u32,
    pub source: WatchSource,
    pub title: String,
    pub by: UserId,
    #[serde(default, with = "crate::wire_layout::later::queue_media")]
    pub media: Option<MediaItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueChange {
    Add {
        source: WatchSource,
        title: String,
        #[serde(default, with = "crate::wire_layout::later::queue_media")]
        media: Option<MediaItem>,
    },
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
    #[serde(default, with = "crate::wire_layout::later::media_listen")]
    pub listen: bool,
    #[serde(default, with = "crate::wire_layout::later::media_note")]
    pub note: Option<MediaNote>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaNote {
    pub subtitle: String,
    pub join: Option<String>,
}

impl MediaNote {
    fn fits_spotify(&self) -> bool {
        self.subtitle.chars().count() <= MAX_MEDIA_SUBTITLE_CHARS
            && !self.subtitle.chars().any(char::is_control)
            && self.join.as_deref().is_none_or(crate::spotify::is_jam_link)
    }
}

pub fn is_video_link(url: &str) -> bool {
    is_direct_link(url, &VIDEO_LINK_EXTENSIONS)
}

pub fn is_audio_link(url: &str) -> bool {
    is_direct_link(url, &AUDIO_LINK_EXTENSIONS)
}

fn is_direct_link(url: &str, extensions: &[&str]) -> bool {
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
    !stem.is_empty() && extensions.iter().any(|e| ext.eq_ignore_ascii_case(e))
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

    pub fn valid_to_hear(&self) -> bool {
        match self {
            WatchSource::Link { url } => is_audio_link(url) || is_video_link(url),
            WatchSource::Attachment { attachment } => {
                (attachment.mime_type.starts_with("audio/") || attachment.mime_type.starts_with("video/"))
                    && !attachment.blob.is_empty()
                    && !attachment.filename.is_empty()
            }
            WatchSource::YouTube { video } => is_youtube_video_id(video),
        }
    }

    pub fn valid_for(&self, listening: bool) -> bool {
        if listening {
            self.valid_to_hear()
        } else {
            self.valid()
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
            && (!self.is_spotify() || crate::spotify::valid_item(&self.library, &self.item))
    }

    pub fn is_plex(&self) -> bool {
        self.provider == PLEX_PROVIDER
    }

    pub fn is_spotify(&self) -> bool {
        self.provider == crate::spotify::PROVIDER
    }
}

impl MediaWatch {
    pub fn valid(&self) -> bool {
        plain_run_id(&self.id) && self.media.valid() && self.note_fits()
    }

    fn note_fits(&self) -> bool {
        if !self.media.is_spotify() {
            return self.note.is_none();
        }
        self.listen && self.note.as_ref().is_none_or(MediaNote::fits_spotify)
    }
}

fn provider_turned_on(state: &ServerState, watch: &MediaWatch) -> bool {
    !watch.media.is_spotify() || crate::addon::is_on(&state.server, crate::spotify::ADDON)
}

impl ActivityKind {
    pub fn quiz_stand_in() -> Self {
        ActivityKind::Watch { source: WatchSource::media_stand_in() }
    }

    pub fn valid(&self) -> bool {
        match self {
            ActivityKind::Watch { source } => source.valid(),
            ActivityKind::TicTacToe => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Media,
    Board,
    Quiz { rounds: u8 },
}

impl Activity {
    pub fn name(&self) -> &'static str {
        match (&self.more, &self.kind) {
            (Some(ActivityMore::Listen), _) => "Listen together",
            (Some(ActivityMore::Trivia { .. }), _) => "Trivia night",
            (None, ActivityKind::Watch { .. }) => "Watch together",
            (None, ActivityKind::TicTacToe) => "Tic-tac-toe",
        }
    }

    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= MAX_ACTIVITY_ID_CHARS
            && self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && self.kind_valid()
    }

    fn kind_valid(&self) -> bool {
        match (&self.more, &self.kind) {
            (None, kind) => kind.valid(),
            (Some(ActivityMore::Listen), ActivityKind::Watch { source }) => source.valid_to_hear(),
            (Some(ActivityMore::Listen), ActivityKind::TicTacToe) => false,
            (Some(ActivityMore::Trivia { pack, rounds, seconds }), kind) => {
                *kind == ActivityKind::quiz_stand_in()
                    && !pack.trim().is_empty()
                    && plain_title(pack)
                    && (1..=MAX_TRIVIA_ROUNDS).contains(rounds)
                    && (MIN_TRIVIA_SECONDS..=MAX_TRIVIA_SECONDS).contains(seconds)
            }
        }
    }

    pub fn plays_media(&self) -> bool {
        self.family() == Family::Media
    }

    pub fn listening(&self) -> bool {
        matches!(self.more, Some(ActivityMore::Listen))
    }

    fn family(&self) -> Family {
        match (&self.more, &self.kind) {
            (Some(ActivityMore::Trivia { rounds, .. }), _) => Family::Quiz { rounds: *rounds },
            (_, ActivityKind::Watch { .. }) => Family::Media,
            (_, ActivityKind::TicTacToe) => Family::Board,
        }
    }
}

fn finite_position(position: f64) -> bool {
    position.is_finite() && position >= 0.0
}

fn plain_question(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

fn plain_scores(scores: &[TriviaScore]) -> bool {
    let mut users: Vec<UserId> = scores.iter().map(|score| score.user).collect();
    users.sort_unstable();
    users.dedup();
    scores.len() <= MAX_PARTICIPANTS && users.len() == scores.len()
}

fn fair_round(round: u8, rounds: u8) -> bool {
    round >= 1 && round <= rounds
}

impl ActivityInput {
    pub fn valid_for(&self, activity: &Activity) -> bool {
        self.fits(activity.family())
    }

    fn fits(&self, family: Family) -> bool {
        let media = family == Family::Media;
        let game = family == Family::Board;
        match self {
            ActivityInput::Join | ActivityInput::Leave => true,
            ActivityInput::Playback { position, .. } => media && finite_position(*position),
            ActivityInput::Move { cell } => game && (*cell as usize) < BOARD_CELLS,
            ActivityInput::Rematch => game,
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

impl QuizInput {
    pub fn valid_for(&self, activity: &Activity) -> bool {
        self.fits(activity.family())
    }

    fn fits(&self, family: Family) -> bool {
        let Family::Quiz { rounds } = family else { return false };
        match self {
            QuizInput::Ask { round, question, choices, scores, .. } => {
                fair_round(*round, rounds)
                    && plain_question(question, MAX_TRIVIA_QUESTION_CHARS)
                    && (MIN_TRIVIA_CHOICES..=MAX_TRIVIA_CHOICES).contains(&choices.len())
                    && choices.iter().all(|choice| plain_question(choice, MAX_TRIVIA_CHOICE_CHARS))
                    && plain_scores(scores)
            }
            QuizInput::Answer { round, choice } => fair_round(*round, rounds) && (*choice as usize) < MAX_TRIVIA_CHOICES,
            QuizInput::Reveal { round, correct, scores } => {
                fair_round(*round, rounds) && (*correct as usize) < MAX_TRIVIA_CHOICES && plain_scores(scores)
            }
        }
    }

    pub fn starter_only(&self) -> bool {
        matches!(self, QuizInput::Ask { .. } | QuizInput::Reveal { .. })
    }
}

impl From<ActivityInput> for AnyInput {
    fn from(input: ActivityInput) -> Self {
        AnyInput::Activity(input)
    }
}

impl From<QuizInput> for AnyInput {
    fn from(quiz: QuizInput) -> Self {
        AnyInput::Quiz(quiz)
    }
}

impl AnyInput {
    pub fn of(input: &ActivityInput, quiz: Option<&QuizInput>) -> Self {
        match quiz {
            Some(quiz) => AnyInput::Quiz(quiz.clone()),
            None => AnyInput::Activity(input.clone()),
        }
    }

    pub fn into_parts(self) -> (ActivityInput, Option<QuizInput>) {
        match self {
            AnyInput::Activity(input) => (input, None),
            AnyInput::Quiz(quiz) => (ActivityInput::Join, Some(quiz)),
        }
    }

    fn fits(&self, family: Family) -> bool {
        match self {
            AnyInput::Activity(input) => input.fits(family),
            AnyInput::Quiz(quiz) => quiz.fits(family),
        }
    }

    pub fn valid_for(&self, activity: &Activity) -> bool {
        self.fits(activity.family())
    }

    pub fn starter_only(&self) -> bool {
        match self {
            AnyInput::Activity(input) => input.starter_only(),
            AnyInput::Quiz(quiz) => quiz.starter_only(),
        }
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
        self.valid_for(false)
    }

    pub fn valid_for(&self, listening: bool) -> bool {
        queued_source_fits(&self.source, self.media.as_ref(), listening) && plain_title(&self.title)
    }
}

impl WatchSource {
    pub fn media_stand_in() -> Self {
        WatchSource::Link { url: String::new() }
    }
}

fn queued_source_fits(source: &WatchSource, media: Option<&MediaItem>, listening: bool) -> bool {
    match media {
        Some(media) => !listening && media.is_plex() && media.valid() && *source == WatchSource::media_stand_in(),
        None => source.valid_for(listening),
    }
}

impl QueueChange {
    pub fn valid(&self) -> bool {
        self.valid_for(false)
    }

    pub fn valid_for(&self, listening: bool) -> bool {
        match self {
            QueueChange::Add { source, title, media } => queued_source_fits(source, media.as_ref(), listening) && plain_title(title),
            QueueChange::Remove { .. } => true,
            QueueChange::Skip { run } | QueueChange::Finished { run } => plain_run_id(run),
            QueueChange::Lineup { items } => {
                let mut slots: Vec<u32> = items.iter().map(|item| item.slot).collect();
                slots.sort_unstable();
                slots.dedup();
                items.len() <= MAX_QUEUE_LENGTH && slots.len() == items.len() && items.iter().all(|item| item.valid_for(listening))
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
        Some(PinnedActivity::Watch) => activity.more.is_none() && matches!(activity.kind, ActivityKind::Watch { .. }),
        Some(PinnedActivity::Plex) => false,
        Some(PinnedActivity::Listen) => activity.listening(),
    }
}

pub fn media_fits_channel(state: &ServerState, channel: ChannelId, watch: &MediaWatch) -> bool {
    match pinned(state, channel) {
        None => state.server.activities_enabled,
        Some(PinnedActivity::Watch) => true,
        Some(PinnedActivity::Plex) => watch.media.provider == PLEX_PROVIDER,
        Some(PinnedActivity::Listen) => watch.listen,
    }
}

pub fn admits_set(state: &ServerState, by: UserId, channel: ChannelId, activity: Option<&Activity>) -> bool {
    if !present(state, by, channel) || activity.is_some_and(|a| !fits_channel(state, channel, a)) {
        return false;
    }
    match activity {
        Some(next) => next.starter == by && next.valid() && may_replace_running(state, by, channel),
        None => state.activities.get(&channel).is_some_and(|current| current.plays_media() || may_end(&state.server, by, current)),
    }
}

pub fn admits_media_set(state: &ServerState, by: UserId, channel: ChannelId, watch: Option<&MediaWatch>) -> bool {
    if !present(state, by, channel) || watch.is_some_and(|w| !media_fits_channel(state, channel, w) || !provider_turned_on(state, w)) {
        return false;
    }
    match watch {
        Some(next) => next.starter == by && next.valid() && may_replace_running(state, by, channel),
        None => state.media_watches.contains_key(&channel),
    }
}

struct Running {
    family: Family,
    listening: bool,
    starter: UserId,
}

fn running(state: &ServerState, channel: ChannelId) -> Option<Running> {
    if let Some(activity) = state.activities.get(&channel) {
        return Some(Running { family: activity.family(), listening: activity.listening(), starter: activity.starter });
    }
    state.media_watches.get(&channel).map(|media| Running { family: Family::Media, listening: media.listen, starter: media.starter })
}

fn admits_with(state: &ServerState, by: UserId, channel: ChannelId, fits: impl Fn(Family) -> bool, starter_only: bool) -> bool {
    let Some(running) = running(state, channel) else { return false };
    present(state, by, channel) && fits(running.family) && (!starter_only || running.starter == by)
}

pub fn admits_input(state: &ServerState, by: UserId, channel: ChannelId, input: &ActivityInput) -> bool {
    admits_with(state, by, channel, |family| input.fits(family), input.starter_only())
}

pub fn admits_quiz(state: &ServerState, by: UserId, channel: ChannelId, quiz: &QuizInput) -> bool {
    admits_with(state, by, channel, |family| quiz.fits(family), quiz.starter_only())
}

pub fn admits_step(state: &ServerState, by: UserId, channel: ChannelId, input: &ActivityInput, quiz: Option<&QuizInput>) -> bool {
    match quiz {
        Some(quiz) => admits_quiz(state, by, channel, quiz),
        None => admits_input(state, by, channel, input),
    }
}

pub fn admits_queue(state: &ServerState, by: UserId, channel: ChannelId, change: &QueueChange) -> bool {
    let Some(running) = running(state, channel) else { return false };
    running.family == Family::Media
        && present(state, by, channel)
        && change.valid_for(running.listening)
        && (!change.starter_only() || running.starter == by)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CallActivity {
    Set { activity: Option<Activity> },
    Input {
        seq: u64,
        input: ActivityInput,
        #[serde(default, with = "crate::wire_layout::later::call_quiz")]
        quiz: Option<QuizInput>,
    },
    Queue { seq: u64, change: QueueChange },
}

impl Eq for CallActivity {}

impl CallActivity {
    pub fn input(seq: u64, input: AnyInput) -> Self {
        let (input, quiz) = input.into_parts();
        CallActivity::Input { seq, input, quiz }
    }
}

impl WatchSource {
    pub fn fits_a_call(&self) -> bool {
        self.fits_a_call_for(false)
    }

    pub fn fits_a_call_for(&self, listening: bool) -> bool {
        self.valid_for(listening) && !matches!(self, WatchSource::Attachment { .. })
    }
}

impl Activity {
    pub fn fits_a_call(&self) -> bool {
        self.valid()
            && match (&self.more, &self.kind) {
                (Some(ActivityMore::Trivia { .. }), _) | (_, ActivityKind::TicTacToe) => true,
                (more, ActivityKind::Watch { source }) => source.fits_a_call_for(more.is_some()),
            }
    }
}

impl QueueChange {
    pub fn fits_a_call(&self) -> bool {
        self.fits_a_call_for(false)
    }

    pub fn fits_a_call_for(&self, listening: bool) -> bool {
        self.valid_for(listening)
            && match self {
                QueueChange::Add { source, media, .. } => media.is_none() && source.fits_a_call_for(listening),
                QueueChange::Lineup { items } => items.iter().all(|item| item.media.is_none() && item.source.fits_a_call_for(listening)),
                QueueChange::Remove { .. } | QueueChange::Skip { .. } | QueueChange::Finished { .. } => true,
            }
    }
}

pub fn admits_call_activity(running: Option<&Activity>, by: UserId, step: &CallActivity) -> bool {
    match step {
        CallActivity::Set { activity: Some(next) } => next.starter == by && next.fits_a_call(),
        CallActivity::Set { activity: None } => running.is_some(),
        CallActivity::Input { input, quiz, .. } => {
            let input = AnyInput::of(input, quiz.as_ref());
            running.is_some_and(|run| input.valid_for(run) && (!input.starter_only() || run.starter == by))
        }
        CallActivity::Queue { change, .. } => running.is_some_and(|run| {
            run.plays_media() && change.fits_a_call_for(run.listening()) && (!change.starter_only() || run.starter == by)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ServerEvent;
    use crate::test_support::{fixture, join};

    fn game(starter: UserId) -> Activity {
        Activity { id: "run-1".into(), kind: ActivityKind::TicTacToe, starter, started_at: 1_000, more: None }
    }

    fn watch(starter: UserId, url: &str) -> Activity {
        let source = WatchSource::Link { url: url.into() };
        Activity { id: "run-2".into(), kind: ActivityKind::Watch { source }, starter, started_at: 1_000, more: None }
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
        assert!(is_video_link("https://example.org/live/stream.m3u8?token=1"));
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
        let board = game(UserId::new());
        let film = watch(UserId::new(), "https://example.org/a.mp4");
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
        let input = ServerEvent::ActivityInput { server: sid, channel: voice, seq: 1, input: ActivityInput::Join, by: user, quiz: None };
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
        MediaWatch { id: "run-3".into(), media, starter, started_at: 1_000, listen: false, note: None }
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

    const SPOTIFY_ALBUM: &str = "4hT2abcdefghijklmnopqR";

    fn spotify(starter: UserId, join: Option<&str>) -> MediaWatch {
        let media = MediaItem { provider: crate::spotify::PROVIDER.into(), library: "album".into(), item: SPOTIFY_ALBUM.into(), title: "Night Swim".into() };
        let note = Some(MediaNote { subtitle: "Paper Comets".into(), join: join.map(str::to_string) });
        MediaWatch { id: "run-4".into(), media, starter, started_at: 1_000, listen: true, note }
    }

    #[test]
    fn a_spotify_share_names_a_real_item_and_maybe_a_jam() {
        let user = UserId::new();
        assert!(spotify(user, None).valid());
        assert!(spotify(user, Some("https://spotify.link/jT8kQ4aB")).valid());
        assert!(!spotify(user, Some("https://evil.example/jam")).valid(), "only a Spotify Jam link joins");
        assert!(!MediaWatch { listen: false, ..spotify(user, None) }.valid(), "Spotify is for listening");
        let mut artist = spotify(user, None);
        artist.media.library = "artist".into();
        assert!(!artist.valid());
        let mut short = spotify(user, None);
        short.media.item = "abc".into();
        assert!(!short.valid());
        let mut long = spotify(user, None);
        long.note = Some(MediaNote { subtitle: "x".repeat(MAX_MEDIA_SUBTITLE_CHARS + 1), join: None });
        assert!(!long.valid());
        assert!(!MediaWatch { note: Some(MediaNote::default()), ..plex(user, "1") }.valid(), "only Spotify shares carry a note");
    }

    #[test]
    fn a_spotify_share_starts_only_where_the_add_on_is_on_and_ends_when_it_goes_off() {
        let (mut state, _, _) = fixture();
        state.server.activities_enabled = true;
        let sid = state.server.id;
        let voice = state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap();
        let user = join(&mut state, "user");
        enter_voice(&mut state, user, voice);
        let share = spotify(user, Some("https://spotify.link/jT8kQ4aB"));
        assert!(!admits_media_set(&state, user, voice, Some(&share)), "the add-on is off");
        state.server.addons.insert(crate::spotify::ADDON.into());
        assert!(admits_media_set(&state, user, voice, Some(&share)));
        let start = ServerEvent::MediaWatchSet { server: sid, channel: voice, watch: Some(share.clone()), by: user };
        assert_eq!(state.apply(start), Ok(true));
        let queued = QueueChange::Add { source: WatchSource::media_stand_in(), title: "Night Swim".into(), media: Some(share.media.clone()) };
        assert!(!admits_queue(&state, user, voice, &queued), "the queue lives in the Jam");
        assert_eq!(state.apply(ServerEvent::AddonSet { server: sid, addon: crate::spotify::ADDON.into(), on: false }), Ok(true));
        assert!(state.media_watches.get(&voice).is_none(), "turning it off ends the share");
    }

    #[test]
    fn older_apps_read_a_spotify_share_without_its_note() {
        let user = UserId::new();
        let share = spotify(user, Some("https://spotify.link/jT8kQ4aB"));
        let bytes = crate::wire_layout::encode(&share).unwrap();
        assert_eq!(crate::wire_layout::decode::<MediaWatch>(&bytes).unwrap(), share);
        let older: MediaWatch = crate::wire_layout::read_as_first_layout(&bytes).unwrap();
        assert_eq!(older.note, None);
        assert_eq!(older.media, share.media);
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
        assert!(admits_media_set(&state, other, voice, None), "anyone in the room can end a watch");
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
        hear(&mut state, voice, other, ActivityInput::Join);
        let leave = ServerEvent::VoiceState { user: owner, channel: None, muted: false, deafened: false, since: None };
        assert_eq!(state.apply(leave), Ok(true));
        let heir = state.media_watches.get(&voice).map(|w| w.starter);
        assert_eq!(heir, Some(other), "the starter leaving voice hands it to someone who joined it");
    }

    fn voice_room(state: &ServerState) -> ChannelId {
        state.server.channels.iter().find(|c| c.kind == crate::server::ChannelKind::Voice).map(|c| c.id).unwrap()
    }

    fn leave_voice(state: &mut ServerState, user: UserId) {
        let event = ServerEvent::VoiceState { user, channel: None, muted: false, deafened: false, since: None };
        assert_eq!(state.apply(event), Ok(true));
    }

    fn hear(state: &mut ServerState, channel: ChannelId, by: UserId, input: ActivityInput) {
        let event = ServerEvent::ActivityInput { server: state.server.id, channel, seq: 1, input, by, quiz: None };
        assert_eq!(state.apply(event), Ok(false), "inputs never change the shared state");
    }

    fn joined_by(state: &mut ServerState, channel: ChannelId, watchers: &[UserId]) {
        for who in watchers {
            hear(state, channel, *who, ActivityInput::Join);
        }
    }

    fn watching_room() -> (ServerState, ChannelId, UserId, UserId, UserId) {
        let (mut state, _, _) = fixture();
        state.server.activities_enabled = true;
        let voice = voice_room(&state);
        let starter = join(&mut state, "starter");
        let first = join(&mut state, "first");
        let second = join(&mut state, "second");
        for who in [starter, first, second] {
            enter_voice(&mut state, who, voice);
        }
        (state, voice, starter, first.min(second), first.max(second))
    }

    #[test]
    fn a_watch_carries_on_with_the_same_heir_on_every_device_when_its_starter_leaves() {
        let (mut state, voice, starter, heir, other) = watching_room();
        let sid = state.server.id;
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(watch(starter, "https://example.org/film.mp4")), by: starter };
        assert_eq!(state.apply(start), Ok(true));
        joined_by(&mut state, voice, &[heir, other]);
        let mut elsewhere = state.clone();
        leave_voice(&mut state, starter);
        leave_voice(&mut elsewhere, starter);
        let run = state.activities.get(&voice).expect("the watch keeps going");
        assert_eq!((run.id.as_str(), run.starter), ("run-2", heir));
        assert_eq!(elsewhere.activities.get(&voice), Some(run), "every device picks the same heir");
        let sync = ActivityInput::Sync { participants: vec![], players: vec![], board: vec![0; 9], playing: true, position: 42.0, at: 1 };
        assert!(admits_input(&state, heir, voice, &sync), "the heir keeps everyone in step");
        assert!(!admits_input(&state, other, voice, &sync));
        assert!(admits_set(&state, heir, voice, None), "the heir can end it");
        let again = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(run.clone()), by: heir };
        assert_eq!(state.apply(again), Ok(false), "the heir saying it again changes nothing");
        leave_voice(&mut state, heir);
        assert_eq!(state.activities.get(&voice).map(|a| a.starter), Some(other));
        leave_voice(&mut state, other);
        assert!(state.activities.is_empty(), "it ends once nobody is left");
    }

    #[test]
    fn moving_to_another_room_hands_the_watch_to_the_room_it_was_in() {
        let (mut state, voice, starter, heir, _) = watching_room();
        let sid = state.server.id;
        let lounge = ChannelId::new();
        state.server.channels.push(crate::server::Channel { id: lounge, ..state.server.channel(voice).unwrap().clone() });
        let start = ServerEvent::MediaWatchSet { server: sid, channel: voice, watch: Some(plex(starter, "1")), by: starter };
        assert_eq!(state.apply(start), Ok(true));
        joined_by(&mut state, voice, &[heir]);
        enter_voice(&mut state, starter, lounge);
        assert_eq!(state.media_watches.get(&voice).map(|w| w.starter), Some(heir));
        assert!(state.media_watches.get(&lounge).is_none());
    }

    #[test]
    fn the_watch_ends_when_nobody_left_in_the_room_joined_it() {
        let (mut state, voice, starter, _, _) = watching_room();
        let sid = state.server.id;
        let start = ServerEvent::MediaWatchSet { server: sid, channel: voice, watch: Some(plex(starter, "1")), by: starter };
        assert_eq!(state.apply(start), Ok(true));
        leave_voice(&mut state, starter);
        assert!(state.media_watches.is_empty(), "members who never joined do not inherit it");
    }

    #[test]
    fn only_members_who_joined_and_stayed_can_inherit_the_watch() {
        let (mut state, voice, starter, first, second) = watching_room();
        let sid = state.server.id;
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(watch(starter, "https://example.org/film.mp4")), by: starter };
        assert_eq!(state.apply(start), Ok(true));
        let outsider = UserId::new();
        hear(&mut state, voice, outsider, ActivityInput::Join);
        hear(&mut state, voice, first, ActivityInput::Join);
        hear(&mut state, voice, first, ActivityInput::Leave);
        hear(&mut state, voice, second, ActivityInput::Playback { playing: true, position: 8.0, at: 1 });
        assert_eq!(state.run_watchers(voice), [starter, second].into_iter().collect());
        leave_voice(&mut state, starter);
        assert_eq!(state.activities.get(&voice).map(|a| a.starter), Some(second), "pressing play counts as watching, leaving the watch does not");
        leave_voice(&mut state, second);
        assert!(state.activities.is_empty());
    }

    #[test]
    fn the_starters_sync_tells_late_devices_who_is_watching() {
        let (mut state, voice, starter, first, second) = watching_room();
        let sid = state.server.id;
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(watch(starter, "https://example.org/film.mp4")), by: starter };
        assert_eq!(state.apply(start), Ok(true));
        let sync = |participants| ActivityInput::Sync { participants, players: vec![], board: vec![0; 9], playing: true, position: 3.0, at: 1 };
        hear(&mut state, voice, first, sync(vec![first, second]));
        assert_eq!(state.run_watchers(voice), [starter].into_iter().collect(), "only the starter's sync counts");
        hear(&mut state, voice, starter, sync(vec![second]));
        assert_eq!(state.run_watchers(voice), [starter, second].into_iter().collect());
        let next = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(Activity { id: "run-9".into(), ..watch(starter, "https://example.org/b.mp4") }), by: starter };
        assert_eq!(state.apply(next), Ok(true));
        assert_eq!(state.run_watchers(voice), [starter].into_iter().collect(), "a new watch starts with only its starter");
    }

    #[test]
    fn anyone_in_the_room_can_end_a_stuck_watch_but_not_a_game_or_someone_elses_start() {
        let (mut state, voice, starter, first, _) = watching_room();
        let sid = state.server.id;
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(watch(starter, "https://example.org/film.mp4")), by: starter };
        assert_eq!(state.apply(start), Ok(true));
        assert!(!admits_set(&state, first, voice, Some(&watch(first, "https://example.org/b.mp4"))), "replacing it still needs the starter or a moderator");
        assert!(!admits_set(&state, UserId::new(), voice, None), "someone outside the room cannot end it");
        assert_eq!(state.apply(ServerEvent::ActivitySet { server: sid, channel: voice, activity: None, by: first }), Ok(true));
        assert!(admits_set(&state, first, voice, Some(&watch(first, "https://example.org/b.mp4"))), "then anyone can start the next");
        let game_start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(game(starter)), by: starter };
        assert_eq!(state.apply(ServerEvent::ActivitySet { server: sid, channel: voice, activity: None, by: starter }), Ok(false));
        assert_eq!(state.apply(game_start), Ok(true));
        assert!(!admits_set(&state, first, voice, None), "a game still ends only with its starter or a moderator");
    }

    #[test]
    fn games_and_trivia_still_end_with_their_starter() {
        for run in [|u| game(u), |u| quiz(u, 3)] as [fn(UserId) -> Activity; 2] {
            let (mut state, voice, starter, _, _) = watching_room();
            let sid = state.server.id;
            let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(run(starter)), by: starter };
            assert_eq!(state.apply(start), Ok(true));
            leave_voice(&mut state, starter);
            assert!(state.activities.is_empty());
        }
    }

    fn tune(video: &str) -> WatchSource {
        WatchSource::YouTube { video: video.into() }
    }

    fn slot(slot: u32, video: &str, by: UserId) -> QueuedWatch {
        QueuedWatch { slot, source: tune(video), title: String::new(), by, media: None }
    }

    #[test]
    fn queue_changes_carry_only_real_videos_and_plain_titles() {
        let user = UserId::new();
        assert!(QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "Song".into(), media: None }.valid());
        assert!(!QueueChange::Add { source: tune("nope"), title: String::new(), media: None }.valid());
        assert!(!QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "x".repeat(MAX_QUEUE_TITLE_CHARS + 1), media: None }.valid());
        assert!(!QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "two\nlines".into(), media: None }.valid());
        assert!(QueueChange::Add { source: WatchSource::Link { url: "https://example.org/a.mp4".into() }, title: String::new(), media: None }.valid());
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
        let add = QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: String::new(), media: None };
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

    fn queued_title(item: &str) -> MediaItem {
        MediaItem { provider: PLEX_PROVIDER.into(), library: "5f2c9e1a7b".into(), item: item.into(), title: "Night Train".into() }
    }

    #[test]
    fn a_plex_title_queues_behind_any_watch_and_older_apps_see_an_unplayable_stand_in() {
        let (mut state, _, _) = fixture();
        state.server.activities_enabled = true;
        let sid = state.server.id;
        let voice = voice_channel(&state);
        let user = join(&mut state, "user");
        enter_voice(&mut state, user, voice);
        let add = QueueChange::Add { source: WatchSource::media_stand_in(), title: "Night Train".into(), media: Some(queued_title("41")) };
        let start = ServerEvent::MediaWatchSet { server: sid, channel: voice, watch: Some(plex(user, "3")), by: user };
        assert_eq!(state.apply(start), Ok(true));
        assert!(admits_queue(&state, user, voice, &add), "behind a Plex title");
        let film = Activity { kind: ActivityKind::Watch { source: tune("dQw4w9WgXcQ") }, ..game(user) };
        assert_eq!(state.apply(ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(film), by: user }), Ok(true));
        assert!(admits_queue(&state, user, voice, &add), "behind a YouTube video");
        let item = QueuedWatch { slot: 1, source: WatchSource::media_stand_in(), title: "Night Train".into(), by: user, media: Some(queued_title("41")) };
        assert!(QueueChange::Lineup { items: vec![item.clone(), slot(2, "dQw4w9WgXcQ", user)] }.valid());
        assert!(!QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: String::new(), media: Some(queued_title("41")) }.valid(), "a Plex title carries only the stand-in");
        assert!(!QueueChange::Add { source: WatchSource::media_stand_in(), title: String::new(), media: Some(queued_title("4 1")) }.valid());
        let other = MediaItem { provider: "jelly".into(), ..queued_title("41") };
        assert!(!QueueChange::Add { source: WatchSource::media_stand_in(), title: String::new(), media: Some(other) }.valid());
        assert!(!QueueChange::Add { source: WatchSource::media_stand_in(), title: String::new(), media: None }.valid(), "the stand-in alone plays nothing");
        assert!(!add.valid_for(true), "Plex songs are not queued yet");
        assert!(!add.fits_a_call() && !QueueChange::Lineup { items: vec![item.clone()] }.fits_a_call(), "calls have no Plex");
        let older: QueueChange = crate::wire_layout::read_as_first_layout(&crate::wire_layout::encode(&add).unwrap()).unwrap();
        assert_eq!(older, QueueChange::Add { source: WatchSource::media_stand_in(), title: "Night Train".into(), media: None });
        assert!(!older.valid(), "older apps turn the add away instead of playing something else");
        let newer: QueueChange = crate::wire_layout::decode(&crate::wire_layout::encode(&add).unwrap()).unwrap();
        assert_eq!(newer, add);
        let lineup = QueueChange::Lineup { items: vec![item] };
        assert_eq!(crate::wire_layout::decode::<QueueChange>(&crate::wire_layout::encode(&lineup).unwrap()).unwrap(), lineup);
    }

    #[test]
    fn queue_changes_have_plain_json_names() {
        let json = serde_json::to_string(&QueueChange::Skip { run: "run-1".into() }).unwrap();
        assert_eq!(json, r#"{"skip":{"run":"run-1"}}"#);
        let add = QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: "Song".into(), media: None };
        assert_eq!(serde_json::to_string(&add).unwrap(), r#"{"add":{"source":{"youtube":{"video":"dQw4w9WgXcQ"}},"title":"Song","media":null}}"#);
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
        let play = CallActivity::Input { seq: 1, input: ActivityInput::Playback { playing: true, position: 3.0, at: 9 }, quiz: None };
        assert!(admits_call_activity(Some(&link), me, &play));
        assert!(!admits_call_activity(None, me, &play));
        assert!(!admits_call_activity(Some(&game(them)), me, &play));
        let mv = CallActivity::Input { seq: 2, input: ActivityInput::Move { cell: 4 }, quiz: None };
        assert!(admits_call_activity(Some(&game(them)), me, &mv));
        let sync = CallActivity::Input {
            seq: 3,
            input: ActivityInput::Sync { participants: vec![], players: vec![], board: vec![0; BOARD_CELLS], position: 0.0, playing: false, at: 0 },
            quiz: None,
        };
        assert!(admits_call_activity(Some(&link), them, &sync));
        assert!(!admits_call_activity(Some(&link), me, &sync));
        let add = |url: &str| CallActivity::Queue { seq: 4, change: QueueChange::Add { source: WatchSource::Link { url: url.into() }, title: "next".into(), media: None } };
        assert!(admits_call_activity(Some(&link), me, &add("https://example.com/next.webm")));
        assert!(!admits_call_activity(Some(&game(them)), me, &add("https://example.com/next.webm")));
        assert!(!admits_call_activity(Some(&link), me, &add("not a link")));
    }

    fn song(starter: UserId, url: &str) -> Activity {
        let source = WatchSource::Link { url: url.into() };
        Activity { id: "run-4".into(), kind: ActivityKind::Watch { source }, starter, started_at: 1_000, more: Some(ActivityMore::Listen) }
    }

    fn quiz(starter: UserId, rounds: u8) -> Activity {
        let more = Some(ActivityMore::Trivia { pack: "General knowledge".into(), rounds, seconds: 20 });
        Activity { id: "run-5".into(), kind: ActivityKind::quiz_stand_in(), starter, started_at: 1_000, more }
    }

    fn ask(round: u8, choices: usize) -> QuizInput {
        let choices = (0..choices).map(|n| format!("Choice {n}")).collect();
        QuizInput::Ask { round, question: "Which planet is closest to the Sun?".into(), choices, ends_at: 9_000, scores: vec![] }
    }

    #[test]
    fn listening_takes_songs_as_well_as_videos() {
        let user = UserId::new();
        assert!(is_audio_link("https://cdn.example/set/track.mp3"));
        assert!(is_audio_link("https://cdn.example/a.FLAC?sig=1"));
        assert!(!is_audio_link("http://cdn.example/track.mp3"));
        assert!(!is_audio_link("https://cdn.example/track.mid"));
        assert!(song(user, "https://cdn.example/track.mp3").valid());
        assert!(song(user, "https://cdn.example/live.mp4").valid(), "a video link can be listened to");
        assert!(!watch(user, "https://cdn.example/track.mp3").valid(), "watching still needs a video");
        let tune = Attachment { blob: "b".into(), filename: "song.m4a".into(), size_bytes: 1, mime_type: "audio/mp4".into(), provider: None };
        assert!(WatchSource::Attachment { attachment: tune.clone() }.valid_to_hear());
        assert!(!WatchSource::Attachment { attachment: tune.clone() }.valid());
        let picture = Attachment { mime_type: "image/png".into(), ..tune };
        assert!(!WatchSource::Attachment { attachment: picture }.valid_to_hear());
        assert_eq!(song(user, "https://cdn.example/a.mp3").name(), "Listen together");
    }

    #[test]
    fn trivia_needs_a_pack_and_sane_rounds() {
        let user = UserId::new();
        assert!(quiz(user, 10).valid());
        assert!(!quiz(user, 0).valid());
        assert!(!quiz(user, MAX_TRIVIA_ROUNDS + 1).valid());
        let slow = Activity { more: Some(ActivityMore::Trivia { pack: "Pack".into(), rounds: 5, seconds: MAX_TRIVIA_SECONDS + 1 }), ..quiz(user, 5) };
        assert!(!slow.valid());
        let blank = Activity { more: Some(ActivityMore::Trivia { pack: "  ".into(), rounds: 5, seconds: 20 }), ..quiz(user, 5) };
        assert!(!blank.valid());
        let filmed = Activity { kind: ActivityKind::Watch { source: tune("dQw4w9WgXcQ") }, ..quiz(user, 5) };
        assert!(!filmed.valid(), "a quiz carries only the stand-in that older apps turn away");
        assert_eq!(quiz(user, 5).name(), "Trivia night");
        assert!(!quiz(user, 5).kind.valid(), "older apps refuse the stand-in");
    }

    #[test]
    fn trivia_inputs_stay_in_their_game() {
        let user = UserId::new();
        let trivia = quiz(user, 3);
        let film = watch(user, "https://cdn.example/a.mp4");
        assert!(ask(1, 4).valid_for(&trivia));
        assert!(ask(3, 2).valid_for(&trivia));
        assert!(!ask(4, 4).valid_for(&trivia), "past the last round");
        assert!(!ask(0, 4).valid_for(&trivia));
        assert!(!ask(1, 1).valid_for(&trivia) && !ask(1, 5).valid_for(&trivia));
        assert!(!ask(1, 4).valid_for(&film));
        assert!(QuizInput::Answer { round: 2, choice: 3 }.valid_for(&trivia));
        assert!(!QuizInput::Answer { round: 2, choice: 4 }.valid_for(&trivia));
        assert!(!ActivityInput::Playback { playing: true, position: 1.0, at: 1 }.valid_for(&trivia));
        assert!(!ActivityInput::Move { cell: 1 }.valid_for(&trivia));
        let sync = ActivityInput::Sync { participants: vec![user], players: vec![], board: vec![CELL_EMPTY; BOARD_CELLS], playing: false, position: 0.0, at: 1 };
        assert!(sync.valid_for(&trivia), "latecomers learn who is playing");
        let twice = vec![TriviaScore { user, points: 1 }, TriviaScore { user, points: 2 }];
        assert!(!QuizInput::Reveal { round: 1, correct: 0, scores: twice }.valid_for(&trivia));
        assert!(QuizInput::Reveal { round: 1, correct: 0, scores: vec![TriviaScore { user, points: 150 }] }.valid_for(&trivia));
        assert!(ask(1, 4).starter_only() && !QuizInput::Answer { round: 1, choice: 0 }.starter_only());
        let long = QuizInput::Ask { round: 1, question: "x".repeat(MAX_TRIVIA_QUESTION_CHARS + 1), choices: vec!["a".into(), "b".into()], ends_at: 0, scores: vec![] };
        assert!(!long.valid_for(&trivia));
    }

    #[test]
    fn only_the_quiz_host_asks_and_everyone_present_answers() {
        let (mut state, _, _) = fixture();
        state.server.activities_enabled = true;
        let sid = state.server.id;
        let voice = voice_channel(&state);
        let host = join(&mut state, "host");
        let player = join(&mut state, "player");
        enter_voice(&mut state, host, voice);
        enter_voice(&mut state, player, voice);
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(quiz(host, 5)), by: host };
        assert_eq!(state.apply(start), Ok(true));
        assert!(admits_quiz(&state, host, voice, &ask(1, 4)));
        assert!(!admits_quiz(&state, player, voice, &ask(1, 4)), "players cannot ask");
        assert!(admits_step(&state, player, voice, &ActivityInput::Join, Some(&QuizInput::Answer { round: 1, choice: 2 })));
        assert!(!admits_step(&state, player, voice, &ActivityInput::Join, Some(&QuizInput::Answer { round: 9, choice: 2 })));
        assert!(admits_input(&state, player, voice, &ActivityInput::Join));
        assert!(!admits_queue(&state, player, voice, &QueueChange::Add { source: tune("dQw4w9WgXcQ"), title: String::new(), media: None }), "a quiz has no queue");
    }

    #[test]
    fn a_listening_run_queues_songs_and_a_listen_channel_takes_only_listening() {
        let (mut state, _, _) = fixture();
        state.server.activities_enabled = true;
        let sid = state.server.id;
        let voice = voice_channel(&state);
        let user = join(&mut state, "user");
        enter_voice(&mut state, user, voice);
        let start = ServerEvent::ActivitySet { server: sid, channel: voice, activity: Some(song(user, "https://cdn.example/a.mp3")), by: user };
        assert_eq!(state.apply(start), Ok(true));
        let next = QueueChange::Add { source: WatchSource::Link { url: "https://cdn.example/b.ogg".into() }, title: "B side".into(), media: None };
        assert!(admits_queue(&state, user, voice, &next));
        let mp3 = QueueChange::Add { source: WatchSource::Link { url: "https://cdn.example/b.mp3".into() }, title: String::new(), media: None };
        assert!(admits_queue(&state, user, voice, &mp3));
        assert!(!mp3.valid(), "a watch queue still needs videos");
        assert!(admits_input(&state, user, voice, &ActivityInput::Playback { playing: false, position: 30.0, at: 1 }));
        assert!(!admits_quiz(&state, user, voice, &QuizInput::Answer { round: 1, choice: 0 }), "songs take no answers");
        pin(&mut state, voice, PinnedActivity::Listen);
        assert!(admits_set(&state, user, voice, Some(&song(user, "https://cdn.example/a.mp3"))));
        assert!(!admits_set(&state, user, voice, Some(&watch(user, "https://cdn.example/a.mp4"))));
        assert!(!admits_set(&state, user, voice, Some(&quiz(user, 3))));
        assert!(!admits_media_set(&state, user, voice, Some(&plex(user, "1"))), "a Plex film is not for listening");
        assert!(admits_media_set(&state, user, voice, Some(&MediaWatch { listen: true, ..plex(user, "1") })));
    }

    #[test]
    fn older_apps_read_a_song_as_a_watch_and_turn_away_a_quiz() {
        let user = UserId::new();
        let old = |activity: &Activity| -> Activity { crate::wire_layout::read_as_first_layout(&crate::wire_layout::encode(activity).unwrap()).unwrap() };
        let tag = |kind: &ActivityKind| postcard::to_stdvec(kind).unwrap()[0];
        assert_eq!(tag(&watch(user, "https://cdn.example/a.mp4").kind), 0);
        assert_eq!(tag(&ActivityKind::TicTacToe), 1);
        let film = watch(user, "https://cdn.example/a.mp4");
        assert_eq!(crate::wire_layout::encode(&film).unwrap(), crate::wire_layout::first_layout(&film).unwrap(), "a film reads the same to older apps");
        let youtube = Activity { kind: ActivityKind::Watch { source: tune("dQw4w9WgXcQ") }, ..song(user, "https://cdn.example/a.mp3") };
        assert!(youtube.valid() && old(&youtube).more.is_none() && old(&youtube).kind.valid(), "older apps watch a YouTube song");
        assert!(!old(&song(user, "https://cdn.example/a.mp3")).kind.valid(), "older apps turn away an audio link");
        let trivia = quiz(user, 2);
        assert!(!old(&trivia).kind.valid(), "older apps turn away a quiz");
        assert_eq!(crate::wire_layout::decode::<Activity>(&crate::wire_layout::encode(&trivia).unwrap()).unwrap(), trivia);
        let json = serde_json::to_value(&trivia).unwrap();
        assert_eq!(json["more"], serde_json::json!({ "trivia": { "pack": "General knowledge", "rounds": 2, "seconds": 20 } }));
        assert_eq!(serde_json::to_value(song(user, "https://cdn.example/a.mp3")).unwrap()["more"], "listen");
        let plain: Activity = serde_json::from_value(serde_json::json!({ "id": "run-1", "kind": "tic_tac_toe", "starter": user, "started_at": 1 })).unwrap();
        assert_eq!(plain.more, None);
        let step = CallActivity::input(4, ask(1, 2).into());
        let heard: CallActivity = crate::wire_layout::decode(&crate::wire_layout::encode(&step).unwrap()).unwrap();
        assert_eq!(heard, step);
        assert_eq!(crate::wire_layout::read_as_first_layout::<CallActivity>(&crate::wire_layout::encode(&step).unwrap()).unwrap(), CallActivity::Input { seq: 4, input: ActivityInput::Join, quiz: None });
        let film = plex(user, "1");
        let heard: MediaWatch = crate::wire_layout::decode(&crate::wire_layout::encode(&MediaWatch { listen: true, ..film }).unwrap()).unwrap();
        assert!(heard.listen);
    }

    #[test]
    fn a_listening_call_skips_attachments_and_a_quiz_fits_a_call() {
        let me = UserId::new();
        assert!(song(me, "https://cdn.example/a.mp3").fits_a_call());
        assert!(quiz(me, 3).fits_a_call());
        let running = song(me, "https://cdn.example/a.mp3");
        let add = CallActivity::Queue { seq: 1, change: QueueChange::Add { source: WatchSource::Link { url: "https://cdn.example/b.opus".into() }, title: String::new(), media: None } };
        assert!(admits_call_activity(Some(&running), me, &add));
        let them = UserId::new();
        let host = quiz(them, 3);
        assert!(admits_call_activity(Some(&host), them, &CallActivity::input(1, ask(1, 3).into())));
        assert!(!admits_call_activity(Some(&host), me, &CallActivity::input(1, ask(1, 3).into())), "only the host asks");
        assert!(admits_call_activity(Some(&host), me, &CallActivity::input(2, QuizInput::Answer { round: 1, choice: 2 }.into())));
        assert!(!admits_call_activity(Some(&running), me, &CallActivity::input(2, QuizInput::Answer { round: 1, choice: 2 }.into())));
    }
}
