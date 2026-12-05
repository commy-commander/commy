use crate::kit::{channel_of, command, gate, harmless, member_of, mention, number, option, role_named, send, JsonFile, Kept, PerServer};
use chrono::{DateTime, Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::{ChannelId, Message, Permissions, RoleId, ServerId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const NAME: &str = "Altitude";
pub const XP_PER_MESSAGE: u64 = 15;
pub const COOLDOWN_SECONDS: i64 = 60;
pub const MAX_LEVEL: u32 = 500;
pub const TOP_SHOWN: usize = 10;
pub const MAX_REWARDS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Climber {
    pub xp: u64,
    pub last: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Announce {
    #[default]
    Here,
    In(ChannelId),
    Off,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flight {
    #[serde(default)]
    pub climbers: BTreeMap<UserId, Climber>,
    #[serde(default)]
    pub rewards: BTreeMap<u32, RoleId>,
    #[serde(default)]
    pub announce: Announce,
}

pub type AltitudeFile = JsonFile<PerServer<Flight>>;

pub fn xp_for(level: u32) -> u64 {
    let level = level as u64;
    50 * level * (level + 1)
}

pub fn level_of(xp: u64) -> u32 {
    let mut level = 0;
    while level < MAX_LEVEL && xp_for(level + 1) <= xp {
        level += 1;
    }
    level
}

pub struct Altitude {
    flights: Kept<PerServer<Flight>>,
}

impl Altitude {
    pub fn new(file: Option<AltitudeFile>) -> anyhow::Result<Self> {
        Ok(Self { flights: Kept::open(file)? })
    }

    pub fn flight(&self, server: ServerId) -> Option<&Flight> {
        self.flights.get().get(server)
    }

    fn spoke(&mut self, ctx: &Ctx, message: &Message) -> Vec<Act> {
        let user = message.author;
        if ctx.state.is_bot(user) || message.command_use().is_some() || !ctx.state.server.is_current_member(user) {
            return Vec::new();
        }
        let flight = self.flights.get().get(ctx.server);
        let before = flight.and_then(|f| f.climbers.get(&user)).copied();
        if before.is_some_and(|c| message.created_at < c.last + Duration::seconds(COOLDOWN_SECONDS)) {
            return Vec::new();
        }
        let xp = before.map_or(0, |c| c.xp) + XP_PER_MESSAGE;
        let flight = self.flights.change().of(ctx.server);
        flight.climbers.insert(user, Climber { xp, last: message.created_at });
        let (from, to) = (level_of(xp - XP_PER_MESSAGE), level_of(xp));
        if to == from {
            return Vec::new();
        }
        let mut acts = Vec::new();
        let line = format!("{} reached altitude {to}!", mention(ctx, user));
        match flight.announce {
            Announce::Here if ctx.state.server.can_post_in(message.channel, ctx.me) => acts.push(send(message.channel, line)),
            Announce::In(channel) if ctx.state.server.can_post_in(channel, ctx.me) => acts.push(send(channel, line)),
            _ => {}
        }
        acts.extend(rewards_due(ctx, flight, user, to));
        acts
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let (needs, bot_needs) = match used.command.as_str() {
            "rank" | "top" => (Permissions::SEND_MESSAGES, Permissions::SEND_MESSAGES),
            "level-reward" | "level-reward-remove" => (Permissions::MANAGE_ROLES, Permissions::MANAGE_ROLES),
            "level-announce" | "level-quiet" => (Permissions::MANAGE_SERVER, Permissions::SEND_MESSAGES),
            _ => return Vec::new(),
        };
        if let Some(refusal) = gate(ctx, used, needs, bot_needs, NAME) {
            return vec![refusal];
        }
        let reply = match used.command.as_str() {
            "rank" => self.rank(ctx, used),
            "top" => self.top(ctx),
            "level-reward" => self.reward(ctx, used),
            "level-reward-remove" => self.unreward(ctx, used),
            _ => self.announce(ctx, used),
        };
        self.flights.save();
        vec![used.reply(reply)]
    }

    fn rank(&self, ctx: &Ctx, used: &CommandInvoked) -> String {
        let user = member_of(used, "member").unwrap_or(used.message.author);
        let flight = self.flight(ctx.server);
        let Some(climber) = flight.and_then(|f| f.climbers.get(&user)) else {
            return format!("{} hasn't taken off yet.", ctx.name_of(user));
        };
        let level = level_of(climber.xp);
        let place = flight.map_or(0, |f| f.climbers.values().filter(|c| c.xp > climber.xp).count()) + 1;
        let next = xp_for(level + 1).saturating_sub(climber.xp);
        format!("{} is at altitude {level} with {} XP, #{place} on this server. {next} XP to the next level.", ctx.name_of(user), climber.xp)
    }

    fn top(&self, ctx: &Ctx) -> String {
        let Some(flight) = self.flight(ctx.server).filter(|f| !f.climbers.is_empty()) else {
            return "Nobody has taken off yet.".into();
        };
        let mut order: Vec<(&UserId, &Climber)> = flight.climbers.iter().filter(|(u, _)| ctx.state.server.is_current_member(**u)).collect();
        order.sort_by_key(|(_, c)| std::cmp::Reverse(c.xp));
        let lines: Vec<String> = order
            .iter()
            .take(TOP_SHOWN)
            .enumerate()
            .map(|(i, (user, c))| format!("{}. {} · altitude {} · {} XP", i + 1, ctx.name_of(**user), level_of(c.xp), c.xp))
            .collect();
        format!("Highest flyers:\n{}", lines.join("\n"))
    }

    fn reward(&mut self, ctx: &Ctx, used: &CommandInvoked) -> String {
        let Some(level) = number(used, "level", 1, MAX_LEVEL as i64).map(|l| l as u32) else {
            return format!("Levels go from 1 to {MAX_LEVEL}.");
        };
        let Some(role) = used.option("role").and_then(|t| role_named(ctx, t)) else { return "No role goes by that name.".into() };
        if let Err(refusal) = harmless(ctx, role) {
            return refusal;
        }
        let flight = self.flights.change().of(ctx.server);
        if !flight.rewards.contains_key(&level) && flight.rewards.len() >= MAX_REWARDS {
            return format!("A server can have up to {MAX_REWARDS} level rewards.");
        }
        flight.rewards.insert(level, role.id);
        format!("Members get {} at altitude {level}.", role.name)
    }

    fn unreward(&mut self, ctx: &Ctx, used: &CommandInvoked) -> String {
        let Some(level) = number(used, "level", 1, MAX_LEVEL as i64).map(|l| l as u32) else {
            return format!("Levels go from 1 to {MAX_LEVEL}.");
        };
        match self.flights.change().of(ctx.server).rewards.remove(&level) {
            Some(_) => format!("No more reward at altitude {level}."),
            None => format!("There's no reward at altitude {level}."),
        }
    }

    fn announce(&mut self, ctx: &Ctx, used: &CommandInvoked) -> String {
        let (announce, reply) = match used.command.as_str() {
            "level-quiet" => (Announce::Off, "Level ups won't be announced.".to_string()),
            _ => match channel_of(used, "channel").and_then(|c| ctx.state.server.channel(c)) {
                None => (Announce::Here, "Level ups will be announced where they happen.".to_string()),
                Some(channel) if ctx.state.server.can_post_in(channel.id, ctx.me) => {
                    (Announce::In(channel.id), format!("Level ups will be announced in #{}.", channel.name))
                }
                Some(channel) => return format!("{NAME} can't post in #{}.", channel.name),
            },
        };
        self.flights.change().of(ctx.server).announce = announce;
        reply
    }
}

fn rewards_due(ctx: &Ctx, flight: &Flight, user: UserId, level: u32) -> Vec<Act> {
    let Some(member) = ctx.state.server.member(user) else { return Vec::new() };
    flight
        .rewards
        .range(..=level)
        .filter(|(_, role)| !member.roles.contains(role))
        .filter_map(|(_, role)| ctx.state.server.roles.iter().find(|r| r.id == *role))
        .filter(|role| harmless(ctx, role).is_ok())
        .map(|role| Act::AddRole { user, role: role.id })
        .collect()
}

impl Handler for Altitude {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::MessageCreate(message) => self.spoke(ctx, message),
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn tidy(&mut self, _now: DateTime<Utc>) {
        self.flights.save();
    }

    fn forget(&mut self, server: ServerId) {
        self.flights.forget(server);
    }
}

pub fn commands() -> Vec<BotCommand> {
    let level = || option("level", "The level", OptionKind::Integer, true);
    vec![
        command("rank", "Show your altitude, or someone else's", vec![option("member", "Who to show", OptionKind::User, false)]),
        command("top", "Show the highest flyers", vec![]),
        command(
            "level-reward",
            "Give a role when members reach a level",
            vec![level(), option("role", "A role with no permissions of its own", OptionKind::String, true)],
        ),
        command("level-reward-remove", "Stop giving a role at a level", vec![level()]),
        command(
            "level-announce",
            "Announce level ups in a channel, or where they happen",
            vec![option("channel", "Leave out for where they happen", OptionKind::Channel, false)],
        ),
        command("level-quiet", "Stop announcing level ups", vec![]),
    ]
}
