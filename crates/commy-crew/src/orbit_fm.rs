use crate::kit::{command, number, option, send};
use chrono::{DateTime, Utc};
use commy_bot::radio::web_link;
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler, Track, TrackSource};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::{Attachment, ChannelId, Message, MessageId, Permissions, ServerId, UserId};
use std::collections::{HashMap, HashSet, VecDeque};

pub const NAME: &str = "Orbit FM";
pub const MAX_QUEUE: usize = 50;
pub const REMEMBER_FILES: usize = 200;
pub const SHOW_QUEUE: usize = 10;
pub const QUEUE_EMOJI: &str = "🎵";
pub const EMPTY_TICKS: u8 = 2;
pub const STATUS_CHARS: usize = 80;
pub const TITLE_CHARS: usize = 60;
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "wav"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub id: u64,
    pub title: String,
    pub source: TrackSource,
    pub by: UserId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Heard {
    message: MessageId,
    channel: ChannelId,
    file: Attachment,
}

#[derive(Debug, Default)]
pub struct Station {
    pub room: Option<ChannelId>,
    pub text: Option<ChannelId>,
    pub queue: VecDeque<Song>,
    pub now: Option<Song>,
    pub paused: bool,
    pub votes: HashSet<UserId>,
    empty_ticks: u8,
    files: VecDeque<Heard>,
}

impl Station {
    fn clear(&mut self) {
        self.room = None;
        self.queue.clear();
        self.now = None;
        self.paused = false;
        self.votes.clear();
        self.empty_ticks = 0;
    }
}

#[derive(Default)]
pub struct OrbitFm {
    stations: HashMap<ServerId, Station>,
    next_id: u64,
}

impl OrbitFm {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn station(&self, server: ServerId) -> Option<&Station> {
        self.stations.get(&server)
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        match used.command.as_str() {
            "play" => self.play(ctx, used),
            "radio" => self.radio(ctx, used),
            "queue" => vec![used.reply(self.listing(ctx.server))],
            "np" => vec![used.reply(self.playing(ctx.server))],
            "skip" => self.skip(ctx, used),
            "pause" => self.pause(ctx, used, true),
            "resume" => self.pause(ctx, used, false),
            "stop" => self.stop(ctx, used),
            "volume" => self.volume(ctx, used),
            "leave" => self.leave(ctx, used),
            _ => Vec::new(),
        }
    }

    fn play(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let wanted = used.option("name").map(str::trim).filter(|n| !n.is_empty()).map(str::to_lowercase);
        let station = self.stations.entry(ctx.server).or_default();
        let here = used.message.channel;
        let found = station
            .files
            .iter()
            .rev()
            .filter(|h| wanted.is_some() || h.channel == here)
            .find(|h| wanted.as_ref().is_none_or(|w| h.file.filename.to_lowercase().contains(w.as_str())))
            .map(|h| h.file.clone());
        let Some(file) = found else {
            return vec![used.reply(match wanted {
                Some(_) => "No music file by that name was posted here lately. Post one, then try /play again.",
                None => "Post a music file in this channel first, then use /play. You can also react 🎵 to a message with music.",
            })];
        };
        self.enqueue(ctx, used.message.author, here, Some(used.message.id), song_of(&file))
    }

    fn radio(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(url) = used.option("url").and_then(web_link) else {
            return vec![used.reply("That is not a web link. Give the station's stream address, starting with https://")];
        };
        let title = url.host_str().unwrap_or("a station").to_string();
        let source = TrackSource::Stream { url: url.to_string() };
        self.enqueue(ctx, used.message.author, used.message.channel, Some(used.message.id), (title, source))
    }

    fn enqueue(&mut self, ctx: &Ctx, by: UserId, text: ChannelId, reply_to: Option<MessageId>, (title, source): (String, TrackSource)) -> Vec<Act> {
        let reply = |content: String| Act::Send { channel: text, content, reply_to };
        let Some(room) = ctx.state.voice_states.get(&by).copied() else {
            return vec![reply("Join a voice channel first, then ask again.".into())];
        };
        if let Some(problem) = cannot_join(ctx, room) {
            return vec![reply(problem)];
        }
        self.next_id += 1;
        let song = Song { id: self.next_id, title, source, by };
        let station = self.stations.entry(ctx.server).or_default();
        if station.now.is_some() && station.room != Some(room) {
            let elsewhere = station.room.map_or("another channel".to_string(), |r| channel_name(ctx, r));
            return vec![reply(format!("{NAME} is playing in {elsewhere} right now. Join there, or use /stop first."))];
        }
        if station.queue.len() >= MAX_QUEUE {
            return vec![reply(format!("The queue is full ({MAX_QUEUE} songs). Wait for a few to finish."))];
        }
        station.text = Some(text);
        if station.now.is_some() {
            let title = song.title.clone();
            station.queue.push_back(song);
            return vec![reply(format!("Queued {title}. It is number {} in line.", station.queue.len()))];
        }
        let mut acts = Vec::new();
        if ctx.state.voice_states.get(&ctx.me) != Some(&room) {
            acts.push(Act::JoinVoice { channel: room });
        }
        station.room = Some(room);
        station.empty_ticks = 0;
        acts.extend(start(station, song));
        acts
    }

    fn listing(&self, server: ServerId) -> String {
        let Some(station) = self.stations.get(&server).filter(|s| s.now.is_some()) else {
            return "Nothing is playing. Start something with /play or /radio.".into();
        };
        let mut lines = vec![self.playing(server)];
        for (n, song) in station.queue.iter().take(SHOW_QUEUE).enumerate() {
            lines.push(format!("{}. {}", n + 1, song.title));
        }
        if station.queue.len() > SHOW_QUEUE {
            lines.push(format!("and {} more", station.queue.len() - SHOW_QUEUE));
        }
        if station.queue.is_empty() {
            lines.push("Nothing else is queued.".into());
        }
        lines.join("\n")
    }

    fn playing(&self, server: ServerId) -> String {
        match self.stations.get(&server).and_then(|s| Some((s.now.as_ref()?, s.paused))) {
            Some((song, true)) => format!("Paused: {}", song.title),
            Some((song, false)) => format!("Now playing: {}", song.title),
            None => "Nothing is playing.".into(),
        }
    }

    fn listening(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Result<&mut Station, &'static str> {
        let author = used.message.author;
        let moves = ctx.state.server.permissions_for(author).allows(Permissions::MOVE_MEMBERS);
        let station = self.stations.get_mut(&ctx.server).filter(|s| s.now.is_some()).ok_or("Nothing is playing.")?;
        if !moves && ctx.state.voice_states.get(&author) != station.room.as_ref() {
            return Err("Join the voice channel where the music is playing first.");
        }
        Ok(station)
    }

    fn skip(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let author = used.message.author;
        let moves = ctx.state.server.permissions_for(author).allows(Permissions::MOVE_MEMBERS);
        let station = match self.listening(ctx, used) {
            Ok(station) => station,
            Err(reply) => return vec![used.reply(reply)],
        };
        let listeners = station.room.map_or(0, |room| listeners(ctx, room).len());
        let needed = listeners.div_ceil(2).max(1);
        let queued_it = station.now.as_ref().is_some_and(|s| s.by == author);
        station.votes.insert(author);
        if !(moves || queued_it || station.votes.len() >= needed) {
            return vec![used.reply(format!("Vote counted: {} of {needed} to skip.", station.votes.len()))];
        }
        let skipped = station.now.as_ref().map(|s| s.title.clone()).unwrap_or_default();
        let mut acts = vec![used.reply(format!("Skipped {skipped}."))];
        acts.extend(advance(station));
        acts
    }

    fn pause(&mut self, ctx: &Ctx, used: &CommandInvoked, paused: bool) -> Vec<Act> {
        let station = match self.listening(ctx, used) {
            Ok(station) => station,
            Err(reply) => return vec![used.reply(reply)],
        };
        if station.paused == paused {
            return vec![used.reply(if paused { "The music is already paused." } else { "The music is already playing." })];
        }
        station.paused = paused;
        let title = station.now.as_ref().map(|s| s.title.clone()).unwrap_or_default();
        vec![
            Act::Pause { paused },
            Act::SetVoiceStatus { text: status(if paused { "Paused" } else { "Now playing" }, &title) },
            used.reply(if paused { "Paused. Use /resume to carry on." } else { "Playing again." }),
        ]
    }

    fn stop(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let station = match self.listening(ctx, used) {
            Ok(station) => station,
            Err(reply) => return vec![used.reply(reply)],
        };
        station.queue.clear();
        station.now = None;
        station.paused = false;
        station.votes.clear();
        vec![Act::StopPlaying, Act::SetVoiceStatus { text: String::new() }, used.reply("Stopped, and the queue is clear.")]
    }

    fn volume(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(percent) = number(used, "percent", 1, 100) else {
            return vec![used.reply("Pick a volume from 1 to 100.")];
        };
        if let Err(reply) = self.listening(ctx, used) {
            return vec![used.reply(reply)];
        }
        vec![Act::SetVolume { percent: percent as u8 }, used.reply(format!("Volume set to {percent}."))]
    }

    fn leave(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let author = used.message.author;
        let moves = ctx.state.server.permissions_for(author).allows(Permissions::MOVE_MEMBERS);
        let Some(station) = self.stations.get_mut(&ctx.server).filter(|s| s.room.is_some()) else {
            return vec![used.reply(format!("{NAME} is not in a voice channel."))];
        };
        if !moves && ctx.state.voice_states.get(&author) != station.room.as_ref() {
            return vec![used.reply(format!("Join the voice channel {NAME} is in first."))];
        }
        station.clear();
        vec![Act::StopPlaying, Act::SetVoiceStatus { text: String::new() }, Act::LeaveVoice, used.reply("See you next time.")]
    }

    fn heard(&mut self, ctx: &Ctx, message: &Message) -> Vec<Act> {
        if message.author == ctx.me || ctx.state.is_bot(message.author) {
            return Vec::new();
        }
        let station = self.stations.entry(ctx.server).or_default();
        for file in message.files().filter(|f| is_music(f)) {
            if station.files.len() >= REMEMBER_FILES {
                station.files.pop_front();
            }
            station.files.push_back(Heard { message: message.id, channel: message.channel, file: file.clone() });
        }
        Vec::new()
    }

    fn reacted(&mut self, ctx: &Ctx, channel: ChannelId, message: MessageId, user: UserId, emoji: &str) -> Vec<Act> {
        if emoji != QUEUE_EMOJI || user == ctx.me || ctx.state.is_bot(user) {
            return Vec::new();
        }
        let Some(file) = self.stations.get(&ctx.server).and_then(|s| s.files.iter().rev().find(|h| h.message == message)).map(|h| h.file.clone()) else {
            return Vec::new();
        };
        self.enqueue(ctx, user, channel, Some(message), song_of(&file))
    }

    fn ended(&mut self, ctx: &Ctx, id: u64, error: &Option<String>) -> Vec<Act> {
        let Some(station) = self.stations.get_mut(&ctx.server) else { return Vec::new() };
        let Some(song) = station.now.as_ref().filter(|s| s.id == id) else { return Vec::new() };
        let mut acts = Vec::new();
        if let (Some(error), Some(text)) = (error, station.text) {
            acts.push(send(text, format!("Couldn't play {}: {error}.", song.title)));
        }
        acts.extend(advance(station));
        acts
    }

    fn tick(&mut self, ctx: &Ctx) -> Vec<Act> {
        let Some(station) = self.stations.get_mut(&ctx.server) else { return Vec::new() };
        let Some(room) = station.room else { return Vec::new() };
        let seated = ctx.state.voice_states.get(&ctx.me).copied();
        if let Some(moved) = seated.filter(|m| *m != room) {
            station.room = Some(moved);
        }
        let room = station.room.unwrap_or(room);
        if seated.is_some() && !listeners(ctx, room).is_empty() {
            station.empty_ticks = 0;
            return Vec::new();
        }
        station.empty_ticks += 1;
        if station.empty_ticks < EMPTY_TICKS {
            return Vec::new();
        }
        station.clear();
        vec![Act::StopPlaying, Act::SetVoiceStatus { text: String::new() }, Act::LeaveVoice]
    }
}

fn start(station: &mut Station, song: Song) -> Vec<Act> {
    station.paused = false;
    station.votes.clear();
    let track = Track { id: song.id, title: song.title.clone(), source: song.source.clone() };
    let mut acts = vec![Act::Play { track }, Act::SetVoiceStatus { text: status("Now playing", &song.title) }];
    if let Some(text) = station.text {
        acts.push(send(text, format!("Now playing: {}", song.title)));
    }
    station.now = Some(song);
    acts
}

fn advance(station: &mut Station) -> Vec<Act> {
    station.now = None;
    match station.queue.pop_front() {
        Some(next) => start(station, next),
        None => {
            station.paused = false;
            station.votes.clear();
            vec![Act::StopPlaying, Act::SetVoiceStatus { text: String::new() }]
        }
    }
}

fn status(label: &str, title: &str) -> String {
    format!("{label}: {title}").chars().take(STATUS_CHARS).collect()
}

fn listeners(ctx: &Ctx, room: ChannelId) -> Vec<UserId> {
    ctx.state.voice_states.iter().filter(|(user, seat)| **seat == room && **user != ctx.me && !ctx.state.is_bot(**user)).map(|(user, _)| *user).collect()
}

fn channel_name(ctx: &Ctx, channel: ChannelId) -> String {
    ctx.state.server.channel(channel).map_or("another channel".into(), |c| c.name.clone())
}

fn cannot_join(ctx: &Ctx, room: ChannelId) -> Option<String> {
    let server = &ctx.state.server;
    let perms = server.permissions_for(ctx.me);
    let allowed = server.can_view(room, ctx.me) && perms.allows(Permissions::CONNECT_VOICE) && perms.allows(Permissions::SPEAK);
    (!allowed).then(|| format!("{NAME} needs a role that can Connect and Speak in {}.", channel_name(ctx, room)))
}

pub fn is_music(file: &Attachment) -> bool {
    if file.blob.is_empty() || file.size_bytes == 0 || file.size_bytes > commy_bot::voice::MAX_TRACK_BYTES {
        return false;
    }
    let extension = commy_bot::player::extension_of(&file.filename).map(str::to_ascii_lowercase);
    file.mime_type.starts_with("audio/") || extension.is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.as_str()))
}

fn song_of(file: &Attachment) -> (String, TrackSource) {
    let stem = file.filename.rsplit_once('.').map_or(file.filename.as_str(), |(stem, _)| stem);
    let title: String = stem.trim().chars().filter(|c| !c.is_control()).take(TITLE_CHARS).collect();
    let title = if title.is_empty() { "a song".to_string() } else { title };
    let source = TrackSource::File { blob: file.blob.clone(), provider: file.provider.clone(), size: file.size_bytes, name: file.filename.clone() };
    (title, source)
}

impl Handler for OrbitFm {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::MessageCreate(message) => self.heard(ctx, message),
            BotEvent::ReactionAdd { channel, message, user, emoji } => self.reacted(ctx, *channel, *message, *user, emoji),
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            BotEvent::TrackEnded { id, error } => self.ended(ctx, *id, error),
            BotEvent::Tick => self.tick(ctx),
            _ => Vec::new(),
        }
    }

    fn tidy(&mut self, _now: DateTime<Utc>) {
        self.stations.retain(|_, s| s.room.is_some() || !s.files.is_empty());
    }

    fn forget(&mut self, server: ServerId) {
        self.stations.remove(&server);
    }
}

pub fn commands() -> Vec<BotCommand> {
    vec![
        command("play", "Play the newest music file posted here, or one by name", vec![option("name", "Part of the file's name", OptionKind::String, false)]),
        command("radio", "Play an internet radio station", vec![option("url", "The station's stream address", OptionKind::String, true)]),
        command("queue", "See what is playing and what is next", vec![]),
        command("np", "See what is playing now", vec![]),
        command("skip", "Vote to skip the song that is playing", vec![]),
        command("pause", "Pause the music", vec![]),
        command("resume", "Carry on playing", vec![]),
        command("stop", "Stop the music and clear the queue", vec![]),
        command("volume", "Set how loud the music is", vec![option("percent", "From 1 to 100", OptionKind::Integer, true)]),
        command("leave", "Send Orbit FM out of the voice channel", vec![]),
    ]
}
