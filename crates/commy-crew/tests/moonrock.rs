mod common;

use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Handler};
use commy_core::command::valid_commands;
use commy_core::Permissions;
use commy_crew::moonrock::{commands, Moonrock, MoonrockFile, DAILY};
use common::{replies, Room};

fn room() -> Room {
    Room::new("moonrock", Permissions::NONE, Permissions::MANAGE_SERVER)
}

#[test]
fn it_registers_valid_commands() {
    let room = room();
    let mut moonrock = Moonrock::new(None).unwrap();
    assert_eq!(room.event(&mut moonrock, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
}

#[test]
fn dailies_gifts_and_bets_move_moonrocks() {
    let mut room = room();
    let dir = std::env::temp_dir().join(format!("commy-crew-moonrock-{}", commy_core::UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("moonrock.json");
    let mut moonrock = Moonrock::seeded(Some(MoonrockFile::new(&path)), 11).unwrap();
    let (moderator, member, server) = (room.moderator, room.member, room.state.server.id);

    assert_eq!(replies(&room.by(&mut moonrock, member, "daily", &[])), vec!["You collected 100 moonrocks. You have 100 moonrocks."]);
    assert!(replies(&room.by(&mut moonrock, member, "daily", &[]))[0].starts_with("Your next daily moonrocks land in 19h"));
    assert_eq!(replies(&room.by(&mut moonrock, member, "give", &[("member", moderator.to_string()), ("amount", "30".into())])), vec!["Gave 30 moonrocks to mod."]);
    assert_eq!((moonrock.balance(server, member), moonrock.balance(server, moderator)), (70, 30));
    assert_eq!(replies(&room.by(&mut moonrock, member, "give", &[("member", member.to_string()), ("amount", "1".into())])), vec!["Pick someone else."]);
    assert_eq!(replies(&room.by(&mut moonrock, member, "flip", &[("amount", "500".into()), ("side", "heads".into())])), vec!["You only have 70 moonrocks."]);
    assert_eq!(replies(&room.by(&mut moonrock, member, "flip", &[("amount", "5".into()), ("side", "edge".into())])), vec!["Call heads or tails."]);

    let flipped = replies(&room.by(&mut moonrock, member, "flip", &[("amount", "10".into()), ("side", "heads".into())]))[0].clone();
    let after_flip = moonrock.balance(server, member);
    assert!(flipped.contains("won") && after_flip == 80 || flipped.contains("lost") && after_flip == 60, "{flipped}");
    let rolled = replies(&room.by(&mut moonrock, member, "dice", &[("amount", "10".into()), ("guess", "3".into())]))[0].clone();
    let after_dice = moonrock.balance(server, member);
    assert!(rolled.contains("won") && after_dice == after_flip + 50 || rolled.contains("lost") && after_dice == after_flip - 10, "{rolled}");

    assert_eq!(replies(&room.by(&mut moonrock, member, "grant", &[("member", member.to_string()), ("amount", "5".into())])), vec!["You need Manage Server to use /grant."]);
    room.by(&mut moonrock, moderator, "grant", &[("member", moderator.to_string()), ("amount", "-1000".into())]);
    assert_eq!(moonrock.balance(server, moderator), 0);
    assert_eq!(replies(&room.by(&mut moonrock, member, "richest", &[])), vec![format!("Richest on this server:\n1. loud · {after_dice} moonrocks")]);

    let reloaded = Moonrock::new(Some(MoonrockFile::new(&path))).unwrap();
    assert_eq!(reloaded.balance(server, member), after_dice);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_removed_bot_deletes_what_it_saved_for_the_server_thirty_days_later() {
    let mut room = room();
    let dir = std::env::temp_dir().join(format!("commy-crew-removed-{}", commy_core::UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let (member, server) = (room.member, room.state.server.id);
    let saved = || std::fs::read_to_string(dir.join("moonrock.json")).unwrap_or_default().contains(&server.to_string());
    let mut crewmate = commy_crew::hire("Moonrock", Some(&dir)).unwrap();
    room.by(&mut crewmate, member, "daily", &[]);
    assert!(saved());

    crewmate.forget(server);
    assert!(crewmate.removed_from(server).is_some());
    crewmate.tidy(Utc::now() + Duration::days(29));
    assert!(saved(), "kept for thirty days in case the bot is added back");
    room.event(&mut crewmate, BotEvent::Ready);
    assert!(crewmate.removed_from(server).is_none(), "added back, so nothing is due to be deleted");
    crewmate.tidy(Utc::now() + Duration::days(60));
    assert!(saved());

    crewmate.forget(server);
    drop(crewmate);
    let mut restarted = commy_crew::hire("Moonrock", Some(&dir)).unwrap();
    assert!(restarted.removed_from(server).is_some(), "a restart does not lose track of the removal");
    restarted.tidy(Utc::now() + Duration::days(31));
    assert!(!saved(), "thirty days after it was removed, what it saved for the server is gone");
    assert!(restarted.removed_from(server).is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_daily_comes_back_after_twenty_hours() {
    let room = room();
    let mut moonrock = Moonrock::new(None).unwrap();
    let message = commy_core::test_support::post(&room.state, room.channel, room.member, "/daily");
    let used = |at| (BotEvent::CommandInvoked(CommandInvoked { message: commy_core::Message { created_at: at, ..message.clone() }, command: "daily".into(), options: Default::default() }), at);
    let now = Utc::now();
    let (first, at) = used(now);
    room.event_at(&mut moonrock, first, at);
    let (second, at) = used(now + Duration::hours(20));
    room.event_at(&mut moonrock, second, at);
    assert_eq!(moonrock.balance(room.state.server.id, room.member), 2 * DAILY);
}
