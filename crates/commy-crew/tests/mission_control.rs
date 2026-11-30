mod common;

use chrono::Utc;
use commy_bot::{Act, BotEvent, CommandInvoked, Handler};
use commy_core::command::valid_commands;
use commy_core::server::{Channel, ChannelKind, Role};
use commy_core::test_support::post_at;
use commy_core::{ChannelId, Permissions, ServerEvent, UserId};
use commy_crew::mission_control::{commands, record_parts, ticket_name, DeskFile, MissionControl, RECORD_PARTS, RECORD_PART_CHARS};
use common::{replies, role, Room};
use std::collections::BTreeMap;

fn room() -> Room {
    Room::new("mission control", Permissions::MANAGE_CHANNELS | Permissions::MANAGE_ROLES, Permissions::MANAGE_SERVER)
}

fn command_in(room: &mut Room, desk: &mut MissionControl, channel: ChannelId, author: UserId, command: &str, options: &[(&str, String)]) -> Vec<Act> {
    let message = post_at(&room.state, channel, author, &format!("/{command}"), Utc::now());
    room.state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
    let used = CommandInvoked { message, command: command.into(), options: options.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>() };
    desk.handle(&room.ctx(), &BotEvent::CommandInvoked(used))
}

fn carry_out(room: &mut Room, acts: &[Act]) {
    let server = room.state.server.id;
    for act in acts {
        let event = match act.clone() {
            Act::CreateRole { id, name } => ServerEvent::RoleCreate {
                server,
                role: Role { id, name, color: None, permissions: Permissions::NONE, position: 1, hoist: false, self_assignable: false, mentionable: false, tag: None, banner: None },
            },
            Act::AddRole { user, role } => ServerEvent::RoleAssign { server, user, role },
            Act::CreateChannel { id, name, parent, view } => {
                let mut channel = Channel::new(name, ChannelKind::Text, 9);
                channel.id = id;
                channel.parent = parent;
                channel.view_roles = view;
                ServerEvent::ChannelCreate { server, channel }
            }
            Act::DeleteChannel { channel } => ServerEvent::ChannelDelete { server, channel },
            Act::DeleteRole { role } => ServerEvent::RoleDelete { server, role },
            _ => continue,
        };
        room.state.apply(event).unwrap();
    }
}

#[test]
fn it_registers_valid_commands() {
    let room = room();
    let mut desk = MissionControl::new(None).unwrap();
    assert_eq!(room.event(&mut desk, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
}

#[test]
fn a_ticket_is_a_private_channel_for_its_opener_and_the_support_team() {
    let mut room = room();
    let mut desk = MissionControl::new(None).unwrap();
    let (moderator, member, general) = (room.moderator, room.member, room.channel);
    let support = role(&mut room.state, "support", Permissions::NONE, 3);
    let helper = room.join("helper");
    room.state.apply(ServerEvent::RoleAssign { server: room.state.server.id, user: helper, role: support }).unwrap();

    assert_eq!(replies(&room.by(&mut desk, member, "ticket", &[])), vec!["Tickets aren't set up here yet. Someone with Manage Server can run /ticket-setup."]);
    assert_eq!(replies(&room.by(&mut desk, member, "ticket-setup", &[("support", "support".into())])), vec!["You need Manage Server to use /ticket-setup."]);
    let set = room.by(&mut desk, moderator, "ticket-setup", &[("support", "@Support".into()), ("log", general.to_string())]);
    assert_eq!(replies(&set), vec!["Tickets go to support. Closed tickets are saved in #general."]);

    let opened = room.by(&mut desk, member, "ticket", &[("topic", "Can't hear anyone".into())]);
    let Some(Act::CreateChannel { id: channel, view, .. }) = opened.iter().find(|a| matches!(a, Act::CreateChannel { .. })).cloned() else { panic!("no channel") };
    let Some(Act::CreateRole { id: ticket, name }) = opened[0].clone().into() else { panic!("no role first") };
    assert_eq!(name, ticket_name(1));
    assert_eq!(view, vec![ticket, support]);
    assert_eq!(opened[1], Act::AddRole { user: room.bot, role: ticket }, "the bot joins its own ticket before making the channel");
    assert!(opened.contains(&Act::AddRole { user: member, role: ticket }));
    assert_eq!(replies(&opened)[1], "Opened #ticket-0001 for you. Only you and the support team can see it.");
    carry_out(&mut room, &opened);
    let server = &room.state.server;
    assert!(server.can_view(channel, member) && server.can_view(channel, helper) && server.can_view(channel, room.bot));
    assert!(!server.can_view(channel, moderator), "a moderator outside the support role can't read it");

    assert_eq!(replies(&room.by(&mut desk, member, "ticket", &[])), vec!["You already have #ticket-0001 open."]);
    let other = room.join("other");
    assert_eq!(replies(&command_in(&mut room, &mut desk, channel, member, "claim", &[])), vec!["Only the support team can claim tickets."]);
    assert_eq!(replies(&command_in(&mut room, &mut desk, channel, helper, "claim", &[])), vec!["@helper is handling this ticket."]);
    let added = command_in(&mut room, &mut desk, channel, helper, "ticket-add", &[("member", other.to_string())]);
    assert_eq!(added[0], Act::AddRole { user: other, role: ticket });
    carry_out(&mut room, &added);

    let said = post_at(&room.state, channel, member, "Still no sound", Utc::now());
    room.event(&mut desk, BotEvent::MessageCreate(said));
    assert_eq!(replies(&room.by(&mut desk, helper, "tickets", &[]))[0].lines().count(), 2);
    assert_eq!(replies(&command_in(&mut room, &mut desk, channel, other, "close", &[])), vec!["Only the person who opened it or the support team can close this ticket."]);
    let outsider = room.join("outsider");
    assert_eq!(replies(&room.by(&mut desk, outsider, "close", &[])), vec!["Use /close inside a ticket."]);

    let closed = command_in(&mut room, &mut desk, channel, member, "close", &[("reason", "fixed".into())]);
    let record = replies(&closed);
    assert_eq!(record.len(), 1);
    assert!(record[0].starts_with("#ticket-0001 by loud, handled by helper, opened"), "{}", record[0]);
    assert!(record[0].contains("Reason: fixed") && record[0].contains("loud: Still no sound"), "{}", record[0]);
    assert!(matches!(&closed[0], Act::Send { channel: c, .. } if *c == general));
    assert_eq!(&closed[1..], &[Act::DeleteChannel { channel }, Act::DeleteRole { role: ticket }]);
    assert_eq!(replies(&room.by(&mut desk, helper, "tickets", &[])), vec!["No tickets are open."]);
    let again = room.by(&mut desk, member, "ticket", &[]);
    assert!(matches!(&again[0], Act::CreateRole { name, .. } if name == "ticket-0002"), "numbers never repeat");
}

#[test]
fn the_bot_needs_its_powers_and_settings_survive_a_restart() {
    let mut weak = Room::new("mission control", Permissions::NONE, Permissions::MANAGE_SERVER);
    let dir = std::env::temp_dir().join(format!("commy-crew-mission-{}", UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mission-control.json");
    let mut desk = MissionControl::new(Some(DeskFile::new(&path))).unwrap();
    role(&mut weak.state, "support", Permissions::NONE, 3);
    let moderator = weak.moderator;
    assert_eq!(
        replies(&weak.by(&mut desk, moderator, "ticket-setup", &[("support", "support".into())])),
        vec!["Mission Control needs a role with Manage Channels and Manage Roles for tickets."]
    );
    let mut room = room();
    let mut desk = MissionControl::new(Some(DeskFile::new(&path))).unwrap();
    role(&mut room.state, "support", Permissions::NONE, 3);
    let moderator = room.moderator;
    room.by(&mut desk, moderator, "ticket-setup", &[("support", "support".into())]);
    let reloaded = MissionControl::new(Some(DeskFile::new(&path))).unwrap();
    assert_eq!(reloaded.desk(room.state.server.id), desk.desk(room.state.server.id));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_long_record_is_split_and_says_what_was_left_out() {
    let lines: Vec<String> = (0..400).map(|i| format!("12:00 someone: line {i} {}", "x".repeat(200))).collect();
    let parts = record_parts("title", &lines, 7);
    assert_eq!(parts.len(), RECORD_PARTS);
    assert!(parts.iter().all(|p| p.len() <= RECORD_PART_CHARS + 60));
    let shown: usize = parts.iter().map(|p| p.lines().filter(|l| l.contains("someone")).count()).sum();
    assert!(parts.last().unwrap().ends_with(&format!("...and {} more message(s) not kept.", 400 - shown + 7)));
    assert_eq!(record_parts("title", &[], 0), vec!["title"]);
}
