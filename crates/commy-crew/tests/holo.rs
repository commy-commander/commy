mod common;

use chrono::Utc;
use commy_bot::{Act, BotEvent};
use commy_core::command::valid_commands;
use commy_core::test_support::post_at;
use commy_core::{Attachment, Permissions, Persona, UserId};
use commy_crew::holo::{commands, CastFile, Holo, MAX_PER_MEMBER, TAKE_BACK};
use common::{replies, Room};

fn room() -> Room {
    Room::new("holo", Permissions::MANAGE_MESSAGES | Permissions::ATTACH_FILES, Permissions::NONE)
}

fn spoken(acts: &[Act]) -> Vec<(String, String, Option<UserId>, Option<String>)> {
    acts.iter()
        .filter_map(|a| match a {
            Act::SendAs { content, persona, picture, .. } => {
                Some((persona.name.clone(), content.clone(), persona.by, picture.as_ref().map(|p| p.blob.clone())))
            }
            _ => None,
        })
        .collect()
}

fn picture(blob: &str, mime: &str, size: u64) -> Attachment {
    Attachment { blob: blob.into(), filename: "vega.png".into(), size_bytes: size, mime_type: mime.into(), provider: Some("member-node".into()) }
}

#[test]
fn it_registers_valid_commands() {
    let room = room();
    let mut holo = Holo::new(None).unwrap();
    assert_eq!(room.event(&mut holo, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
}

#[test]
fn members_make_characters_and_speak_as_them() {
    let mut room = room();
    let mut holo = Holo::new(None).unwrap();
    let (member, general) = (room.member, room.channel);
    assert_eq!(replies(&room.by(&mut holo, member, "say", &[("character", "Vega".into()), ("text", "hi".into())])), vec!["You don't have a character by that name. See /characters."]);
    assert_eq!(replies(&room.by(&mut holo, member, "character-add", &[("name", "Bad: name".into())])), vec!["A character's name is 1 to 32 characters, without a colon."]);
    let made = room.by(&mut holo, member, "character-add", &[("name", "  Captain   Vega ".into())]);
    assert!(replies(&made)[0].starts_with("Captain Vega is ready."), "{:?}", replies(&made));
    assert_eq!(replies(&room.by(&mut holo, member, "character-add", &[("name", "captain vega".into())])), vec!["You already have Captain Vega."]);
    assert_eq!(replies(&room.by(&mut holo, member, "characters", &[])), vec!["Your characters: Captain Vega (no picture yet)"]);
    assert_eq!(replies(&room.by(&mut holo, room.moderator, "characters", &[])), vec!["You have no characters yet. Make one with /character-add."]);

    let said = room.by(&mut holo, member, "say", &[("character", "captain vega".into()), ("text", "Hold the line!".into())]);
    assert_eq!(spoken(&said), vec![("Captain Vega".into(), "Hold the line!".into(), Some(member), None)]);
    assert!(matches!(said.last(), Some(Act::Remove { .. })), "the /say message is tidied away");

    let now = Utc::now();
    let out = room.post(&mut holo, member, "Captain Vega: Fall back to the ship", now);
    assert!(matches!(out[0], Act::Remove { .. }));
    assert_eq!(spoken(&out), vec![("Captain Vega".into(), "Fall back to the ship".into(), Some(member), None)]);
    assert!(room.post(&mut holo, member, "Nobody: hello", now).is_empty());
    assert!(room.post(&mut holo, room.moderator, "Captain Vega: I am not her", now).is_empty(), "only the owner speaks as a character");
    assert!(room.post(&mut holo, member, "Captain Vega:   ", now).is_empty());

    let Some(Act::SendAs { id, .. }) = out.iter().find(|a| matches!(a, Act::SendAs { .. })).cloned() else { panic!() };
    let take_back = |holo: &mut Holo, room: &Room, user| room.event(holo, BotEvent::ReactionAdd { channel: general, message: id, user, emoji: TAKE_BACK.into() });
    assert!(take_back(&mut holo, &room, room.moderator).is_empty(), "only the writer takes a line back");
    assert_eq!(take_back(&mut holo, &room, member), vec![Act::Remove { message: id }]);

    for n in 1..MAX_PER_MEMBER {
        room.by(&mut holo, member, "character-add", &[("name", format!("Extra {n}"))]);
    }
    assert!(replies(&room.by(&mut holo, member, "character-add", &[("name", "One too many".into())]))[0].starts_with("You can have up to 10 characters."));
    assert_eq!(replies(&room.by(&mut holo, member, "character-remove", &[("name", "extra 3".into())])), vec!["Extra 3 is gone."]);
    assert_eq!(holo.cast(room.state.server.id).unwrap().of(member).count(), MAX_PER_MEMBER - 1);
}

#[test]
fn a_character_gets_a_picture_the_bot_keeps() {
    let mut room = room();
    let mut holo = Holo::new(None).unwrap();
    let member = room.member;
    room.by(&mut holo, member, "character-add", &[("name", "Vega".into())]);
    let now = Utc::now();
    let mut stray = post_at(&room.state, room.channel, member, "", now);
    stray.attachments.push(picture(&"a".repeat(52), "image/png", 900));
    assert!(room.event(&mut holo, BotEvent::MessageCreate(stray)).is_empty(), "pictures count only after /character-picture");

    assert!(replies(&room.by(&mut holo, member, "character-picture", &[("name", "vega".into())]))[0].starts_with("Post Vega's picture here"));
    let mut too_big = post_at(&room.state, room.channel, member, "", now);
    too_big.attachments.push(picture(&"b".repeat(52), "image/png", 600 * 1024));
    assert!(replies(&room.event(&mut holo, BotEvent::MessageCreate(too_big)))[0].starts_with("That picture won't work."));

    room.by(&mut holo, member, "character-picture", &[("name", "vega".into())]);
    let first = "c".repeat(52);
    let mut upload = post_at(&room.state, room.channel, member, "", now);
    upload.attachments.push(picture(&first, "image/png", 900));
    let kept = room.event(&mut holo, BotEvent::MessageCreate(upload));
    assert_eq!(kept[0], Act::KeepPicture { blob: first.clone(), provider: Some("member-node".into()), size: 900 });
    assert_eq!(replies(&kept), vec!["Vega has a new picture."]);
    let said = room.by(&mut holo, member, "say", &[("character", "Vega".into()), ("text", "Look at me".into())]);
    assert_eq!(spoken(&said)[0].3.as_deref(), Some(first.as_str()));

    room.by(&mut holo, member, "character-picture", &[("name", "vega".into())]);
    let second = "d".repeat(52);
    let mut again = post_at(&room.state, room.channel, member, "", now);
    again.attachments.push(picture(&second, "image/jpeg", 1200));
    let swapped = room.event(&mut holo, BotEvent::MessageCreate(again));
    assert!(swapped.contains(&Act::ForgetPicture { blob: first }), "the old picture is let go");
    let removed = room.by(&mut holo, member, "character-remove", &[("name", "Vega".into())]);
    assert_eq!(removed[0], Act::ForgetPicture { blob: second });
}

#[test]
fn without_manage_messages_the_shortcut_waits_and_say_still_works() {
    let mut room = Room::new("holo", Permissions::NONE, Permissions::NONE);
    let mut holo = Holo::new(None).unwrap();
    let member = room.member;
    room.by(&mut holo, member, "character-add", &[("name", "Vega".into())]);
    assert!(room.post(&mut holo, member, "Vega: hello", Utc::now()).is_empty(), "no copy is left beside the original");
    let said = room.by(&mut holo, member, "say", &[("character", "Vega".into()), ("text", "hello".into())]);
    assert_eq!(said.len(), 1);
    assert!(matches!(&said[0], Act::SendAs { persona, .. } if *persona == Persona::new("Vega", Some(member)).unwrap()));
}

#[test]
fn characters_survive_a_restart() {
    let mut room = room();
    let dir = std::env::temp_dir().join(format!("commy-crew-holo-{}", UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("holo.json");
    let mut holo = Holo::new(Some(CastFile::new(&path))).unwrap();
    let member = room.member;
    room.by(&mut holo, member, "character-add", &[("name", "Vega".into())]);
    let reloaded = Holo::new(Some(CastFile::new(&path))).unwrap();
    assert_eq!(reloaded.cast(room.state.server.id), holo.cast(room.state.server.id));
    let _ = std::fs::remove_dir_all(dir);
}
