use crate::line::Chat;
use chrono::{DateTime, Duration, Utc};
use commy_core::{BotCommand, ChannelId, Message, MessageId, Persona, PersonaPicture, RoleId, ServerId, ServerState, UserId};
use commy_net::media::TalkOver;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

pub const LATE_AFTER_SECONDS: i64 = 120;

#[derive(Debug, Clone, PartialEq)]
pub enum BotEvent {
    Ready,
    MessageCreate(Message),
    MessageUpdate(Message),
    MessageDelete { channel: ChannelId, message: MessageId },
    ReactionAdd { channel: ChannelId, message: MessageId, user: UserId, emoji: String },
    ReactionRemove { channel: ChannelId, message: MessageId, user: UserId, emoji: String },
    MemberJoin(UserId),
    MemberLeave(UserId),
    CommandInvoked(CommandInvoked),
    TrackEnded { id: u64, error: Option<String> },
    Rung,
    TalkEnded { user: UserId, seconds: u32 },
    Tick,
}

impl BotEvent {
    pub fn message(&self) -> Option<&Message> {
        match self {
            BotEvent::MessageCreate(m) | BotEvent::MessageUpdate(m) => Some(m),
            BotEvent::CommandInvoked(c) => Some(&c.message),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandInvoked {
    pub message: Message,
    pub command: String,
    pub options: BTreeMap<String, String>,
}

impl CommandInvoked {
    pub fn option(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str)
    }

    pub fn reply(&self, text: impl Into<String>) -> Act {
        Act::Send { channel: self.message.channel, content: text.into(), reply_to: Some(self.message.id) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Send { channel: ChannelId, content: String, reply_to: Option<MessageId> },
    Post { id: MessageId, channel: ChannelId, content: String },
    Edit { message: MessageId, content: String },
    Remove { message: MessageId },
    React { message: MessageId, emoji: String, active: bool },
    Kick { user: UserId },
    Ban { user: UserId },
    BanFor { user: UserId, until: DateTime<Utc> },
    Unban { user: UserId },
    Timeout { user: UserId, until: Option<DateTime<Utc>> },
    AddRole { user: UserId, role: RoleId },
    RemoveRole { user: UserId, role: RoleId },
    SetCommands { commands: Vec<BotCommand> },
    CreateRole { id: RoleId, name: String },
    DeleteRole { role: RoleId },
    CreateChannel { id: ChannelId, name: String, parent: Option<ChannelId>, view: Vec<RoleId> },
    DeleteChannel { channel: ChannelId },
    SendAs { id: MessageId, channel: ChannelId, content: String, reply_to: Option<MessageId>, persona: Persona, picture: Option<PersonaPicture> },
    KeepPicture { blob: String, provider: Option<String>, size: u64 },
    ForgetPicture { blob: String },
    JoinVoice { channel: ChannelId },
    LeaveVoice,
    Play { track: Track },
    Pause { paused: bool },
    StopPlaying,
    SetVolume { percent: u8 },
    SetVoiceStatus { text: String },
    Rename { name: String },
    Typing { channel: ChannelId },
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackSource {
    File { blob: String, provider: Option<String>, size: u64, name: String },
    Stream { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub source: TrackSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceJob {
    Join(ChannelId),
    Leave,
    Play(Track),
    Pause(bool),
    Stop,
    Volume(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureJob {
    Keep { blob: String, provider: Option<String>, size: u64 },
    Forget { blob: String },
}

impl Act {
    pub fn picture_job(&self) -> Option<PictureJob> {
        match self {
            Act::KeepPicture { blob, provider, size } => Some(PictureJob::Keep { blob: blob.clone(), provider: provider.clone(), size: *size }),
            Act::ForgetPicture { blob } => Some(PictureJob::Forget { blob: blob.clone() }),
            _ => None,
        }
    }

    pub fn player_job(&self) -> Option<VoiceJob> {
        match self {
            Act::Play { track } => Some(VoiceJob::Play(track.clone())),
            Act::Pause { paused } => Some(VoiceJob::Pause(*paused)),
            Act::StopPlaying => Some(VoiceJob::Stop),
            Act::SetVolume { percent } => Some(VoiceJob::Volume((*percent).min(crate::player::MAX_VOLUME))),
            _ => None,
        }
    }
}

pub struct Ctx<'a> {
    pub server: ServerId,
    pub state: &'a ServerState,
    pub me: UserId,
    pub now: DateTime<Utc>,
}

impl Ctx<'_> {
    pub fn is_late(&self, message: &Message) -> bool {
        self.now - written(message) > Duration::seconds(LATE_AFTER_SECONDS)
    }

    pub fn message_id(&self) -> MessageId {
        MessageId::for_author(self.me)
    }

    pub fn name_of(&self, user: UserId) -> &str {
        self.state.profiles.get(&user).map_or("someone", |p| p.visible_name())
    }
}

pub fn written(message: &Message) -> DateTime<Utc> {
    message.edited_at.unwrap_or(message.created_at)
}

pub type Errand = Pin<Box<dyn Future<Output = Vec<Act>> + Send>>;

pub trait Handler: Send {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act>;

    fn errands(&mut self) -> Vec<(ServerId, Errand)> {
        Vec::new()
    }

    fn rings(&mut self) -> Vec<ServerId> {
        Vec::new()
    }

    fn pick_up(&mut self, _ctx: &Ctx, _user: UserId) -> Option<Result<Chat, TalkOver>> {
        None
    }

    fn tidy(&mut self, _now: DateTime<Utc>) {}

    fn keeps(&self, _server: ServerId) -> Vec<MessageId> {
        Vec::new()
    }

    fn forget(&mut self, _server: ServerId) {}
}

impl<F> Handler for F
where
    F: FnMut(&Ctx, &BotEvent) -> Vec<Act> + Send,
{
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        self(ctx, event)
    }
}
