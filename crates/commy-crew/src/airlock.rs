use crate::cases::{Case, CaseBook, CaseFile, CaseKind, NewCase};
use crate::kit::{command, gate, number, option, when};
use chrono::Duration;
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::automod::moderates;
use commy_core::command::{BotCommand, OptionKind};
use commy_core::{ChannelId, Message, Permissions, ServerId, UserId};

pub const NAME: &str = "Airlock";
pub const MAX_TIMEOUT_MINUTES: i64 = 28 * 24 * 60;
pub const MAX_BAN_HOURS: i64 = 366 * 24;
pub const MAX_CLEAN: usize = 50;
pub const CASES_SHOWN: usize = 10;
const REASON_CHARS: usize = 300;

pub struct Airlock {
    book: CaseBook,
    file: Option<CaseFile>,
}

impl Airlock {
    pub fn new(file: Option<CaseFile>) -> anyhow::Result<Self> {
        let book = match &file {
            Some(file) => file.load()?,
            None => CaseBook::default(),
        };
        Ok(Self { book, file })
    }

    pub fn book(&self) -> &CaseBook {
        &self.book
    }

    fn keep(&self) {
        if let Some(file) = &self.file {
            if let Err(e) = file.save(&self.book) {
                tracing::warn!("could not save Airlock cases to {}: {e}", file.path().display());
            }
        }
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(command) = Command::named(&used.command) else { return Vec::new() };
        if let Some(refusal) = gate(ctx, used, command.needs(), command.bot_needs(), NAME) {
            return vec![refusal];
        }
        match command {
            Command::Warn | Command::Timeout | Command::EndTimeout | Command::Kick | Command::Ban => self.act_on(ctx, used, command),
            Command::Unban => self.unban(ctx, used),
            Command::Case => self.show_case(ctx, used),
            Command::Cases => self.show_cases(ctx, used),
            Command::Clean => clean(ctx, used),
            Command::Log => self.set_log(ctx, used),
        }
    }

    fn act_on(&mut self, ctx: &Ctx, used: &CommandInvoked, command: Command) -> Vec<Act> {
        let author = used.message.author;
        let Some(user) = used.option("member").and_then(|v| v.parse::<UserId>().ok()) else {
            return vec![used.reply("Pick a member.")];
        };
        if let Some(refusal) = protected(ctx, author, user) {
            return vec![used.reply(refusal)];
        }
        let reason = reason_of(used);
        let (kind, act, until) = match command {
            Command::Warn => (CaseKind::Warn, None, None),
            Command::Timeout => {
                let Some(minutes) = number(used, "minutes", 1, MAX_TIMEOUT_MINUTES) else {
                    return vec![used.reply(format!("Minutes go from 1 to {MAX_TIMEOUT_MINUTES} (28 days)."))];
                };
                let until = ctx.now + Duration::minutes(minutes);
                (CaseKind::Timeout, Some(Act::Timeout { user, until: Some(until) }), Some(until))
            }
            Command::EndTimeout => {
                if !ctx.state.server.is_timed_out(user, ctx.now) {
                    return vec![used.reply(format!("{} is not timed out.", ctx.name_of(user)))];
                }
                (CaseKind::EndTimeout, Some(Act::Timeout { user, until: None }), None)
            }
            Command::Kick => (CaseKind::Kick, Some(Act::Kick { user }), None),
            Command::Ban => match used.option("hours") {
                None => (CaseKind::Ban, Some(Act::Ban { user }), None),
                Some(_) => {
                    let Some(hours) = number(used, "hours", 1, MAX_BAN_HOURS) else {
                        return vec![used.reply(format!("Hours go from 1 to {MAX_BAN_HOURS}; leave it out for a ban with no end."))];
                    };
                    let until = ctx.now + Duration::hours(hours);
                    (CaseKind::Ban, Some(Act::BanFor { user, until }), Some(until))
                }
            },
            _ => return Vec::new(),
        };
        let case = self.book.record(ctx.server, NewCase { kind, user, by: author, reason, at: ctx.now, until });
        self.keep();
        let mut acts: Vec<Act> = act.into_iter().collect();
        acts.push(used.reply(confirmation(ctx, &case)));
        acts.extend(self.log(ctx, used.message.channel, &case));
        acts
    }

    fn unban(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let text = used.option("who").unwrap_or_default();
        let Some(user) = banned_named(ctx, text) else {
            return vec![used.reply("Nobody banned goes by that name or id.")];
        };
        let case = self.book.record(
            ctx.server,
            NewCase { kind: CaseKind::Unban, user, by: used.message.author, reason: reason_of(used), at: ctx.now, until: None },
        );
        self.keep();
        let mut acts = vec![Act::Unban { user }, used.reply(confirmation(ctx, &case))];
        acts.extend(self.log(ctx, used.message.channel, &case));
        acts
    }

    fn show_case(&self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let number = used.option("number").and_then(|v| v.trim().parse::<u32>().ok());
        match number.and_then(|n| self.book.case(ctx.server, n)) {
            Some(case) => vec![used.reply(case_line(ctx, case))],
            None => vec![used.reply("No case with that number.")],
        }
    }

    fn show_cases(&self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(user) = used.option("member").and_then(|v| v.parse::<UserId>().ok()) else {
            return vec![used.reply("Pick a member.")];
        };
        let cases = self.book.latest_for(ctx.server, user, CASES_SHOWN);
        if cases.is_empty() {
            return vec![used.reply(format!("{} has no cases.", ctx.name_of(user)))];
        }
        let lines: Vec<String> = cases.iter().map(|c| case_line(ctx, c)).collect();
        vec![used.reply(format!("Latest cases for {}:\n{}", ctx.name_of(user), lines.join("\n")))]
    }

    fn set_log(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let channel = used.option("channel").and_then(|v| v.parse::<ChannelId>().ok());
        let named = channel.and_then(|c| ctx.state.server.channel(c));
        let reply = match named {
            Some(found) if ctx.state.server.can_post_in(found.id, ctx.me) => format!("{NAME} will log cases in #{}.", found.name),
            Some(found) => return vec![used.reply(format!("{NAME} can't post in #{}.", found.name))],
            None => "Logging is off.".into(),
        };
        self.book.set_log_channel(ctx.server, named.map(|c| c.id));
        self.keep();
        vec![used.reply(reply)]
    }

    fn log(&self, ctx: &Ctx, from: ChannelId, case: &Case) -> Option<Act> {
        let channel = self.book.log_channel(ctx.server).filter(|c| *c != from)?;
        ctx.state.server.can_post_in(channel, ctx.me).then(|| Act::Send { channel, content: case_line(ctx, case), reply_to: None })
    }
}

impl Handler for Airlock {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            _ => Vec::new(),
        }
    }

    fn forget(&mut self, server: ServerId) {
        if self.book.forget(server) {
            self.keep();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Warn,
    Timeout,
    EndTimeout,
    Kick,
    Ban,
    Unban,
    Case,
    Cases,
    Clean,
    Log,
}

impl Command {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "warn" => Self::Warn,
            "timeout" => Self::Timeout,
            "end-timeout" => Self::EndTimeout,
            "kick" => Self::Kick,
            "ban" => Self::Ban,
            "unban" => Self::Unban,
            "case" => Self::Case,
            "cases" => Self::Cases,
            "clean" => Self::Clean,
            "modlog" => Self::Log,
            _ => return None,
        })
    }

    fn needs(self) -> Permissions {
        match self {
            Self::Warn | Self::Clean | Self::Case | Self::Cases => Permissions::MANAGE_MESSAGES,
            Self::Timeout | Self::EndTimeout => Permissions::TIME_OUT_MEMBERS,
            Self::Kick => Permissions::KICK_MEMBERS,
            Self::Ban | Self::Unban => Permissions::BAN_MEMBERS,
            Self::Log => Permissions::MANAGE_SERVER,
        }
    }

    fn bot_needs(self) -> Permissions {
        match self {
            Self::Warn | Self::Case | Self::Cases | Self::Log => Permissions::SEND_MESSAGES,
            other => other.needs(),
        }
    }
}

pub fn commands() -> Vec<BotCommand> {
    let member = || option("member", "Who it is for", OptionKind::User, true);
    let reason = || option("reason", "Why, kept in the case", OptionKind::String, false);
    vec![
        command("warn", "Warn a member and keep a case", vec![member(), reason()]),
        command(
            "timeout",
            "Stop a member posting or talking for a while",
            vec![member(), option("minutes", "How long, up to 40320 (28 days)", OptionKind::Integer, true), reason()],
        ),
        command("end-timeout", "End a member's timeout early", vec![member(), reason()]),
        command("kick", "Remove a member; they can join again", vec![member(), reason()]),
        command(
            "ban",
            "Keep a member out, for some hours or for good",
            vec![member(), option("hours", "How long; leave out for no end", OptionKind::Integer, false), reason()],
        ),
        command(
            "unban",
            "Let a banned person back in",
            vec![option("who", "Their name or id", OptionKind::String, true), reason()],
        ),
        command("case", "Show one case", vec![option("number", "The case number", OptionKind::Integer, true)]),
        command("cases", "Show a member's latest cases", vec![member()]),
        command(
            "clean",
            "Remove the latest messages in this channel",
            vec![option("count", "How many, up to 50", OptionKind::Integer, true)],
        ),
        command(
            "modlog",
            "Choose where cases are logged; leave out to stop",
            vec![option("channel", "The log channel", OptionKind::Channel, false)],
        ),
    ]
}

fn clean(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let Some(count) = number(used, "count", 1, MAX_CLEAN as i64) else {
        return vec![used.reply(format!("Count goes from 1 to {MAX_CLEAN}."))];
    };
    let channel = used.message.channel;
    let mut newest: Vec<&Message> = ctx
        .state
        .messages(channel)
        .iter()
        .filter(|m| m.id != used.message.id && m.created_at <= used.message.created_at)
        .collect();
    newest.sort_by_key(|m| std::cmp::Reverse(m.created_at));
    let chosen: Vec<Act> = newest.into_iter().take(count as usize).map(|m| Act::Remove { message: m.id }).collect();
    let removed = chosen.len();
    let mut acts = chosen;
    acts.push(Act::Remove { message: used.message.id });
    let note = match removed {
        0 => "Nothing to remove here.".to_string(),
        1 => "Removed 1 message.".to_string(),
        n => format!("Removed {n} messages."),
    };
    acts.push(Act::Send { channel, content: note, reply_to: None });
    acts
}

fn protected(ctx: &Ctx, author: UserId, user: UserId) -> Option<String> {
    let server = &ctx.state.server;
    if user == author {
        return Some("That's you.".into());
    }
    if user == ctx.me {
        return Some(format!("{NAME} can't act on itself."));
    }
    if !server.is_current_member(user) {
        return Some("They are not a member of this server.".into());
    }
    if user == server.owner {
        return Some("The server owner can't be moderated.".into());
    }
    if moderates(server, user) && author != server.owner {
        return Some(format!("{} is a moderator; only the owner can do that.", ctx.name_of(user)));
    }
    None
}

fn banned_named(ctx: &Ctx, text: &str) -> Option<UserId> {
    let text = text.trim().trim_start_matches('@');
    let server = &ctx.state.server;
    let parsed = text.parse::<UserId>().ok();
    server.banned.iter().copied().filter(|id| server.banned_at(*id, ctx.now.timestamp_millis())).find(|id| {
        Some(*id) == parsed
            || ctx.state.profiles.get(id).is_some_and(|p| p.visible_name().eq_ignore_ascii_case(text) || p.username.eq_ignore_ascii_case(text))
    })
}

fn reason_of(used: &CommandInvoked) -> Option<String> {
    let text: String = used.option("reason")?.chars().filter(|c| !c.is_control()).take(REASON_CHARS).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn confirmation(ctx: &Ctx, case: &Case) -> String {
    let who = ctx.name_of(case.user);
    let what = match case.kind {
        CaseKind::Warn => format!("Warned {who}"),
        CaseKind::Timeout => format!("Timed out {who} until {}", case.until.map(when).unwrap_or_default()),
        CaseKind::EndTimeout => format!("Ended {who}'s timeout"),
        CaseKind::Kick => format!("Kicked {who}"),
        CaseKind::Ban => match case.until {
            Some(until) => format!("Banned {who} until {}", when(until)),
            None => format!("Banned {who}"),
        },
        CaseKind::Unban => format!("Unbanned {who}"),
    };
    match &case.reason {
        Some(reason) => format!("{what}. Case {}. Reason: {reason}", case.number),
        None => format!("{what}. Case {}.", case.number),
    }
}

fn case_line(ctx: &Ctx, case: &Case) -> String {
    let mut line = format!("Case {} · {} · {} by {} · {}", case.number, case.kind.label(), ctx.name_of(case.user), ctx.name_of(case.by), when(case.at));
    if let Some(until) = case.until {
        line.push_str(&format!(" · until {}", when(until)));
    }
    if let Some(reason) = &case.reason {
        line.push_str(&format!(" · {reason}"));
    }
    line
}
