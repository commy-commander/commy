mod common;

use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent, Handler};
use commy_core::command::valid_commands;
use commy_core::Permissions;
use commy_crew::supply_drop::{commands, SupplyDrop, ENTER, MAX_MINUTES};
use common::{replies, Room};

fn room() -> Room {
    Room::new("supply", Permissions::NONE, Permissions::MANAGE_EVENTS)
}

#[test]
fn it_registers_valid_commands() {
    let room = room();
    let mut drop = SupplyDrop::new(None).unwrap();
    assert_eq!(room.event(&mut drop, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
}

#[test]
fn giveaways_take_entries_by_reaction_and_end_on_time() {
    let mut room = room();
    let mut drop = SupplyDrop::seeded(None, 7).unwrap();
    let (moderator, member, channel, server) = (room.moderator, room.member, room.channel, room.state.server.id);
    assert_eq!(replies(&room.by(&mut drop, member, "giveaway", &[("prize", "a mug".into()), ("minutes", "5".into())])), vec!["You need Manage Events to use /giveaway."]);
    let too_long = room.by(&mut drop, moderator, "giveaway", &[("prize", "a mug".into()), ("minutes", (MAX_MINUTES + 1).to_string())]);
    assert_eq!(replies(&too_long), vec!["Minutes go from 1 to 43200 (30 days)."]);

    let started = room.by(&mut drop, moderator, "giveaway", &[("prize", "a mug".into()), ("minutes", "5".into())]);
    let Act::Post { id: message, content, .. } = &started[0] else { panic!("expected a post, got {started:?}") };
    let message = *message;
    assert!(content.starts_with("**Supply Drop #1: a mug**\nReact with 🎉 to enter."), "{content}");
    assert_eq!(started[1], Act::React { message, emoji: ENTER.into(), active: true });
    assert_eq!(drop.keeps(server), vec![message]);

    let other = room.join("other");
    for user in [member, other, room.bot] {
        room.event(&mut drop, BotEvent::ReactionAdd { channel, message, user, emoji: ENTER.into() });
    }
    room.event(&mut drop, BotEvent::ReactionAdd { channel, message, user: moderator, emoji: "👍".into() });
    room.event(&mut drop, BotEvent::ReactionRemove { channel, message, user: other, emoji: ENTER.into() });
    assert_eq!(drop.drops(server)[0].entrants.iter().copied().collect::<Vec<_>>(), vec![member]);
    assert!(replies(&room.by(&mut drop, member, "giveaways", &[]))[0].ends_with("1 entered"));

    assert!(room.event(&mut drop, BotEvent::Tick).is_empty(), "nothing ends early");
    let ended = room.event_at(&mut drop, BotEvent::Tick, Utc::now() + Duration::minutes(6));
    assert_eq!(replies(&ended).last().map(String::as_str), Some("@loud won a mug! (giveaway 1)"));
    assert!(drop.drops(server)[0].ended && drop.keeps(server).is_empty());
    assert!(room.event_at(&mut drop, BotEvent::Tick, Utc::now() + Duration::minutes(7)).is_empty());

    let reroll = room.by(&mut drop, moderator, "giveaway-reroll", &[("number", "1".into())]);
    assert_eq!(replies(&reroll), vec!["Nobody else can win a mug (giveaway 1)."]);
    assert_eq!(replies(&room.by(&mut drop, moderator, "giveaway-end", &[("number", "1".into())])), vec!["Giveaway 1 has already ended."]);
    assert_eq!(replies(&room.by(&mut drop, moderator, "giveaway-end", &[("number", "9".into())])), vec!["No giveaway number 9."]);
}

#[test]
fn ending_early_picks_the_asked_number_of_winners() {
    let mut room = room();
    let mut drop = SupplyDrop::seeded(None, 3).unwrap();
    let (moderator, channel, server) = (room.moderator, room.channel, room.state.server.id);
    let started = room.by(&mut drop, moderator, "giveaway", &[("prize", "stickers".into()), ("minutes", "60".into()), ("winners", "2".into())]);
    let Act::Post { id: message, .. } = started[0] else { panic!() };
    let people: Vec<_> = (0..5).map(|i| room.join(&format!("p{i}"))).collect();
    for user in &people {
        room.event(&mut drop, BotEvent::ReactionAdd { channel, message, user: *user, emoji: ENTER.into() });
    }
    room.by(&mut drop, moderator, "giveaway-end", &[("number", "1".into())]);
    let first = drop.drops(server)[0].picked.clone();
    assert_eq!(first.len(), 2);
    room.by(&mut drop, moderator, "giveaway-reroll", &[("number", "1".into()), ("winners", "2".into())]);
    let all = &drop.drops(server)[0].picked;
    assert_eq!(all.len(), 4);
    assert!(all[2..].iter().all(|u| !first.contains(u)), "rerolls never pick a winner twice");
}
