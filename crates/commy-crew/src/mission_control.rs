use crate::kit::{channel_of, command, member_of, mention, option, permission_name, role_named, send, text_of, when, JsonFile, Kept, PerServer};
use chrono::{DateTime, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::server::ChannelKind;
use commy_core::{ChannelId, Message, Permissions, RoleId, ServerId, UserId};
use serde::{Deserialize, Serialize};

pub const NAME: &str = "Mission Control";
pub const MAX_OPEN: usize = 50;
pub const TOPIC_CHARS: usize = 200;
pub const REASON_CHARS: usize = 200;
pub const RECORD_LINES: usize = 300;
pub const LINE_CHARS: usize = 300;
pub const RECORD_PART_CHARS: usize = 3000;
pub const RECORD_PARTS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub number: u64,
    pub channel: ChannelId,
    pub role: RoleId,
    pub by: UserId,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub claimed: Option<UserId>,
    pub opened: DateTime<Utc>,
    #[serde(default)]
    pub record: Vec<String>,
    #[serde(default)]
    pub dropped: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Desk {
    #[serde(default)]
    pub support: Option<RoleId>,
    #[serde(default)]
    pub category: Option<ChannelId>,
    #[serde(default)]
    pub log: Option<ChannelId>,
    #[serde(default)]
    pub next: u64,
    #[serde(default)]
    pub open: Vec<Ticket>,
}

impl Desk {
    pub fn ticket_in(&self, channel: ChannelId) -> Option<&Ticket> {
        self.open.iter().find(|t| t.channel == channel)
    }

    fn ticket_in_mut(&mut self, channel: ChannelId) -> Option<&mut Ticket> {
        self.open.iter_mut().find(|t| t.channel == channel)
    }

    pub fn ticket_of(&self, user: UserId) -> Option<&Ticket> {
        self.open.iter().find(|t| t.by == user)
    }
}

pub type DeskFile = JsonFile<PerServer<Desk>>;

pub struct MissionControl {
    desks: Kept<PerServer<Desk>>,
}

pub fn ticket_name(number: u64) -> String {
    format!("ticket-{number:04}")
}

fn is_support(ctx: &Ctx, desk: &Desk, user: UserId) -> bool {
    let server = &ctx.state.server;
    let held = server.member(user).is_some_and(|m| desk.support.is_some_and(|s| m.roles.contains(&s)));
    held || server.permissions_for(user).allows(Permissions::MANAGE_CHANNELS)
}

pub fn record_line(ctx: &Ctx, message: &Message) -> String {
    let text: String = message.content.chars().filter(|c| *c != '\n').take(LINE_CHARS).collect();
    let files = if message.attachments.is_empty() { String::new() } else { format!(" [{} file(s)]", message.attachments.len()) };
    format!("{} {}: {text}{files}", message.created_at.format("%H:%M"), ctx.name_of(message.author))
}

pub fn record_parts(title: &str, lines: &[String], dropped: usize) -> Vec<String> {
    let mut parts = vec![title.to_string()];
    let mut shown = 0;
    for line in lines {
        let last = parts.last_mut().expect("parts start with the title");
        if last.len() + line.len() + 1 <= RECORD_PART_CHARS {
            last.push('\n');
            last.push_str(line);
        } else if parts.len() < RECORD_PARTS {
            parts.push(line.clone());
        } else {
            break;
        }
        shown += 1;
    }
    let left = lines.len() - shown + dropped;
    if left > 0 {
        let last = parts.last_mut().expect("parts start with the title");
        last.push_str(&format!("\n...and {left} more message(s) not kept."));
    }
    parts
}

impl MissionControl {
    pub fn new(file: Option<DeskFile>) -> anyhow::Result<Self> {
        Ok(Self { desks: Kept::open(file)? })
    }

    pub fn desk(&self, server: ServerId) -> Option<&Desk> {
        self.desks.get().get(server)
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let acts = match used.command.as_str() {
            "ticket-setup" => self.setup(ctx, used),
            "ticket" => self.open(ctx, used),
            "claim" => self.claim(ctx, used),
            "ticket-add" => self.add(ctx, used),
            "close" => self.close(ctx, used),
            "tickets" => self.list(ctx, used),
            _ => return Vec::new(),
        };
        self.desks.save();
        acts
    }

    fn bot_ready(ctx: &Ctx, used: &CommandInvoked) -> Option<Act> {
        let perms = ctx.state.server.permissions_for(ctx.me);
        (!perms.allows(Permissions::MANAGE_CHANNELS) || !perms.allows(Permissions::MANAGE_ROLES)).then(|| used.reply(format!("{NAME} needs a role with Manage Channels and Manage Roles for tickets.")))
    }

    fn setup(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        if !ctx.state.server.permissions_for(used.message.author).allows(Permissions::MANAGE_SERVER) {
            return vec![used.reply(format!("You need {} to use /ticket-setup.", permission_name(Permissions::MANAGE_SERVER)))];
        }
        if let Some(refusal) = Self::bot_ready(ctx, used) {
            return vec![refusal];
        }
        let Some(role) = used.option("support").and_then(|text| role_named(ctx, text)) else {
            return vec![used.reply("Pick the role whose members answer tickets.")];
        };
        let server = &ctx.state.server;
        let category = match channel_of(used, "category") {
            None => None,
            Some(id) => match server.channel(id) {
                Some(c) if c.kind == ChannelKind::Category => Some(id),
                _ => return vec![used.reply("Pick a category for ticket channels, or leave it out.")],
            },
        };
        let log = match channel_of(used, "log") {
            None => None,
            Some(id) if server.can_post_in(id, ctx.me) => Some(id),
            Some(_) => return vec![used.reply(format!("{NAME} can't post in that log channel."))],
        };
        let desk = self.desks.change().of(ctx.server);
        desk.support = Some(role.id);
        desk.category = category;
        desk.log = log;
        let saved = match log.and_then(|id| server.channel(id)) {
            Some(channel) => format!(" Closed tickets are saved in #{}.", channel.name),
            None => " Closed tickets aren't saved; add a log channel to keep a record.".into(),
        };
        vec![used.reply(format!("Tickets go to {}.{saved}", role.name))]
    }

    fn open(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let by = used.message.author;
        let Some(desk) = self.desk(ctx.server).filter(|d| d.support.is_some()) else {
            return vec![used.reply("Tickets aren't set up here yet. Someone with Manage Server can run /ticket-setup.")];
        };
        if let Some(refusal) = Self::bot_ready(ctx, used) {
            return vec![refusal];
        }
        if let Some(open) = desk.ticket_of(by) {
            return vec![used.reply(format!("You already have #{} open.", ticket_name(open.number)))];
        }
        if desk.open.len() >= MAX_OPEN {
            return vec![used.reply("There are too many open tickets right now. Try again soon.")];
        }
        let support = desk.support.expect("checked above");
        let category = desk.category.filter(|c| ctx.state.server.channel(*c).is_some());
        let topic = text_of(used, "topic", TOPIC_CHARS);
        let desk = self.desks.change().of(ctx.server);
        desk.next += 1;
        let number = desk.next;
        let name = ticket_name(number);
        let role = RoleId::new();
        let channel = ChannelId::new();
        desk.open.push(Ticket { number, channel, role, by, topic: topic.clone(), claimed: None, opened: ctx.now, record: Vec::new(), dropped: 0 });
        let about = topic.map(|t| format!("\nAbout: {t}")).unwrap_or_default();
        vec![
            Act::CreateRole { id: role, name: name.clone() },
            Act::AddRole { user: ctx.me, role },
            Act::CreateChannel { id: channel, name: name.clone(), parent: category, view: vec![role, support] },
            Act::AddRole { user: by, role },
            send(channel, format!("{} opened this ticket.{about}\nThe support team will be with you soon. Use /close when it's sorted.", mention(ctx, by))),
            used.reply(format!("Opened #{name} for you. Only you and the support team can see it.")),
        ]
    }

    fn claim(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let user = used.message.author;
        let Some(desk) = self.desk(ctx.server) else { return vec![used.reply("Use /claim inside a ticket.")] };
        if desk.ticket_in(used.message.channel).is_none() {
            return vec![used.reply("Use /claim inside a ticket.")];
        }
        if !is_support(ctx, desk, user) {
            return vec![used.reply("Only the support team can claim tickets.")];
        }
        let ticket = self.desks.change().of(ctx.server).ticket_in_mut(used.message.channel).expect("checked above");
        ticket.claimed = Some(user);
        vec![send(used.message.channel, format!("{} is handling this ticket.", mention(ctx, user)))]
    }

    fn add(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let Some(desk) = self.desk(ctx.server) else { return vec![used.reply("Use /ticket-add inside a ticket.")] };
        let Some(ticket) = desk.ticket_in(used.message.channel) else { return vec![used.reply("Use /ticket-add inside a ticket.")] };
        if !is_support(ctx, desk, used.message.author) {
            return vec![used.reply("Only the support team can add people to a ticket.")];
        }
        let Some(member) = member_of(used, "member").filter(|m| ctx.state.server.is_current_member(*m)) else {
            return vec![used.reply("Pick a member of this server.")];
        };
        if ctx.state.server.member(member).is_some_and(|m| m.roles.contains(&ticket.role)) {
            return vec![used.reply(format!("{} can already see this ticket.", ctx.name_of(member)))];
        }
        vec![Act::AddRole { user: member, role: ticket.role }, send(used.message.channel, format!("Added {} to this ticket.", mention(ctx, member)))]
    }

    fn close(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let user = used.message.author;
        let Some(desk) = self.desk(ctx.server) else { return vec![used.reply("Use /close inside a ticket.")] };
        let Some(ticket) = desk.ticket_in(used.message.channel) else { return vec![used.reply("Use /close inside a ticket.")] };
        if ticket.by != user && !is_support(ctx, desk, user) {
            return vec![used.reply("Only the person who opened it or the support team can close this ticket.")];
        }
        let log = desk.log.filter(|l| ctx.state.server.can_post_in(*l, ctx.me));
        let ticket = ticket.clone();
        self.desks.change().of(ctx.server).open.retain(|t| t.channel != ticket.channel);
        let mut acts = Vec::new();
        if let Some(log) = log {
            let reason = text_of(used, "reason", REASON_CHARS).map(|r| format!(" Reason: {r}")).unwrap_or_default();
            let claimed = ticket.claimed.map(|c| format!(", handled by {}", ctx.name_of(c))).unwrap_or_default();
            let title = format!(
                "#{} by {}{claimed}, opened {}, closed by {} at {}.{reason}",
                ticket_name(ticket.number),
                ctx.name_of(ticket.by),
                when(ticket.opened),
                ctx.name_of(user),
                when(ctx.now),
            );
            acts.extend(record_parts(&title, &ticket.record, ticket.dropped).into_iter().map(|part| send(log, part)));
        }
        acts.push(Act::DeleteChannel { channel: ticket.channel });
        acts.push(Act::DeleteRole { role: ticket.role });
        acts
    }

    fn list(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        let desk = self.desk(ctx.server).cloned().unwrap_or_default();
        if !is_support(ctx, &desk, used.message.author) {
            return vec![used.reply("Only the support team can list tickets.")];
        }
        if desk.open.is_empty() {
            return vec![used.reply("No tickets are open.")];
        }
        let lines: Vec<String> = desk
            .open
            .iter()
            .map(|t| {
                let claimed = t.claimed.map(|c| format!(", handled by {}", ctx.name_of(c))).unwrap_or_else(|| ", waiting".into());
                format!("#{} by {}{claimed}, opened {}", ticket_name(t.number), ctx.name_of(t.by), when(t.opened))
            })
            .collect();
        vec![used.reply(format!("Open tickets:\n{}", lines.join("\n")))]
    }

    fn noted(&mut self, ctx: &Ctx, message: &Message) {
        if message.author == ctx.me || self.desk(ctx.server).and_then(|d| d.ticket_in(message.channel)).is_none() {
            return;
        }
        let line = record_line(ctx, message);
        let ticket = self.desks.change().of(ctx.server).ticket_in_mut(message.channel).expect("checked above");
        if ticket.record.len() >= RECORD_LINES {
            ticket.dropped += 1;
        } else {
            ticket.record.push(line);
        }
        self.desks.save();
    }

    fn tidy_up(&mut self, ctx: &Ctx) -> Vec<Act> {
        let Some(desk) = self.desk(ctx.server) else { return Vec::new() };
        let gone: Vec<Ticket> = desk.open.iter().filter(|t| ctx.state.server.channel(t.channel).is_none() && t.opened < ctx.now - chrono::Duration::minutes(5)).cloned().collect();
        if gone.is_empty() {
            return Vec::new();
        }
        self.desks.change().of(ctx.server).open.retain(|t| !gone.contains(t));
        self.desks.save();
        gone.iter().filter(|t| ctx.state.server.roles.iter().any(|r| r.id == t.role)).map(|t| Act::DeleteRole { role: t.role }).collect()
    }
}

impl Handler for MissionControl {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands { commands: commands() }],
            BotEvent::MessageCreate(message) => {
                self.noted(ctx, message);
                Vec::new()
            }
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            BotEvent::Tick => self.tidy_up(ctx),
            _ => Vec::new(),
        }
    }

    fn forget(&mut self, server: ServerId) {
        self.desks.forget(server);
    }
}

pub fn commands() -> Vec<BotCommand> {
    vec![
        command("ticket", "Open a private ticket with the support team", vec![option("topic", "What it's about", OptionKind::String, false)]),
        command("claim", "Take on this ticket", vec![]),
        command("ticket-add", "Let another member see this ticket", vec![option("member", "Who to add", OptionKind::User, true)]),
        command("close", "Close this ticket", vec![option("reason", "Why it's closed", OptionKind::String, false)]),
        command("tickets", "List open tickets", vec![]),
        command(
            "ticket-setup",
            "Choose who answers tickets and where they go",
            vec![
                option("support", "The role whose members answer tickets", OptionKind::String, true),
                option("category", "A category for ticket channels", OptionKind::Channel, false),
                option("log", "Where closed tickets are saved", OptionKind::Channel, false),
            ],
        ),
    ]
}
