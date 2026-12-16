use chrono::Utc;
use commy_bot::bridge::{self, Bridge, Tap};
use commy_bot::storage::DataDir;
use commy_bot::webhook::{Webhook, Webhooks};
use commy_bot::{Act, ActError, BotEvent, BotStore, Ctx, Outgoing, Policy};
use commy_core::command::{BotCommand, CommandOption, CommandUse, OptionKind};
use commy_core::test_support::{identity_for, post, signed};
use commy_core::{Message, Permissions, ServerEvent, SignedEvent, UserId};
use commy_net::WirePayload;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedReceiver;

mod common;
use common::World;

fn pong(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::MessageCreate(m) if m.content == "!ping" && !ctx.is_late(m) => {
            vec![Act::Send { channel: m.channel, content: format!("pong, {}", ctx.name_of(m.author)), reply_to: Some(m.id) }]
        }
        BotEvent::MemberJoin(user) => {
            let general = ctx.state.server.channels[0].id;
            vec![Act::Send { channel: general, content: format!("welcome {}", ctx.name_of(*user)), reply_to: None }]
        }
        _ => Vec::new(),
    }
}

fn sent(out: &[WirePayload]) -> Vec<commy_core::Message> {
    out.iter()
        .filter_map(|p| match p {
            WirePayload::Event(ServerEvent::MessageCreate { message }) => Some(message.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_handler_answers_commands_and_greets_newcomers() {
    let mut world = World::joined_with(Policy::default(), |bot| bot.with(pong));
    let ping = post(&world.owner_state, world.channel, world.member, "!ping");
    let out = world.posted(ping.clone());
    let replies = sent(&out);
    assert_eq!(replies.len(), 1);
    assert_eq!((replies[0].content.as_str(), replies[0].reply_to), ("pong, member", Some(ping.id)));
    world.deliver(out);
    assert!(world.owner_state.has_message(replies[0].id), "members accept the bot's signed reply");

    let sid = world.sid();
    let state = world.bot.replica(sid).unwrap().state.as_ref().unwrap();
    let later = Ctx { server: sid, state, me: world.bot_id, now: Utc::now() + chrono::Duration::minutes(10) };
    assert!(later.is_late(&ping) && pong(&later, &BotEvent::MessageCreate(ping.clone())).is_empty(), "no answers to stale commands");

    let newcomer = commy_core::test_support::keyed_profile("newcomer");
    let out = world.by(newcomer.id, ServerEvent::MemberJoin { server: sid, profile: newcomer.clone() });
    assert_eq!(sent(&out).iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), vec!["welcome newcomer"]);
}

fn clock(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Tick => {
            let general = ctx.state.server.channels[0].id;
            vec![Act::Send { channel: general, content: format!("tick {}", ctx.now.timestamp()), reply_to: None }]
        }
        _ => Vec::new(),
    }
}

#[test]
fn handlers_get_a_tick_for_each_server_they_are_in() {
    let mut world = World::joined_with(Policy::default(), |bot| bot.with(clock));
    let sid = world.sid();
    let now = Utc::now();
    let out = world.bot.tick(&[sid], now);
    assert_eq!(out.len(), 1);
    assert!(out.iter().all(|(server, _)| *server == sid));
    let payloads: Vec<_> = out.into_iter().map(|(_, p)| p).collect();
    assert_eq!(sent(&payloads)[0].content, format!("tick {}", now.timestamp()));
    assert!(world.bot.tick(&[commy_core::ServerId::new()], now).is_empty(), "no tick for servers the bot is not in");
}

#[derive(Default)]
struct Board {
    id: Option<commy_core::MessageId>,
}

impl commy_bot::Handler for Board {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        if *event != BotEvent::Tick || self.id.is_some() {
            return Vec::new();
        }
        let id = *self.id.insert(ctx.message_id());
        vec![Act::Post { id, channel: ctx.state.server.channels[0].id, content: "board".into() }]
    }

    fn keeps(&self, _server: commy_core::ServerId) -> Vec<commy_core::MessageId> {
        self.id.into_iter().collect()
    }
}

#[test]
fn handlers_post_with_their_own_ids_and_keep_those_messages() {
    let mut world = World::joined_with(Policy::default(), |bot| bot.with(Board::default()).with(pong));
    let sid = world.sid();
    let foreign = Act::Post { id: commy_core::MessageId::for_author(world.member), channel: world.channel, content: "x".into() };
    assert_eq!(world.bot.perform(sid, foreign, Utc::now()).unwrap_err(), ActError::ForeignId);
    let now = Utc::now();
    let out: Vec<_> = world.bot.tick(&[sid], now).into_iter().map(|(_, p)| p).collect();
    let board = sent(&out);
    assert_eq!(board.len(), 1);
    let id = board[0].id;
    let ping = post(&world.owner_state, world.channel, world.member, "!ping");
    let reply = sent(&world.posted(ping))[0].id;
    let kept = |world: &World, id| world.bot.replica(sid).unwrap().state.as_ref().unwrap().has_message(id);
    assert!(kept(&world, id) && kept(&world, reply));
    world.bot.tidy(now + chrono::Duration::hours(commy_bot::KEEP_HOURS + 1));
    assert!(kept(&world, id), "a message a handler keeps outlasts the bot's day of messages");
    assert!(!kept(&world, reply));
    let again = world.bot.perform(sid, Act::Post { id, channel: world.channel, content: "again".into() }, now);
    assert_eq!(again.unwrap_err(), ActError::Duplicate);
}

#[test]
fn a_bot_can_leave_and_then_forgets_the_server() {
    let mut world = World::joined_with(Policy::default(), |bot| bot);
    let sid = world.sid();
    assert!(world.bot.take_left().is_empty());
    let clock_behind_the_join = Utc::now() - chrono::Duration::seconds(1);
    let out = world.bot.perform(sid, Act::Leave, clock_behind_the_join).unwrap();
    world.deliver(vec![out]);
    assert!(!world.owner_state.server.is_current_member(world.bot_id), "members accept the bot leaving");
    assert_eq!(world.bot.take_left(), vec![sid]);
    assert!(world.bot.replica(sid).is_none());
    assert!(world.bot.take_left().is_empty());
}

#[test]
fn a_kick_signed_the_moment_the_bot_restarts_still_removes_it() {
    let mut world = World::joined_with(Policy::default(), |bot| bot);
    let sid = world.sid();
    let at = Utc::now().timestamp_millis() + 1_000;
    let kick = ServerEvent::MemberLeave { server: sid, user: world.bot_id };
    let kick = SignedEvent::sign(sid, world.owner, at, kick, &identity_for(world.owner));
    let restart = world.bot.announcements(sid, at);
    world.deliver(restart);
    world.owner_state.apply_signed(&kick).unwrap();
    assert!(!world.owner_state.server.is_current_member(world.bot_id), "members accept the kick");
    world.bot.on_event(sid, kick.event, Some(kick.action), Instant::now(), Utc::now());
    assert_eq!(world.bot.take_left(), vec![sid], "the bot accepts the kick too");
}

#[test]
fn a_bot_that_is_removed_forgets_the_server() {
    let mut world = World::joined_with(Policy::default(), |bot| bot);
    let sid = world.sid();
    world.clock = Utc::now().timestamp_millis() + 1_000;
    world.by_owner(ServerEvent::MemberLeave { server: sid, user: world.member });
    assert!(world.bot.take_left().is_empty(), "someone else leaving changes nothing for the bot");
    world.by_owner(ServerEvent::MemberLeave { server: sid, user: world.bot_id });
    assert!(!world.owner_state.server.is_current_member(world.bot_id));
    assert_eq!(world.bot.take_left(), vec![sid], "a removed bot keeps no copy of the server");
    assert!(world.bot.replica(sid).is_none());
}

#[test]
fn a_limited_bot_takes_in_and_keeps_nothing_from_channels_outside_its_limit() {
    let mut world = World::joined_with(Policy::default(), |bot| bot.with(pong));
    let sid = world.sid();
    world.clock = Utc::now().timestamp_millis() + 1_000;
    let side = commy_core::Channel::new("side", commy_core::ChannelKind::Text, 5);
    let side_id = side.id;
    world.by_owner(ServerEvent::ChannelCreate { server: sid, channel: side });
    let before = post(&world.owner_state, side_id, world.member, "said before the limit");
    world.posted(before.clone());
    assert!(world.bot.replica(sid).unwrap().has(before.id));

    let scope = commy_core::bot_scope::BotScope { channels: vec![world.channel], role: None };
    world.by_owner(ServerEvent::BotScopeSet { server: sid, bot: world.bot_id, scope: Some(scope) });
    let outside = post(&world.owner_state, side_id, world.member, "!ping");
    assert!(world.posted(outside.clone()).is_empty(), "nothing outside its limit reaches the bot");
    assert!(!world.bot.replica(sid).unwrap().has(outside.id));
    let missed = post(&world.owner_state, side_id, world.member, "said while it was away");
    let (report, _) = world.bot.on_caught_up(sid, vec![missed.clone()], Vec::new(), Instant::now(), Utc::now());
    assert!(report.applied.is_empty() && !world.bot.replica(sid).unwrap().has(missed.id));

    let kept = world.bot.replica(sid).unwrap().copy_to_keep(world.bot_id).unwrap();
    assert!(kept.messages.iter().all(|(channel, _)| *channel != side_id), "what it read before the limit is not kept either");
    assert!(kept.messages.iter().any(|(channel, _)| *channel == world.channel));

    let inside = post(&world.owner_state, world.channel, world.member, "!ping");
    assert_eq!(sent(&world.posted(inside)).len(), 1, "inside its limit it works as before");
}

struct Notebook(Arc<Mutex<Vec<commy_core::ServerId>>>);

impl commy_bot::Handler for Notebook {
    fn handle(&mut self, _: &Ctx, _: &BotEvent) -> Vec<Act> {
        Vec::new()
    }

    fn forget(&mut self, server: commy_core::ServerId) {
        self.0.lock().unwrap().push(server);
    }
}

#[test]
fn handlers_are_told_to_forget_a_server_the_bot_is_no_longer_in() {
    let forgotten = Arc::new(Mutex::new(Vec::new()));
    let notebook = Notebook(forgotten.clone());
    let mut world = World::joined_with(Policy::default(), |bot| bot.with(notebook));
    let sid = world.sid();
    world.clock = Utc::now().timestamp_millis() + 1_000;
    world.by_owner(ServerEvent::MemberLeave { server: sid, user: world.member });
    world.bot.take_left();
    assert!(forgotten.lock().unwrap().is_empty());
    world.by_owner(ServerEvent::MemberLeave { server: sid, user: world.bot_id });
    assert_eq!(world.bot.take_left(), vec![sid]);
    assert_eq!(*forgotten.lock().unwrap(), vec![sid]);
}

fn dice() -> Vec<BotCommand> {
    vec![
        BotCommand {
            name: "roll".into(),
            description: "Roll some dice".into(),
            options: vec![CommandOption { name: "sides".into(), description: "How many sides".into(), required: false, kind: OptionKind::Integer }],
        },
        BotCommand {
            name: "poke".into(),
            description: "Poke a member".into(),
            options: vec![CommandOption { name: "who".into(), description: "The member".into(), required: true, kind: OptionKind::User }],
        },
    ]
}

fn dice_bot(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands { commands: dice() }],
        BotEvent::CommandInvoked(used) if used.command == "roll" => {
            let sides = used.option("sides").and_then(|s| s.parse::<u32>().ok()).unwrap_or(6);
            vec![used.reply(format!("{} rolled a {sides}-sided die", ctx.name_of(used.message.author)))]
        }
        BotEvent::CommandInvoked(used) => vec![used.reply(format!("poked {}", used.option("who").unwrap_or("nobody")))],
        _ => Vec::new(),
    }
}

fn used(world: &World, author: UserId, text: &str, marker: CommandUse) -> Message {
    let mut message = Message::new(world.channel, author, text);
    message.attachments.push(marker.into_attachment());
    signed(&world.owner_state, message)
}

#[test]
fn slash_commands_are_registered_on_ready_and_invocations_reach_handlers() {
    let mut world = World::joined_with(Policy::default(), |bot| bot.with(dice_bot));
    let sid = world.sid();
    assert_eq!(world.owner_state.commands_of(world.bot_id), dice().as_slice(), "members learn the list from the signed event");
    assert_eq!(world.bot.commands(sid), dice().as_slice());
    let hello = world.bot.announcements(sid, Utc::now().timestamp_millis());
    assert!(
        hello.iter().any(|p| matches!(p, WirePayload::Signed(s) if matches!(&s.event, ServerEvent::BotCommandsSet { commands, .. } if *commands == dice()))),
        "the list rides along whenever the bot says hello, so newcomers get it"
    );

    let roll = used(&world, world.member, "/roll 20", CommandUse::new(world.bot_id, "roll").with("sides", "20"));
    let out = world.posted(roll.clone());
    let replies = sent(&out);
    assert_eq!(replies.len(), 1);
    assert_eq!((replies[0].content.as_str(), replies[0].reply_to), ("member rolled a 20-sided die", Some(roll.id)));
    world.deliver(out);

    let bare = used(&world, world.member, "/roll", CommandUse::new(world.bot_id, "roll"));
    assert_eq!(sent(&world.posted(bare)).iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), vec!["member rolled a 6-sided die"]);

    let wrong_type = used(&world, world.member, "/roll d20", CommandUse::new(world.bot_id, "roll").with("sides", "d20"));
    assert!(sent(&world.posted(wrong_type)).is_empty(), "options that do not fit the command are not invocations");
    let missing = used(&world, world.member, "/poke", CommandUse::new(world.bot_id, "poke"));
    assert!(sent(&world.posted(missing)).is_empty(), "a required option is needed");
    let unknown = used(&world, world.member, "/dance", CommandUse::new(world.bot_id, "dance"));
    assert!(sent(&world.posted(unknown)).is_empty());
    let other_bot = used(&world, world.member, "/roll", CommandUse::new(UserId::new(), "roll"));
    assert!(sent(&world.posted(other_bot)).is_empty(), "commands of other bots are left alone");
    let plain = post(&world.owner_state, world.channel, world.member, "/roll 20");
    assert!(sent(&world.posted(plain)).is_empty(), "plain text is not an invocation without the marker");

    let poke = used(&world, world.member, "/poke @owner", CommandUse::new(world.bot_id, "poke").with("who", world.owner.to_string()));
    assert_eq!(sent(&world.posted(poke)).iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), vec![format!("poked {}", world.owner)]);

    let mut bad = dice();
    bad[0].name = "Roll".into();
    assert_eq!(world.bot.register_commands(sid, bad, Utc::now()), Err(ActError::BadCommands));
    let cleared = world.bot.register_commands(sid, Vec::new(), Utc::now()).unwrap();
    world.deliver(vec![cleared]);
    assert!(world.owner_state.commands_of(world.bot_id).is_empty());
    assert!(world.bot.commands(sid).is_empty());
}

#[test]
fn only_the_bot_itself_sets_its_commands() {
    let mut world = World::joined(Policy::default());
    let sid = world.sid();
    let by = world.member;
    let forged = commy_core::SignedEvent::sign(
        sid,
        by,
        Utc::now().timestamp_millis(),
        ServerEvent::BotCommandsSet { server: sid, bot: world.bot_id, commands: dice(), by },
        &commy_core::test_support::identity_for(by),
    );
    assert_eq!(world.owner_state.apply_signed(&forged), Err(commy_core::StoreError::NotAllowed));
    world.bot.on_event(sid, forged.event.clone(), Some(forged.action), Instant::now(), Utc::now());
    assert!(world.bot.replica(sid).unwrap().state.as_ref().unwrap().commands_of(world.bot_id).is_empty());
}

#[test]
fn reactions_and_departures_reach_handlers() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let mut world = World::joined_with(Policy::default(), move |bot| {
        bot.with(move |_: &Ctx, event: &BotEvent| {
            log.lock().unwrap().push(event.clone());
            Vec::new()
        })
    });
    let hello = post(&world.owner_state, world.channel, world.member, "hello");
    world.posted(hello.clone());
    let sid = world.sid();
    let react = |active| ServerEvent::ReactionSet { channel: world.channel, message: hello.id, emoji: "👍".into(), user: world.member, active };
    let (on, off) = (react(true), react(false));
    world.by(world.member, on);
    world.by(world.member, off);
    let member = world.member;
    world.by(world.owner, ServerEvent::MemberLeave { server: sid, user: member });
    let seen = seen.lock().unwrap();
    let reactions: Vec<_> = seen.iter().filter(|e| matches!(e, BotEvent::ReactionAdd { .. } | BotEvent::ReactionRemove { .. })).collect();
    assert_eq!(reactions.len(), 2);
    assert!(matches!(reactions[0], BotEvent::ReactionAdd { emoji, user, .. } if emoji == "👍" && *user == member));
    assert!(matches!(reactions[1], BotEvent::ReactionRemove { .. }));
    assert_eq!(seen.last(), Some(&BotEvent::MemberLeave(member)));
    assert!(seen.iter().any(|e| matches!(e, BotEvent::MessageCreate(m) if m.id == hello.id)));
}

#[test]
fn actions_are_checked_against_the_bots_roles() {
    let mut world = World::joined(Policy::default());
    let sid = world.sid();
    let now = Utc::now();
    let theirs = post(&world.owner_state, world.channel, world.member, "hi");
    world.posted(theirs.clone());

    let remove = world.bot.perform(sid, Act::Remove { message: theirs.id }, now);
    assert_eq!(remove, Err(ActError::Missing("Manage Messages")));
    assert_eq!(world.bot.perform(sid, Act::Ban { user: world.member }, now), Err(ActError::Missing("Ban Members")));
    assert_eq!(world.bot.perform(sid, Act::Kick { user: world.owner }, now), Err(ActError::Owner));
    assert_eq!(world.bot.perform(sid, Act::Kick { user: world.bot_id }, now), Err(ActError::Itself));
    assert_eq!(world.bot.perform(sid, Act::Edit { message: theirs.id, content: "x".into() }, now), Err(ActError::NotOwn));
    assert_eq!(world.bot.perform(sid, Act::Send { channel: world.channel, content: "  ".into(), reply_to: None }, now), Err(ActError::Empty));
    let nowhere = commy_core::ChannelId::new();
    assert_eq!(world.bot.perform(sid, Act::Send { channel: nowhere, content: "hi".into(), reply_to: None }, now), Err(ActError::UnknownChannel));
    assert_eq!(world.bot.perform(sid, Act::React { message: theirs.id, emoji: "nope".into(), active: true }, now), Err(ActError::BadEmoji));

    let react = world.bot.perform(sid, Act::React { message: theirs.id, emoji: "🎉".into(), active: true }, now).unwrap();
    let own = world.bot.perform(sid, Act::Send { channel: world.channel, content: "first".into(), reply_to: None }, now).unwrap();
    let own_id = sent(std::slice::from_ref(&own))[0].id;
    let edit = world.bot.perform(sid, Act::Edit { message: own_id, content: "second".into() }, now).unwrap();
    world.deliver(vec![react, own, edit]);
    assert_eq!(world.owner_state.message(own_id).unwrap().content, "second");
    assert!(world.owner_state.message(theirs.id).unwrap().reactions.iter().any(|r| r.emoji == "🎉" && r.users.contains(&world.bot_id)));

    world.promote(Permissions::MANAGE_MESSAGES | Permissions::KICK_MEMBERS | Permissions::MANAGE_ROLES | Permissions::SEND_MESSAGES);
    let own_role = world.owner_state.server.roles.iter().find(|r| r.name == "bots").unwrap().id;
    assert_eq!(world.bot.perform(sid, Act::AddRole { user: world.member, role: own_role }, Utc::now()), Err(ActError::Missing("Manage Roles")), "a bot can't hand out its own top role");
    let helpers = commy_core::Role {
        id: commy_core::RoleId::new(),
        name: "helpers".into(),
        color: None,
        permissions: Permissions::SEND_MESSAGES,
        position: 1,
        hoist: false,
        self_assignable: false,
        mentionable: false,
        tag: None,
        banner: None,
    };
    let role = helpers.id;
    let raised = commy_core::Role { position: 5, ..world.owner_state.server.roles.iter().find(|r| r.id == own_role).unwrap().clone() };
    world.by_owner(ServerEvent::RoleUpdate { server: sid, role: raised });
    world.by_owner(ServerEvent::RoleCreate { server: sid, role: helpers });
    let give = world.bot.perform(sid, Act::AddRole { user: world.member, role }, Utc::now()).unwrap();
    let removed = world.bot.perform(sid, Act::Remove { message: theirs.id }, Utc::now()).unwrap();
    let kick = world.bot.perform(sid, Act::Kick { user: world.member }, Utc::now()).unwrap();
    world.deliver(vec![give, removed, kick]);
    assert!(!world.owner_state.has_message(theirs.id));
    assert!(!world.owner_state.server.is_current_member(world.member));
}

#[test]
fn bots_time_out_ban_for_a_while_and_unban() {
    let mut world = World::joined(Policy::default());
    let sid = world.sid();
    let now = Utc::now();
    let soon = now + chrono::Duration::minutes(10);
    let member = world.member;
    assert_eq!(world.bot.perform(sid, Act::Timeout { user: member, until: Some(soon) }, now), Err(ActError::Missing("Time Out Members")));
    assert_eq!(world.bot.perform(sid, Act::BanFor { user: member, until: soon }, now), Err(ActError::Missing("Ban Members")));

    world.promote(Permissions::BAN_MEMBERS | Permissions::TIME_OUT_MEMBERS | Permissions::SEND_MESSAGES);
    let past = now - chrono::Duration::minutes(1);
    assert_eq!(world.bot.perform(sid, Act::Timeout { user: member, until: Some(past) }, now), Err(ActError::EndsInPast));
    assert_eq!(world.bot.perform(sid, Act::Timeout { user: world.owner, until: Some(soon) }, now), Err(ActError::Owner));
    assert_eq!(world.bot.perform(sid, Act::Unban { user: member }, now), Err(ActError::NotBanned));

    let quiet = world.bot.perform(sid, Act::Timeout { user: member, until: Some(soon) }, now).unwrap();
    world.deliver(vec![quiet]);
    assert!(world.owner_state.server.is_timed_out(member, Utc::now()), "members accept the bot's timeout");
    let lifted_at = now + chrono::Duration::seconds(1);
    let lifted = world.bot.perform(sid, Act::Timeout { user: member, until: None }, lifted_at).unwrap();
    world.deliver(vec![lifted]);
    assert!(!world.owner_state.server.is_timed_out(member, lifted_at));

    let banned_at = lifted_at + chrono::Duration::seconds(1);
    let hour = banned_at + chrono::Duration::hours(1);
    let ban = world.bot.perform(sid, Act::BanFor { user: member, until: hour }, banned_at).unwrap();
    world.deliver(vec![ban]);
    assert!(world.owner_state.server.is_banned(member));
    assert_eq!(world.owner_state.server.ban_until(member), Some(hour.timestamp_millis()));

    let unbanned_at = banned_at + chrono::Duration::seconds(1);
    let unban = world.bot.perform(sid, Act::Unban { user: member }, unbanned_at).unwrap();
    world.deliver(vec![unban]);
    assert!(!world.owner_state.server.is_banned(member));
    assert_eq!(world.bot.perform(sid, Act::Unban { user: member }, unbanned_at), Err(ActError::NotBanned));
}

#[test]
fn auto_moderation_applies_to_what_the_bot_sends() {
    let mut world = World::joined(Policy::default());
    world.block("gold");
    let sid = world.sid();
    let held = world.bot.perform(sid, Act::Send { channel: world.channel, content: "buy gold".into(), reply_to: None }, Utc::now());
    assert_eq!(held, Err(ActError::Held("blocked word".into())));
}

fn drain(outgoing: &mut UnboundedReceiver<Outgoing>) -> Vec<WirePayload> {
    let mut sent = Vec::new();
    while let Ok(item) = outgoing.try_recv() {
        if let Outgoing::Send(_, payload) = item {
            sent.push(*payload);
        }
    }
    sent
}

async fn next(reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> Value {
    let mut line = String::new();
    tokio::time::timeout(std::time::Duration::from_secs(5), reader.read_line(&mut line)).await.unwrap().unwrap();
    serde_json::from_str(&line).unwrap()
}

async fn write(stream: &mut tokio::net::tcp::OwnedWriteHalf, value: Value) {
    stream.write_all(format!("{value}\n").as_bytes()).await.unwrap();
}

#[tokio::test]
async fn bridge_clients_need_the_token_then_get_events_and_act() {
    let (taps, _) = tokio::sync::broadcast::channel(16);
    let tap = taps.clone();
    let world = World::joined_with(Policy::default(), move |bot| bot.with(Tap::new(tap)));
    let World { bot, member, channel, owner_state, bot_id, .. } = world;
    let sid = owner_state.server.id;
    let (out, mut outgoing) = tokio::sync::mpsc::unbounded_channel();
    let store = Arc::new(BotStore::new(Arc::new(Mutex::new(bot)), out));
    let listener = TcpListener::bind(bridge::loopback(0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(bridge::listen(listener, Arc::new(Bridge::new(store.clone(), "secret".into(), taps))));

    let (read, mut send) = TcpStream::connect(bridge::loopback(port)).await.unwrap().into_split();
    let mut read = BufReader::new(read);
    write(&mut send, json!({"op": "hello", "token": "guess"})).await;
    assert_eq!(next(&mut read).await["type"], "denied");

    let (read, mut send) = TcpStream::connect(bridge::loopback(port)).await.unwrap().into_split();
    let mut read = BufReader::new(read);
    write(&mut send, json!({"op": "hello", "token": "secret"})).await;
    let hello = next(&mut read).await;
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["me"]["id"], bot_id.to_string());
    let server = &hello["servers"][0];
    assert_eq!((server["id"].as_str(), server["ready"].as_bool()), (Some(sid.to_string().as_str()), Some(true)));
    assert!(server["members"].as_array().unwrap().iter().any(|m| m["id"] == member.to_string() && m["bot"] == false));

    let message = post(&owner_state, channel, member, &format!("hey <@{bot_id}> @Tidy"));
    let delivered = store.bot().on_event(sid, ServerEvent::MessageCreate { message: message.clone() }, None, Instant::now(), Utc::now());
    assert!(delivered.is_empty());
    let event = next(&mut read).await;
    assert_eq!(event["type"], "message_create");
    assert_eq!(event["message"]["author"]["name"], "member");
    assert_eq!(event["message"]["mentions"], json!([bot_id.to_string()]));
    assert_eq!(event["message"]["late"], false);

    let channel_name = owner_state.server.channel(channel).unwrap().name.clone();
    write(&mut send, json!({
        "op": "send", "nonce": 7, "server": owner_state.server.name, "channel": format!("#{channel_name}"),
        "content": format!("hi <@{member}>"), "embeds": [{"title": "Status", "fields": [{"name": "Build", "value": "green"}]}],
        "reply_to": message.id.to_string(),
    })).await;
    let result = next(&mut read).await;
    assert_eq!((result["type"].as_str(), result["nonce"].as_i64(), result["ok"].as_bool()), (Some("result"), Some(7), Some(true)));
    assert_eq!(result["message"]["content"], "hi @member\n\nStatus\nBuild: green");
    let sent = drain(&mut outgoing);
    assert_eq!(sent.len(), 1);

    write(&mut send, json!({"op": "ban", "nonce": "b", "server": sid.to_string(), "user": member.to_string()})).await;
    let result = next(&mut read).await;
    assert_eq!((result["nonce"].as_str(), result["ok"].as_bool()), (Some("b"), Some(false)));
    assert_eq!(result["error"], "the bot needs a role with Ban Members");
    write(&mut send, json!({"op": "fly", "nonce": 3})).await;
    let result = next(&mut read).await;
    assert_eq!((result["nonce"].as_i64(), result["ok"].as_bool()), (Some(3), Some(false)));
    assert!(drain(&mut outgoing).is_empty());
}

#[tokio::test]
async fn webhooks_post_into_their_channel_until_removed() {
    let world = World::joined(Policy::default());
    let World { bot, channel, owner_state, .. } = world;
    let sid = owner_state.server.id;
    let dir = std::env::temp_dir().join(format!("commy-bot-hooks-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let hook = data.add_webhook(Webhook::new("Builds\u{7}", sid, channel)).unwrap();
    assert_eq!(hook.name, "Builds");
    let url = std::fs::read_to_string(data.webhook_url_file(&hook.id)).unwrap();
    assert!(url.trim().ends_with(&hook.path()));
    let (out, mut outgoing) = tokio::sync::mpsc::unbounded_channel();
    let store = Arc::new(BotStore::new(Arc::new(Mutex::new(bot)), out));
    let hooks = Arc::new(Webhooks::new(store.clone(), DataDir::new(&dir)));

    let body = json!({"content": "deploy done", "embeds": [{"title": "v1.2", "url": "https://example.com/r"}]}).to_string();
    assert_eq!(hooks.post(&hook.id, "wrong", body.as_bytes()).0.as_u16(), 404);
    assert_eq!(hooks.post(&hook.id, &hook.secret, b"not json").0.as_u16(), 400);
    assert_eq!(hooks.post(&hook.id, &hook.secret, br#"{"content": " "}"#).0.as_u16(), 422);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(commy_bot::webhook::listen(listener, hooks.clone()));
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!(
        "POST {} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        hook.path(),
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 204"), "{response}");
    let posted = sent(&drain(&mut outgoing));
    assert_eq!(posted.len(), 1);
    assert_eq!((posted[0].channel, posted[0].content.as_str()), (channel, "deploy done\n\nv1.2\nhttps://example.com/r"));

    for _ in 2..commy_bot::webhook::PER_MINUTE {
        assert_eq!(hooks.post(&hook.id, &hook.secret, body.as_bytes()).0.as_u16(), 204);
    }
    assert_eq!(hooks.post(&hook.id, &hook.secret, body.as_bytes()).0.as_u16(), 429, "refused posts count too");

    assert!(data.remove_webhook(&hook.id).unwrap());
    assert!(!data.webhook_url_file(&hook.id).exists());
    assert_eq!(hooks.post(&hook.id, &hook.secret, body.as_bytes()).0.as_u16(), 404);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_bridge_token_is_kept_until_reset() {
    let dir = std::env::temp_dir().join(format!("commy-bot-token-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let token = data.bridge_token(false).unwrap();
    assert_eq!(token.len(), 64);
    assert_eq!(data.bridge_token(false).unwrap(), token);
    assert_ne!(data.bridge_token(true).unwrap(), token);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bot_makes_a_private_channel_keeps_its_key_and_cleans_up() {
    use commy_core::channel_key::{self, Keyring};
    use commy_core::test_support::identity_for;
    use commy_core::{ChannelId, Role, RoleId};
    let mut world = World::joined_with(Policy::default(), |bot| bot);
    let sid = world.sid();
    let staff = Role {
        id: RoleId::new(),
        name: "crew".into(),
        color: None,
        permissions: Permissions::MANAGE_ROLES | Permissions::MANAGE_CHANNELS,
        position: 5,
        hoist: false,
        self_assignable: false,
        mentionable: false,
        tag: None,
        banner: None,
    };
    let staff_id = staff.id;
    world.by_owner(ServerEvent::RoleCreate { server: sid, role: staff });
    world.by_owner(ServerEvent::RoleAssign { server: sid, user: world.bot_id, role: staff_id });

    let now = Utc::now();
    let ticket = RoleId::new();
    let room = ChannelId::new();
    let act = |world: &mut World, act: Act| {
        let out = world.bot.perform(sid, act, now).unwrap();
        let tended = world.bot.tend_channel_keys(sid, now);
        world.deliver(std::iter::once(out).chain(tended).collect());
    };
    act(&mut world, Act::CreateRole { id: ticket, name: "ticket-1".into() });
    act(&mut world, Act::CreateChannel { id: room, name: "ticket-1".into(), parent: None, view: vec![ticket, staff_id] });
    assert!(world.owner_state.server.channel(room).unwrap().is_private());
    assert!(world.owner_state.channel_keys(room).is_some_and(|k| k.newest().is_some()), "the bot keys the channel it made");
    let member = world.member;
    act(&mut world, Act::AddRole { user: member, role: ticket });
    let member_ring = Keyring::unlock(&world.owner_state, room, world.member, &identity_for(world.member));
    assert!(member_ring.sending_key(&world.owner_state, room).is_some(), "the person with the ticket gets the key");

    let sent = world.bot.perform(sid, Act::Send { channel: room, content: "How can we help?".into(), reply_to: None }, now).unwrap();
    world.deliver(vec![sent]);
    let stored = world.owner_state.messages(room).last().unwrap().clone();
    assert!(channel_key::is_sealed(&stored.content));
    assert_eq!(channel_key::read_message(sid, &stored, &member_ring).unwrap().content, "How can we help?");

    act(&mut world, Act::DeleteChannel { channel: room });
    act(&mut world, Act::DeleteRole { role: ticket });
    assert!(world.owner_state.server.channel(room).is_none());
    assert!(!world.owner_state.server.roles.iter().any(|r| r.id == ticket));
    assert_eq!(world.bot.perform(sid, Act::DeleteRole { role: staff_id }, now).unwrap_err(), ActError::RoleAbove);
    assert_eq!(world.bot.perform(sid, Act::CreateRole { id: RoleId::new(), name: "  ".into() }, now).unwrap_err(), ActError::BadName);
}

fn speaker(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::MessageCreate(m) if m.content.starts_with("vega: ") && m.author != ctx.me => vec![
            Act::KeepPicture { blob: "f".repeat(64), provider: Some("writer-node".into()), size: 900 },
            Act::SendAs {
                id: ctx.message_id(),
                channel: m.channel,
                content: m.content["vega: ".len()..].into(),
                reply_to: None,
                persona: commy_core::Persona::new("Vega", Some(m.author)).unwrap(),
                picture: Some(commy_core::PersonaPicture { blob: "f".repeat(64), size_bytes: 900, provider: Some("writer-node".into()) }),
            },
        ],
        BotEvent::MessageCreate(m) if m.content == "forget" => vec![Act::ForgetPicture { blob: "f".repeat(64) }],
        _ => Vec::new(),
    }
}

#[test]
fn a_bot_speaks_as_a_character_and_keeps_its_picture() {
    let mut world = World::joined_with(Policy::default(), |bot| bot.with(speaker));
    world.bot.set_node("bot-node".into());
    let sid = world.sid();
    let everyone = world.owner_state.server.roles.iter().find(|r| r.position == commy_core::server::EVERYONE_ROLE_POSITION).unwrap().clone();
    let mut no_files = everyone.clone();
    no_files.permissions.remove(Permissions::ATTACH_FILES);
    world.by_owner(ServerEvent::RoleUpdate { server: sid, role: no_files });
    let said = post(&world.owner_state, world.channel, world.member, "vega: Hold the line!");
    let out = world.posted(said);
    let spoken = sent(&out);
    assert_eq!(spoken.len(), 1);
    let (persona, picture) = spoken[0].persona().unwrap();
    assert_eq!((spoken[0].content.as_str(), persona.name.as_str(), persona.by), ("Hold the line!", "Vega", Some(world.member)));
    assert!(picture.is_none(), "without Attach Files the character speaks without a picture");
    assert_eq!(world.bot.take_picture_jobs(), vec![commy_bot::PictureJob::Keep { blob: "f".repeat(64), provider: Some("writer-node".into()), size: 900 }]);
    world.deliver(out);
    assert!(world.owner_state.has_message(spoken[0].id));
    world.by_owner(ServerEvent::RoleUpdate { server: sid, role: everyone });

    let again = post(&world.owner_state, world.channel, world.member, "vega: Again!");
    let out = world.posted(again);
    let picture = sent(&out)[0].persona().unwrap().1.unwrap();
    assert_eq!((picture.blob, picture.provider), ("f".repeat(64), Some("bot-node".into())), "apps fetch the picture from the bot");
    world.deliver(out);
    assert_eq!(world.owner_state.messages(world.channel).last().unwrap().content, "Again!");
    world.bot.take_picture_jobs();
    let forget = post(&world.owner_state, world.channel, world.member, "forget");
    assert!(world.posted(forget).is_empty());
    assert_eq!(world.bot.take_picture_jobs(), vec![commy_bot::PictureJob::Forget { blob: "f".repeat(64) }]);
    let bad = Act::SendAs { id: commy_core::MessageId::for_author(world.bot_id), channel: world.channel, content: "hi".into(), reply_to: None, persona: commy_core::Persona { name: String::new(), by: None }, picture: None };
    assert_eq!(world.bot.perform(sid, bad, Utc::now()), Err(ActError::BadPersona));
}

#[test]
fn a_bot_keeps_pictures_in_its_folder() {
    let dir = std::env::temp_dir().join(format!("commy-bot-pictures-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let png = [&[0x89, b'P', b'N', b'G'][..], &[0u8; 60][..]].concat();
    let blob = commy_net::node::blob_hash(&png);
    assert!(!data.keeps_picture(&blob));
    data.keep_picture(&blob, &png).unwrap();
    assert!(data.keeps_picture(&blob));
    assert_eq!(data.kept_pictures(), vec![(blob.clone(), png.clone())]);
    assert!(data.keep_picture("../escape", &png).is_err());
    assert!(data.keep_picture(&blob, b"not a picture").is_err());
    assert!(data.forget_picture(&blob).unwrap());
    assert!(data.kept_pictures().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
