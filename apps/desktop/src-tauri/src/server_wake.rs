use crate::lock_or_recover::LockOrRecover;
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use commy_core::{ChannelId, Message, ServerId, ServerState, UserId};
use commy_net::server_wake::{channel_ranks, choice, next_mute_end, point_whos, ring_plan, unwanted_whos, wake_text, AllRings, RingDue};
use data_encoding::BASE64;
use tauri::AppHandle;

use crate::state::App;
use crate::{account_log, away_homes, channel_lock, community_sync, push_wake};
use tauri::Manager;

static LAST_ALL: Mutex<Option<AllRings>> = Mutex::new(None);
static MUTE_END_WATCHED: Mutex<Option<i64>> = Mutex::new(None);
const MUTE_END_SLACK_SECS: i64 = 2;

fn ring_due(server: ServerId, channel: ChannelId) -> RingDue {
    LAST_ALL.lock_or_recover().get_or_insert_with(AllRings::default).ring_due(server, channel, chrono::Utc::now().timestamp_millis())
}

pub fn wake_when_mutes_end(app: &App, handle: &AppHandle) {
    let now = chrono::Utc::now().timestamp();
    let Some(end) = next_mute_end(&account_log::pref_values(app), now) else { return };
    {
        let mut watched = MUTE_END_WATCHED.lock_or_recover();
        if watched.is_some_and(|at| at > now && at <= end) {
            return;
        }
        *watched = Some(end);
    }
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        let wait = (end - now + MUTE_END_SLACK_SECS).max(0) as u64;
        tokio::time::sleep(Duration::from_secs(wait)).await;
        *MUTE_END_WATCHED.lock_or_recover() = None;
        push_wake::register(&handle);
    });
}

pub fn ring(app: &App, server: ServerId, message: &Message) {
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return };
    if message.author != me {
        return;
    }
    let found = {
        let servers = app.servers.lock_or_recover();
        servers.get(&server).and_then(|state| {
            let private = state.server.channel(message.channel).is_some_and(|c| c.is_private());
            let opened = channel_lock::holder_of(app).open(state, message)?;
            let text = match commy_net::private_group::is_private(message) {
                true => String::new(),
                false => wake_text(&opened.content, &message.attachments),
            };
            let whos = ring_plan(state, me, message.channel, &opened.content, ring_due(server, message.channel));
            Some((private, whos, member_homes(app, state), text))
        })
    };
    let Some((private, whos, homes, text)) = found else { return };
    if whos.is_empty() {
        return;
    }
    let Some(keys) = community_sync::wake_keys(server, private.then_some(message.channel)) else { return };
    let today = push_wake::today();
    let preview = push_wake::preview(app, &keys, &me.to_string(), Some(message.channel.to_string()), &text, false, false);
    let lists = [whos.broad.as_slice(), whos.direct.as_slice(), whos.hush.as_slice(), whos.quiet.as_slice()];
    let split = commy_view::away::whos_by_home(lists, &homes);
    for (home, mut tags) in commy_view::away::tags_by_home(split, |who| keys.wake_tag(who, today)) {
        let (http, preview) = (app.http.clone(), preview.clone());
        match home {
            None => {
                push_wake::hush_own_phones(app, &mut tags);
                crate::account_session::spawn(push_wake::ring_tags(http, tags, preview));
            }
            Some(home) => {
                let Some(handle) = push_wake::handle() else { continue };
                crate::account_session::spawn(async move {
                    let Some(url) = away_homes::sync_now(&handle.state::<App>(), &home).await else { return };
                    push_wake::ring_tags_at(http, Some(url), tags, preview).await;
                });
            }
        }
    }
}

fn member_homes(app: &App, state: &ServerState) -> BTreeMap<String, String> {
    state
        .server
        .members
        .iter()
        .filter_map(|member| Some((member.user.to_string(), away_homes::away_home(app, state.profiles.get(&member.user)?)?)))
        .collect()
}

fn point_channels(state: &ServerState, me: UserId, point: Option<ChannelId>) -> Vec<ChannelId> {
    if let Some(channel) = point {
        return vec![channel];
    }
    let server = &state.server;
    server.channels.iter().filter(|c| c.kind.holds_messages() && !c.is_private() && server.can_view(c.id, me)).map(|c| c.id).collect()
}

#[derive(Default)]
pub struct ServerTags {
    pub tags: Vec<(ServerId, ([u8; 32], i64))>,
    pub unsettled: HashSet<ServerId>,
    pub unwanted: Vec<(ServerId, ([u8; 32], i64))>,
}

fn settled(state: &ServerState, me: UserId, live: impl Fn(Option<ChannelId>) -> bool) -> bool {
    let server = &state.server;
    if !server.is_current_member(me) || state.is_deleted() {
        return true;
    }
    live(None) && server.channels.iter().filter(|c| c.kind.holds_messages() && c.is_private() && server.can_view(c.id, me)).all(|c| live(Some(c.id)))
}

pub fn wake_tags(app: &App, days: &[i64]) -> ServerTags {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let Some(me) = me else { return ServerTags { unsettled: app.servers.lock_or_recover().keys().copied().collect(), ..Default::default() } };
    let prefs = account_log::pref_values(app);
    let now = chrono::Utc::now().timestamp();
    let points = community_sync::wake_points();
    let servers = app.servers.lock_or_recover();
    let live: HashSet<(ServerId, Option<ChannelId>)> = points.iter().map(|(server, channel, _)| (*server, *channel)).collect();
    let unsettled = servers.iter().filter(|(server, state)| !settled(state, me, |channel| live.contains(&(**server, channel)))).map(|(server, _)| *server).collect();
    let mut personal = Vec::new();
    let mut broad = Vec::new();
    let mut unwanted = Vec::new();
    let mine = me.to_string();
    for (server, channel, keys) in points {
        let Some(state) = servers.get(&server) else { continue };
        if channel.is_some_and(|c: ChannelId| !state.server.can_view(c, me)) {
            continue;
        }
        let chosen = choice(&prefs, server);
        let own = channel_ranks(&prefs, server, now);
        let tagged = |whos: Vec<String>| -> Vec<(ServerId, ([u8; 32], i64))> {
            whos.iter().flat_map(|who| days.iter().map(|day| (server, (keys.wake_tag(who, *day), *day)))).collect()
        };
        let (to_me, to_many) = personal_first(&mine, point_whos(state, me, &chosen, &own, &point_channels(state, me, channel)));
        personal.extend(tagged(to_me));
        broad.extend(tagged(to_many));
        unwanted.extend(tagged(unwanted_whos(state, me, &chosen)));
    }
    personal.extend(broad);
    ServerTags { tags: personal, unsettled, unwanted }
}

fn personal_first(me: &str, whos: Vec<String>) -> (Vec<String>, Vec<String>) {
    whos.into_iter().partition(|who| who == me)
}

pub fn preview_keys(app: &App, days: &[i64]) -> Vec<(ServerId, [u8; 32])> {
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return Vec::new() };
    let points = community_sync::wake_points();
    let servers = app.servers.lock_or_recover();
    points
        .into_iter()
        .filter(|(server, channel, _)| servers.get(server).is_some_and(|state| channel.is_none_or(|c| state.server.can_view(c, me))))
        .flat_map(|(server, _, keys)| days.iter().map(move |day| (server, keys.preview_key(*day))))
        .collect()
}

#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Label {
    #[serde(rename = "n")]
    name: String,
    #[serde(rename = "g")]
    group: bool,
    #[serde(rename = "c")]
    channels: BTreeMap<String, String>,
    #[serde(rename = "m")]
    members: BTreeMap<String, String>,
    #[serde(rename = "k")]
    keys: BTreeMap<String, String>,
}

pub fn label(state: &ServerState, me: UserId) -> Option<Label> {
    let server = &state.server;
    if !server.is_current_member(me) || state.is_deleted() {
        return None;
    }
    let channels = server.channels.iter().filter(|c| c.kind.holds_messages() && server.can_view(c.id, me)).map(|c| (c.id.to_string(), commy_core::server::shown_server_name(&c.name))).collect();
    let members = server
        .members
        .iter()
        .filter_map(|m| commy_view::known_name_of(state, m.user).map(|name| (m.user.to_string(), name)))
        .collect();
    let keys = server.members.iter().filter_map(|m| state.identity_of(m.user).map(|key| (m.user.to_string(), BASE64.encode(&key.0)))).collect();
    Some(Label { name: commy_core::server::shown_server_name(&server.name), group: server.group, channels, members, keys })
}

pub fn labels(app: &App) -> BTreeMap<String, Label> {
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return BTreeMap::new() };
    app.servers.lock_or_recover().iter().filter_map(|(id, state)| label(state, me).map(|l| (id.to_string(), l))).collect()
}

pub fn forget() {
    *LAST_ALL.lock_or_recover() = None;
    *MUTE_END_WATCHED.lock_or_recover() = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::permissions::Permissions;
    use commy_core::server::Role;
    use commy_core::{RoleId, ServerEvent, UserProfile};

    fn server_with(names: &[&str]) -> (ServerState, Vec<UserId>) {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(commy_core::Server::new("test", owner.id));
        state.profiles.insert(owner.id, owner.clone());
        let mut ids = vec![owner.id];
        for name in names {
            let profile = UserProfile::new(*name);
            ids.push(profile.id);
            state.apply(ServerEvent::MemberJoin { server: state.server.id, profile }).unwrap();
        }
        (state, ids)
    }

    fn crew(state: &mut ServerState, holder: UserId) -> RoleId {
        let role = Role {
            id: RoleId::new(),
            name: "crew".into(),
            color: None,
            permissions: Permissions::NONE,
            position: 1,
            hoist: false,
            self_assignable: false,
            tag: None,
            banner: None,
            mentionable: true,
        };
        let id = role.id;
        let server = state.server.id;
        state.apply(ServerEvent::RoleCreate { server, role }).unwrap();
        state.apply(ServerEvent::RoleAssign { server, user: holder, role: id }).unwrap();
        id
    }

    #[test]
    fn a_phone_learns_only_the_channels_it_can_read() {
        let (mut state, ids) = server_with(&["kit", "sam"]);
        let (kit, sam) = (ids[1], ids[2]);
        let kit_key = commy_core::Identity::generate().public();
        state.profiles.get_mut(&kit).unwrap().identity = Some(kit_key);
        let role = crew(&mut state, kit);
        let mut locked = commy_core::server::Channel::new("crew", commy_core::ChannelKind::Text, 9);
        locked.view_roles = vec![role];
        let channel = locked.id.to_string();
        state.server.channels.push(locked);
        let for_kit = label(&state, kit).unwrap();
        let for_sam = label(&state, sam).unwrap();
        assert_eq!(for_kit.channels.get(&channel).map(String::as_str), Some("crew"));
        assert!(!for_sam.channels.contains_key(&channel));
        assert_eq!(for_sam.members.get(&kit.to_string()).map(String::as_str), Some("kit"));
        assert_eq!(for_sam.name, "test");
        assert_eq!(for_sam.keys.get(&kit.to_string()), Some(&BASE64.encode(&kit_key.0)), "previews are checked against the key the server knows");
        assert!(label(&state, UserId::new()).is_none(), "a server we are not in shows nothing");
    }

    #[test]
    fn mentions_of_me_come_before_the_tags_shared_with_everyone() {
        let me = UserId::new().to_string();
        let whos = vec!["all:3".to_string(), me.clone(), "everyone:3".to_string(), "all-channel:9:3".to_string()];
        let (to_me, to_many) = personal_first(&me, whos);
        assert_eq!(to_me, vec![me.clone()]);
        assert_eq!(to_many, vec!["all:3".to_string(), "everyone:3".to_string(), "all-channel:9:3".to_string()], "the rest keep their order");
        let (none, all) = personal_first(&me, vec!["all:1".to_string()]);
        assert!(none.is_empty());
        assert_eq!(all, vec!["all:1".to_string()]);
    }

    #[test]
    fn a_server_counts_as_settled_only_once_every_stream_it_listens_on_is_live() {
        let (mut state, ids) = server_with(&["kit", "sam"]);
        let (kit, sam) = (ids[1], ids[2]);
        let role = crew(&mut state, kit);
        let mut locked = commy_core::server::Channel::new("crew", commy_core::ChannelKind::Text, 9);
        locked.view_roles = vec![role];
        let channel = locked.id;
        state.server.channels.push(locked);
        assert!(!settled(&state, kit, |_| false));
        assert!(!settled(&state, kit, |c| c == Some(channel)), "the server's own stream is not live yet");
        assert!(!settled(&state, kit, |c| c.is_none()), "a locked channel kit can read is not live yet");
        assert!(settled(&state, kit, |_| true));
        assert!(settled(&state, sam, |c| c.is_none()), "sam cannot read the locked channel");
        let stranger = UserId::new();
        assert!(settled(&state, stranger, |_| false), "a server we left wants nothing");
    }
}
