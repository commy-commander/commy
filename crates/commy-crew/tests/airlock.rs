use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::command::valid_commands;
use commy_core::server::{Channel, ChannelKind};
use commy_core::test_support::{fixture, join, post_at};
use commy_core::{ChannelId, Message, Permissions, Role, RoleId, ServerEvent, ServerState, UserId};
use commy_crew::airlock::{commands, MAX_CLEAN};
use commy_crew::Airlock;
use std::collections::BTreeMap;

struct Room {
    state: ServerState,
    channel: ChannelId,
    owner: UserId,
    bot: UserId,
    moderator: UserId,
    member: UserId,
    airlock: Airlock,
}

fn give(state: &mut ServerState, user: UserId, name: &str, permissions: Permissions, position: u32) {
    let server = state.server.id;
    let role = Role {
        id: RoleId::new(),
        name: name.into(),
        color: None,
        permissions,
        position,
        hoist: false,
        self_assignable: false,
        mentionable: false,
        tag: None,
        banner: None,
    };
    let id = role.id;
    state.apply(ServerEvent::RoleCreate { server, role }).unwrap();
    state.apply(ServerEvent::RoleAssign { server, user, role: id }).unwrap();
}

fn mod_powers() -> Permissions {
    Permissions::MANAGE_MESSAGES
        | Permissions::TIME_OUT_MEMBERS
        | Permissions::KICK_MEMBERS
        | Permissions::BAN_MEMBERS
        | Permissions::SEND_MESSAGES
}

impl Room {
    fn new() -> Self {
        let (mut state, channel, owner) = fixture();
        let bot = join(&mut state, "airlock");
        let moderator = join(&mut state, "mod");
        let member = join(&mut state, "loud");
        give(&mut state, bot, "bots", mod_powers(), 5);
        give(&mut state, moderator, "mods", mod_powers(), 4);
        Self { state, channel, owner, bot, moderator, member, airlock: Airlock::new(None).unwrap() }
    }

    fn bare() -> Self {
        let (mut state, channel, owner) = fixture();
        let bot = join(&mut state, "airlock");
        let moderator = join(&mut state, "mod");
        let member = join(&mut state, "loud");
        give(&mut state, moderator, "mods", mod_powers(), 4);
        Self { state, channel, owner, bot, moderator, member, airlock: Airlock::new(None).unwrap() }
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx { server: self.state.server.id, state: &self.state, me: self.bot, now: Utc::now() }
    }

    fn by(&mut self, author: UserId, command: &str, options: &[(&str, String)]) -> Vec<Act> {
        let message = post_at(&self.state, self.channel, author, &format!("/{command}"), Utc::now());
        self.state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
        let used = CommandInvoked {
            message,
            command: command.into(),
            options: options.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>(),
        };
        let ctx = Ctx { server: self.state.server.id, state: &self.state, me: self.bot, now: Utc::now() };
        self.airlock.handle(&ctx, &BotEvent::CommandInvoked(used))
    }
}

fn replies(acts: &[Act]) -> Vec<String> {
    acts.iter()
        .filter_map(|a| match a {
            Act::Send { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn it_registers_valid_commands_when_a_server_is_ready() {
    let room = Room::new();
    let ctx = room.ctx();
    let acts = Airlock::new(None).unwrap().handle(&ctx, &BotEvent::Ready);
    assert_eq!(acts, vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
    assert_eq!(commands().len(), 10);
}

#[test]
fn only_people_with_the_matching_permission_can_use_it() {
    let mut room = Room::new();
    let member = room.member;
    let target = room.moderator;
    let acts = room.by(member, "ban", &[("member", target.to_string())]);
    assert_eq!(replies(&acts), vec!["You need Ban Members to use /ban."]);
    assert_eq!(acts.len(), 1);

    let mut bare = Room::bare();
    let (moderator, member) = (bare.moderator, bare.member);
    let acts = bare.by(moderator, "ban", &[("member", member.to_string())]);
    assert_eq!(replies(&acts), vec!["Airlock needs a role with Ban Members for that."]);
}

#[test]
fn bans_for_a_while_keep_a_case_and_go_to_the_log() {
    let mut room = Room::new();
    let server = room.state.server.id;
    let log = Channel::new("mod-log", ChannelKind::Text, 1);
    let log_id = log.id;
    room.state.apply(ServerEvent::ChannelCreate { server, channel: log }).unwrap();
    let (owner, moderator, member) = (room.owner, room.moderator, room.member);

    let set = room.by(owner, "modlog", &[("channel", log_id.to_string())]);
    assert_eq!(replies(&set), vec!["Airlock will log cases in #mod-log."]);

    let before = Utc::now();
    let acts = room.by(moderator, "ban", &[("member", member.to_string()), ("hours", "2".into()), ("reason", "spam links".into())]);
    let Act::BanFor { user, until } = &acts[0] else { panic!("expected a timed ban, got {acts:?}") };
    assert_eq!(*user, member);
    assert!(*until >= before + Duration::hours(2) && *until <= Utc::now() + Duration::hours(2));
    let said = replies(&acts);
    assert!(said[0].starts_with("Banned loud until ") && said[0].ends_with("Case 1. Reason: spam links"), "{said:?}");
    assert!(said[1].starts_with("Case 1 · Ban · loud by mod · "));
    assert!(matches!(&acts[2], Act::Send { channel, .. } if *channel == log_id));

    let forever = room.by(moderator, "ban", &[("member", member.to_string())]);
    assert_eq!(forever[0], Act::Ban { user: member });
    let too_long = room.by(moderator, "ban", &[("member", member.to_string()), ("hours", "0".into())]);
    assert!(replies(&too_long)[0].starts_with("Hours go from 1"));

    let shown = room.by(moderator, "case", &[("number", "1".into())]);
    assert!(replies(&shown)[0].contains("spam links"));
    let listed = room.by(moderator, "cases", &[("member", member.to_string())]);
    assert!(replies(&listed)[0].starts_with("Latest cases for loud:\nCase 1 · Ban"));
    assert_eq!(room.airlock.book().latest_for(server, member, 10).len(), 2);

    commy_bot::Handler::forget(&mut room.airlock, server);
    assert!(room.airlock.book().server(server).is_none(), "forgetting a server drops its cases and its log channel");
}

#[test]
fn moderators_and_the_owner_are_protected() {
    let mut room = Room::new();
    let (owner, moderator, member) = (room.owner, room.moderator, room.member);
    let other_mod = join(&mut room.state, "other-mod");
    give(&mut room.state, other_mod, "mods-2", Permissions::BAN_MEMBERS | Permissions::MANAGE_MESSAGES, 3);

    assert_eq!(replies(&room.by(moderator, "kick", &[("member", owner.to_string())])), vec!["The server owner can't be moderated."]);
    assert_eq!(replies(&room.by(moderator, "warn", &[("member", moderator.to_string())])), vec!["That's you."]);
    assert_eq!(
        replies(&room.by(moderator, "ban", &[("member", other_mod.to_string())])),
        vec!["other-mod is a moderator; only the owner can do that."]
    );
    assert!(matches!(room.by(owner, "ban", &[("member", other_mod.to_string())])[0], Act::Ban { .. }));
    let warned = room.by(moderator, "warn", &[("member", member.to_string())]);
    assert_eq!(replies(&warned), vec!["Warned loud. Case 2."]);
}

#[test]
fn timeouts_check_their_length_and_can_end_early() {
    let mut room = Room::new();
    let (moderator, member) = (room.moderator, room.member);
    let wrong = room.by(moderator, "timeout", &[("member", member.to_string()), ("minutes", "99999".into())]);
    assert!(replies(&wrong)[0].starts_with("Minutes go from 1 to 40320"));
    let not_yet = room.by(moderator, "end-timeout", &[("member", member.to_string())]);
    assert_eq!(replies(&not_yet), vec!["loud is not timed out."]);

    let acts = room.by(moderator, "timeout", &[("member", member.to_string()), ("minutes", "10".into())]);
    let Act::Timeout { user, until: Some(until) } = acts[0] else { panic!("expected a timeout, got {acts:?}") };
    assert_eq!(user, member);
    let server = room.state.server.id;
    room.state
        .apply(ServerEvent::MemberTimeout { server, user: member, by: room.bot, at: Utc::now(), until: Some(until) })
        .unwrap();
    let ended = room.by(moderator, "end-timeout", &[("member", member.to_string())]);
    assert_eq!(ended[0], Act::Timeout { user: member, until: None });
}

#[test]
fn unban_finds_banned_people_by_name() {
    let mut room = Room::new();
    let (moderator, member) = (room.moderator, room.member);
    let nobody = room.by(moderator, "unban", &[("who", "loud".into())]);
    assert_eq!(replies(&nobody), vec!["Nobody banned goes by that name or id."]);
    let server = room.state.server.id;
    room.state.apply(ServerEvent::MemberBan { server, user: member }).unwrap();
    let acts = room.by(moderator, "unban", &[("who", "@loud".into())]);
    assert_eq!(acts[0], Act::Unban { user: member });
    assert_eq!(replies(&acts), vec!["Unbanned loud. Case 1."]);
}

#[test]
fn clean_removes_the_newest_messages_and_the_command() {
    let mut room = Room::new();
    let (moderator, member) = (room.moderator, room.member);
    let mut posted: Vec<Message> = Vec::new();
    for i in 0..4 {
        let at = Utc::now() - Duration::seconds(10 - i);
        let message = post_at(&room.state, room.channel, member, &format!("spam {i}"), at);
        room.state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
        posted.push(message);
    }
    let acts = room.by(moderator, "clean", &[("count", "2".into())]);
    let removed: Vec<_> = acts
        .iter()
        .filter_map(|a| match a {
            Act::Remove { message } => Some(*message),
            _ => None,
        })
        .collect();
    assert_eq!(removed.len(), 3);
    assert_eq!(&removed[..2], &[posted[3].id, posted[2].id]);
    assert_eq!(replies(&acts), vec!["Removed 2 messages."]);
    let over = room.by(moderator, "clean", &[("count", (MAX_CLEAN + 1).to_string())]);
    assert_eq!(replies(&over), vec![format!("Count goes from 1 to {MAX_CLEAN}.")]);
}

#[test]
fn stale_commands_from_catch_up_are_ignored() {
    let room = Room::new();
    let (moderator, member) = (room.moderator, room.member);
    let old = post_at(&room.state, room.channel, moderator, "/ban", Utc::now() - Duration::minutes(30));
    let used = CommandInvoked {
        message: old,
        command: "ban".into(),
        options: [("member".to_string(), member.to_string())].into_iter().collect(),
    };
    let ctx = room.ctx();
    let mut airlock = Airlock::new(None).unwrap();
    assert!(airlock.handle(&ctx, &BotEvent::CommandInvoked(used)).is_empty());
}
