use crate::lock_or_recover::LockOrRecover;
use crate::state::App;
use commy_core::ids::CALL_SERVER;
use commy_core::{ChannelId, ServerEvent, ServerId, ServerState, UserId, UserProfile};
use tauri::{Emitter, Manager};

pub(crate) fn announcement(app: &App, server: ServerId) -> Option<ServerEvent> {
    let user = app.profile.lock_or_recover().as_ref().map(|p| p.id)?;
    let node = app.node_hex.lock_or_recover().clone()?;
    let (voice, since) = match app.voice_session.lock_or_recover().as_ref().filter(|s| s.server == server) {
        Some(session) => (Some(session.channel), Some(session.joined_ms)),
        None => (None, None),
    };
    Some(ServerEvent::DeviceAnnounce { server, user, node, voice, since, screen: None })
}

pub(crate) async fn announce(app: &App, server: ServerId) {
    if server == CALL_SERVER {
        return;
    }
    let Some(event) = announcement(app, server) else { return };
    if let Some(state) = app.servers.lock_or_recover().get_mut(&server) {
        let _ = state.apply(event.clone());
    }
    crate::broadcast_event(app, server, event).await;
}

pub(crate) fn picture_back(announce: Option<ServerEvent>) -> Option<ServerEvent> {
    let ServerEvent::DeviceAnnounce { server, user, node, voice: Some(room), since, .. } = announce? else { return None };
    Some(ServerEvent::DeviceAnnounce { server, user, node, voice: Some(room), since, screen: Some(room) })
}

pub(crate) async fn take_picture_back(app: &App, server: ServerId) -> bool {
    let Some(event) = picture_back(announcement(app, server)) else { return false };
    if let Some(state) = app.servers.lock_or_recover().get_mut(&server) {
        let _ = state.apply(event.clone());
    }
    crate::broadcast_event(app, server, event).await;
    true
}

fn has_sibling(state: &ServerState, me: UserId, ours: &str) -> bool {
    state.devices_of(me).iter().any(|d| !d.node.eq_ignore_ascii_case(ours))
}

pub(crate) async fn claim_profile_node(app: &App, server: ServerId) {
    let Some(me) = app.profile.lock_or_recover().clone() else { return };
    let Some(ours) = app.node_hex.lock_or_recover().clone() else { return };
    let siblings = app.servers.lock_or_recover().get(&server).is_some_and(|s| has_sibling(s, me.id, &ours));
    if siblings {
        let profile = app.announced(UserProfile { node: Some(ours), ..me });
        crate::broadcast_event(app, server, ServerEvent::MemberJoin { server, profile }).await;
    }
}

pub(crate) fn point_at_voice(state: &ServerState, profile: &mut UserProfile) {
    if let Some(node) = state.voice_device(profile.id) {
        profile.node = Some(node.to_string());
    }
}

pub(crate) fn takes_over(me: UserId, ours: &str, joined_ms: i64, event: &ServerEvent) -> bool {
    let ServerEvent::DeviceAnnounce { user, node, voice: Some(_), since: Some(since), .. } = event else { return false };
    *user == me && !node.eq_ignore_ascii_case(ours) && *since > joined_ms
}

pub(crate) fn greeting_from_sibling<'a>(me: UserId, ours: &str, event: &'a ServerEvent) -> Option<&'a str> {
    let ServerEvent::DeviceAnnounce { user, node, voice: None, .. } = event else { return None };
    (*user == me && !node.eq_ignore_ascii_case(ours)).then_some(node.as_str())
}

pub(crate) async fn on_announce(handle: &tauri::AppHandle, server: ServerId, event: &ServerEvent) {
    let ServerEvent::DeviceAnnounce { user, node, voice, .. } = event else { return };
    let app = handle.state::<App>();
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return };
    let ours = app.node_hex.lock_or_recover().clone().unwrap_or_default();
    let joined = app.voice_session.lock_or_recover().as_ref().filter(|s| s.server != CALL_SERVER).map(|s| s.joined_ms);
    if let Some(joined_ms) = joined {
        if takes_over(me, &ours, joined_ms, event) {
            hand_over(&app, handle).await;
            return;
        }
    }
    if let Some(sibling) = greeting_from_sibling(me, &ours, event) {
        let owed = app.voice_session.lock_or_recover().as_mut().filter(|s| s.server == server).is_some_and(|s| s.owes_sibling_answer(sibling));
        if owed {
            tracing::info!("telling our other device that we are in voice here");
            crate::liveness::keep_seat(&app).await;
        }
        return;
    }
    if *user != me && follow_device(&app, handle, server, *user, node, *voice, since_of(event)) {
        tracing::info!("answering {user}'s voice join with our seat");
        crate::liveness::keep_seat(&app).await;
    }
}

fn since_of(event: &ServerEvent) -> Option<i64> {
    match event {
        ServerEvent::DeviceAnnounce { since, .. } => *since,
        _ => None,
    }
}

pub(crate) use crate::view::voice_links::{link_outlived, new_join, same_link};

fn follow_device(
    app: &tauri::State<'_, App>,
    handle: &tauri::AppHandle,
    server: ServerId,
    user: UserId,
    node: &str,
    voice: Option<ChannelId>,
    since: Option<i64>,
) -> bool {
    let (here, answer) = {
        let mut session = app.voice_session.lock_or_recover();
        let Some(session) = session.as_mut().filter(|s| s.server == server) else { return false };
        let here = Some(session.channel) == voice;
        let answer = session.owes_answer(user, voice, since);
        let other_device = here && session.peer_node(user).is_some_and(|linked| !linked.eq_ignore_ascii_case(node));
        if session.link_outlived(user, node, voice, since) || other_device {
            tracing::info!("dropping the voice link to {user}: the device it went to left or joined again");
            session.detach_peer(user);
        }
        (here, answer)
    };
    if here {
        crate::react_to_voice_change(app, handle, server, user, voice);
    }
    answer
}

async fn hand_over(app: &App, handle: &tauri::AppHandle) {
    let Some(server) = app.voice_session.lock_or_recover().as_ref().map(|s| s.server) else { return };
    let Some(me) = app.profile.lock_or_recover().clone() else { return };
    crate::stop_voice_here(app, server, &me).await;
    announce(app, server).await;
    let _ = handle.emit("voice-elsewhere", server.to_string());
    let _ = handle.emit("server-event", server.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn announce_from(user: UserId, node: &str, voice: Option<ChannelId>, since: Option<i64>) -> ServerEvent {
        ServerEvent::DeviceAnnounce { server: ServerId::new(), user, node: node.into(), voice, since, screen: None }
    }

    #[test]
    fn only_the_device_in_voice_can_take_the_picture_back() {
        let (me, room) = (UserId::new(), ChannelId::new());
        let ours = "ab".repeat(32);
        assert_eq!(picture_back(Some(announce_from(me, &ours, None, None))), None);
        assert_eq!(picture_back(None), None);
        let Some(ServerEvent::DeviceAnnounce { voice, since, screen, .. }) = picture_back(Some(announce_from(me, &ours, Some(room), Some(7)))) else { panic!("a device in voice can ask") };
        assert_eq!((voice, since, screen), (Some(room), Some(7), Some(room)));
    }

    #[test]
    fn a_later_join_on_another_of_our_devices_takes_voice_over() {
        let (me, room) = (UserId::new(), ChannelId::new());
        let (ours, tablet) = ("ab".repeat(32), "cd".repeat(32));
        assert!(takes_over(me, &ours, 1_000, &announce_from(me, &tablet, Some(room), Some(2_000))));
        assert!(!takes_over(me, &ours, 3_000, &announce_from(me, &tablet, Some(room), Some(2_000))), "we joined after it");
        assert!(!takes_over(me, &ours, 1_000, &announce_from(me, &tablet, None, None)), "it is not in voice");
        assert!(!takes_over(me, &ours, 1_000, &announce_from(me, &ours.to_uppercase(), Some(room), Some(2_000))), "that is us");
        assert!(!takes_over(me, &ours, 1_000, &announce_from(UserId::new(), &tablet, Some(room), Some(2_000))), "someone else");
    }

    #[test]
    fn our_other_device_greeting_us_is_told_where_we_are() {
        let (me, room) = (UserId::new(), ChannelId::new());
        let (ours, phone) = ("ab".repeat(32), "cd".repeat(32));
        assert_eq!(greeting_from_sibling(me, &ours, &announce_from(me, &phone, None, None)), Some(phone.as_str()));
        assert_eq!(greeting_from_sibling(me, &ours, &announce_from(me, &phone, Some(room), Some(2_000))), None, "it joined voice itself");
        assert_eq!(greeting_from_sibling(me, &ours, &announce_from(me, &ours.to_uppercase(), None, None)), None, "that is us");
        assert_eq!(greeting_from_sibling(me, &ours, &announce_from(UserId::new(), &phone, None, None)), None, "someone else");
    }

    #[test]
    fn our_profile_points_at_the_device_in_voice() {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(commy_core::Server::new("s", owner.id));
        state.profiles.insert(owner.id, owner.clone());
        let sid = state.server.id;
        let room = state.server.channels.iter().find(|c| c.kind.is_voice()).unwrap().id;
        let tablet = "cd".repeat(32);
        let mut profile = UserProfile { node: Some("ab".repeat(32)), ..owner.clone() };
        point_at_voice(&state, &mut profile);
        assert_eq!(profile.node, Some("ab".repeat(32)), "nobody is in voice");
        state.apply(ServerEvent::VoiceState { user: owner.id, channel: Some(room), muted: false, deafened: false, since: None }).unwrap();
        state.apply(announce_from_server(sid, owner.id, &tablet, Some(room))).unwrap();
        assert!(has_sibling(&state, owner.id, &"ab".repeat(32)));
        assert!(!has_sibling(&state, owner.id, &tablet));
        point_at_voice(&state, &mut profile);
        assert_eq!(profile.node, Some(tablet));
    }

    #[test]
    fn a_link_ends_when_its_device_leaves_or_joins_again() {
        let (desktop, phone) = ("ab".repeat(32), "cd".repeat(32));
        let old = Some((desktop.as_str(), Duration::from_secs(60)));
        let recent = Some((desktop.as_str(), Duration::from_secs(6)));
        let fresh = Some((desktop.as_str(), Duration::from_secs(1)));
        assert!(link_outlived(old, false, &desktop.to_uppercase(), Some(1_000), None), "the linked device says it is not in our room");
        assert!(!link_outlived(old, false, &phone, Some(1_000), None), "another device of theirs is not in voice");
        assert!(!link_outlived(old, true, &desktop, Some(1_000), Some(1_000)), "the seat repeated");
        assert!(link_outlived(old, true, &desktop, Some(1_000), Some(9_000)), "the app restarted and joined again");
        assert!(link_outlived(recent, true, &desktop, Some(1_000), Some(9_000)), "the app restarted seconds after the link was made");
        assert!(!link_outlived(fresh, true, &desktop, Some(1_000), Some(9_000)), "the link already belongs to the new join");
        assert!(!link_outlived(old, true, &desktop, None, Some(9_000)), "the first join we hear of");
        assert!(!link_outlived(None, false, &desktop, Some(1_000), None), "no link");
        assert!(same_link(old, &desktop.to_uppercase()));
        assert!(!same_link(old, &phone), "a link to another of their devices");
        assert!(!same_link(None, &desktop));
    }

    #[test]
    fn a_join_into_our_room_is_answered_once() {
        assert!(new_join(None, true, Some(1_000)), "the first join we hear of");
        assert!(!new_join(Some(1_000), true, Some(1_000)), "their seat repeated");
        assert!(new_join(Some(1_000), true, Some(9_000)), "they restarted and joined again");
        assert!(!new_join(None, false, Some(1_000)), "they joined another room");
        assert!(!new_join(None, true, None), "an announce without a join");
    }

    fn announce_from_server(server: ServerId, user: UserId, node: &str, voice: Option<ChannelId>) -> ServerEvent {
        ServerEvent::DeviceAnnounce { server, user, node: node.into(), voice, since: Some(1), screen: None }
    }
}
