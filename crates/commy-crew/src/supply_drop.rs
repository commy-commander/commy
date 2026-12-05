use crate::kit::{command, gate, mention, number, option, text_of, when, JsonFile, Kept, PerServer};
use chrono::{DateTime, Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::{ChannelId, MessageId, Permissions, ServerId, UserId};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::SeedableRng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const NAME: &str = "Supply Drop";
pub const ENTER: &str = "🎉";
pub const MAX_MINUTES: i64 = 30 * 24 * 60;
pub const MAX_WINNERS: i64 = 20;
pub const MAX_RUNNING: usize = 10;
const PRIZE_CHARS: usize = 100;
const KEPT_ENDED: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Giveaway {
    pub number: u32,
    pub channel: ChannelId,
    pub message: MessageId,
    pub prize: String,
    pub by: UserId,
    pub ends: DateTime<Utc>,
    pub winners: u32,
    #[serde(default)]
    pub entrants: BTreeSet<UserId>,
    #[serde(default)]
    pub picked: Vec<UserId>,
    #[serde(default)]
    pub ended: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default)]
    pub drops: Vec<Giveaway>,
    #[serde(default)]
    pub next: u32,
}

pub type SupplyDropFile = JsonFile<PerServer<Ledger>>;

pub struct SupplyDrop {
    drops: Kept<PerServer<Ledger>>,
    rng: StdRng,
}

impl SupplyDrop {
    pub fn new(file: Option<SupplyDropFile>) -> anyhow::Result<Self> {
        Ok(Self { drops: Kept::open(file)?, rng: StdRng::from_entropy() })
    }

    pub fn seeded(file: Option<SupplyDropFile>, seed: u64) -> anyhow::Result<Self> {
        Ok(Self { drops: Kept::open(file)?, rng: StdRng::seed_from_u64(seed) })
    }

    pub fn drops(&self, server: ServerId) -> &[Giveaway] {
        self.drops.get().get(server).map_or(&[], |d| d.drops.as_slice())
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let needs = match used.command.as_str() {
            "giveaway" | "giveaway-end" | "giveaway-reroll" => Permissions::MANAGE_EVENTS,
            "giveaways" => return vec![used.reply(self.listing(ctx))],
            _ => return Vec::new(),
        };
        if let Some(refusal) = gate(ctx, used, needs, Permissions::ADD_REACTIONS, NAME) {
            return vec![refusal];
        }
        let acts = match used.command.as_str() {
            "giveaway" => self.start(ctx, used),
            "giveaway-end" => match self.find(ctx, used, false) {
                Ok(index) => self.finish(ctx, index),
                Err(reply) => vec![used.reply(reply)],
            },
            _ => match self.find(ctx, used, true) {
                Ok(index) => self.reroll(ctx, used, index),
                Err(reply) => vec![used.reply(reply)],
            },
        };
        self.drops.save();
        acts
    }

    fn start(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let channel = used.message.channel;
        let Some(prize) = text_of(used, "prize", PRIZE_CHARS) else { return vec![used.reply("Say what the prize is.")] };
        let Some(minutes) = number(used, "minutes", 1, MAX_MINUTES) else {
            return vec![used.reply(format!("Minutes go from 1 to {MAX_MINUTES} (30 days)."))];
        };
        let winners = match used.option("winners") {
            None => 1,
            Some(_) => match number(used, "winners", 1, MAX_WINNERS) {
                Some(n) => n as u32,
                None => return vec![used.reply(format!("Winners go from 1 to {MAX_WINNERS}."))],
            },
        };
        let book = self.drops.change().of(ctx.server);
        if book.drops.iter().filter(|d| !d.ended).count() >= MAX_RUNNING {
            return vec![used.reply(format!("Up to {MAX_RUNNING} giveaways can run at once."))];
        }
        book.next = book.next.max(book.drops.iter().map(|d| d.number).max().unwrap_or(0)) + 1;
        let drop = Giveaway {
            number: book.next,
            channel,
            message: ctx.message_id(),
            prize,
            by: used.message.author,
            ends: ctx.now + Duration::minutes(minutes),
            winners,
            entrants: BTreeSet::new(),
            picked: Vec::new(),
            ended: false,
        };
        let acts = vec![
            Act::Post { id: drop.message, channel, content: running_text(ctx, &drop) },
            Act::React { message: drop.message, emoji: ENTER.into(), active: true },
        ];
        book.drops.push(drop);
        let extra = book.drops.iter().filter(|d| d.ended).count().saturating_sub(KEPT_ENDED);
        let mut dropped = 0;
        book.drops.retain(|d| {
            let gone = d.ended && dropped < extra;
            dropped += gone as usize;
            !gone
        });
        acts
    }

    fn find(&self, ctx: &Ctx, used: &CommandInvoked, ended: bool) -> Result<usize, String> {
        let number = number(used, "number", 1, u32::MAX as i64).ok_or("Pick a giveaway number.")? as u32;
        let index = self.drops(ctx.server).iter().position(|d| d.number == number).ok_or(format!("No giveaway number {number}."))?;
        match (self.drops(ctx.server)[index].ended, ended) {
            (true, false) => Err(format!("Giveaway {number} has already ended.")),
            (false, true) => Err(format!("Giveaway {number} is still running.")),
            _ => Ok(index),
        }
    }

    fn eligible(ctx: &Ctx, drop: &Giveaway) -> Vec<UserId> {
        drop.entrants.iter().copied().filter(|u| ctx.state.server.is_current_member(*u) && !drop.picked.contains(u)).collect()
    }

    fn finish(&mut self, ctx: &Ctx, index: usize) -> Vec<Act> {
        let book = self.drops.change().of(ctx.server);
        let drop = &mut book.drops[index];
        let mut pool = Self::eligible(ctx, drop);
        pool.shuffle(&mut self.rng);
        pool.truncate(drop.winners as usize);
        drop.picked = pool;
        drop.ended = true;
        let drop = drop.clone();
        let mut acts = Vec::new();
        if ctx.state.has_message(drop.message) {
            acts.push(Act::Edit { message: drop.message, content: ended_text(ctx, &drop) });
        }
        if ctx.state.server.can_post_in(drop.channel, ctx.me) {
            let reply_to = ctx.state.has_message(drop.message).then_some(drop.message);
            acts.push(Act::Send { channel: drop.channel, content: result_text(ctx, &drop.picked, &drop), reply_to });
        }
        acts
    }

    fn reroll(&mut self, ctx: &Ctx, used: &CommandInvoked, index: usize) -> Vec<Act> {
        let count = match used.option("winners") {
            None => 1,
            Some(_) => match number(used, "winners", 1, MAX_WINNERS) {
                Some(n) => n as usize,
                None => return vec![used.reply(format!("Winners go from 1 to {MAX_WINNERS}."))],
            },
        };
        let book = self.drops.change().of(ctx.server);
        let drop = &mut book.drops[index];
        let mut pool = Self::eligible(ctx, drop);
        pool.shuffle(&mut self.rng);
        pool.truncate(count);
        drop.picked.extend(pool.iter().copied());
        let drop = drop.clone();
        vec![used.reply(result_text(ctx, &pool, &drop))]
    }

    fn entered(&mut self, ctx: &Ctx, message: MessageId, user: UserId, emoji: &str, on: bool) -> Vec<Act> {
        if emoji != ENTER || user == ctx.me || ctx.state.is_bot(user) {
            return Vec::new();
        }
        let Some(index) = self.drops(ctx.server).iter().position(|d| d.message == message && !d.ended) else { return Vec::new() };
        let drop = &mut self.drops.change().of(ctx.server).drops[index];
        if on {
            drop.entrants.insert(user);
        } else {
            drop.entrants.remove(&user);
        }
        Vec::new()
    }

    fn tick(&mut self, ctx: &Ctx) -> Vec<Act> {
        let due: Vec<usize> = self.drops(ctx.server).iter().enumerate().filter(|(_, d)| !d.ended && d.ends <= ctx.now).map(|(i, _)| i).collect();
        let acts: Vec<Act> = due.into_iter().flat_map(|i| self.finish(ctx, i)).collect();
        self.drops.save();
        acts
    }

    fn listing(&self, ctx: &Ctx) -> String {
        let running: Vec<String> = self
            .drops(ctx.server)
            .iter()
            .filter(|d| !d.ended)
            .map(|d| format!("#{} · {} · ends {} · {} entered", d.number, d.prize, when(d.ends), d.entrants.len()))
            .collect();
        match running.is_empty() {
            true => "No giveaways are running.".into(),
            false => format!("Running giveaways:\n{}", running.join("\n")),
        }
    }
}

impl Handler for SupplyDrop {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::Tick => self.tick(ctx),
            BotEvent::ReactionAdd { message, user, emoji, .. } => self.entered(ctx, *message, *user, emoji, true),
            BotEvent::ReactionRemove { message, user, emoji, .. } => self.entered(ctx, *message, *user, emoji, false),
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn tidy(&mut self, _now: DateTime<Utc>) {
        self.drops.save();
    }

    fn keeps(&self, server: ServerId) -> Vec<MessageId> {
        self.drops(server).iter().filter(|d| !d.ended).map(|d| d.message).collect()
    }

    fn forget(&mut self, server: ServerId) {
        self.drops.forget(server);
    }
}

fn plural(count: u32) -> &'static str {
    if count == 1 {
        "winner"
    } else {
        "winners"
    }
}

pub fn running_text(ctx: &Ctx, drop: &Giveaway) -> String {
    format!(
        "**Supply Drop #{}: {}**\nReact with {ENTER} to enter. Ends {}. {} {}. From {}.",
        drop.number,
        drop.prize,
        when(drop.ends),
        drop.winners,
        plural(drop.winners),
        ctx.name_of(drop.by)
    )
}

pub fn ended_text(ctx: &Ctx, drop: &Giveaway) -> String {
    let names: Vec<&str> = drop.picked.iter().map(|u| ctx.name_of(*u)).collect();
    let result = if names.is_empty() { "nobody entered".to_string() } else { names.join(", ") };
    format!("**Supply Drop #{}: {}**\nEnded {}. Won by {result}.", drop.number, drop.prize, when(drop.ends.min(ctx.now)))
}

pub fn result_text(ctx: &Ctx, picked: &[UserId], drop: &Giveaway) -> String {
    if picked.is_empty() {
        return format!("Nobody else can win {} (giveaway {}).", drop.prize, drop.number);
    }
    let names: Vec<String> = picked.iter().map(|u| mention(ctx, *u)).collect();
    format!("{} won {}! (giveaway {})", names.join(", "), drop.prize, drop.number)
}

pub fn commands() -> Vec<BotCommand> {
    let number = || option("number", "The giveaway's number", OptionKind::Integer, true);
    vec![
        command(
            "giveaway",
            "Start a giveaway in this channel",
            vec![
                option("prize", "What they win", OptionKind::String, true),
                option("minutes", "How long it runs, up to 30 days", OptionKind::Integer, true),
                option("winners", "How many win, 1 if left out", OptionKind::Integer, false),
            ],
        ),
        command("giveaways", "List running giveaways", vec![]),
        command("giveaway-end", "End a giveaway now", vec![number()]),
        command(
            "giveaway-reroll",
            "Pick more winners for an ended giveaway",
            vec![number(), option("winners", "How many, 1 if left out", OptionKind::Integer, false)],
        ),
    ]
}
