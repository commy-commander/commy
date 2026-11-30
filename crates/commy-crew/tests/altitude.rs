mod common;

use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent, Handler};
use commy_core::command::valid_commands;
use commy_core::{Permissions, UserId};
use commy_crew::altitude::{commands, level_of, xp_for, Altitude, AltitudeFile, XP_PER_MESSAGE};
use common::{replies, role, Room};

fn room() -> Room {
    Room::new("altitude", Permissions::MANAGE_ROLES, Permissions::MANAGE_ROLES | Permissions::MANAGE_SERVER)
}

#[test]
fn it_registers_valid_commands_and_levels_climb_steadily() {
    let room = room();
    let mut altitude = Altitude::new(None).unwrap();
    assert_eq!(room.event(&mut altitude, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
    assert_eq!((xp_for(1), xp_for(2), xp_for(10)), (100, 300, 5500));
    assert_eq!((level_of(0), level_of(99), level_of(100), level_of(5499), level_of(5500)), (0, 0, 1, 9, 10));
}

#[test]
fn talking_earns_xp_once_a_minute_and_levels_bring_rewards() {
    let mut room = room();
    let dir = std::env::temp_dir().join(format!("commy-crew-altitude-{}", UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("altitude.json");
    let mut altitude = Altitude::new(Some(AltitudeFile::new(&path))).unwrap();
    let (moderator, member, channel, server) = (room.moderator, room.member, room.channel, room.state.server.id);
    let cadet = role(&mut room.state, "Cadet", Permissions::NONE, 1);
    assert_eq!(replies(&room.by(&mut altitude, moderator, "level-reward", &[("level", "1".into()), ("role", "cadet".into())])), vec!["Members get Cadet at altitude 1."]);

    let start = Utc::now() - Duration::hours(1);
    let mut said = Vec::new();
    for i in 0..7 {
        said.extend(room.post(&mut altitude, member, &format!("hello {i}"), start + Duration::seconds(61 * i)));
        assert!(room.post(&mut altitude, member, "again", start + Duration::seconds(61 * i + 5)).is_empty());
    }
    let xp = altitude.flight(server).unwrap().climbers[&member].xp;
    assert_eq!(xp, 7 * XP_PER_MESSAGE);
    assert_eq!(said[0], Act::Send { channel, content: "@loud reached altitude 1!".into(), reply_to: None });
    assert_eq!(said[1], Act::AddRole { user: member, role: cadet });

    let rank = room.by(&mut altitude, member, "rank", &[]);
    assert_eq!(replies(&rank), vec!["loud is at altitude 1 with 105 XP, #1 on this server. 195 XP to the next level."]);
    assert_eq!(replies(&room.by(&mut altitude, member, "rank", &[("member", moderator.to_string())])), vec!["mod hasn't taken off yet."]);
    assert_eq!(replies(&room.by(&mut altitude, member, "top", &[])), vec!["Highest flyers:\n1. loud · altitude 1 · 105 XP"]);

    assert_eq!(replies(&room.by(&mut altitude, moderator, "level-quiet", &[])), vec!["Level ups won't be announced."]);
    altitude.tidy(Utc::now());
    let reloaded = Altitude::new(Some(AltitudeFile::new(&path))).unwrap();
    assert_eq!(reloaded.flight(server), altitude.flight(server));
    std::fs::remove_dir_all(dir).unwrap();
}
