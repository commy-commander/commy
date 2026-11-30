mod common;

use chrono::Utc;
use commy_bot::{Act, BotEvent, TrackSource};
use commy_core::command::valid_commands;
use commy_core::test_support::post_at;
use commy_core::{Attachment, ChannelId, Message, Permissions, ServerEvent, UserId};
use commy_crew::orbit_fm::{commands, is_music, OrbitFm, EMPTY_TICKS, QUEUE_EMOJI};
use common::{replies, Room};

fn room() -> (Room, ChannelId) {
    let room = Room::new("orbit", Permissions::NONE, Permissions::MOVE_MEMBERS);
    let voice = room.state.server.channels[1].id;
    (room, voice)
}

fn sit(room: &mut Room, user: UserId, channel: Option<ChannelId>) {
    let since = channel.map(|_| Utc::now().timestamp());
    room.state.apply(ServerEvent::VoiceState { user, channel, muted: false, deafened: false, since }).unwrap();
}

fn song(name: &str, size: u64) -> Attachment {
    Attachment { blob: format!("{:a<52}", name.len()), filename: name.into(), size_bytes: size, mime_type: "audio/mpeg".into(), provider: Some("member-node".into()) }
}

fn share(room: &mut Room, fm: &mut OrbitFm, author: UserId, file: Attachment) -> Message {
    let mut message = post_at(&room.state, room.channel, author, "", Utc::now());
    message.attachments.push(file);
    assert!(room.event(fm, BotEvent::MessageCreate(message.clone())).is_empty());
    message
}

fn played(acts: &[Act]) -> Vec<(u64, String)> {
    acts.iter()
        .filter_map(|a| match a {
            Act::Play { track } => Some((track.id, track.title.clone())),
            _ => None,
        })
        .collect()
}

fn statuses(acts: &[Act]) -> Vec<String> {
    acts.iter()
        .filter_map(|a| match a {
            Act::SetVoiceStatus { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn it_registers_valid_commands() {
    let (room, _) = room();
    let mut fm = OrbitFm::new();
    assert_eq!(room.event(&mut fm, BotEvent::Ready), vec![Act::SetCommands { commands: commands() }]);
    assert!(valid_commands(&commands()));
}

#[test]
fn music_posted_in_the_channel_plays_in_the_askers_voice_channel_and_queues_up() {
    let (mut room, voice) = room();
    let mut fm = OrbitFm::new();
    let (member, bot) = (room.member, room.bot);
    assert_eq!(replies(&room.by(&mut fm, member, "play", &[])), vec!["Post a music file in this channel first, then use /play. You can also react 🎵 to a message with music."]);
    share(&mut room, &mut fm, member, song("Space Oddity.mp3", 4_000_000));
    assert_eq!(replies(&room.by(&mut fm, member, "play", &[])), vec!["Join a voice channel first, then ask again."]);

    sit(&mut room, member, Some(voice));
    let first = room.by(&mut fm, member, "play", &[]);
    assert_eq!(first[0], Act::JoinVoice { channel: voice });
    assert_eq!(played(&first).len(), 1);
    assert_eq!(played(&first)[0].1, "Space Oddity");
    assert_eq!(statuses(&first), vec!["Now playing: Space Oddity"]);
    assert_eq!(replies(&first), vec!["Now playing: Space Oddity"]);
    let Some(Act::Play { track }) = first.iter().find(|a| matches!(a, Act::Play { .. })) else { panic!() };
    assert!(matches!(&track.source, TrackSource::File { provider: Some(p), size: 4_000_000, .. } if p == "member-node"));
    sit(&mut room, bot, Some(voice));

    share(&mut room, &mut fm, member, song("Rocket Man.flac", 9_000_000));
    share(&mut room, &mut fm, member, song("Starman.ogg", 3_000_000));
    assert_eq!(replies(&room.by(&mut fm, member, "play", &[("name", "rocket".into())])), vec!["Queued Rocket Man. It is number 1 in line."]);
    assert_eq!(replies(&room.by(&mut fm, member, "play", &[("name", "nothing like it".into())])), vec!["No music file by that name was posted here lately. Post one, then try /play again."]);
    assert_eq!(replies(&room.by(&mut fm, member, "queue", &[])), vec!["Now playing: Space Oddity\n1. Rocket Man"]);

    let stale = room.event(&mut fm, BotEvent::TrackEnded { id: track.id + 100, error: None });
    assert!(stale.is_empty(), "an old track ending changes nothing");
    let next = room.event(&mut fm, BotEvent::TrackEnded { id: track.id, error: None });
    assert_eq!(played(&next)[0].1, "Rocket Man");
    assert!(!next.iter().any(|a| matches!(a, Act::JoinVoice { .. })), "already seated");
    let Some((rocket, _)) = played(&next).first().cloned() else { panic!() };
    let broken = room.event(&mut fm, BotEvent::TrackEnded { id: rocket, error: Some("nobody who has that file is online".into()) });
    assert_eq!(replies(&broken), vec!["Couldn't play Rocket Man: nobody who has that file is online."]);
    assert!(broken.contains(&Act::StopPlaying));
    assert_eq!(statuses(&broken), vec![""]);
    assert_eq!(replies(&room.by(&mut fm, member, "np", &[])), vec!["Nothing is playing."]);
}

#[test]
fn a_music_reaction_queues_that_file() {
    let (mut room, voice) = room();
    let mut fm = OrbitFm::new();
    let (member, owner) = (room.member, room.owner);
    let posted = share(&mut room, &mut fm, owner, song("Moonage Daydream.m4a", 2_000_000));
    let text = room.post(&mut fm, member, "just words", Utc::now());
    assert!(text.is_empty());
    sit(&mut room, member, Some(voice));
    let react = |fm: &mut OrbitFm, room: &Room, message, emoji: &str| {
        room.event(fm, BotEvent::ReactionAdd { channel: room.channel, message, user: member, emoji: emoji.into() })
    };
    assert!(react(&mut fm, &room, posted.id, "👍").is_empty());
    let queued = react(&mut fm, &room, posted.id, QUEUE_EMOJI);
    assert_eq!(played(&queued)[0].1, "Moonage Daydream");
}

#[test]
fn skips_take_half_the_listeners_unless_you_queued_it_or_move_members() {
    let (mut room, voice) = room();
    let mut fm = OrbitFm::new();
    let (member, moderator, bot) = (room.member, room.moderator, room.bot);
    let (b, c) = (room.join("b"), room.join("c"));
    share(&mut room, &mut fm, member, song("one.mp3", 1000));
    for user in [member, b, c, bot] {
        sit(&mut room, user, Some(voice));
    }
    room.by(&mut fm, member, "play", &[]);
    room.by(&mut fm, member, "play", &[]);
    room.by(&mut fm, member, "play", &[]);
    assert_eq!(replies(&room.by(&mut fm, moderator, "pause", &[]))[0], "Paused. Use /resume to carry on.", "Move Members works from outside");
    let outsider = room.join("outsider");
    assert_eq!(replies(&room.by(&mut fm, outsider, "skip", &[])), vec!["Join the voice channel where the music is playing first."]);
    assert_eq!(replies(&room.by(&mut fm, b, "skip", &[])), vec!["Vote counted: 1 of 2 to skip."]);
    assert_eq!(replies(&room.by(&mut fm, b, "skip", &[])), vec!["Vote counted: 1 of 2 to skip."], "one vote each");
    let skipped = room.by(&mut fm, c, "skip", &[]);
    assert_eq!(replies(&skipped)[0], "Skipped one.");
    assert_eq!(played(&skipped).len(), 1);
    assert_eq!(replies(&room.by(&mut fm, b, "skip", &[])), vec!["Vote counted: 1 of 2 to skip."], "votes start over for the next song");
    assert_eq!(replies(&room.by(&mut fm, member, "skip", &[]))[0], "Skipped one.", "whoever queued it skips at once");
    assert_eq!(replies(&room.by(&mut fm, moderator, "skip", &[]))[0], "Skipped one.");
    assert_eq!(replies(&room.by(&mut fm, b, "skip", &[])), vec!["Nothing is playing."]);
}

#[test]
fn pause_volume_stop_and_leave() {
    let (mut room, voice) = room();
    let mut fm = OrbitFm::new();
    let (member, bot) = (room.member, room.bot);
    share(&mut room, &mut fm, member, song("track.wav", 1000));
    sit(&mut room, member, Some(voice));
    room.by(&mut fm, member, "play", &[]);
    sit(&mut room, bot, Some(voice));
    let paused = room.by(&mut fm, member, "pause", &[]);
    assert_eq!(paused[0], Act::Pause { paused: true });
    assert_eq!(statuses(&paused), vec!["Paused: track"]);
    assert_eq!(replies(&room.by(&mut fm, member, "pause", &[])), vec!["The music is already paused."]);
    assert_eq!(room.by(&mut fm, member, "resume", &[])[0], Act::Pause { paused: false });
    assert_eq!(replies(&room.by(&mut fm, member, "volume", &[("percent", "400".into())])), vec!["Pick a volume from 1 to 100."]);
    assert_eq!(room.by(&mut fm, member, "volume", &[("percent", "30".into())])[0], Act::SetVolume { percent: 30 });
    let stopped = room.by(&mut fm, member, "stop", &[]);
    assert_eq!(stopped[0], Act::StopPlaying);
    assert_eq!(replies(&stopped), vec!["Stopped, and the queue is clear."]);
    let left = room.by(&mut fm, member, "leave", &[]);
    assert!(left.contains(&Act::LeaveVoice));
    assert_eq!(replies(&room.by(&mut fm, member, "leave", &[])), vec!["Orbit FM is not in a voice channel."]);
}

#[test]
fn it_plays_in_one_channel_at_a_time_and_needs_connect_and_speak() {
    let (mut room, voice) = room();
    let mut fm = OrbitFm::new();
    let (member, owner) = (room.member, room.owner);
    let afar = commy_core::Channel::new("Lounge", commy_core::ChannelKind::Voice, 9);
    let lounge = afar.id;
    room.state.apply(ServerEvent::ChannelCreate { server: room.state.server.id, channel: afar }).unwrap();
    share(&mut room, &mut fm, member, song("a.mp3", 1000));
    sit(&mut room, member, Some(voice));
    sit(&mut room, owner, Some(lounge));
    room.by(&mut fm, member, "play", &[]);
    assert_eq!(replies(&room.by(&mut fm, owner, "play", &[])), vec!["Orbit FM is playing in General right now. Join there, or use /stop first."]);

    let (mut quiet, voice) = self::room();
    let mut fm = OrbitFm::new();
    let member = quiet.member;
    let mut everyone = quiet.state.server.roles[0].clone();
    everyone.permissions.remove(Permissions::SPEAK);
    quiet.state.apply(ServerEvent::RoleUpdate { server: quiet.state.server.id, role: everyone }).unwrap();
    share(&mut quiet, &mut fm, member, song("a.mp3", 1000));
    sit(&mut quiet, member, Some(voice));
    assert_eq!(replies(&quiet.by(&mut fm, member, "play", &[])), vec!["Orbit FM needs a role that can Connect and Speak in General."]);
}

#[test]
fn radio_takes_only_web_links() {
    let (mut room, voice) = room();
    let mut fm = OrbitFm::new();
    let member = room.member;
    sit(&mut room, member, Some(voice));
    assert_eq!(replies(&room.by(&mut fm, member, "radio", &[("url", "file:///etc/passwd".into())])), vec!["That is not a web link. Give the station's stream address, starting with https://"]);
    let tuned = room.by(&mut fm, member, "radio", &[("url", "https://radio.example/live.mp3".into())]);
    let Some(Act::Play { track }) = tuned.iter().find(|a| matches!(a, Act::Play { .. })) else { panic!("{tuned:?}") };
    assert_eq!(track.title, "radio.example");
    assert_eq!(track.source, TrackSource::Stream { url: "https://radio.example/live.mp3".into() });
}

#[test]
fn it_leaves_once_everyone_else_has_gone() {
    let (mut room, voice) = room();
    let mut fm = OrbitFm::new();
    let (member, bot) = (room.member, room.bot);
    share(&mut room, &mut fm, member, song("a.mp3", 1000));
    sit(&mut room, member, Some(voice));
    room.by(&mut fm, member, "play", &[]);
    sit(&mut room, bot, Some(voice));
    assert!(room.event(&mut fm, BotEvent::Tick).is_empty());
    sit(&mut room, member, None);
    for _ in 1..EMPTY_TICKS {
        assert!(room.event(&mut fm, BotEvent::Tick).is_empty(), "it waits a little");
    }
    let gone = room.event(&mut fm, BotEvent::Tick);
    assert!(gone.contains(&Act::LeaveVoice) && gone.contains(&Act::StopPlaying));
    assert!(fm.station(room.state.server.id).unwrap().room.is_none());
}

#[test]
fn only_music_files_count() {
    assert!(is_music(&song("a.mp3", 10)));
    assert!(is_music(&Attachment { mime_type: "application/octet-stream".into(), ..song("b.FLAC", 10) }));
    assert!(!is_music(&Attachment { mime_type: "image/png".into(), ..song("c.png", 10) }));
    assert!(!is_music(&song("huge.mp3", commy_bot::voice::MAX_TRACK_BYTES + 1)));
}
