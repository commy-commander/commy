mod common;

use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent};
use commy_core::command::valid_commands;
use commy_core::{Permissions, ServerEvent};
use commy_crew::hatch::{commands, Hatch, HatchFile};
use common::{replies, role, Room};

fn room() -> Room {
    Room::new("hatch", Permissions::MANAGE_ROLES, Permissions::MANAGE_SERVER | Permissions::MANAGE_ROLES)
}

#[test]
fn it_registers_valid_commands() {
    let room = room();
    let mut hatch = Hatch::new(None).unwrap();
    assert_eq!(room.event(&mut hatch, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
}

#[test]
fn newcomers_are_welcomed_and_given_the_join_role() {
    let mut room = room();
    let mut hatch = Hatch::new(None).unwrap();
    let (moderator, member, channel) = (room.moderator, room.member, room.channel);
    assert_eq!(replies(&room.by(&mut hatch, member, "welcome", &[("channel", channel.to_string())])), vec!["You need Manage Server to use /welcome."]);
    let set = room.by(&mut hatch, moderator, "welcome", &[("channel", channel.to_string()), ("message", "Hi {member}, you're number {count} in {server}".into())]);
    assert_eq!(replies(&set), vec!["Hatch will welcome newcomers in #general."]);

    let crew = role(&mut room.state, "crew", Permissions::NONE, 1);
    role(&mut room.state, "deck", Permissions::BAN_MEMBERS, 2);
    role(&mut room.state, "bridge", Permissions::NONE, 9);
    assert_eq!(replies(&room.by(&mut hatch, moderator, "join-role", &[("role", "deck".into())])), vec!["deck gives permissions, so it can't be handed out by a bot."]);
    assert_eq!(replies(&room.by(&mut hatch, moderator, "join-role", &[("role", "bridge".into())])), vec!["Move bridge below the bot's own role first."]);
    assert_eq!(replies(&room.by(&mut hatch, moderator, "join-role", &[("role", "@Crew".into())])), vec!["Newcomers will get crew."]);

    let newcomer = room.join("rookie");
    let acts = room.event(&mut hatch, BotEvent::MemberJoin(newcomer));
    assert_eq!(acts[0], Act::Send { channel, content: "Hi @rookie, you're number 5 in test".into(), reply_to: None });
    assert_eq!(acts[1], Act::AddRole { user: newcomer, role: crew });
    let later = room.event_at(&mut hatch, BotEvent::MemberJoin(newcomer), Utc::now() + Duration::hours(1));
    assert!(later.is_empty(), "joins replayed long after the fact are not greeted again");
}

#[test]
fn goodbyes_skip_banned_people_and_settings_survive_a_restart() {
    let mut room = room();
    let dir = std::env::temp_dir().join(format!("commy-crew-hatch-{}", commy_core::UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hatch.json");
    let mut hatch = Hatch::new(Some(HatchFile::new(&path))).unwrap();
    let (moderator, channel, server) = (room.moderator, room.channel, room.state.server.id);
    room.by(&mut hatch, moderator, "goodbye", &[("channel", channel.to_string())]);
    let reloaded = Hatch::new(Some(HatchFile::new(&path))).unwrap();
    assert_eq!(reloaded.doors(server), hatch.doors(server));

    let leaver = room.join("leaver");
    room.state.apply(ServerEvent::MemberLeave { server, user: leaver }).unwrap();
    assert_eq!(replies(&room.event(&mut hatch, BotEvent::MemberLeave(leaver))), vec!["leaver left test."]);
    let banned = room.join("spammer");
    room.state.apply(ServerEvent::MemberBan { server, user: banned }).unwrap();
    assert!(room.event(&mut hatch, BotEvent::MemberLeave(banned)).is_empty());

    assert_eq!(replies(&room.by(&mut hatch, moderator, "welcome-test", &[])), vec!["Set a welcome first with /welcome."]);
    room.by(&mut hatch, moderator, "goodbye-off", &[]);
    assert!(hatch.doors(server).unwrap().goodbye.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}
