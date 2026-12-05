use crate::kit::{channel_of, command, gate, harmless, mention, option, role_named, send, text_of, JsonFile, Kept, PerServer};
use chrono::Duration;
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::{ChannelId, Permissions, RoleId, ServerId, UserId};
use serde::{Deserialize, Serialize};

pub const NAME: &str = "Hatch";
pub const MESSAGE_CHARS: usize = 500;
pub const DEFAULT_WELCOME: &str = "Welcome to {server}, {member}!";
pub const DEFAULT_GOODBYE: &str = "{name} left {server}.";
const FRESH_JOIN_MINUTES: i64 = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub channel: ChannelId,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doors {
    #[serde(default)]
    pub welcome: Option<Note>,
    #[serde(default)]
    pub goodbye: Option<Note>,
    #[serde(default)]
    pub role: Option<RoleId>,
}

pub type HatchFile = JsonFile<PerServer<Doors>>;

pub struct Hatch {
    doors: Kept<PerServer<Doors>>,
}

impl Hatch {
    pub fn new(file: Option<HatchFile>) -> anyhow::Result<Self> {
        Ok(Self { doors: Kept::open(file)? })
    }

    pub fn doors(&self, server: ServerId) -> Option<&Doors> {
        self.doors.get().get(server)
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let (needs, bot_needs) = match used.command.as_str() {
            "join-role" => (Permissions::MANAGE_ROLES, Permissions::MANAGE_ROLES),
            "welcome" | "welcome-off" | "goodbye" | "goodbye-off" | "welcome-test" => (Permissions::MANAGE_SERVER, Permissions::SEND_MESSAGES),
            _ => return Vec::new(),
        };
        if let Some(refusal) = gate(ctx, used, needs, bot_needs, NAME) {
            return vec![refusal];
        }
        let reply = match used.command.as_str() {
            "welcome" => self.set_note(ctx, used, true),
            "goodbye" => self.set_note(ctx, used, false),
            "welcome-off" => {
                self.doors.change().of(ctx.server).welcome = None;
                "Hatch won't greet newcomers.".to_string()
            }
            "goodbye-off" => {
                self.doors.change().of(ctx.server).goodbye = None;
                "Hatch won't say goodbye.".to_string()
            }
            "join-role" => self.set_role(ctx, used),
            _ => {
                let author = used.message.author;
                return match self.greeting(ctx, author) {
                    Some(act) => vec![act],
                    None => vec![used.reply("Set a welcome first with /welcome.")],
                };
            }
        };
        self.doors.save();
        vec![used.reply(reply)]
    }

    fn set_note(&mut self, ctx: &Ctx, used: &CommandInvoked, welcome: bool) -> String {
        let Some(channel) = channel_of(used, "channel").and_then(|c| ctx.state.server.channel(c)) else {
            return "Pick a channel.".into();
        };
        if !ctx.state.server.can_post_in(channel.id, ctx.me) {
            return format!("{NAME} can't post in #{}.", channel.name);
        }
        let fallback = if welcome { DEFAULT_WELCOME } else { DEFAULT_GOODBYE };
        let text = text_of(used, "message", MESSAGE_CHARS).unwrap_or_else(|| fallback.into());
        let note = Some(Note { channel: channel.id, text });
        let doors = self.doors.change().of(ctx.server);
        if welcome {
            doors.welcome = note;
            format!("Hatch will welcome newcomers in #{}.", channel.name)
        } else {
            doors.goodbye = note;
            format!("Hatch will say goodbye in #{}.", channel.name)
        }
    }

    fn set_role(&mut self, ctx: &Ctx, used: &CommandInvoked) -> String {
        let Some(text) = used.option("role") else {
            self.doors.change().of(ctx.server).role = None;
            return "Newcomers won't get a role from Hatch.".into();
        };
        let Some(role) = role_named(ctx, text) else { return "No role goes by that name.".into() };
        if let Err(refusal) = harmless(ctx, role) {
            return refusal;
        }
        self.doors.change().of(ctx.server).role = Some(role.id);
        format!("Newcomers will get {}.", role.name)
    }

    fn greeting(&self, ctx: &Ctx, user: UserId) -> Option<Act> {
        let note = self.doors(ctx.server)?.welcome.as_ref()?;
        ctx.state.server.can_post_in(note.channel, ctx.me).then(|| send(note.channel, fill(ctx, &note.text, user)))
    }

    fn arrived(&self, ctx: &Ctx, user: UserId) -> Vec<Act> {
        let Some(member) = ctx.state.server.member(user) else { return Vec::new() };
        if ctx.now - member.joined_at > Duration::minutes(FRESH_JOIN_MINUTES) || ctx.state.is_bot(user) {
            return Vec::new();
        }
        let mut acts: Vec<Act> = self.greeting(ctx, user).into_iter().collect();
        let role = self.doors(ctx.server).and_then(|d| d.role).and_then(|id| ctx.state.server.roles.iter().find(|r| r.id == id));
        if let Some(role) = role.filter(|r| harmless(ctx, r).is_ok() && !member.roles.contains(&r.id)) {
            acts.push(Act::AddRole { user, role: role.id });
        }
        acts
    }

    fn left(&self, ctx: &Ctx, user: UserId) -> Vec<Act> {
        let Some(note) = self.doors(ctx.server).and_then(|d| d.goodbye.as_ref()) else { return Vec::new() };
        if ctx.state.server.is_banned(user) || !ctx.state.server.can_post_in(note.channel, ctx.me) {
            return Vec::new();
        }
        vec![send(note.channel, fill(ctx, &note.text, user))]
    }
}

impl Handler for Hatch {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::MemberJoin(user) => self.arrived(ctx, *user),
            BotEvent::MemberLeave(user) => self.left(ctx, *user),
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn forget(&mut self, server: ServerId) {
        self.doors.forget(server);
    }
}

pub fn fill(ctx: &Ctx, text: &str, user: UserId) -> String {
    let count = ctx.state.server.members.iter().filter(|m| ctx.state.server.is_current_member(m.user)).count();
    text.replace("{member}", &mention(ctx, user))
        .replace("{name}", ctx.name_of(user))
        .replace("{server}", &ctx.state.server.name)
        .replace("{count}", &count.to_string())
}

pub fn commands() -> Vec<BotCommand> {
    let channel = || option("channel", "Where to post it", OptionKind::Channel, true);
    let message = || option("message", "Use {member}, {name}, {server} and {count}", OptionKind::String, false);
    vec![
        command("welcome", "Greet newcomers in a channel", vec![channel(), message()]),
        command("welcome-off", "Stop greeting newcomers", vec![]),
        command("welcome-test", "Post the welcome for yourself", vec![]),
        command("goodbye", "Say goodbye when someone leaves", vec![channel(), message()]),
        command("goodbye-off", "Stop saying goodbye", vec![]),
        command(
            "join-role",
            "Give newcomers a role; leave out to stop",
            vec![option("role", "A role with no permissions of its own", OptionKind::String, false)],
        ),
    ]
}
