use crate::kit::{command, option, text_of, JsonFile, Kept, PerServer};
use chrono::{DateTime, Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::persona::{persona_name, MAX_PERSONA_PICTURE_BYTES};
use commy_core::{Attachment, ChannelId, Message, MessageId, Permissions, Persona, PersonaPicture, ServerId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const NAME: &str = "Holo";
pub const MAX_PER_MEMBER: usize = 10;
pub const MAX_PER_SERVER: usize = 500;
pub const SAY_CHARS: usize = 2000;
pub const PICTURE_WAIT_MINUTES: i64 = 5;
pub const TAKE_BACK: &str = "❌";
const REMEMBER_SPOKEN: usize = 5000;
const PICTURE_MIMES: &[&str] = &["image/png", "image/jpeg", "image/gif"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    pub blob: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Character {
    pub owner: UserId,
    pub name: String,
    #[serde(default)]
    pub picture: Option<Picture>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cast {
    #[serde(default)]
    pub characters: Vec<Character>,
}

impl Cast {
    pub fn of(&self, owner: UserId) -> impl Iterator<Item = &Character> {
        self.characters.iter().filter(move |c| c.owner == owner)
    }

    pub fn find(&self, owner: UserId, name: &str) -> Option<&Character> {
        let name = name.trim();
        self.of(owner).find(|c| c.name.eq_ignore_ascii_case(name))
    }

    fn position(&self, owner: UserId, name: &str) -> Option<usize> {
        let name = name.trim();
        self.characters.iter().position(|c| c.owner == owner && c.name.eq_ignore_ascii_case(name))
    }

    fn shows(&self, blob: &str) -> bool {
        self.characters.iter().any(|c| c.picture.as_ref().is_some_and(|p| p.blob == blob))
    }
}

pub type CastFile = JsonFile<PerServer<Cast>>;

struct Waiting {
    server: ServerId,
    owner: UserId,
    channel: ChannelId,
    name: String,
    until: DateTime<Utc>,
}

pub struct Holo {
    casts: Kept<PerServer<Cast>>,
    waiting: Vec<Waiting>,
    spoken: HashMap<MessageId, (UserId, DateTime<Utc>)>,
}

impl Holo {
    pub fn new(file: Option<CastFile>) -> anyhow::Result<Self> {
        Ok(Self { casts: Kept::open(file)?, waiting: Vec::new(), spoken: HashMap::new() })
    }

    pub fn cast(&self, server: ServerId) -> Option<&Cast> {
        self.casts.get().get(server)
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let acts = match used.command.as_str() {
            "character-add" => self.add(ctx, used),
            "character-picture" => self.ask_picture(ctx, used),
            "character-remove" => self.remove(ctx, used),
            "characters" => vec![used.reply(self.listing(ctx, used.message.author))],
            "say" => self.say(ctx, used),
            _ => return Vec::new(),
        };
        self.casts.save();
        acts
    }

    fn add(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let owner = used.message.author;
        let Some(name) = used.option("name").and_then(persona_name).filter(|n| !n.contains(':')) else {
            return vec![used.reply("A character's name is 1 to 32 characters, without a colon.")];
        };
        let cast = self.cast(ctx.server).cloned().unwrap_or_default();
        if let Some(existing) = cast.find(owner, &name) {
            return vec![used.reply(format!("You already have {}.", existing.name))];
        }
        if cast.of(owner).count() >= MAX_PER_MEMBER {
            return vec![used.reply(format!("You can have up to {MAX_PER_MEMBER} characters. Remove one with /character-remove first."))];
        }
        if cast.characters.len() >= MAX_PER_SERVER {
            return vec![used.reply(format!("This server already has {MAX_PER_SERVER} characters."))];
        }
        self.casts.change().of(ctx.server).characters.push(Character { owner, name: name.clone(), picture: None });
        vec![used.reply(format!(
            "{name} is ready. Start a message with \"{name}:\" or use /say to speak as {name}. Give {name} a picture with /character-picture."
        ))]
    }

    fn ask_picture(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let owner = used.message.author;
        let Some(character) = used.option("name").and_then(|n| self.cast(ctx.server)?.find(owner, n)).cloned() else {
            return vec![used.reply("You don't have a character by that name. See /characters.")];
        };
        self.waiting.retain(|w| !(w.server == ctx.server && w.owner == owner));
        self.waiting.push(Waiting {
            server: ctx.server,
            owner,
            channel: used.message.channel,
            name: character.name.clone(),
            until: ctx.now + Duration::minutes(PICTURE_WAIT_MINUTES),
        });
        vec![used.reply(format!(
            "Post {}'s picture here in the next {PICTURE_WAIT_MINUTES} minutes: a PNG, JPEG or GIF up to {} KB.",
            character.name,
            MAX_PERSONA_PICTURE_BYTES / 1024
        ))]
    }

    fn take_picture(&mut self, ctx: &Ctx, message: &Message) -> Vec<Act> {
        let owner = message.author;
        let Some(at) = self.waiting.iter().position(|w| w.server == ctx.server && w.owner == owner && w.channel == message.channel && ctx.now <= w.until) else {
            return Vec::new();
        };
        let Some(file) = message.files().find(|a| a.is_image()) else { return Vec::new() };
        let waiting = self.waiting.remove(at);
        let reply = |text: String| Act::Send { channel: message.channel, content: text, reply_to: Some(message.id) };
        if !usable_picture(file) {
            return vec![reply(format!("That picture won't work. Use a PNG, JPEG or GIF up to {} KB, then run /character-picture again.", MAX_PERSONA_PICTURE_BYTES / 1024))];
        }
        let Some(at) = self.cast(ctx.server).and_then(|c| c.position(owner, &waiting.name)) else { return Vec::new() };
        let cast = self.casts.change().of(ctx.server);
        let old = cast.characters[at].picture.replace(Picture { blob: file.blob.clone(), size: file.size_bytes });
        let mut acts = vec![Act::KeepPicture { blob: file.blob.clone(), provider: file.provider.clone(), size: file.size_bytes }];
        if let Some(old) = old.filter(|o| !cast.shows(&o.blob)) {
            acts.push(Act::ForgetPicture { blob: old.blob });
        }
        self.casts.save();
        acts.push(reply(format!("{} has a new picture.", waiting.name)));
        acts
    }

    fn remove(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let owner = used.message.author;
        let Some(at) = used.option("name").and_then(|n| self.cast(ctx.server)?.position(owner, n)) else {
            return vec![used.reply("You don't have a character by that name. See /characters.")];
        };
        let cast = self.casts.change().of(ctx.server);
        let gone = cast.characters.remove(at);
        let mut acts = Vec::new();
        if let Some(picture) = gone.picture.filter(|p| !cast.shows(&p.blob)) {
            acts.push(Act::ForgetPicture { blob: picture.blob });
        }
        acts.push(used.reply(format!("{} is gone.", gone.name)));
        acts
    }

    fn listing(&self, ctx: &Ctx, owner: UserId) -> String {
        let names: Vec<String> = self
            .cast(ctx.server)
            .map(|c| c.of(owner).map(|c| if c.picture.is_some() { c.name.clone() } else { format!("{} (no picture yet)", c.name) }).collect())
            .unwrap_or_default();
        match names.is_empty() {
            true => "You have no characters yet. Make one with /character-add.".into(),
            false => format!("Your characters: {}", names.join(", ")),
        }
    }

    fn say(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let owner = used.message.author;
        let Some(character) = used.option("character").and_then(|n| self.cast(ctx.server)?.find(owner, n)).cloned() else {
            return vec![used.reply("You don't have a character by that name. See /characters.")];
        };
        let Some(text) = text_of(used, "text", SAY_CHARS) else {
            return vec![used.reply(format!("What should {} say?", character.name))];
        };
        let mut acts = vec![self.speak(ctx, &character, used.message.channel, text, None)];
        if ctx.state.server.permissions_for(ctx.me).allows(Permissions::MANAGE_MESSAGES) {
            acts.push(Act::Remove { message: used.message.id });
        }
        acts
    }

    fn speak(&mut self, ctx: &Ctx, character: &Character, channel: ChannelId, text: String, reply_to: Option<MessageId>) -> Act {
        let id = ctx.message_id();
        if self.spoken.len() >= REMEMBER_SPOKEN {
            let oldest = self.spoken.iter().min_by_key(|(_, (_, at))| *at).map(|(id, _)| *id);
            oldest.map(|id| self.spoken.remove(&id));
        }
        self.spoken.insert(id, (character.owner, ctx.now));
        Act::SendAs {
            id,
            channel,
            content: text,
            reply_to,
            persona: Persona { name: character.name.clone(), by: Some(character.owner) },
            picture: character.picture.as_ref().map(|p| PersonaPicture { blob: p.blob.clone(), size_bytes: p.size, provider: None }),
        }
    }

    fn shortcut(&mut self, ctx: &Ctx, message: &Message) -> Vec<Act> {
        let Some((name, text)) = message.content.split_once(':') else { return Vec::new() };
        let text = text.trim();
        if text.is_empty() || message.attachments.iter().any(|a| !a.is_card() || a.is_command()) {
            return Vec::new();
        }
        let Some(character) = self.cast(ctx.server).and_then(|c| c.find(message.author, name)).cloned() else { return Vec::new() };
        if !ctx.state.server.permissions_for(ctx.me).allows(Permissions::MANAGE_MESSAGES) {
            return Vec::new();
        }
        let spoken = self.speak(ctx, &character, message.channel, text.to_string(), message.reply_to);
        vec![Act::Remove { message: message.id }, spoken]
    }

    fn heard(&mut self, ctx: &Ctx, message: &Message) -> Vec<Act> {
        if message.author == ctx.me || ctx.state.is_bot(message.author) || ctx.is_late(message) {
            return Vec::new();
        }
        let picture = self.take_picture(ctx, message);
        if !picture.is_empty() {
            return picture;
        }
        self.shortcut(ctx, message)
    }

    fn reacted(&mut self, message: MessageId, user: UserId, emoji: &str) -> Vec<Act> {
        match self.spoken.get(&message) {
            Some((writer, _)) if *writer == user && emoji == TAKE_BACK => {
                self.spoken.remove(&message);
                vec![Act::Remove { message }]
            }
            _ => Vec::new(),
        }
    }
}

fn usable_picture(file: &Attachment) -> bool {
    !file.blob.is_empty() && file.size_bytes > 0 && file.size_bytes <= MAX_PERSONA_PICTURE_BYTES && PICTURE_MIMES.contains(&file.mime_type.as_str())
}

impl Handler for Holo {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::MessageCreate(message) => self.heard(ctx, message),
            BotEvent::ReactionAdd { message, user, emoji, .. } => self.reacted(*message, *user, emoji),
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn tidy(&mut self, now: DateTime<Utc>) {
        self.waiting.retain(|w| now <= w.until);
        let since = now - Duration::hours(commy_bot::KEEP_HOURS);
        self.spoken.retain(|_, (_, at)| *at >= since);
    }

    fn forget(&mut self, server: ServerId) {
        self.casts.forget(server);
        self.waiting.retain(|w| w.server != server);
    }
}

pub fn commands() -> Vec<BotCommand> {
    let name = || option("name", "The character's name", OptionKind::String, true);
    vec![
        command("character-add", "Make a character you can speak as", vec![name()]),
        command("character-picture", "Give one of your characters a picture", vec![name()]),
        command("characters", "List your characters", vec![]),
        command(
            "say",
            "Say something as one of your characters",
            vec![
                option("character", "Which of your characters", OptionKind::String, true),
                option("text", "What they say", OptionKind::String, true),
            ],
        ),
        command("character-remove", "Remove one of your characters", vec![name()]),
    ]
}
