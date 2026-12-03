use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::dm::{CallSignal, DmAction, DmMessage};
use commy_core::{ChannelId, ChannelKind, DmStore, IdentityKey, MessageId, Permissions, ServerId, ServerState, UserId, UserProfile};
use serde::{Deserialize, Serialize};

use crate::safety::{self, SafetySettings};
use crate::DmThreadView;

#[derive(Serialize, Deserialize)]
struct InviteKey {
    #[serde(rename = "i")]
    id: String,
    #[serde(rename = "s")]
    secret: String,
}

pub const EPOCHS: u32 = 3;
pub const MAX_PARTNERS: usize = 40;
pub const RECENT_MS: i64 = 90 * 24 * 60 * 60 * 1000;
pub const QUIET_AFTER_SECS: i64 = 10 * 60;
pub const CALL_FRESH_MS: i64 = 60 * 1000;
pub const ANSWERED_CALL: &str = "answered";

pub fn syncable(message: &DmMessage) -> bool {
    matches!(message.action, DmAction::Post | DmAction::Edit { .. } | DmAction::Delete { .. } | DmAction::React { .. })
        && !message.content.starts_with(safety::REPORT_PREFIX)
        && safety::FriendSignal::decode(&message.content).is_none()
}

pub fn is_call(message: &DmMessage) -> bool {
    matches!(message.action, DmAction::Call { .. })
}

pub fn rings(message: &DmMessage) -> bool {
    match message.action {
        DmAction::Post | DmAction::GroupInvite { .. } | DmAction::Call { signal: CallSignal::Ring, .. } => true,
        DmAction::Call { signal: CallSignal::HangUp, .. } => !was_answered(message),
        _ => false,
    }
}

pub fn hang_up(from: UserId, to: UserId, call: ChannelId, answered: bool) -> DmMessage {
    DmMessage::acting(from, to, DmAction::call(call, CallSignal::HangUp), if answered { ANSWERED_CALL } else { "" })
}

pub fn was_answered(message: &DmMessage) -> bool {
    call_ended(message) && message.content == ANSWERED_CALL
}

pub fn call_ended(message: &DmMessage) -> bool {
    matches!(message.action, DmAction::Call { signal: CallSignal::HangUp, .. })
}

pub fn wake_text(message: &DmMessage) -> String {
    match message.action {
        DmAction::Call { signal: CallSignal::HangUp, .. } => "Missed call".to_string(),
        DmAction::Call { .. } => "Calling you".to_string(),
        DmAction::GroupInvite { .. } => "Added you to a group".to_string(),
        _ => crate::dm_excerpt(message),
    }
}

pub fn written_on(message: &DmMessage, node_hex: Option<&str>) -> bool {
    node_hex.is_some_and(|node| node.eq_ignore_ascii_case(message.from_node.trim()))
}

pub fn call_fresh(at: i64, now: i64) -> bool {
    (now - at).abs() < CALL_FRESH_MS
}

pub fn should_ring(live_now: bool, created_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    live_now && (now - created_at).num_seconds() < QUIET_AFTER_SECS
}

pub fn pick_partners(noted: &BTreeMap<UserId, i64>, local: &[(UserId, i64)], now: i64) -> Vec<UserId> {
    let mut latest: BTreeMap<UserId, i64> = BTreeMap::new();
    for (user, at) in noted.iter().map(|(u, a)| (*u, *a)).chain(local.iter().copied()) {
        if now - at < RECENT_MS {
            let seen = latest.entry(user).or_insert(at);
            *seen = (*seen).max(at);
        }
    }
    let mut ranked: Vec<(UserId, i64)> = latest.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.into_iter().take(MAX_PARTNERS).map(|(user, _)| user).collect()
}

pub fn follows(dms: &DmStore, partner: UserId, queued: &HashSet<MessageId>, now_ms: i64) -> bool {
    let since = now_ms - RECENT_MS;
    dms.conversation(partner)
        .iter()
        .any(|m| m.created_at.timestamp_millis() > since && (m.from == partner || !queued.contains(&m.id)))
}

pub fn key_matches_pins(key: IdentityKey, pins: impl IntoIterator<Item = Option<IdentityKey>>) -> bool {
    pins.into_iter().flatten().all(|pinned| pinned == key)
}

pub fn member_entries(servers: &HashMap<ServerId, ServerState>, user: UserId) -> impl Iterator<Item = &UserProfile> {
    servers.values().filter(move |s| s.server.is_member(user)).filter_map(move |s| s.profiles.get(&user))
}

pub fn freshest_profile<'a>(
    contacts: &'a HashMap<UserId, UserProfile>,
    servers: &'a HashMap<ServerId, ServerState>,
    user: UserId,
) -> Option<&'a UserProfile> {
    let contact = contacts.get(&user);
    let pinned = contact.and_then(|p| p.identity);
    member_entries(servers, user)
        .find(|p| pinned.is_none() || p.identity == pinned)
        .or(contact)
        .or_else(|| servers.values().find_map(|s| s.profiles.get(&user)))
}

pub fn member_profile(servers: &HashMap<ServerId, ServerState>, user: UserId) -> Option<UserProfile> {
    let profile = member_entries(servers, user).next()?.clone();
    let mut keys = member_entries(servers, user).filter_map(|p| p.identity);
    let identity = keys.next().filter(|first| keys.all(|key| key == *first));
    Some(UserProfile { identity, ..profile })
}

pub fn partner_profile(known: Option<&UserProfile>, servers: &HashMap<ServerId, ServerState>, user: UserId) -> Option<UserProfile> {
    let mut profile = known.cloned().or_else(|| member_profile(servers, user))?;
    if let Some(card) = crate::away::newest_home(&profile, member_entries(servers, user)) {
        profile.home = Some(card);
    }
    Some(profile)
}

pub fn kicked_profile(servers: &HashMap<ServerId, ServerState>, me: UserId, user: UserId) -> Option<UserProfile> {
    servers
        .values()
        .filter(|s| s.server.kicked.iter().any(|k| k.user == user))
        .filter(|s| s.server.permissions_for(me).allows(Permissions::KICK_MEMBERS))
        .find_map(|s| s.profiles.get(&user))
        .cloned()
}

pub fn reachable_profile(servers: &HashMap<ServerId, ServerState>, me: UserId, user: UserId) -> Option<UserProfile> {
    member_profile(servers, user).or_else(|| kicked_profile(servers, me, user))
}

pub fn group_invite(from: UserId, to: UserId, ticket: String, key: Option<(KeyId, &ChannelSecret)>) -> DmMessage {
    let content = key
        .map(|(id, secret)| {
            let key = InviteKey { id: id.to_hex(), secret: data_encoding::BASE64URL_NOPAD.encode(secret.bytes()) };
            serde_json::to_string(&key).expect("invite key encodes")
        })
        .unwrap_or_default();
    DmMessage::acting(from, to, DmAction::GroupInvite { ticket }, content)
}

pub fn invite_key_of(message: &DmMessage) -> Option<(KeyId, ChannelSecret)> {
    if !matches!(message.action, DmAction::GroupInvite { .. }) {
        return None;
    }
    let key: InviteKey = serde_json::from_str(&message.content).ok()?;
    let id: [u8; 16] = data_encoding::HEXLOWER_PERMISSIVE.decode(key.id.as_bytes()).ok()?.try_into().ok()?;
    let secret: [u8; 32] = data_encoding::BASE64URL_NOPAD.decode(key.secret.as_bytes()).ok()?.try_into().ok()?;
    Some((KeyId(id), ChannelSecret::from_bytes(secret)))
}

pub fn invite_welcome(dms: &DmStore, safety: &SafetySettings, servers: &HashMap<ServerId, ServerState>, me: UserId, from: UserId) -> bool {
    !safety.is_blocked(from)
        && (dms.has_sent_to(me, from) || safety.friends.contains(&from) || servers.values().any(|s| s.server.is_member(from)))
}

pub const SEALED_GROUP_PREVIEW: &str = "Private message";
pub const SEALED_PREVIEW: &str = "Sealed message";

pub fn group_threads<'a>(servers: impl IntoIterator<Item = &'a ServerState>, me: UserId) -> Vec<DmThreadView> {
    servers
        .into_iter()
        .filter(|s| s.server.group)
        .map(|state| {
            let last = state
                .server
                .sorted_channels()
                .into_iter()
                .filter(|c| c.kind == ChannelKind::Text)
                .flat_map(|c| state.messages(c.id).iter())
                .max_by_key(|m| m.created_at);
            DmThreadView {
                user: state.server.id.to_string(),
                name: crate::server_name(state, Some(me)),
                last_message: last
                    .map(|m| {
                        let who = if m.author == me { "You".to_string() } else { crate::display_name(state, m.author) };
                        let opened = crate::keys::KeyHolder::new(None).open(state, m);
                        let text = match opened {
                            None if commy_core::channel_key::is_private_body(&m.content) => SEALED_GROUP_PREVIEW.to_string(),
                            None => SEALED_PREVIEW.to_string(),
                            Some(m) if m.content.is_empty() => m.files().next().map(|a| a.filename.clone()).unwrap_or_default(),
                            Some(m) => safety::truncate(&m.content, 60),
                        };
                        format!("{who}: {text}")
                    })
                    .unwrap_or_default(),
                last_at: last.map(|m| m.created_at.to_rfc3339()).unwrap_or_default(),
                kind: "group".to_string(),
            }
        })
        .collect()
}

pub fn sort_threads(views: &mut Vec<DmThreadView>, dms: &DmStore, safety: &SafetySettings, me: UserId) {
    views.sort_by(|a, b| b.last_at.cmp(&a.last_at));
    views.retain_mut(|view| {
        if view.kind == "group" {
            return true;
        }
        let Ok(partner) = view.user.parse::<UserId>() else { return true };
        if safety.is_blocked(partner) {
            return false;
        }
        if !safety.accepted.contains(&partner) && !dms.has_sent_to(me, partner) {
            view.kind = if safety.spam.contains(&partner) { "spam" } else { "request" }.to_string();
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renamed(profile: &UserProfile, name: &str) -> UserProfile {
        UserProfile { display_name: Some(name.into()), ..profile.clone() }
    }

    fn hangout_with(member: &UserProfile) -> HashMap<ServerId, ServerState> {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(commy_core::Server::new("Hangout", owner.id));
        let sid = state.server.id;
        state.apply(commy_core::ServerEvent::MemberJoin { server: sid, profile: member.clone() }).unwrap();
        HashMap::from([(sid, state)])
    }

    #[test]
    fn a_friend_who_renamed_in_a_shared_server_shows_the_new_name() {
        let eve = renamed(&UserProfile::new("eve"), "Eve With A Very Long Name");
        let contacts = HashMap::from([(eve.id, eve.clone())]);
        let mut servers = hangout_with(&eve);
        let state = servers.values_mut().next().unwrap();
        state.apply(commy_core::ServerEvent::ProfileUpdate { profile: renamed(&eve, "Eve") }).unwrap();
        assert_eq!(freshest_profile(&contacts, &servers, eve.id).map(|p| p.visible_name()), Some("Eve"));
    }

    #[test]
    fn a_friend_in_no_shared_server_shows_the_name_from_their_messages() {
        let eve = renamed(&UserProfile::new("eve"), "Eve");
        let contacts = HashMap::from([(eve.id, eve.clone())]);
        let mut servers = hangout_with(&renamed(&eve, "Old Eve"));
        let state = servers.values_mut().next().unwrap();
        let sid = state.server.id;
        state.apply(commy_core::ServerEvent::MemberLeave { server: sid, user: eve.id }).unwrap();
        assert_eq!(freshest_profile(&contacts, &servers, eve.id).map(|p| p.visible_name()), Some("Eve"));
        assert_eq!(freshest_profile(&HashMap::new(), &servers, eve.id).map(|p| p.id), Some(eve.id));
        assert_eq!(freshest_profile(&HashMap::new(), &HashMap::new(), eve.id), None);
    }

    #[test]
    fn a_server_profile_under_another_identity_does_not_replace_a_known_friend() {
        let mut eve = renamed(&UserProfile::new("eve"), "Eve");
        eve.identity = Some(commy_core::Identity::generate().public());
        let contacts = HashMap::from([(eve.id, eve.clone())]);
        let mut impostor = renamed(&eve, "Not Eve");
        impostor.identity = Some(commy_core::Identity::generate().public());
        let servers = hangout_with(&impostor);
        assert_eq!(freshest_profile(&contacts, &servers, eve.id).map(|p| p.visible_name()), Some("Eve"));
    }

    #[test]
    fn a_moderator_can_still_reach_someone_they_kicked() {
        let owner = UserProfile::new("owner");
        let (me, friend) = (owner.id, UserProfile::new("friend"));
        let other = UserId::new();
        let mut state = ServerState::new(commy_core::Server::new("Hangout", me));
        let sid = state.server.id;
        state.apply(commy_core::ServerEvent::MemberJoin { server: sid, profile: friend.clone() }).unwrap();
        let mut servers = HashMap::from([(sid, state)]);
        assert_eq!(reachable_profile(&servers, me, friend.id).map(|p| p.id), Some(friend.id));
        let state = servers.get_mut(&sid).unwrap();
        state.apply(commy_core::ServerEvent::MemberLeave { server: sid, user: friend.id }).unwrap();
        assert_eq!(reachable_profile(&servers, me, friend.id), None, "a person who left on their own is out of reach");
        servers.get_mut(&sid).unwrap().server.kicked = vec![commy_core::removals::Kick { user: friend.id, by: me, at: 1 }];
        assert_eq!(reachable_profile(&servers, me, friend.id).map(|p| p.id), Some(friend.id));
        assert_eq!(reachable_profile(&servers, other, friend.id), None, "only people who can kick reach them");
    }

    #[test]
    fn a_contact_who_moved_home_is_reached_at_the_new_home() {
        use commy_core::home::{card_payload, HomeCard, CARD_DAYS, CARD_PURPOSE};
        use commy_core::Identity;
        const DAY_MS: i64 = 24 * 60 * 60 * 1000;
        let person = Identity::generate();
        let mut ben = UserProfile::new("ben");
        ben.identity = Some(person.public());
        let card = |home: &str, issued: i64| {
            let server = Identity::generate();
            let expires = issued + CARD_DAYS * DAY_MS;
            let payload = card_payload(ben.id, &person.public(), issued, expires);
            let sig = commy_core::server_key::sign(&server, CARD_PURPOSE, home, payload.as_bytes());
            HomeCard { home: home.into(), user: ben.id, identity: person.public(), key: server.public(), issued, expires, sig }
        };
        let contact = UserProfile { home: Some(card("https://staging.commy.chat", 1_000)), ..ben.clone() };
        let moved = UserProfile { home: Some(card("https://dev.commy.chat", 2_000)), ..ben.clone() };
        let owner = UserProfile::new("ana");
        let mut state = ServerState::new(commy_core::Server::new("Hangout", owner.id));
        let sid = state.server.id;
        state.apply(commy_core::ServerEvent::MemberJoin { server: sid, profile: moved }).unwrap();
        let servers = HashMap::from([(sid, state)]);
        let reached = partner_profile(Some(&contact), &servers, ben.id).unwrap();
        assert_eq!(reached.home.map(|c| c.home).as_deref(), Some("https://dev.commy.chat"));
        assert_eq!(partner_profile(Some(&contact), &HashMap::new(), ben.id).unwrap().home.map(|c| c.home).as_deref(), Some("https://staging.commy.chat"));
        assert_eq!(partner_profile(None, &servers, ben.id).map(|p| p.id), Some(ben.id));
        assert_eq!(partner_profile(None, &HashMap::new(), ben.id), None);
    }

    #[test]
    fn only_conversation_messages_go_to_the_service() {
        let (a, b) = (UserId::new(), UserId::new());
        assert!(syncable(&DmMessage::new(a, b, "hello")));
        let target = MessageId::new();
        assert!(syncable(&DmMessage::acting(a, b, DmAction::Edit { target }, "hello!")));
        assert!(syncable(&DmMessage::acting(a, b, DmAction::React { target, emoji: "🔥".into(), active: true }, "")));
        assert!(!syncable(&DmMessage::acting(a, b, DmAction::GroupInvite { ticket: "t".into() }, "")));
        assert!(!syncable(&DmMessage::new(a, b, format!("{}spam", safety::REPORT_PREFIX))));
        assert!(!syncable(&DmMessage::new(a, b, safety::FriendSignal::Request.encode())));
    }

    #[test]
    fn hanging_up_an_answered_call_never_wakes_a_phone_as_missed() {
        let (a, b) = (UserId::new(), UserId::new());
        let channel = commy_core::ChannelId::new();
        let unanswered = hang_up(a, b, channel, false);
        assert!(rings(&unanswered) && !was_answered(&unanswered));
        assert_eq!(wake_text(&unanswered), "Missed call");
        let answered = hang_up(a, b, channel, true);
        assert!(call_ended(&answered), "the call still ends on every device that hears it");
        assert!(was_answered(&answered));
        assert!(!rings(&answered), "a call someone picked up is not a missed call");
        assert_eq!(answered.action.call_note(), Some((channel, commy_core::CallNote::Signal(CallSignal::HangUp))));
        assert!(!was_answered(&DmMessage::new(a, b, ANSWERED_CALL)), "only a hang-up can be answered");
    }

    #[test]
    fn a_call_rings_only_while_fresh() {
        let (a, b) = (UserId::new(), UserId::new());
        let channel = commy_core::ChannelId::new();
        let ring = DmMessage::acting(a, b, DmAction::call(channel, CallSignal::Ring), "");
        let hang_up = DmMessage::acting(a, b, DmAction::call(channel, CallSignal::HangUp), "");
        assert!(is_call(&ring) && is_call(&hang_up));
        assert!(!is_call(&DmMessage::new(a, b, "hello")));
        assert!(!syncable(&ring), "calls never become conversation history");
        assert!(rings(&ring));
        assert!(rings(&hang_up), "a hang-up reaches a closed phone so its ringing stops");
        assert!(call_ended(&hang_up) && !call_ended(&ring));
        assert_eq!(wake_text(&ring), "Calling you");
        assert_eq!(wake_text(&hang_up), "Missed call");
        let accept = DmMessage::acting(a, b, DmAction::call(channel, CallSignal::Accept), "");
        assert!(!rings(&accept));
        let now = 1_000_000_000_000;
        assert!(call_fresh(now - 5_000, now));
        assert!(call_fresh(now + 5_000, now), "a clock a little ahead still rings");
        assert!(!call_fresh(now - CALL_FRESH_MS - 1, now));
    }

    #[test]
    fn the_most_recent_partners_are_followed() {
        let now = 1_000_000_000_000;
        let (old, fresh, local, renoted) = (UserId::new(), UserId::new(), UserId::new(), UserId::new());
        let noted = BTreeMap::from([(old, now - RECENT_MS - 1), (fresh, now - 10), (renoted, now - RECENT_MS - 5)]);
        let picked = pick_partners(&noted, &[(local, now - 5), (renoted, now - 1)], now);
        assert_eq!(picked, vec![renoted, local, fresh]);
        let many: Vec<(UserId, i64)> = (0..(MAX_PARTNERS as i64 + 5)).map(|n| (UserId::new(), now - n)).collect();
        let picked = pick_partners(&BTreeMap::new(), &many, now);
        assert_eq!(picked.len(), MAX_PARTNERS);
        assert_eq!(picked[0], many[0].0);
    }

    #[test]
    fn only_new_messages_wake_the_partners_phone() {
        let (a, b) = (UserId::new(), UserId::new());
        let target = MessageId::new();
        assert!(rings(&DmMessage::new(a, b, "hello")));
        assert!(!rings(&DmMessage::acting(a, b, DmAction::Edit { target }, "hello!")));
        assert!(!rings(&DmMessage::acting(a, b, DmAction::React { target, emoji: "🔥".into(), active: true }, "")));
        assert!(!rings(&DmMessage::acting(a, b, DmAction::Delete { target }, "")));
        let invite = group_invite(a, b, "ticket".into(), Some((KeyId([1; 16]), &ChannelSecret::from_bytes([2; 32]))));
        assert!(rings(&invite), "a group invite wakes the phone so the group can be joined");
        assert_eq!(wake_text(&invite), "Added you to a group", "the invite's key never goes in a preview");
    }

    #[test]
    fn history_from_the_service_never_rings() {
        let now = Utc::now();
        assert!(should_ring(true, now - chrono::Duration::seconds(5), now));
        assert!(!should_ring(false, now - chrono::Duration::seconds(5), now), "catching up stays quiet");
        assert!(!should_ring(true, now - chrono::Duration::hours(2), now), "old news stays quiet");
    }

    #[test]
    fn a_quiet_partner_follows_again_once_they_write_or_we_reach_them() {
        let (me, partner) = (UserId::new(), UserId::new());
        let mut dms = DmStore::new();
        let ours = DmMessage::new(me, partner, "are you around?");
        let now = ours.created_at.timestamp_millis();
        dms.apply(partner, ours.clone());
        assert!(!follows(&dms, partner, &HashSet::from([ours.id]), now));
        assert!(follows(&dms, partner, &HashSet::new(), now));
        dms.apply(partner, DmMessage::new(partner, me, "hi"));
        assert!(follows(&dms, partner, &HashSet::from([ours.id]), now));
    }

    #[test]
    fn a_group_invite_carries_the_group_key_and_old_invites_still_read() {
        let (a, b) = (UserId::new(), UserId::new());
        let (id, secret) = (KeyId::random(), ChannelSecret::random());
        let invite = group_invite(a, b, "ticket".into(), Some((id, &secret)));
        assert!(matches!(&invite.action, DmAction::GroupInvite { ticket } if ticket == "ticket"));
        let (back, opened) = invite_key_of(&invite).unwrap();
        assert_eq!(back, id);
        assert_eq!(opened.bytes(), secret.bytes());
        assert!(!syncable(&invite));
        assert!(invite_key_of(&group_invite(a, b, "ticket".into(), None)).is_none());
        assert!(invite_key_of(&DmMessage::new(a, b, invite.content.clone())).is_none(), "only an invite carries a key");
    }

    #[test]
    fn group_invites_come_only_from_people_we_know() {
        let (me, friend, member, stranger) = (UserId::new(), UserId::new(), UserId::new(), UserId::new());
        let mut safety = SafetySettings::default();
        safety.friends.insert(friend);
        let mut dms = DmStore::new();
        let talked = UserId::new();
        dms.apply(talked, DmMessage::new(me, talked, "hi"));
        let server = commy_core::Server::new("club", member);
        let servers = HashMap::from([(server.id, ServerState::new(server))]);
        assert!(invite_welcome(&dms, &safety, &servers, me, friend));
        assert!(invite_welcome(&dms, &safety, &servers, me, member));
        assert!(invite_welcome(&dms, &safety, &servers, me, talked));
        assert!(!invite_welcome(&dms, &safety, &servers, me, stranger));
        safety.blocked.push(friend);
        assert!(!invite_welcome(&dms, &safety, &servers, me, friend));
    }

    #[test]
    fn a_group_stays_a_group_in_the_conversation_list() {
        let me = UserId::new();
        let state = ServerState::new(commy_core::Server::group(me));
        let mut views = group_threads([&state], me);
        sort_threads(&mut views, &DmStore::new(), &SafetySettings::default(), me);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].kind, "group");
        assert_eq!(views[0].user, state.server.id.to_string());
    }

    #[test]
    fn a_private_group_message_never_shows_sealed_text_in_the_conversation_list() {
        let identity = commy_core::Identity::generate();
        let mut profile = UserProfile::new("owner");
        profile.identity = Some(identity.public());
        let me = profile.id;
        let mut state = ServerState::new(commy_core::Server::group(me));
        state.profiles.insert(me, profile);
        let channel = state.server.channels[0].id;
        let mut message = commy_core::Message::new(channel, me, "");
        message.content = commy_core::channel_key::wrap_private_body(b"sealed bytes");
        message.sign(state.server.id, &identity);
        state.apply(commy_core::ServerEvent::MessageCreate { message }).unwrap();
        let views = group_threads([&state], me);
        assert_eq!(views[0].last_message, format!("You: {SEALED_GROUP_PREVIEW}"));
    }

    #[test]
    fn a_key_matches_only_when_no_pin_disagrees() {
        let key = commy_core::Identity::generate().public();
        let other = commy_core::Identity::generate().public();
        assert!(key_matches_pins(key, []));
        assert!(key_matches_pins(key, [Some(key), None]));
        assert!(!key_matches_pins(key, [None, Some(other)]));
    }
}
