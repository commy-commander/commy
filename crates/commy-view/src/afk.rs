use crate::act;
use commy_core::{ChannelId, Permissions, ServerState, UserId};

pub const DEFAULT_TIMEOUT_MINUTES: u32 = 10;

pub const MAX_TIMEOUT_MINUTES: u32 = 240;

const NO_TIMEOUT: i64 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleVoice {
    Stay,
    MoveTo(ChannelId),
    Leave,
}

pub fn clamp_timeout_minutes(minutes: u32) -> u32 {
    minutes.min(MAX_TIMEOUT_MINUTES)
}

pub fn voice_timeout_secs(personal_secs: i64, server_minutes: Option<u32>) -> i64 {
    let server = server_minutes.map_or(NO_TIMEOUT, |m| m as i64 * 60);
    match (personal_secs > NO_TIMEOUT, server > NO_TIMEOUT) {
        (true, true) => personal_secs.min(server),
        (true, false) => personal_secs,
        (false, true) => server,
        (false, false) => NO_TIMEOUT,
    }
}

pub fn idle_voice_step(
    state: &ServerState,
    perms: Permissions,
    me: UserId,
    ours: &str,
    current: ChannelId,
    idle_secs: i64,
    timeout_secs: i64,
) -> IdleVoice {
    if timeout_secs <= NO_TIMEOUT || idle_secs < timeout_secs || !voice_is_here(state, me, ours, current) {
        return IdleVoice::Stay;
    }
    let joinable_afk = state
        .server
        .afk_channel()
        .filter(|afk| *afk == current || act::join_voice(state, perms, me, *afk).is_ok());
    match joinable_afk {
        Some(afk) if afk == current => IdleVoice::Stay,
        Some(afk) => IdleVoice::MoveTo(afk),
        None if state.server.afk_timeout_minutes.is_some() => IdleVoice::Leave,
        None => IdleVoice::Stay,
    }
}

pub fn parked_in_afk(state: &ServerState, channel: ChannelId) -> bool {
    state.server.afk_channel() == Some(channel)
}

pub const CAMERA_OFF_WHILE_AFK: &str = "You're AFK. Join another voice room to turn your camera on.";

pub fn camera_allowed(state: &ServerState, channel: ChannelId) -> Result<(), &'static str> {
    if parked_in_afk(state, channel) {
        Err(CAMERA_OFF_WHILE_AFK)
    } else {
        Ok(())
    }
}

pub fn shown_voice_flags(state: &ServerState, user: UserId) -> (bool, bool) {
    let parked = state.voice_states.get(&user).is_some_and(|channel| parked_in_afk(state, *channel));
    if parked {
        (true, true)
    } else {
        state.voice_flags(user)
    }
}

pub fn idle_secs(now: i64, last_ui: i64, last_voice: Option<i64>, sharing: bool) -> i64 {
    if sharing {
        return 0;
    }
    now - last_voice.map_or(last_ui, |voice| voice.max(last_ui))
}

fn voice_is_here(state: &ServerState, me: UserId, ours: &str, current: ChannelId) -> bool {
    state.voice_states.get(&me) == Some(&current) && state.voice_device(me).is_none_or(|node| node.eq_ignore_ascii_case(ours))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::{Server, ServerEvent, UserProfile};

    const OURS: &str = "abababababababababababababababababababababababababababababababab";
    const OTHER: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

    fn hangout() -> (ServerState, UserId, ChannelId, ChannelId) {
        let owner = UserId::new();
        let mut state = ServerState::new(Server::new("Hangout", owner));
        let member = UserProfile::new("friend");
        let id = member.id;
        state.apply(ServerEvent::MemberJoin { server: state.server.id, profile: member }).unwrap();
        let room = |name: &str| state.server.channels.iter().find(|c| c.name == name).unwrap().id;
        let (general, afk) = (room("General"), room("AFK"));
        (state, id, general, afk)
    }

    fn in_voice(state: &mut ServerState, me: UserId, node: &str, room: ChannelId) {
        let server = state.server.id;
        let since = state.voice_join_stamp(me, 1_000);
        state.apply(ServerEvent::VoiceState { user: me, channel: Some(room), muted: false, deafened: false, since: Some(1) }).unwrap();
        state.apply(ServerEvent::DeviceAnnounce { server, user: me, node: node.into(), voice: Some(room), since: Some(since), screen: None }).unwrap();
    }

    fn step(state: &ServerState, me: UserId, current: ChannelId, idle_secs: i64, timeout_secs: i64) -> IdleVoice {
        let mut state = state.clone();
        if state.voice_states.get(&me).is_none() {
            in_voice(&mut state, me, OURS, current);
        }
        idle_voice_step(&state, state.server.permissions_for(me), me, OURS, current, idle_secs, timeout_secs)
    }

    #[test]
    fn an_idle_device_never_pulls_us_out_of_voice_we_joined_on_another_device() {
        let (mut state, me, general, afk) = hangout();
        let perms = state.server.permissions_for(me);
        in_voice(&mut state, me, OURS, general);
        assert_eq!(idle_voice_step(&state, perms, me, OURS, general, 15 * 3600, 600), IdleVoice::MoveTo(afk));
        in_voice(&mut state, me, OTHER, general);
        assert_eq!(idle_voice_step(&state, perms, me, OURS, general, 15 * 3600, 600), IdleVoice::Stay, "same room, other device");
        in_voice(&mut state, me, OTHER, afk);
        assert_eq!(idle_voice_step(&state, perms, me, OURS, general, 15 * 3600, 600), IdleVoice::Stay, "other room, other device");
    }

    #[test]
    fn only_the_afk_room_counts_as_parked() {
        let (mut state, _, general, afk) = hangout();
        assert!(parked_in_afk(&state, afk));
        assert!(!parked_in_afk(&state, general));
        let sid = state.server.id;
        state.apply(ServerEvent::AfkChannelSet { server: sid, channel: None }).unwrap();
        assert!(!parked_in_afk(&state, afk), "with AFK turned off the room is an ordinary voice room");
    }

    #[test]
    fn everyone_in_the_afk_room_shows_muted_and_deafened() {
        let (mut state, me, general, afk) = hangout();
        let sit = |state: &mut ServerState, room: ChannelId, muted: bool| {
            state.apply(ServerEvent::VoiceState { user: me, channel: Some(room), muted, deafened: false, since: Some(1) }).unwrap();
        };
        sit(&mut state, afk, false);
        assert_eq!(shown_voice_flags(&state, me), (true, true));
        sit(&mut state, general, false);
        assert_eq!(shown_voice_flags(&state, me), (false, false), "their own choice comes back in another room");
        sit(&mut state, general, true);
        assert_eq!(shown_voice_flags(&state, me), (true, false));
        let server = state.server.id;
        state.apply(ServerEvent::AfkChannelSet { server, channel: None }).unwrap();
        sit(&mut state, afk, false);
        assert_eq!(shown_voice_flags(&state, me), (false, false), "with AFK turned off the room is an ordinary voice room");
    }

    #[test]
    fn the_camera_stays_off_in_the_afk_room() {
        let (mut state, _, general, afk) = hangout();
        assert_eq!(camera_allowed(&state, afk), Err(CAMERA_OFF_WHILE_AFK));
        assert_eq!(camera_allowed(&state, general), Ok(()));
        let server = state.server.id;
        state.apply(ServerEvent::AfkChannelSet { server, channel: None }).unwrap();
        assert_eq!(camera_allowed(&state, afk), Ok(()), "with AFK turned off the room is an ordinary voice room");
    }

    #[test]
    fn idle_time_runs_from_the_latest_activity() {
        assert_eq!(idle_secs(1_000, 400, Some(900), false), 100, "talking counts");
        assert_eq!(idle_secs(1_000, 950, Some(900), false), 50, "so does using the app");
        assert_eq!(idle_secs(1_000, 400, None, false), 600, "voice parked in AFK is not activity");
        assert_eq!(idle_secs(1_000, 0, None, true), 0, "sharing a screen always counts");
    }

    #[test]
    fn shorter_voice_timeout_wins() {
        assert_eq!(voice_timeout_secs(600, Some(5)), 300);
        assert_eq!(voice_timeout_secs(120, Some(5)), 120);
        assert_eq!(voice_timeout_secs(0, Some(1)), 60, "server limit applies even with yours off");
        assert_eq!(voice_timeout_secs(600, None), 600);
        assert_eq!(voice_timeout_secs(0, None), 0);
    }

    #[test]
    fn timeout_is_clamped() {
        assert_eq!(clamp_timeout_minutes(0), 0);
        assert_eq!(clamp_timeout_minutes(10), 10);
        assert_eq!(clamp_timeout_minutes(10_000), MAX_TIMEOUT_MINUTES);
    }

    #[test]
    fn an_idle_member_is_moved_to_afk_once_the_timeout_passes() {
        let (state, me, general, afk) = hangout();
        assert_eq!(step(&state, me, general, 599, 600), IdleVoice::Stay);
        assert_eq!(step(&state, me, general, 600, 600), IdleVoice::MoveTo(afk));
        assert_eq!(step(&state, me, general, 15 * 3600, 600), IdleVoice::MoveTo(afk));
    }

    #[test]
    fn a_member_already_in_afk_stays_there() {
        let (state, me, _, afk) = hangout();
        assert_eq!(step(&state, me, afk, 15 * 3600, 600), IdleVoice::Stay);
    }

    #[test]
    fn no_timeout_means_nobody_is_moved() {
        let (state, me, general, _) = hangout();
        assert_eq!(step(&state, me, general, 15 * 3600, 0), IdleVoice::Stay);
    }

    #[test]
    fn without_an_afk_room_only_a_server_limit_disconnects() {
        let (mut state, me, general, _) = hangout();
        let sid = state.server.id;
        state.apply(ServerEvent::AfkChannelSet { server: sid, channel: None }).unwrap();
        assert_eq!(step(&state, me, general, 15 * 3600, 600), IdleVoice::Stay);
        state.apply(ServerEvent::AfkTimeoutSet { server: sid, minutes: Some(15) }).unwrap();
        assert_eq!(step(&state, me, general, 15 * 3600, 600), IdleVoice::Leave);
    }

    #[test]
    fn a_full_afk_room_falls_back_to_the_server_limit() {
        let (mut state, me, general, afk) = hangout();
        let sid = state.server.id;
        let owner = state.server.owner;
        state.apply(ServerEvent::ChannelLimit { server: sid, channel: afk, user_limit: 1 }).unwrap();
        state.apply(ServerEvent::VoiceState { user: owner, channel: Some(afk), muted: false, deafened: false, since: None }).unwrap();
        assert_eq!(step(&state, me, general, 15 * 3600, 600), IdleVoice::Stay);
        state.apply(ServerEvent::AfkTimeoutSet { server: sid, minutes: Some(15) }).unwrap();
        assert_eq!(step(&state, me, general, 15 * 3600, 600), IdleVoice::Leave);
    }
}
