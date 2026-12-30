use crate::lock_or_recover::LockOrRecover;
use crate::state::App;
use commy_core::channel_key::{ChannelSecret, KeyId, KeyScope};
use commy_core::{ChannelId, ServerEvent, ServerId, ServerState, UserId};
use commy_net::community_streams::CommunityLanes;
pub use commy_view::keys::KeyHolder;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

const TEND_EVERY: Duration = Duration::from_secs(3);

pub fn holder_of(app: &App) -> KeyHolder {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    KeyHolder::new(me.zip(app.identity()))
}

pub async fn tend_channel(app: &App, handle: &tauri::AppHandle, sid: ServerId, channel: ChannelId) {
    tend_scope(app, handle, sid, KeyScope::Channel(channel)).await;
}

fn records_to_send_with(state: &commy_core::ServerState, events: &[ServerEvent]) -> Vec<commy_net::WirePayload> {
    commy_net::community_streams::records_for_grants(state, events)
        .into_iter()
        .filter(|record| !matches!(record, commy_net::WirePayload::Signed(signed) if events.contains(&signed.event)))
        .collect()
}

pub async fn tend_scope(app: &App, handle: &tauri::AppHandle, sid: ServerId, scope: KeyScope) {
    if !app.key_settled() || app.awaits_snapshot(sid) || key_records_missing(app, sid) {
        return;
    }
    let holder = holder_of(app);
    let _signing = app.signing.read().await;
    let events = {
        let mut servers = app.servers.lock_or_recover();
        let Some(state) = servers.get_mut(&sid) else { return };
        let fresh = crate::sync_eraser::wants_fresh_streams(sid).contains(&scope);
        let mut events = match fresh {
            true => holder.rotation_events(state, scope),
            false => holder.scope_events(state, scope),
        };
        if events.is_empty() && scope == KeyScope::Community {
            events = holder.bot_key_events(state, &CommunityLanes(sid));
        }
        if fresh {
            crate::sync_eraser::fresh_streams_made(sid, scope);
        }
        let mut applied = Vec::new();
        for event in events {
            let at = state.signing_time(&event, chrono::Utc::now().timestamp_millis());
            let Some(signed) = app.sign_event_at(sid, event.clone(), at) else { break };
            match state.apply_own(&signed) {
                Ok(_) => applied.push(event),
                Err(e) => tracing::warn!("channel key event refused locally: {e}"),
            }
        }
        let records = records_to_send_with(state, &applied);
        (applied, records)
    };
    let (events, records) = events;
    if events.is_empty() {
        return;
    }
    crate::sync_eraser::claim_before_sharing(app, sid).await;
    for record in &records {
        crate::community_sync::publish(sid, record);
    }
    for event in events {
        crate::outbox::broadcast_local(app, sid, event).await;
    }
    app.persist_server(sid);
    crate::community_sync::refresh_soon(handle);
    let _ = handle.emit("server-event", &sid.to_string());
}

pub async fn made_invite_key(app: &App, handle: &tauri::AppHandle, sid: ServerId) -> Option<(KeyId, ChannelSecret)> {
    if crate::community_sync::invite_key(app, sid).is_none() {
        tend_scope(app, handle, sid, KeyScope::Community).await;
    }
    crate::community_sync::invite_key(app, sid)
}

fn key_records_missing(app: &App, sid: ServerId) -> bool {
    let handed = crate::account_log::shared_community_key(app, sid).is_some();
    app.servers.lock_or_recover().get(&sid).is_some_and(|state| commy_view::keys::key_records_missing(state, handed))
}

fn scopes_with_work(app: &App, sid: ServerId) -> Vec<KeyScope> {
    if key_records_missing(app, sid) {
        return Vec::new();
    }
    let holder = holder_of(app);
    let mut scopes = {
        let servers = app.servers.lock_or_recover();
        let Some(state) = servers.get(&sid) else { return Vec::new() };
        let mut scopes = holder.scopes_with_work(state);
        if !scopes.contains(&KeyScope::Community) && holder.bot_keys_owed(state, &CommunityLanes(sid)) {
            scopes.push(KeyScope::Community);
        }
        scopes
    };
    for scope in crate::sync_eraser::wants_fresh_streams(sid) {
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    scopes
}

pub async fn tend_server(app: &App, handle: &tauri::AppHandle, sid: ServerId) {
    for scope in scopes_with_work(app, sid) {
        tend_scope(app, handle, sid, scope).await;
    }
}

fn patience(state: &ServerState, me: UserId, scope: KeyScope) -> Duration {
    if state.server.owner == me {
        return Duration::ZERO;
    }
    let place = match scope {
        KeyScope::Channel(channel) => channel.0.as_u128(),
        KeyScope::Community => state.server.id.0.as_u128(),
    };
    let mixed = me.0.as_u128() ^ place;
    Duration::from_millis(1000 + (mixed % 5000) as u64)
}

pub async fn run(handle: tauri::AppHandle) {
    let mut noticed: HashMap<(ServerId, KeyScope), Instant> = HashMap::new();
    loop {
        tokio::time::sleep(TEND_EVERY).await;
        let app = handle.state::<App>();
        if crate::wake::is_resting(&app) {
            continue;
        }
        let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { continue };
        let sids: Vec<ServerId> = app.servers.lock_or_recover().keys().copied().collect();
        let now = Instant::now();
        let mut pending = HashMap::new();
        let mut due = Vec::new();
        for sid in sids {
            for scope in scopes_with_work(&app, sid) {
                let since = *noticed.get(&(sid, scope)).unwrap_or(&now);
                let wait = app.servers.lock_or_recover().get(&sid).map(|s| patience(s, me, scope)).unwrap_or_default();
                if now.duration_since(since) >= wait {
                    due.push((sid, scope));
                } else {
                    pending.insert((sid, scope), since);
                }
            }
        }
        noticed = pending;
        for (sid, scope) in due {
            tend_scope(&app, &handle, sid, scope).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::channel_key;
    use commy_core::{Identity, Message, Permissions, Role, RoleId, Server, ServerEvent, UserProfile};

    fn member(state: &mut ServerState, name: &str) -> (UserId, Identity) {
        let identity = Identity::generate();
        let mut profile = UserProfile::new(name);
        profile.identity = Some(identity.public());
        let id = profile.id;
        if state.server.owner == id || state.server.is_member(id) {
            state.profiles.insert(id, profile);
        } else {
            state.apply(ServerEvent::MemberJoin { server: state.server.id, profile }).unwrap();
        }
        (id, identity)
    }

    fn sign_all(state: &mut ServerState, by: UserId, identity: &Identity, events: &[ServerEvent]) {
        for event in events {
            let signed = commy_core::action::SignedEvent::sign(state.server.id, by, chrono::Utc::now().timestamp_millis(), event.clone(), identity);
            state.apply_signed(&signed).unwrap();
        }
    }

    #[test]
    fn a_grant_carries_the_key_it_opens_unless_that_key_is_new_in_the_same_batch() {
        let owner_identity = Identity::generate();
        let mut owner = UserProfile::new("owner");
        owner.identity = Some(owner_identity.public());
        let owner_id = owner.id;
        let mut state = ServerState::new(Server::new("s", owner_id));
        state.profiles.insert(owner_id, owner);
        let holder = KeyHolder::as_user(owner_id, owner_identity.clone());
        let first = holder.scope_events(&state, KeyScope::Community);
        sign_all(&mut state, owner_id, &owner_identity, &first);
        assert!(records_to_send_with(&state, &first).is_empty(), "a brand new key already goes out with its grants");

        member(&mut state, "ben");
        let grants = holder.scope_events(&state, KeyScope::Community);
        assert!(grants.iter().all(|e| matches!(e, ServerEvent::CommunityKeyGrant { .. })));
        sign_all(&mut state, owner_id, &owner_identity, &grants);
        let records = records_to_send_with(&state, &grants);
        let newest = state.community_keys().newest().unwrap().id;
        assert!(matches!(records.as_slice(), [commy_net::WirePayload::Signed(signed)] if matches!(&signed.event, ServerEvent::CommunityKeyAdd { key, .. } if key.id == newest)));
    }

    #[test]
    fn every_server_gets_a_community_key_from_its_owner() {
        let owner_identity = Identity::generate();
        let mut owner_profile = UserProfile::new("owner");
        owner_profile.identity = Some(owner_identity.public());
        let owner = owner_profile.id;
        let mut state = ServerState::new(Server::new("s", owner));
        state.profiles.insert(owner, owner_profile);
        let (member, member_identity) = member(&mut state, "member");
        let holder = KeyHolder::as_user(owner, owner_identity);
        assert_eq!(holder.scopes_with_work(&state), vec![KeyScope::Community]);
        assert!(holder.channels_with_work(&state).is_empty());
        for event in holder.scope_events(&state, KeyScope::Community) {
            state.apply(event).unwrap();
        }
        let ready = holder.scope_events(&state, KeyScope::Community);
        assert!(matches!(ready.as_slice(), [ServerEvent::DayKeysReady { .. }]), "then the app says it reads day keys");
        state.apply(ready[0].clone()).unwrap();
        assert!(holder.scopes_with_work(&state).is_empty());
        let newest = state.community_keys().newest().unwrap().id;
        let ring = KeyHolder::as_user(member, member_identity).community_ring(&state, None).unwrap();
        assert!(ring.holds(newest));
        assert!(KeyHolder::as_user(member, Identity::generate()).community_ring(&state, None).is_some_and(|r| !r.holds(newest)));
    }

    #[test]
    fn readers_see_sealed_text_and_outsiders_see_nothing() {
        let owner_identity = Identity::generate();
        let mut owner_profile = UserProfile::new("owner");
        owner_profile.identity = Some(owner_identity.public());
        let owner = owner_profile.id;
        let mut state = ServerState::new(Server::new("s", owner));
        state.profiles.insert(owner, owner_profile);
        let server = state.server.id;
        let channel = state.server.channels[0].id;
        let role = Role {
            id: RoleId::new(),
            name: "crew".into(),
            color: None,
            permissions: Permissions::NONE,
            position: 1,
            hoist: false,
            self_assignable: false,
            mentionable: false,
            tag: None,
            banner: None,
        };
        let crew = role.id;
        state.apply(ServerEvent::RoleCreate { server, role }).unwrap();
        state.apply(ServerEvent::ChannelAccessSet { server, channel, view: vec![crew], send: vec![] }).unwrap();
        let (outsider, outsider_identity) = member(&mut state, "outsider");
        let holder = KeyHolder::as_user(owner, owner_identity.clone());
        assert!(!holder.key_ready(&state, channel));
        assert_eq!(holder.channels_with_work(&state), vec![channel]);

        for event in holder.key_events(&state, channel) {
            state.apply(event).unwrap();
        }
        let holder = KeyHolder::as_user(owner, owner_identity.clone());
        assert!(holder.key_ready(&state, channel));
        assert!(holder.channels_with_work(&state).is_empty());

        let mut message = Message::new(channel, owner, "secret plans");
        holder.seal_outgoing(&state, &mut message).unwrap();
        assert!(channel_key::is_sealed(&message.content));
        assert_eq!(holder.open(&state, &message).unwrap().content, "secret plans");
        let edited = holder.seal_edit(&state, &message, "new plans".into()).unwrap();
        assert!(channel_key::is_sealed(&edited));
        assert!(KeyHolder::as_user(outsider, outsider_identity.clone()).open(&state, &message).is_none());
        assert!(KeyHolder::default().open(&state, &message).is_none());

        message.sign(server, &owner_identity);
        state.apply(ServerEvent::MessageCreate { message }).unwrap();
        let query = crate::search::SearchQuery::new(&["plans".to_string()], None, None, None);
        let found = |me: UserId, keys: &KeyHolder| crate::search::search(&state, &query, Some(me), crate::search::Page { offset: 0, limit: 10 }, keys, &crate::view::ChannelOpens::new(), None).total;
        assert_eq!(found(owner, &holder), 1);
        assert_eq!(found(outsider, &KeyHolder::as_user(outsider, outsider_identity)), 0);
    }
}
