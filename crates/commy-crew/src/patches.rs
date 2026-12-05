use crate::kit::{channel_of, command, gate, harmless, option, role_named, text_of, JsonFile, Kept, PerServer};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::{ChannelId, MessageId, Permissions, RoleId, ServerId, UserId};
use serde::{Deserialize, Serialize};

pub const NAME: &str = "Patches";
pub const MAX_PATCHES: usize = 20;
const NOTE_CHARS: usize = 80;
const EMOJI_CHARS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub role: RoleId,
    pub emoji: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub channel: ChannelId,
    pub message: MessageId,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locker {
    #[serde(default)]
    pub patches: Vec<Patch>,
    #[serde(default)]
    pub board: Option<Board>,
}

pub type PatchesFile = JsonFile<PerServer<Locker>>;

pub struct Patches {
    lockers: Kept<PerServer<Locker>>,
}

impl Patches {
    pub fn new(file: Option<PatchesFile>) -> anyhow::Result<Self> {
        Ok(Self { lockers: Kept::open(file)? })
    }

    pub fn locker(&self, server: ServerId) -> Option<&Locker> {
        self.lockers.get().get(server)
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let needs = match used.command.as_str() {
            "patch-add" | "patch-remove" | "patch-board" => Permissions::MANAGE_ROLES,
            "patch" => Permissions::SEND_MESSAGES,
            "patches" => return vec![used.reply(self.listing(ctx))],
            _ => return Vec::new(),
        };
        if let Some(refusal) = gate(ctx, used, needs, Permissions::MANAGE_ROLES, NAME) {
            return vec![refusal];
        }
        let acts = match used.command.as_str() {
            "patch-add" => self.add(ctx, used),
            "patch-remove" => self.remove(ctx, used),
            "patch-board" => self.post_board(ctx, used),
            _ => self.wear(ctx, used),
        };
        self.lockers.save();
        acts
    }

    fn add(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(role) = used.option("role").and_then(|t| role_named(ctx, t)) else {
            return vec![used.reply("No role goes by that name.")];
        };
        if let Err(refusal) = harmless(ctx, role) {
            return vec![used.reply(refusal)];
        }
        let Some(emoji) = text_of(used, "emoji", EMOJI_CHARS).filter(|e| !e.contains(char::is_whitespace)) else {
            return vec![used.reply("Pick one emoji for the patch.")];
        };
        let locker = self.lockers.get().get(ctx.server).cloned().unwrap_or_default();
        if locker.patches.iter().any(|p| p.emoji == emoji && p.role != role.id) {
            return vec![used.reply(format!("{emoji} is already another patch."))];
        }
        let fresh = !locker.patches.iter().any(|p| p.role == role.id);
        if fresh && locker.patches.len() >= MAX_PATCHES {
            return vec![used.reply(format!("A server can have up to {MAX_PATCHES} patches."))];
        }
        let patch = Patch { role: role.id, emoji: emoji.clone(), note: text_of(used, "note", NOTE_CHARS) };
        let locker = self.lockers.change().of(ctx.server);
        match locker.patches.iter_mut().find(|p| p.role == role.id) {
            Some(existing) => *existing = patch,
            None => locker.patches.push(patch),
        }
        let mut acts = vec![used.reply(format!("{emoji} now hands out {}.", role.name))];
        acts.extend(self.refresh_board(ctx, Some(&emoji)));
        acts
    }

    fn remove(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(role) = used.option("role").and_then(|t| role_named(ctx, t)) else {
            return vec![used.reply("No role goes by that name.")];
        };
        let locker = self.lockers.change().of(ctx.server);
        let before = locker.patches.len();
        locker.patches.retain(|p| p.role != role.id);
        if locker.patches.len() == before {
            return vec![used.reply(format!("{} isn't a patch.", role.name))];
        }
        let mut acts = vec![used.reply(format!("{} is no longer a patch.", role.name))];
        acts.extend(self.refresh_board(ctx, None));
        acts
    }

    fn post_board(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(channel) = channel_of(used, "channel").and_then(|c| ctx.state.server.channel(c)) else {
            return vec![used.reply("Pick a channel.")];
        };
        if !ctx.state.server.can_post_in(channel.id, ctx.me) {
            return vec![used.reply(format!("{NAME} can't post in #{}.", channel.name))];
        }
        let locker = self.lockers.change().of(ctx.server);
        if locker.patches.is_empty() {
            return vec![used.reply("Add a patch first with /patch-add.")];
        }
        let message = ctx.message_id();
        let mut acts: Vec<Act> = locker.board.take().map(|old| Act::Remove { message: old.message }).into_iter().collect();
        locker.board = Some(Board { channel: channel.id, message });
        acts.push(Act::Post { id: message, channel: channel.id, content: board_text(ctx, &locker.patches) });
        acts.extend(locker.patches.iter().map(|p| Act::React { message, emoji: p.emoji.clone(), active: true }));
        acts.push(used.reply(format!("Posted the patch board in #{}.", channel.name)));
        acts
    }

    fn refresh_board(&self, ctx: &Ctx, new_emoji: Option<&str>) -> Vec<Act> {
        let Some(locker) = self.locker(ctx.server) else { return Vec::new() };
        let Some(board) = locker.board.filter(|b| ctx.state.has_message(b.message)) else { return Vec::new() };
        let mut acts = vec![Act::Edit { message: board.message, content: board_text(ctx, &locker.patches) }];
        if let Some(emoji) = new_emoji {
            acts.push(Act::React { message: board.message, emoji: emoji.to_string(), active: true });
        }
        acts
    }

    fn wear(&self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(role) = used.option("role").and_then(|t| role_named(ctx, t)) else {
            return vec![used.reply("No role goes by that name.")];
        };
        if !self.locker(ctx.server).is_some_and(|l| l.patches.iter().any(|p| p.role == role.id)) {
            return vec![used.reply(format!("{} isn't a patch. See /patches.", role.name))];
        }
        let user = used.message.author;
        let wearing = ctx.state.server.member(user).is_some_and(|m| m.roles.contains(&role.id));
        match self.toggle(ctx, user, role.id, !wearing) {
            Some(act) if wearing => vec![act, used.reply(format!("Took off {}.", role.name))],
            Some(act) => vec![act, used.reply(format!("You're wearing {} now.", role.name))],
            None => vec![used.reply(format!("{NAME} can't hand out {} any more.", role.name))],
        }
    }

    fn toggle(&self, ctx: &Ctx, user: UserId, role: RoleId, on: bool) -> Option<Act> {
        let found = ctx.state.server.roles.iter().find(|r| r.id == role)?;
        harmless(ctx, found).ok()?;
        let member = ctx.state.server.member(user).filter(|_| ctx.state.server.is_current_member(user))?;
        if member.roles.contains(&role) == on || ctx.state.is_bot(user) {
            return None;
        }
        Some(if on { Act::AddRole { user, role } } else { Act::RemoveRole { user, role } })
    }

    fn reacted(&self, ctx: &Ctx, message: MessageId, user: UserId, emoji: &str, on: bool) -> Vec<Act> {
        let Some(locker) = self.locker(ctx.server) else { return Vec::new() };
        if locker.board.map(|b| b.message) != Some(message) {
            return Vec::new();
        }
        let Some(patch) = locker.patches.iter().find(|p| p.emoji == emoji) else { return Vec::new() };
        self.toggle(ctx, user, patch.role, on).into_iter().collect()
    }

    fn listing(&self, ctx: &Ctx) -> String {
        match self.locker(ctx.server).filter(|l| !l.patches.is_empty()) {
            Some(locker) => format!("Patches you can wear (use /patch):\n{}", lines(ctx, &locker.patches)),
            None => "This server has no patches yet.".into(),
        }
    }
}

impl Handler for Patches {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::ReactionAdd { message, user, emoji, .. } => self.reacted(ctx, *message, *user, emoji, true),
            BotEvent::ReactionRemove { message, user, emoji, .. } => self.reacted(ctx, *message, *user, emoji, false),
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn keeps(&self, server: ServerId) -> Vec<MessageId> {
        self.locker(server).and_then(|l| l.board).map(|b| b.message).into_iter().collect()
    }

    fn forget(&mut self, server: ServerId) {
        self.lockers.forget(server);
    }
}

fn lines(ctx: &Ctx, patches: &[Patch]) -> String {
    patches
        .iter()
        .filter_map(|p| {
            let role = ctx.state.server.roles.iter().find(|r| r.id == p.role)?;
            Some(match &p.note {
                Some(note) => format!("{} {}: {note}", p.emoji, role.name),
                None => format!("{} {}", p.emoji, role.name),
            })
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn board_text(ctx: &Ctx, patches: &[Patch]) -> String {
    format!("**Mission patches**\nReact to wear a patch, and take the reaction off to remove it.\n\n{}", lines(ctx, patches))
}

pub fn commands() -> Vec<BotCommand> {
    let role = || option("role", "The role's name", OptionKind::String, true);
    vec![
        command("patches", "List the patches you can wear", vec![]),
        command("patch", "Put a patch on or take it off", vec![role()]),
        command(
            "patch-add",
            "Make a role a patch members can pick",
            vec![
                role(),
                option("emoji", "The emoji to react with", OptionKind::String, true),
                option("note", "A few words about it", OptionKind::String, false),
            ],
        ),
        command("patch-remove", "Stop offering a role as a patch", vec![role()]),
        command("patch-board", "Post the patch board people react to", vec![option("channel", "Where to post it", OptionKind::Channel, true)]),
    ]
}
