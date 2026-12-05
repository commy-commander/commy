use crate::kit::{channel_of, command, gate, option, JsonFile, Kept, PerServer};
use chrono::{DateTime, Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::user::Presence;
use commy_core::{ChannelId, MessageId, Permissions, ServerId};
use serde::{Deserialize, Serialize};

pub const NAME: &str = "Telemetry";
pub const REFRESH_MINUTES: i64 = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub channel: ChannelId,
    pub message: MessageId,
    pub shown: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Station {
    #[serde(default)]
    pub card: Option<Card>,
}

pub type TelemetryFile = JsonFile<PerServer<Station>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readings {
    pub members: usize,
    pub online: usize,
    pub in_voice: usize,
    pub new_this_week: usize,
    pub messages_today: usize,
}

impl Readings {
    pub fn take(ctx: &Ctx) -> Self {
        let server = &ctx.state.server;
        let members: Vec<_> = server.members.iter().filter(|m| server.is_current_member(m.user)).collect();
        let online = members
            .iter()
            .filter(|m| ctx.state.profiles.get(&m.user).is_some_and(|p| matches!(p.presence, Presence::Online | Presence::Idle | Presence::DoNotDisturb)))
            .count();
        let in_voice = members.iter().filter(|m| ctx.state.voice_states.contains_key(&m.user)).count();
        let people = |user| user != ctx.me && !ctx.state.is_bot(user);
        let week = ctx.now - Duration::days(7);
        let day = ctx.now - Duration::days(1);
        let messages_today =
            server.channels.iter().map(|c| ctx.state.messages(c.id).iter().filter(|m| m.created_at >= day && m.created_at <= ctx.now && people(m.author)).count()).sum();
        Self {
            members: members.len(),
            online,
            in_voice,
            new_this_week: members.iter().filter(|m| m.joined_at >= week).count(),
            messages_today,
        }
    }

    pub fn lines(&self) -> String {
        format!(
            "Members: {}\nOnline now: {}\nIn voice: {}\nJoined this week: {}\nMessages in the last day: {}",
            self.members, self.online, self.in_voice, self.new_this_week, self.messages_today
        )
    }
}

pub fn card_text(ctx: &Ctx, readings: &Readings) -> String {
    format!("**Telemetry for {}**\n{}\nUpdated {}", ctx.state.server.name, readings.lines(), ctx.now.format("%H:%M UTC"))
}

pub struct Telemetry {
    stations: Kept<PerServer<Station>>,
}

impl Telemetry {
    pub fn new(file: Option<TelemetryFile>) -> anyhow::Result<Self> {
        Ok(Self { stations: Kept::open(file)? })
    }

    pub fn card(&self, server: ServerId) -> Option<&Card> {
        self.stations.get().get(server)?.card.as_ref()
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let needs = match used.command.as_str() {
            "telemetry" | "telemetry-off" => Permissions::MANAGE_SERVER,
            "stats" => return vec![used.reply(Readings::take(ctx).lines())],
            _ => return Vec::new(),
        };
        if let Some(refusal) = gate(ctx, used, needs, Permissions::SEND_MESSAGES, NAME) {
            return vec![refusal];
        }
        let acts = match used.command.as_str() {
            "telemetry" => self.place(ctx, used),
            _ => match self.stations.change().of(ctx.server).card.take() {
                Some(old) => vec![Act::Remove { message: old.message }, used.reply("Took the telemetry card down.")],
                None => vec![used.reply("There's no telemetry card up.")],
            },
        };
        self.stations.save();
        acts
    }

    fn place(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(channel) = channel_of(used, "channel").and_then(|c| ctx.state.server.channel(c)) else {
            return vec![used.reply("Pick a channel.")];
        };
        if !ctx.state.server.can_post_in(channel.id, ctx.me) {
            return vec![used.reply(format!("{NAME} can't post in #{}.", channel.name))];
        }
        let readings = Readings::take(ctx);
        let message = ctx.message_id();
        let station = self.stations.change().of(ctx.server);
        let mut acts: Vec<Act> = station.card.take().map(|old| Act::Remove { message: old.message }).into_iter().collect();
        station.card = Some(Card { channel: channel.id, message, shown: readings.lines(), at: ctx.now });
        acts.push(Act::Post { id: message, channel: channel.id, content: card_text(ctx, &readings) });
        acts.push(used.reply(format!("Telemetry is live in #{}, updated every {REFRESH_MINUTES} minutes when something changes.", channel.name)));
        acts
    }

    fn tick(&mut self, ctx: &Ctx) -> Vec<Act> {
        let Some(card) = self.card(ctx.server).cloned() else { return Vec::new() };
        if !ctx.state.has_message(card.message) {
            self.stations.change().of(ctx.server).card = None;
            self.stations.save();
            return Vec::new();
        }
        if ctx.now - card.at < Duration::minutes(REFRESH_MINUTES) {
            return Vec::new();
        }
        let readings = Readings::take(ctx);
        if readings.lines() == card.shown {
            return Vec::new();
        }
        self.stations.change().of(ctx.server).card = Some(Card { shown: readings.lines(), at: ctx.now, ..card.clone() });
        self.stations.save();
        vec![Act::Edit { message: card.message, content: card_text(ctx, &readings) }]
    }
}

impl Handler for Telemetry {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::Tick => self.tick(ctx),
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn keeps(&self, server: ServerId) -> Vec<MessageId> {
        self.card(server).map(|c| c.message).into_iter().collect()
    }

    fn forget(&mut self, server: ServerId) {
        self.stations.forget(server);
    }
}

pub fn commands() -> Vec<BotCommand> {
    vec![
        command("stats", "Show this server's numbers", vec![]),
        command("telemetry", "Post a live stats card in a channel", vec![option("channel", "Where to post it", OptionKind::Channel, true)]),
        command("telemetry-off", "Take the live stats card down", vec![]),
    ]
}
