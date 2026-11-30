mod common;

use commy_bot::{Act, BotEvent, Handler};
use commy_core::command::valid_commands;
use commy_core::{Permissions, ServerEvent};
use commy_crew::patches::{commands, Patches, MAX_PATCHES};
use common::{replies, role, Room};

fn room() -> Room {
    Room::new("patches", Permissions::MANAGE_ROLES, Permissions::MANAGE_ROLES)
}

#[test]
fn it_registers_valid_commands() {
    let room = room();
    let mut patches = Patches::new(None).unwrap();
    assert_eq!(room.event(&mut patches, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
}

#[test]
fn members_wear_patches_from_the_board_or_a_command() {
    let mut room = room();
    let mut patches = Patches::new(None).unwrap();
    let (moderator, member, channel, server) = (room.moderator, room.member, room.channel, room.state.server.id);
    let pilot = role(&mut room.state, "Pilot", Permissions::NONE, 1);
    role(&mut room.state, "Captain", Permissions::KICK_MEMBERS, 2);

    assert_eq!(replies(&room.by(&mut patches, member, "patch-add", &[("role", "Pilot".into()), ("emoji", "🚀".into())])), vec!["You need Manage Roles to use /patch-add."]);
    assert_eq!(
        replies(&room.by(&mut patches, moderator, "patch-add", &[("role", "Captain".into()), ("emoji", "⭐".into())])),
        vec!["Captain gives permissions, so it can't be handed out by a bot."]
    );
    assert_eq!(replies(&room.by(&mut patches, member, "patches", &[])), vec!["This server has no patches yet."]);
    let added = room.by(&mut patches, moderator, "patch-add", &[("role", "pilot".into()), ("emoji", "🚀".into()), ("note", "You fly".into())]);
    assert_eq!(replies(&added), vec!["🚀 now hands out Pilot."]);
    assert_eq!(replies(&room.by(&mut patches, member, "patches", &[])), vec!["Patches you can wear (use /patch):\n🚀 Pilot: You fly"]);

    let posted = room.by(&mut patches, moderator, "patch-board", &[("channel", channel.to_string())]);
    let Act::Post { id: board, .. } = posted[0] else { panic!("expected a board, got {posted:?}") };
    assert_eq!(posted[1], Act::React { message: board, emoji: "🚀".into(), active: true });
    assert_eq!(patches.keeps(server), vec![board]);

    let on = room.event(&mut patches, BotEvent::ReactionAdd { channel, message: board, user: member, emoji: "🚀".into() });
    assert_eq!(on, vec![Act::AddRole { user: member, role: pilot }]);
    room.state.apply(ServerEvent::RoleAssign { server, user: member, role: pilot }).unwrap();
    let off = room.event(&mut patches, BotEvent::ReactionRemove { channel, message: board, user: member, emoji: "🚀".into() });
    assert_eq!(off, vec![Act::RemoveRole { user: member, role: pilot }]);
    let elsewhere = room.event(&mut patches, BotEvent::ReactionAdd { channel, message: commy_core::MessageId::new(), user: member, emoji: "🚀".into() });
    assert!(elsewhere.is_empty());

    let worn = room.by(&mut patches, member, "patch", &[("role", "Pilot".into())]);
    assert_eq!(worn[0], Act::RemoveRole { user: member, role: pilot });
    assert_eq!(replies(&worn), vec!["Took off Pilot."]);
    assert_eq!(replies(&room.by(&mut patches, member, "patch", &[("role", "Captain".into())])), vec!["Captain isn't a patch. See /patches."]);

    let removed = room.by(&mut patches, moderator, "patch-remove", &[("role", "Pilot".into())]);
    assert_eq!(replies(&removed)[0], "Pilot is no longer a patch.");
    assert!(patches.locker(server).unwrap().patches.is_empty());
}

#[test]
fn a_server_has_a_limited_number_of_patches() {
    let mut room = room();
    let mut patches = Patches::new(None).unwrap();
    let moderator = room.moderator;
    for i in 0..=MAX_PATCHES {
        role(&mut room.state, &format!("r{i}"), Permissions::NONE, 1);
    }
    for i in 0..MAX_PATCHES {
        room.by(&mut patches, moderator, "patch-add", &[("role", format!("r{i}")), ("emoji", format!("{i}️⃣"))]);
    }
    let over = room.by(&mut patches, moderator, "patch-add", &[("role", format!("r{MAX_PATCHES}")), ("emoji", "🛰️".into())]);
    assert_eq!(replies(&over), vec![format!("A server can have up to {MAX_PATCHES} patches.")]);
    let taken = room.by(&mut patches, moderator, "patch-add", &[("role", format!("r{MAX_PATCHES}")), ("emoji", "1️⃣".into())]);
    assert_eq!(replies(&taken), vec!["1️⃣ is already another patch."]);
}
