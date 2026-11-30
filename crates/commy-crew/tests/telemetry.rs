mod common;

use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent, Handler};
use commy_core::command::valid_commands;
use commy_core::Permissions;
use commy_crew::telemetry::{commands, Telemetry, REFRESH_MINUTES};
use common::{replies, Room};

fn room() -> Room {
    Room::new("telemetry", Permissions::NONE, Permissions::MANAGE_SERVER)
}

#[test]
fn it_registers_valid_commands_and_shows_numbers() {
    let mut room = room();
    let mut telemetry = Telemetry::new(None).unwrap();
    assert_eq!(room.event(&mut telemetry, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
    let member = room.member;
    let stats = room.by(&mut telemetry, member, "stats", &[]);
    assert_eq!(replies(&stats), vec!["Members: 4\nOnline now: 4\nIn voice: 0\nJoined this week: 4\nMessages in the last day: 1"]);
}

#[test]
fn the_card_updates_only_when_numbers_change() {
    let mut room = room();
    let mut telemetry = Telemetry::new(None).unwrap();
    let (moderator, member, channel, server) = (room.moderator, room.member, room.channel, room.state.server.id);
    assert_eq!(replies(&room.by(&mut telemetry, member, "telemetry", &[("channel", channel.to_string())])), vec!["You need Manage Server to use /telemetry."]);
    let placed = room.by(&mut telemetry, moderator, "telemetry", &[("channel", channel.to_string())]);
    let Act::Post { id: card, content, .. } = &placed[0] else { panic!("expected a card, got {placed:?}") };
    let card = *card;
    assert!(content.starts_with("**Telemetry for test**\nMembers: 4\n"), "{content}");
    room.land(&placed);
    assert_eq!(telemetry.keeps(server), vec![card]);

    let later = Utc::now() + Duration::minutes(REFRESH_MINUTES + 1);
    assert!(room.event_at(&mut telemetry, BotEvent::Tick, later).is_empty(), "same numbers, no edit");
    room.join("newcomer");
    assert!(room.event(&mut telemetry, BotEvent::Tick).is_empty(), "not before the refresh time");
    let edited = room.event_at(&mut telemetry, BotEvent::Tick, later);
    let Act::Edit { message, content } = &edited[0] else { panic!("expected an edit, got {edited:?}") };
    assert_eq!(*message, card);
    assert!(content.contains("Members: 5"));

    let off = room.by(&mut telemetry, moderator, "telemetry-off", &[]);
    assert_eq!(off[0], Act::Remove { message: card });
    assert!(telemetry.card(server).is_none());
}
