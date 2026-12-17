use chrono::{DateTime, Utc};
use commy_core::activity::{admits_media_set, admits_queue, admits_set, admits_step, fits_channel, media_fits_channel, pinned, present};
use commy_core::{Activity, ActivityMore, AnyInput, ChannelId, MediaWatch, PinnedActivity, QueueChange, ServerEvent, ServerState, UserId};
use serde::Serialize;

use crate::act::{not_timed_out, Act};

pub const UNSUPPORTED_SOURCE: &str = "pick a YouTube link or a direct https link to an .mp4, .webm or .ogg file";

pub const UNSUPPORTED_MEDIA: &str = "that title cannot be shared from this media server";

pub const ACTIVITIES_OFF: &str = "Activities are turned off in this server's settings";

pub const NOT_IN_A_CALL: &str = "that cannot be shared in a call yet";

pub const QUEUE_NOT_ALLOWED: &str = "that cannot go in the queue right now";

pub const PLEX_ONLY: &str = "this channel only plays Plex";

pub const WATCH_ONLY: &str = "this channel is for watching together";

pub const LISTEN_ONLY: &str = "this channel is for listening together";

pub const UNSUPPORTED_SONG: &str = "pick a YouTube link, a direct https link to a song, or an attached song";

pub const UNSUPPORTED_TRIVIA: &str = "pick a question pack, 1 to 30 questions and 5 to 60 seconds each";

pub const SAY_SEAT_AGAIN_SECS: u64 = 5;

pub const NOT_AN_ACTIVITY_CHANNEL: &str = "auto-play is only in activity channels";

fn not_for_this_channel(state: &ServerState, channel: ChannelId) -> String {
    match pinned(state, channel) {
        None => ACTIVITIES_OFF,
        Some(PinnedActivity::Plex) => PLEX_ONLY,
        Some(PinnedActivity::Watch) => WATCH_ONLY,
        Some(PinnedActivity::Listen) => LISTEN_ONLY,
    }
    .into()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum HeardInput {
    Input(AnyInput),
    Queue { queue: QueueChange },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InputView {
    pub server: String,
    pub channel: String,
    pub seq: u64,
    pub input: HeardInput,
    pub by: String,
}

fn refusal(starting: bool, running: bool) -> String {
    match (starting, running) {
        (true, true) => "another activity is already running in this channel",
        (false, true) => "only the person who started it or a moderator can end it",
        (false, false) => "nothing is running in this channel",
        (true, false) => "you are not in this voice channel",
    }
    .into()
}

fn running_here(state: &ServerState, channel: ChannelId) -> bool {
    state.activities.contains_key(&channel) || state.media_watches.contains_key(&channel)
}

pub fn set(state: &ServerState, me: UserId, channel: ChannelId, activity: Option<Activity>, now: DateTime<Utc>) -> Act<ServerEvent> {
    not_timed_out(state, me, now)?;
    if activity.as_ref().is_some_and(|a| !fits_channel(state, channel, a)) {
        return Err(not_for_this_channel(state, channel));
    }
    if let Some(bad) = activity.as_ref().filter(|a| !a.valid()) {
        return Err(match bad.more {
            Some(ActivityMore::Listen) => UNSUPPORTED_SONG,
            Some(ActivityMore::Trivia { .. }) => UNSUPPORTED_TRIVIA,
            None => UNSUPPORTED_SOURCE,
        }
        .into());
    }
    if !admits_set(state, me, channel, activity.as_ref()) {
        let running = if activity.is_some() { running_here(state, channel) } else { state.activities.contains_key(&channel) };
        return Err(refusal(activity.is_some(), running));
    }
    Ok(ServerEvent::ActivitySet { server: state.server.id, channel, activity, by: me })
}

pub fn set_media(state: &ServerState, me: UserId, channel: ChannelId, watch: Option<MediaWatch>, now: DateTime<Utc>) -> Act<ServerEvent> {
    not_timed_out(state, me, now)?;
    if watch.as_ref().is_some_and(|w| !media_fits_channel(state, channel, w)) {
        return Err(not_for_this_channel(state, channel));
    }
    if watch.as_ref().is_some_and(|w| !w.valid()) {
        return Err(UNSUPPORTED_MEDIA.into());
    }
    if !admits_media_set(state, me, channel, watch.as_ref()) {
        let running = if watch.is_some() { running_here(state, channel) } else { state.media_watches.contains_key(&channel) };
        return Err(refusal(watch.is_some(), running));
    }
    Ok(ServerEvent::MediaWatchSet { server: state.server.id, channel, watch, by: me })
}

pub fn input(state: &ServerState, me: UserId, channel: ChannelId, seq: u64, input: AnyInput, now: DateTime<Utc>) -> Act<ServerEvent> {
    not_timed_out(state, me, now)?;
    let (input, quiz) = input.into_parts();
    if !admits_step(state, me, channel, &input, quiz.as_ref()) {
        return Err("that is not possible in the running activity".into());
    }
    Ok(ServerEvent::ActivityInput { server: state.server.id, channel, seq, input, by: me, quiz })
}

pub fn queue(state: &ServerState, me: UserId, channel: ChannelId, seq: u64, change: QueueChange, now: DateTime<Utc>) -> Act<ServerEvent> {
    not_timed_out(state, me, now)?;
    if !admits_queue(state, me, channel, &change) {
        return Err(QUEUE_NOT_ALLOWED.into());
    }
    Ok(ServerEvent::ActivityQueue { server: state.server.id, channel, seq, change, by: me })
}

pub fn autoplay_set(state: &ServerState, me: UserId, channel: ChannelId, on: bool, now: DateTime<Utc>) -> Act<ServerEvent> {
    not_timed_out(state, me, now)?;
    if pinned(state, channel).is_none() {
        return Err(NOT_AN_ACTIVITY_CHANNEL.into());
    }
    if !present(state, me, channel) {
        return Err("you are not in this voice channel".into());
    }
    Ok(ServerEvent::ChannelAutoplaySet { server: state.server.id, channel, on, by: me })
}

pub fn heard_input(state: &ServerState, my_channel: ChannelId, event: &ServerEvent) -> Option<InputView> {
    let (server, channel, seq, by, heard) = match event {
        ServerEvent::ActivityInput { server, channel, seq, input, by, quiz } => {
            let heard = admits_step(state, *by, *channel, input, quiz.as_ref()).then(|| HeardInput::Input(AnyInput::of(input, quiz.as_ref())));
            (*server, *channel, *seq, *by, heard)
        }
        ServerEvent::ActivityQueue { server, channel, seq, change, by } => {
            (*server, *channel, *seq, *by, admits_queue(state, *by, *channel, change).then(|| HeardInput::Queue { queue: change.clone() }))
        }
        _ => return None,
    };
    if channel != my_channel || server != state.server.id {
        return None;
    }
    Some(InputView { server: server.to_string(), channel: channel.to_string(), seq, input: heard?, by: by.to_string() })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceSeen {
    channel: Option<ChannelId>,
    flags: (bool, bool),
    screen: Option<ChannelId>,
    started_a_run: bool,
}

pub fn voice_seen(state: &ServerState, user: UserId) -> VoiceSeen {
    let channel = state.voice_states.get(&user).copied();
    let started_a_run = channel.is_some_and(|room| !runs_started_by(state, user, room).is_empty());
    VoiceSeen { channel, flags: state.voice_flags(user), screen: screen_shown(state, user), started_a_run }
}

fn screen_shown(state: &ServerState, user: UserId) -> Option<ChannelId> {
    state.devices_of(user).iter().find_map(|device| device.screen)
}

fn screen_arrived(state: &ServerState, user: UserId, room: ChannelId, before: VoiceSeen, heard: &ServerEvent) -> bool {
    let asks = matches!(heard, ServerEvent::DeviceAnnounce { voice: None, screen: Some(at), .. } if *at == room);
    asks && before.screen != Some(room) && screen_shown(state, user) == Some(room)
}

pub fn voice_subject(event: &ServerEvent) -> Option<UserId> {
    match event {
        ServerEvent::VoiceState { user, .. } | ServerEvent::DeviceAnnounce { user, .. } | ServerEvent::VoiceMove { user, .. } => Some(*user),
        _ => None,
    }
}

pub fn runs_for_newcomer(state: &ServerState, me: UserId, before: VoiceSeen, heard: &ServerEvent) -> Vec<ServerEvent> {
    let Some(user) = voice_subject(heard) else { return Vec::new() };
    let Some(room) = state.voice_states.get(&user).copied() else { return Vec::new() };
    let moved_in = before.channel != Some(room);
    let said_again = matches!(heard, ServerEvent::VoiceState { channel: Some(c), muted, deafened, .. } if *c == room && before.flags == (*muted, *deafened));
    let new_screen = screen_arrived(state, user, room, before, heard);
    if (user == me && !new_screen) || !(moved_in || said_again || new_screen) || !present(state, me, room) {
        return Vec::new();
    }
    runs_started_by(state, me, room)
}

pub fn runs_for_heir(state: &ServerState, me: UserId, before: VoiceSeen, heard: &ServerEvent) -> Vec<ServerEvent> {
    let Some(user) = voice_subject(heard) else { return Vec::new() };
    let Some(room) = before.channel.filter(|_| before.started_a_run) else { return Vec::new() };
    if user == me || state.voice_states.get(&user) == Some(&room) || !present(state, me, room) {
        return Vec::new();
    }
    runs_started_by(state, me, room)
}

pub fn runs_to_hand_over(state: &ServerState, me: UserId, before: VoiceSeen, heard: &ServerEvent) -> Vec<ServerEvent> {
    let mut runs = runs_for_newcomer(state, me, before, heard);
    runs.extend(runs_for_heir(state, me, before, heard));
    runs
}

fn runs_started_by(state: &ServerState, starter: UserId, channel: ChannelId) -> Vec<ServerEvent> {
    let server = state.server.id;
    let activity = state.activities.get(&channel).filter(|a| a.starter == starter).map(|a| ServerEvent::ActivitySet {
        server,
        channel,
        activity: Some(a.clone()),
        by: starter,
    });
    let media = state.media_watches.get(&channel).filter(|w| w.starter == starter).map(|w| ServerEvent::MediaWatchSet {
        server,
        channel,
        watch: Some(w.clone()),
        by: starter,
    });
    activity.into_iter().chain(media).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::server::{ChannelKind, Member};
    use commy_core::{ActivityInput, ActivityKind, QuizInput, Server, WatchSource};

    fn room() -> (ServerState, ChannelId, UserId, UserId) {
        let owner = UserId::new();
        let member = UserId::new();
        let mut state = ServerState::new(Server::new("Hangout", owner));
        state.server.members.push(Member { user: member, nickname: None, roles: vec![], joined_at: Utc::now(), timeout: None });
        state.server.activities_enabled = true;
        let voice = state.server.channels.iter().find(|c| c.kind == ChannelKind::Voice).map(|c| c.id).unwrap();
        for user in [owner, member] {
            let event = ServerEvent::VoiceState { user, channel: Some(voice), muted: false, deafened: false, since: None };
            state.apply(event).unwrap();
        }
        (state, voice, owner, member)
    }

    fn film(starter: UserId) -> Activity {
        let source = WatchSource::YouTube { video: "dQw4w9WgXcQ".into() };
        Activity { id: "run-1".into(), kind: ActivityKind::Watch { source }, starter, started_at: 1, more: None }
    }

    #[test]
    fn starting_follows_the_server_switch_and_the_source_rules() {
        let (mut state, voice, _, member) = room();
        let now = Utc::now();
        let event = set(&state, member, voice, Some(film(member)), now).unwrap();
        assert!(matches!(event, ServerEvent::ActivitySet { by, activity: Some(_), .. } if by == member));
        let bad = Activity { kind: ActivityKind::Watch { source: WatchSource::YouTube { video: "nope".into() } }, ..film(member) };
        assert_eq!(set(&state, member, voice, Some(bad), now), Err(UNSUPPORTED_SOURCE.into()));
        assert!(set(&state, member, voice, None, now).is_err(), "nothing to end yet");
        state.server.activities_enabled = false;
        assert!(set(&state, member, voice, Some(film(member)), now).unwrap_err().contains("turned off"));
    }

    #[test]
    fn inputs_need_a_run_and_reach_only_the_same_channel() {
        let (mut state, voice, owner, member) = room();
        let now = Utc::now();
        let play = ActivityInput::Playback { playing: true, position: 3.0, at: 1 };
        assert!(input(&state, member, voice, 1, play.clone().into(), now).is_err(), "no run yet");
        state.apply(set(&state, owner, voice, Some(film(owner)), now).unwrap()).unwrap();
        let event = input(&state, member, voice, 2, play.clone().into(), now).unwrap();
        let view = heard_input(&state, voice, &event).unwrap();
        assert_eq!(view.seq, 2);
        assert_eq!(view.by, member.to_string());
        assert_eq!(view.input, HeardInput::Input(play.into()));
        assert_eq!(heard_input(&state, ChannelId::new(), &event), None);
        let stranger = ServerEvent::ActivityInput { server: state.server.id, channel: voice, seq: 3, input: ActivityInput::Join, by: UserId::new(), quiz: None };
        assert_eq!(heard_input(&state, voice, &stranger), None);
    }

    fn queued(video: &str) -> QueueChange {
        QueueChange::Add { source: WatchSource::YouTube { video: video.into() }, title: "Song".into(), media: None }
    }

    #[test]
    fn queue_changes_need_a_watch_run_and_reach_only_the_same_channel() {
        let (mut state, voice, owner, member) = room();
        let now = Utc::now();
        assert_eq!(queue(&state, member, voice, 1, queued("dQw4w9WgXcQ"), now), Err(QUEUE_NOT_ALLOWED.into()), "no run yet");
        state.apply(set(&state, owner, voice, Some(film(owner)), now).unwrap()).unwrap();
        let event = queue(&state, member, voice, 2, queued("dQw4w9WgXcQ"), now).unwrap();
        let view = heard_input(&state, voice, &event).unwrap();
        assert_eq!(view.seq, 2);
        assert_eq!(view.input, HeardInput::Queue { queue: queued("dQw4w9WgXcQ") });
        assert_eq!(heard_input(&state, ChannelId::new(), &event), None);
        assert!(queue(&state, member, voice, 3, queued("nope"), now).is_err(), "only real videos go in");
        let lineup = QueueChange::Lineup { items: vec![] };
        assert!(queue(&state, member, voice, 4, lineup.clone(), now).is_err(), "only the starter sends the lineup");
        assert!(queue(&state, owner, voice, 5, lineup, now).is_ok());
        let stranger = ServerEvent::ActivityQueue { server: state.server.id, channel: voice, seq: 6, change: queued("dQw4w9WgXcQ"), by: UserId::new() };
        assert_eq!(heard_input(&state, voice, &stranger), None);
    }

    fn plex_film(starter: UserId) -> MediaWatch {
        let media = commy_core::MediaItem { provider: "plex".into(), library: "a1b2c3d4e5".into(), item: "4512".into(), title: "Night Train".into() };
        MediaWatch { id: "run-9".into(), media, starter, started_at: 1, listen: false, note: None }
    }

    #[test]
    fn a_media_watch_starts_ends_and_takes_playback_like_any_watch() {
        let (mut state, voice, owner, member) = room();
        let now = Utc::now();
        assert_eq!(set_media(&state, owner, voice, None, now), Err("nothing is running in this channel".into()));
        let event = set_media(&state, owner, voice, Some(plex_film(owner)), now).unwrap();
        assert!(matches!(event, ServerEvent::MediaWatchSet { by, watch: Some(_), .. } if by == owner));
        state.apply(event).unwrap();
        let play = ActivityInput::Playback { playing: true, position: 12.0, at: 1 };
        let heard = input(&state, member, voice, 1, play.clone().into(), now).unwrap();
        assert_eq!(heard_input(&state, voice, &heard).unwrap().input, HeardInput::Input(play.into()));
        assert!(input(&state, member, voice, 2, ActivityInput::Move { cell: 1 }.into(), now).is_err());
        assert_eq!(set_media(&state, member, voice, Some(plex_film(member)), now), Err("another activity is already running in this channel".into()));
        assert!(set(&state, member, voice, Some(film(member)), now).is_err(), "a video cannot replace someone else's media watch");
        assert!(set_media(&state, member, voice, None, now).is_ok(), "anyone in the room can end a watch");
        assert!(set_media(&state, owner, voice, None, now).is_ok());
    }

    #[test]
    fn a_media_watch_needs_a_real_title_and_activities_on() {
        let (mut state, voice, _, member) = room();
        let now = Utc::now();
        let mut bad = plex_film(member);
        bad.media.item = "../etc".into();
        assert_eq!(set_media(&state, member, voice, Some(bad), now), Err(UNSUPPORTED_MEDIA.into()));
        state.server.activities_enabled = false;
        assert_eq!(set_media(&state, member, voice, Some(plex_film(member)), now), Err(ACTIVITIES_OFF.into()));
    }

    fn walk_in(state: &mut ServerState, user: UserId, channel: Option<ChannelId>, muted: bool) -> (VoiceSeen, ServerEvent) {
        if !state.server.members.iter().any(|m| m.user == user) {
            state.server.members.push(Member { user, nickname: None, roles: vec![], joined_at: Utc::now(), timeout: None });
        }
        let before = voice_seen(state, user);
        let event = ServerEvent::VoiceState { user, channel, muted, deafened: false, since: None };
        state.apply(event.clone()).unwrap();
        (before, event)
    }

    #[test]
    fn the_starter_hands_a_running_watch_to_whoever_walks_in_later() {
        let (mut state, voice, owner, member) = room();
        let late = UserId::new();
        let now = Utc::now();
        let mut theirs = state.clone();
        state.apply(set(&state, owner, voice, Some(film(owner)), now).unwrap()).unwrap();
        let (before, heard) = walk_in(&mut state, late, Some(voice), false);
        let sent = runs_for_newcomer(&state, owner, before, &heard);
        assert_eq!(sent, vec![ServerEvent::ActivitySet { server: state.server.id, channel: voice, activity: Some(film(owner)), by: owner }]);
        assert!(runs_for_newcomer(&state, member, before, &heard).is_empty(), "only the starter can send it");
        assert!(runs_for_newcomer(&state, late, before, &heard).is_empty(), "nobody answers their own arrival");
        walk_in(&mut theirs, late, Some(voice), false);
        theirs.apply(sent[0].clone()).unwrap();
        assert_eq!(theirs.activities.get(&voice), Some(&film(owner)), "the late device takes it as the running watch");
    }

    #[test]
    fn the_heir_says_the_watch_again_when_its_starter_leaves_so_older_apps_keep_it() {
        let (mut state, voice, owner, member) = room();
        let third = UserId::new();
        walk_in(&mut state, third, Some(voice), false);
        let now = Utc::now();
        state.apply(set(&state, owner, voice, Some(film(owner)), now).unwrap()).unwrap();
        for watcher in [member, third] {
            state.apply(input(&state, watcher, voice, 1, ActivityInput::Join.into(), now).unwrap()).unwrap();
        }
        let mut older = state.clone();
        let (before, left) = walk_in(&mut state, owner, None, false);
        let heir = member.min(third);
        let bystander = member.max(third);
        let sent = runs_to_hand_over(&state, heir, before, &left);
        let carried = Activity { starter: heir, ..film(owner) };
        assert_eq!(sent, vec![ServerEvent::ActivitySet { server: state.server.id, channel: voice, activity: Some(carried.clone()), by: heir }]);
        assert!(runs_to_hand_over(&state, bystander, before, &left).is_empty(), "only the heir says it");
        assert!(runs_to_hand_over(&state, owner, before, &left).is_empty());
        walk_in(&mut older, owner, None, false);
        older.activities.remove(&voice);
        assert_eq!(older.apply(sent[0].clone()), Ok(true), "an app that ended it takes the heir's watch");
        assert_eq!(state.apply(sent[0].clone()), Ok(false), "an app that already handed it on changes nothing");
        assert_eq!(older.activities.get(&voice), state.activities.get(&voice));
    }

    #[test]
    fn nobody_says_it_again_when_someone_else_leaves() {
        let (mut state, voice, owner, member) = room();
        let now = Utc::now();
        state.apply(set(&state, owner, voice, Some(film(owner)), now).unwrap()).unwrap();
        let (before, left) = walk_in(&mut state, member, None, false);
        assert!(runs_to_hand_over(&state, owner, before, &left).is_empty());
        let (before, muted) = walk_in(&mut state, owner, Some(voice), true);
        assert!(runs_to_hand_over(&state, member, before, &muted).is_empty());
    }

    #[test]
    fn a_device_coming_back_gets_it_again_but_a_mute_does_not() {
        let (mut state, voice, owner, member) = room();
        let now = Utc::now();
        state.apply(set_media(&state, owner, voice, Some(plex_film(owner)), now).unwrap()).unwrap();
        let (before, again) = walk_in(&mut state, member, Some(voice), false);
        assert!(matches!(runs_for_newcomer(&state, owner, before, &again).as_slice(), [ServerEvent::MediaWatchSet { watch: Some(_), .. }]));
        let (before, muted) = walk_in(&mut state, member, Some(voice), true);
        assert!(runs_for_newcomer(&state, owner, before, &muted).is_empty());
        let (before, left) = walk_in(&mut state, member, None, true);
        assert!(runs_for_newcomer(&state, owner, before, &left).is_empty());
        let elsewhere = state.server.channels.iter().find(|c| c.id != voice).map(|c| c.id).unwrap();
        let (before, away) = walk_in(&mut state, member, Some(elsewhere), false);
        assert!(runs_for_newcomer(&state, owner, before, &away).is_empty());
    }

    #[test]
    fn a_device_that_takes_its_seat_before_saying_so_still_gets_the_watch() {
        let (mut state, voice, owner, _) = room();
        let late = UserId::new();
        let now = Utc::now();
        state.apply(set(&state, owner, voice, Some(film(owner)), now).unwrap()).unwrap();
        state.server.members.push(Member { user: late, nickname: None, roles: vec![], joined_at: Utc::now(), timeout: None });
        let before = voice_seen(&state, late);
        let device = ServerEvent::DeviceAnnounce { server: state.server.id, user: late, node: "ab".repeat(32), voice: Some(voice), since: None, screen: None };
        state.apply(device.clone()).unwrap();
        assert_eq!(state.voice_states.get(&late), Some(&voice), "the device announcement seats them");
        assert!(matches!(runs_for_newcomer(&state, owner, before, &device).as_slice(), [ServerEvent::ActivitySet { activity: Some(_), .. }]));
        let before = voice_seen(&state, late);
        let unseated = ServerEvent::DeviceAnnounce { server: state.server.id, user: late, node: "ab".repeat(32), voice: Some(voice), since: None, screen: None };
        state.apply(unseated.clone()).unwrap();
        assert!(runs_for_newcomer(&state, owner, before, &unseated).is_empty(), "a repeat device announcement sends nothing");
        let (before, said) = walk_in(&mut state, late, Some(voice), false);
        assert_eq!(runs_for_newcomer(&state, owner, before, &said).len(), 1, "their own voice news still does");
    }

    fn show_screen(state: &mut ServerState, user: UserId, room: ChannelId) -> (VoiceSeen, ServerEvent) {
        let before = voice_seen(state, user);
        let screen = ServerEvent::DeviceAnnounce { server: state.server.id, user, node: "cd".repeat(32), voice: None, since: None, screen: Some(room) };
        state.apply(screen.clone()).unwrap();
        (before, screen)
    }

    #[test]
    fn a_tv_that_becomes_the_screen_later_gets_the_running_watch() {
        let (mut state, voice, owner, member) = room();
        let now = Utc::now();
        state.apply(set(&state, owner, voice, Some(film(owner)), now).unwrap()).unwrap();
        let (before, theirs) = show_screen(&mut state, member, voice);
        assert!(matches!(runs_for_newcomer(&state, owner, before, &theirs).as_slice(), [ServerEvent::ActivitySet { activity: Some(_), .. }]));
        assert!(runs_for_newcomer(&state, member, before, &theirs).is_empty(), "only the starter can send it");
        let (before, again) = show_screen(&mut state, member, voice);
        assert!(runs_for_newcomer(&state, owner, before, &again).is_empty(), "a screen saying it is still here sends nothing");
        let (before, own) = show_screen(&mut state, owner, voice);
        assert_eq!(runs_for_newcomer(&state, owner, before, &own).len(), 1, "the starter's own TV gets it too");
    }

    #[test]
    fn queue_changes_read_as_one_queue_key_for_the_ui() {
        let view = HeardInput::Queue { queue: QueueChange::Skip { run: "run-1".into() } };
        assert_eq!(serde_json::to_string(&view).unwrap(), r#"{"queue":{"skip":{"run":"run-1"}}}"#);
        assert_eq!(serde_json::to_string(&HeardInput::Input(ActivityInput::Join.into())).unwrap(), r#""join""#);
    }

    #[test]
    fn activity_channels_play_their_own_kind_with_the_switch_off() {
        let (mut state, voice, owner, member) = room();
        state.server.activities_enabled = false;
        let now = Utc::now();
        assert_eq!(set(&state, member, voice, Some(film(member)), now), Err(ACTIVITIES_OFF.into()));
        assert_eq!(autoplay_set(&state, member, voice, false, now), Err(NOT_AN_ACTIVITY_CHANNEL.into()));
        let sid = state.server.id;
        let pin = |kind| ServerEvent::ChannelActivitySet { server: sid, channel: voice, activity: Some(commy_core::ChannelActivity::new(kind)) };
        state.apply(pin(PinnedActivity::Plex)).unwrap();
        assert_eq!(set(&state, member, voice, Some(film(member)), now), Err(PLEX_ONLY.into()));
        let event = autoplay_set(&state, member, voice, false, now).unwrap();
        assert!(matches!(event, ServerEvent::ChannelAutoplaySet { on: false, by, .. } if by == member));
        state.apply(event).unwrap();
        assert!(!state.server.channel(voice).unwrap().activity().unwrap().autoplay());
        state.apply(pin(PinnedActivity::Watch)).unwrap();
        assert!(set(&state, member, voice, Some(film(member)), now).is_ok());
        let leave = ServerEvent::VoiceState { user: owner, channel: None, muted: false, deafened: false, since: None };
        state.apply(leave).unwrap();
        assert!(autoplay_set(&state, owner, voice, true, now).is_err(), "only people in the room flip auto-play");
    }

    #[test]
    fn a_bad_song_or_quiz_says_what_to_pick() {
        let (state, voice, _, member) = room();
        let now = Utc::now();
        let song = |url: &str| Activity {
            kind: ActivityKind::Watch { source: WatchSource::Link { url: url.into() } },
            more: Some(ActivityMore::Listen),
            ..film(member)
        };
        assert!(set(&state, member, voice, Some(song("https://cdn.example/a.mp3")), now).is_ok());
        assert_eq!(set(&state, member, voice, Some(song("https://cdn.example/a.txt")), now), Err(UNSUPPORTED_SONG.into()));
        let quiz = Activity {
            kind: ActivityKind::quiz_stand_in(),
            more: Some(ActivityMore::Trivia { pack: "Science".into(), rounds: 0, seconds: 20 }),
            ..film(member)
        };
        assert_eq!(set(&state, member, voice, Some(quiz), now), Err(UNSUPPORTED_TRIVIA.into()));
    }

    #[test]
    fn a_listen_channel_turns_away_films() {
        let (mut state, voice, _, member) = room();
        let sid = state.server.id;
        state.apply(ServerEvent::ChannelActivitySet { server: sid, channel: voice, activity: Some(commy_core::ChannelActivity::new(PinnedActivity::Listen)) }).unwrap();
        assert_eq!(set(&state, member, voice, Some(film(member)), Utc::now()), Err(LISTEN_ONLY.into()));
    }

    #[test]
    fn quiz_steps_ride_beside_a_plain_join_and_read_back_as_one_input() {
        let (mut state, voice, owner, member) = room();
        let now = Utc::now();
        let trivia = Activity {
            kind: ActivityKind::quiz_stand_in(),
            more: Some(ActivityMore::Trivia { pack: "Science".into(), rounds: 5, seconds: 20 }),
            ..film(owner)
        };
        state.apply(set(&state, owner, voice, Some(trivia), now).unwrap()).unwrap();
        let ask: AnyInput = serde_json::from_str(r#"{"ask":{"round":1,"question":"Q?","choices":["a","b"],"ends_at":9,"scores":[]}}"#).unwrap();
        assert!(matches!(ask, AnyInput::Quiz(QuizInput::Ask { round: 1, .. })));
        assert!(input(&state, member, voice, 1, ask.clone(), now).is_err(), "only the host asks");
        let event = input(&state, owner, voice, 1, ask.clone(), now).unwrap();
        assert!(matches!(&event, ServerEvent::ActivityInput { input: ActivityInput::Join, quiz: Some(QuizInput::Ask { .. }), .. }));
        let heard = heard_input(&state, voice, &event).unwrap();
        assert_eq!(serde_json::to_value(&heard.input).unwrap(), serde_json::to_value(&ask).unwrap());
        let answer = AnyInput::from(QuizInput::Answer { round: 1, choice: 1 });
        assert!(input(&state, member, voice, 2, answer, now).is_ok());
        assert!(input(&state, member, voice, 3, ActivityInput::Playback { playing: true, position: 1.0, at: 1 }.into(), now).is_err());
        assert_eq!(serde_json::from_str::<AnyInput>(r#""join""#).unwrap(), AnyInput::Activity(ActivityInput::Join));
    }
}
