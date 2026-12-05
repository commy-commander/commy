use crate::kit::{command, gate, member_of, number, option, JsonFile, Kept, PerServer};
use chrono::{DateTime, Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::{Permissions, ServerId, UserId};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const NAME: &str = "Moonrock";
pub const DAILY: i64 = 100;
pub const DAILY_HOURS: i64 = 20;
pub const MAX_BET: i64 = 1_000_000;
pub const DICE_PAYOUT: i64 = 5;
pub const RICHEST_SHOWN: usize = 10;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pouch {
    pub rocks: i64,
    #[serde(default)]
    pub daily: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bank {
    #[serde(default)]
    pub pouches: BTreeMap<UserId, Pouch>,
}

pub type MoonrockFile = JsonFile<PerServer<Bank>>;

pub struct Moonrock {
    banks: Kept<PerServer<Bank>>,
    rng: StdRng,
}

fn rocks(n: i64) -> String {
    if n == 1 {
        "1 moonrock".into()
    } else {
        format!("{n} moonrocks")
    }
}

impl Moonrock {
    pub fn new(file: Option<MoonrockFile>) -> anyhow::Result<Self> {
        Ok(Self { banks: Kept::open(file)?, rng: StdRng::from_entropy() })
    }

    pub fn seeded(file: Option<MoonrockFile>, seed: u64) -> anyhow::Result<Self> {
        Ok(Self { banks: Kept::open(file)?, rng: StdRng::seed_from_u64(seed) })
    }

    pub fn balance(&self, server: ServerId, user: UserId) -> i64 {
        self.banks.get().get(server).and_then(|b| b.pouches.get(&user)).map_or(0, |p| p.rocks)
    }

    fn pouch(&mut self, server: ServerId, user: UserId) -> &mut Pouch {
        self.banks.change().of(server).pouches.entry(user).or_default()
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let needs = match used.command.as_str() {
            "daily" | "balance" | "give" | "flip" | "dice" | "richest" => Permissions::SEND_MESSAGES,
            "grant" => Permissions::MANAGE_SERVER,
            _ => return Vec::new(),
        };
        if let Some(refusal) = gate(ctx, used, needs, Permissions::SEND_MESSAGES, NAME) {
            return vec![refusal];
        }
        let me = used.message.author;
        let reply = match used.command.as_str() {
            "daily" => self.daily(ctx, me),
            "balance" => {
                let user = member_of(used, "member").unwrap_or(me);
                format!("{} has {}.", ctx.name_of(user), rocks(self.balance(ctx.server, user)))
            }
            "give" => self.give(ctx, used, me),
            "flip" => self.flip(ctx, used, me),
            "dice" => self.dice(ctx, used, me),
            "richest" => self.richest(ctx),
            _ => self.grant(ctx, used),
        };
        self.banks.save();
        vec![used.reply(reply)]
    }

    fn daily(&mut self, ctx: &Ctx, user: UserId) -> String {
        let pouch = self.pouch(ctx.server, user);
        if let Some(next) = pouch.daily.map(|at| at + Duration::hours(DAILY_HOURS)).filter(|next| *next > ctx.now) {
            let left = next - ctx.now;
            return format!("Your next daily moonrocks land in {}h {}m.", left.num_hours(), left.num_minutes() % 60);
        }
        pouch.rocks += DAILY;
        pouch.daily = Some(ctx.now);
        format!("You collected {}. You have {}.", rocks(DAILY), rocks(pouch.rocks))
    }

    fn bet(&self, ctx: &Ctx, used: &CommandInvoked, user: UserId) -> Result<i64, String> {
        let bet = number(used, "amount", 1, MAX_BET).ok_or(format!("Bet from 1 to {MAX_BET}."))?;
        let have = self.balance(ctx.server, user);
        if bet > have {
            return Err(format!("You only have {}.", rocks(have)));
        }
        Ok(bet)
    }

    fn give(&mut self, ctx: &Ctx, used: &CommandInvoked, from: UserId) -> String {
        let Some(to) = member_of(used, "member").filter(|u| ctx.state.server.is_current_member(*u)) else {
            return "Pick a member.".into();
        };
        if to == from || to == ctx.me {
            return "Pick someone else.".into();
        }
        let amount = match self.bet(ctx, used, from) {
            Ok(amount) => amount,
            Err(reply) => return reply.replace("Bet", "Give"),
        };
        self.pouch(ctx.server, from).rocks -= amount;
        self.pouch(ctx.server, to).rocks += amount;
        format!("Gave {} to {}.", rocks(amount), ctx.name_of(to))
    }

    fn flip(&mut self, ctx: &Ctx, used: &CommandInvoked, user: UserId) -> String {
        let call = match used.option("side").map(|s| s.trim().to_lowercase()) {
            Some(side) if side == "heads" || side == "tails" => side,
            _ => return "Call heads or tails.".into(),
        };
        let bet = match self.bet(ctx, used, user) {
            Ok(bet) => bet,
            Err(reply) => return reply,
        };
        let landed = if self.rng.gen_bool(0.5) { "heads" } else { "tails" };
        let pouch = self.pouch(ctx.server, user);
        if landed == call {
            pouch.rocks += bet;
            format!("It landed {landed}. You won {}, and have {}.", rocks(bet), rocks(pouch.rocks))
        } else {
            pouch.rocks -= bet;
            format!("It landed {landed}. You lost {}, and have {}.", rocks(bet), rocks(pouch.rocks))
        }
    }

    fn dice(&mut self, ctx: &Ctx, used: &CommandInvoked, user: UserId) -> String {
        let Some(guess) = number(used, "guess", 1, 6) else { return "Guess a number from 1 to 6.".into() };
        let bet = match self.bet(ctx, used, user) {
            Ok(bet) => bet,
            Err(reply) => return reply,
        };
        let rolled = self.rng.gen_range(1..=6);
        let pouch = self.pouch(ctx.server, user);
        if rolled == guess {
            pouch.rocks += bet * DICE_PAYOUT;
            format!("Rolled a {rolled}! You won {}, and have {}.", rocks(bet * DICE_PAYOUT), rocks(pouch.rocks))
        } else {
            pouch.rocks -= bet;
            format!("Rolled a {rolled}. You lost {}, and have {}.", rocks(bet), rocks(pouch.rocks))
        }
    }

    fn richest(&self, ctx: &Ctx) -> String {
        let Some(bank) = self.banks.get().get(ctx.server) else { return "Nobody has moonrocks yet.".into() };
        let mut order: Vec<(&UserId, &Pouch)> =
            bank.pouches.iter().filter(|(u, p)| p.rocks > 0 && ctx.state.server.is_current_member(**u)).collect();
        if order.is_empty() {
            return "Nobody has moonrocks yet.".into();
        }
        order.sort_by_key(|(_, p)| std::cmp::Reverse(p.rocks));
        let lines: Vec<String> =
            order.iter().take(RICHEST_SHOWN).enumerate().map(|(i, (u, p))| format!("{}. {} · {}", i + 1, ctx.name_of(**u), rocks(p.rocks))).collect();
        format!("Richest on this server:\n{}", lines.join("\n"))
    }

    fn grant(&mut self, ctx: &Ctx, used: &CommandInvoked) -> String {
        let Some(user) = member_of(used, "member").filter(|u| ctx.state.server.is_current_member(*u)) else {
            return "Pick a member.".into();
        };
        let Some(amount) = number(used, "amount", -MAX_BET, MAX_BET).filter(|n| *n != 0) else {
            return format!("Grant from -{MAX_BET} to {MAX_BET}, not 0.");
        };
        let pouch = self.pouch(ctx.server, user);
        pouch.rocks = (pouch.rocks + amount).max(0);
        format!("{} now has {}.", ctx.name_of(user), rocks(pouch.rocks))
    }
}

impl Handler for Moonrock {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn forget(&mut self, server: ServerId) {
        self.banks.forget(server);
    }
}

pub fn commands() -> Vec<BotCommand> {
    let amount = || option("amount", "How many moonrocks", OptionKind::Integer, true);
    vec![
        command("daily", "Collect your daily moonrocks", vec![]),
        command("balance", "Show your moonrocks, or someone else's", vec![option("member", "Who to show", OptionKind::User, false)]),
        command("give", "Give moonrocks to someone", vec![option("member", "Who gets them", OptionKind::User, true), amount()]),
        command("flip", "Bet on a coin flip", vec![amount(), option("side", "heads or tails", OptionKind::String, true)]),
        command("dice", "Guess the roll and win five times your bet", vec![amount(), option("guess", "1 to 6", OptionKind::Integer, true)]),
        command("richest", "Show who has the most moonrocks", vec![]),
        command(
            "grant",
            "Add or take away someone's moonrocks",
            vec![option("member", "Who", OptionKind::User, true), option("amount", "Use a minus sign to take away", OptionKind::Integer, true)],
        ),
    ]
}
