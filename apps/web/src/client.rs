use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use commy_core::channel_key::{ChannelSecret, KeyId, KeyScope, Keyring};
use commy_core::{
    action, Action, Attachment, ChannelId, ChannelKind, CommandUse, Identity, IdentityKey, Message, MessageId, Permissions, Presence, ServerEvent, ServerId,
    ServerState, SignedEvent, Snapshot, TagId, UserId, UserProfile,
};
use commy_net::community_streams::{self as streams, Lane, Want};
use commy_net::inbox;
use commy_net::server_wake;
use commy_net::protocol::{build_sync_response_within, gossip_size, sign_sync_response, verify_sync_response, SyncMember, MAX_GOSSIP_BYTES};
use commy_net::{ServerTicket, WirePayload};
use commy_sync::StreamKeys;
use commy_view::act::{self, Act};
use commy_view::keys::KeyHolder;
use commy_view::liveness::{self, Liveness};
use commy_view::reads::{ReadMark, ReadState, ReadView};
use commy_view::search::{Page, SearchQuery, SearchResults};
use commy_view::{forum, MessageView, PinView, ServerSummary, ServerView};

pub type Servers = Arc<Mutex<HashMap<ServerId, ServerState>>>;
pub type Me = Arc<Mutex<Option<(UserProfile, Identity)>>>;

pub fn gossip_keys(servers: Servers, me: Me) -> commy_net::gossip_seal::GossipKeys {
    Arc::new(move |server| {
        let holder = KeyHolder::new(me.lock().unwrap().as_ref().map(|(profile, identity)| (profile.id, identity.clone())));
        let servers = servers.lock().unwrap();
        let state = servers.get(&server)?;
        let community = holder.community_ring(state, None)?;
        Some(commy_net::gossip_seal::server_keys_with_days(state, &community, &holder.day_ring(state)))
    })
}

pub const MAX_MESSAGE_LEN: usize = 4000;
pub const SNAPSHOT_MAX_AGE_MS: i64 = 900_000;
const PAGE: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub enum Applied {
    Nothing,
    Changed,
    Created(Message),
}

#[derive(Default)]
pub struct Client {
    pub servers: Servers,
    pub me: Me,
    pub tickets: HashMap<ServerId, ServerTicket>,
    pub pending: HashSet<MessageId>,
    pub liveness: Mutex<Liveness>,
    pub screen: Mutex<Option<(ServerId, ChannelId)>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenFate {
    Kept,
    Left,
    Moved(ChannelId),
    Taken,
}

impl Client {
    pub fn profile(&self) -> Option<UserProfile> {
        self.me.lock().unwrap().as_ref().map(|(profile, _)| profile.clone())
    }

    fn me_id(&self) -> Option<UserId> {
        self.me.lock().unwrap().as_ref().map(|(profile, _)| profile.id)
    }

    pub fn me_pair(&self) -> Option<(UserId, commy_core::IdentityKey)> {
        self.me.lock().unwrap().as_ref().map(|(profile, identity)| (profile.id, identity.public()))
    }

    pub fn keys(&self) -> KeyHolder {
        KeyHolder::new(self.me.lock().unwrap().as_ref().map(|(profile, identity)| (profile.id, identity.clone())))
    }

    pub fn has(&self, server: ServerId) -> bool {
        self.servers.lock().unwrap().contains_key(&server)
    }

    pub fn follow_owner(&mut self, server: ServerId) -> Option<(UserId, IdentityKey)> {
        let (owner, known) = {
            let servers = self.servers.lock().unwrap();
            let state = servers.get(&server)?;
            (state.server.owner, state.identity_of(state.server.owner))
        };
        let mine = self.me.lock().unwrap().as_ref().filter(|(me, _)| me.id == owner).map(|(_, identity)| identity.public());
        let key = known.or(mine)?;
        let ticket = self.tickets.get_mut(&server)?;
        if ticket.owner.is_none_or(|(held, _)| held == owner) {
            return None;
        }
        ticket.owner = Some((owner, key));
        Some((owner, key))
    }

    pub fn adopt_owner(&mut self, server: ServerId, owner: (UserId, IdentityKey)) {
        if self.has(server) {
            return;
        }
        if let Some(ticket) = self.tickets.get_mut(&server) {
            ticket.owner = Some(owner);
        }
    }

    pub fn list_servers(&self) -> Vec<ServerSummary> {
        let me = self.me_id();
        let servers = self.servers.lock().unwrap();
        let mut list: Vec<ServerSummary> = servers.values().map(|s| ServerSummary::from_state(s, me)).collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    pub fn get_server(&self, server: ServerId) -> Result<ServerView, String> {
        let me = self.me_id();
        let keys = self.keys();
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        Ok(ServerView::for_viewer(state, me, &keys))
    }

    pub fn get_messages(&self, server: ServerId, channel: ChannelId, around: Option<MessageId>) -> Result<Vec<MessageView>, String> {
        let me = self.me_id();
        let keys = self.keys();
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        match around {
            Some(id) => commy_view::message_views_around(state, channel, id, &self.pending, me, &keys, None)
                .ok_or_else(|| "That message is not loaded in this browser".to_string()),
            None => Ok(commy_view::message_views(state, channel, PAGE, &self.pending, me, &keys, None)),
        }
    }

    pub fn get_pins(&self, server: ServerId, channel: Option<ChannelId>) -> Result<Vec<PinView>, String> {
        let me = self.me_id().ok_or("Your servers are not unlocked yet")?;
        let keys = self.keys();
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        Ok(commy_view::pin_views(state, channel, me, &keys))
    }

    pub fn act(
        &self,
        server: ServerId,
        build: impl FnOnce(&ServerState, &act::Me, &Identity, &KeyHolder) -> Act<ServerEvent>,
    ) -> Result<WirePayload, String> {
        let (profile, identity) = self.me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let keys = KeyHolder::new(Some((profile.id, identity.clone())));
        let mut servers = self.servers.lock().unwrap();
        let state = servers.get_mut(&server).ok_or("This server is still loading")?;
        let me = act::Me { user: profile.id, perms: state.server.permissions_for(profile.id), now: Utc::now() };
        let event = build(state, &me, &identity, &keys)?;
        sign_own(state, server, &me, &identity, event)
    }

    pub fn act_all(&self, server: ServerId, build: impl FnOnce(&ServerState, &act::Me) -> Act<Vec<ServerEvent>>) -> Result<Vec<WirePayload>, String> {
        let (profile, identity) = self.me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let mut servers = self.servers.lock().unwrap();
        let state = servers.get_mut(&server).ok_or("This server is still loading")?;
        let me = act::Me { user: profile.id, perms: state.server.permissions_for(profile.id), now: Utc::now() };
        let events = build(state, &me)?;
        events.into_iter().map(|event| sign_own(state, server, &me, &identity, event)).collect()
    }

    pub fn typing(&self, server: ServerId, channel: ChannelId) -> Result<Option<WirePayload>, String> {
        let (profile, identity) = self.me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        let now = Utc::now();
        let Some(event) = act::typing(state, profile.id, channel, now)? else { return Ok(None) };
        Ok(Some(WirePayload::Signed(SignedEvent::sign(server, profile.id, now.timestamp_millis(), event, &identity))))
    }

    pub fn hear_activity_step(&self, server: ServerId, event: &ServerEvent) {
        if let Some(state) = self.servers.lock().unwrap().get_mut(&server) {
            state.hear_activity_step(event);
        }
    }

    pub fn admits(&self, server: ServerId, event: &ServerEvent, action: Option<Action>) -> bool {
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return false };
        match action {
            Some(action) => state.admits_signed(&SignedEvent { action, event: event.clone() }).is_ok(),
            None => state.admits_unsigned(event).is_ok(),
        }
    }

    pub fn compose(
        &self,
        server: ServerId,
        channel: ChannelId,
        content: &str,
        reply_to: Option<MessageId>,
        tts: bool,
        command: Option<CommandUse>,
    ) -> Result<(Message, MessageView), String> {
        self.compose_in(server, channel, content, |state, message| {
            commy_view::expressions::outside_images(state, state.server.permissions_for(message.author), &message.content)?;
            if tts {
                act::mark_tts(state, state.server.permissions_for(message.author), message)?;
            }
            if let Some(used) = command {
                message.attachments.push(act::command_marker(state, used)?);
            }
            if let Some(target) = reply_to {
                if !state.messages(channel).iter().any(|m| m.id == target) {
                    return Err("The message you replied to no longer exists".into());
                }
                message.reply_to = Some(target);
            }
            forum::inside_post(state, channel, message.reply_to)
        })
    }

    pub fn compose_post(&self, server: ServerId, channel: ChannelId, content: &str, tags: &[TagId]) -> Result<(Message, MessageView), String> {
        self.compose_in(server, channel, content, |state, _| forum::can_post(state, channel, tags))
    }

    fn compose_in(
        &self,
        server: ServerId,
        channel: ChannelId,
        content: &str,
        shape: impl FnOnce(&ServerState, &mut Message) -> Act<()>,
    ) -> Result<(Message, MessageView), String> {
        let content = clean_message(content)?;
        let (profile, identity) = self.me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let keys = KeyHolder::new(Some((profile.id, identity.clone())));
        let mut servers = self.servers.lock().unwrap();
        let state = servers.get_mut(&server).ok_or("This server is still loading")?;
        check_can_post(state, profile.id, channel)?;
        let mut message = Message::new(channel, profile.id, content);
        shape(state, &mut message)?;
        if let Some(wait) = state.slow_mode_wait(channel, profile.id, message.created_at) {
            return Err(format!("Slow mode is on here: you can send again in {wait} seconds"));
        }
        if let Some(hold) = state.hold(&message) {
            return Err(hold.refusal().into());
        }
        seal_sign_apply(state, &keys, &identity, message)
    }

    pub fn compose_poll(&self, server: ServerId, channel: ChannelId, poll: PollForm) -> Result<(Message, MessageView), String> {
        let (profile, identity) = self.me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let keys = KeyHolder::new(Some((profile.id, identity.clone())));
        let mut servers = self.servers.lock().unwrap();
        let state = servers.get_mut(&server).ok_or("This server is still loading")?;
        check_can_post(state, profile.id, channel)?;
        let perms = state.server.permissions_for(profile.id);
        let poll = act::poll(perms, poll.question, poll.options, poll.multi, poll.hours, Utc::now())?;
        let mut message = Message::new(channel, profile.id, "");
        message.attachments.push(poll.into_attachment());
        seal_sign_apply(state, &keys, &identity, message)
    }

    pub fn upload_fits(&self, server: ServerId, size: u64) -> Result<(), String> {
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        commy_view::moderate::upload_fits(state, size)
    }

    pub fn compose_attachment(&self, server: ServerId, channel: ChannelId, attachments: Vec<Attachment>, needed: Permissions, action: &str) -> Result<(Message, MessageView), String> {
        let (profile, identity) = self.me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let keys = KeyHolder::new(Some((profile.id, identity.clone())));
        let mut servers = self.servers.lock().unwrap();
        let state = servers.get_mut(&server).ok_or("This server is still loading")?;
        check_can_post(state, profile.id, channel)?;
        if !state.server.permissions_for(profile.id).allows(needed) {
            return Err(format!("you do not have permission to {action}"));
        }
        let mut message = Message::new(channel, profile.id, "");
        message.attachments = attachments;
        seal_sign_apply(state, &keys, &identity, message)
    }

    pub fn read_view(&self, reads: &ReadState, only: Option<&[String]>) -> ReadView {
        let me = self.me_id();
        let servers = self.servers.lock().unwrap();
        commy_view::reads::view(servers.values(), reads, only, me, &HashSet::new())
    }

    pub fn latest_marks(&self, server: ServerId, channels: Option<&[String]>, now_ms: i64) -> Result<BTreeMap<String, ReadMark>, String> {
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        Ok(state
            .server
            .channels
            .iter()
            .filter(|c| channels.is_none_or(|ids| ids.contains(&c.id.to_string())))
            .filter_map(|c| commy_view::reads::latest_mark(state.messages(c.id), now_ms).map(|mark| (c.id.to_string(), mark)))
            .collect())
    }

    pub fn search(&self, server: ServerId, query: &SearchQuery, page: Page) -> Result<SearchResults, String> {
        let me = self.me_id();
        let keys = self.keys();
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        Ok(commy_view::search::search(state, query, me, page, &keys, &commy_view::ChannelOpens::new(), Some(Utc::now())))
    }

    pub fn search_dms(&self, dms: &commy_core::dm::DmStore, query: &SearchQuery, partner: Option<UserId>, blocked: &[UserId], page: Page) -> Result<commy_view::search::DmSearchResults, String> {
        let me = self.me_id().ok_or("Your servers are not unlocked yet")?;
        let keys = self.keys();
        let servers = self.servers.lock().unwrap();
        Ok(commy_view::search::search_dms(dms, &servers, query, me, partner, blocked, page, &keys))
    }

    pub fn apply_live(&self, server: ServerId, event: ServerEvent, action: Option<Action>) -> Applied {
        self.apply_from(server, event, action, false, true)
    }

    pub fn apply_stored(&self, server: ServerId, event: ServerEvent, action: Option<Action>, fresh: bool) -> Applied {
        self.apply_from(server, event, action, true, fresh)
    }

    fn apply_from(&self, server: ServerId, event: ServerEvent, action: Option<Action>, stored: bool, fresh: bool) -> Applied {
        let keys = self.keys();
        let me = self.me_id();
        let mut servers = self.servers.lock().unwrap();
        let Some(state) = servers.get_mut(&server) else { return Applied::Nothing };
        let profile = match &event {
            ServerEvent::ProfileUpdate { profile } | ServerEvent::MemberJoin { profile, .. } if stored => {
                Some((profile.id, fresh && profile.presence.is_visible_online()))
            }
            _ => None,
        };
        let shown = profile.map(|(user, _)| state.profiles.get(&user).map_or(Presence::Offline, |p| p.presence));
        let news = liveness::seat_news(&event).filter(|_| !stored);
        let applied = commy_net::catchup::apply_live(state, event, action);
        if applied.0.is_ok() {
            self.liveness.lock().unwrap().heard_seat_news(state, news, web_time::Instant::now());
        }
        if let (Some((user, here_now)), Some(shown)) = (profile, shown) {
            if here_now && applied.0 == Ok(true) {
                self.liveness.lock().unwrap().heard_through_service(server, user, web_time::Instant::now());
            } else if let Some(profile) = state.profiles.get_mut(&user) {
                profile.presence = shown;
            }
        }
        match applied {
            (Ok(true), Some(message), _) => {
                let visible = me.is_some_and(|me| state.server.can_view(message.channel, me));
                match keys.open(state, &message) {
                    Some(opened) if visible && keys.hold(state, &message).is_none() => Applied::Created(opened),
                    _ => Applied::Changed,
                }
            }
            (Ok(true), _, _) => Applied::Changed,
            _ => Applied::Nothing,
        }
    }

    pub fn apply_signal(&self, server: ServerId, node: &[u8; 32], event: ServerEvent, action: Option<Action>) -> bool {
        let speaker = liveness::speaker(&event, action.as_ref());
        let said = match &event {
            ServerEvent::PresenceUpdate { user, presence } => Some((*user, *presence)),
            _ => None,
        };
        let news = liveness::seat_news(&event);
        let now = web_time::Instant::now();
        let mut servers = self.servers.lock().unwrap();
        let Some(state) = servers.get_mut(&server) else { return false };
        let fresh = said.is_some() && state.signed_recently(&event, action.as_ref(), Utc::now().timestamp_millis());
        let mut changed = match commy_net::catchup::apply_live(state, event, action).0 {
            Ok(changed) => changed,
            Err(_) => return false,
        };
        let mut live = self.liveness.lock().unwrap();
        live.heard_seat_news(state, news, now);
        let said_at = action.map(|a| a.at);
        if let Some((user, presence)) = said.filter(|_| fresh) {
            changed |= live.settle_device_presence(state, user, node, presence, now, said_at);
        }
        if let Some(user) = speaker {
            live.heard_through_service(server, user, now);
            live.heard_device(server, user, &liveness::node_hex(node), now);
        }
        changed
    }

    pub fn hear_peer(&self, server: ServerId, sender: &[u8; 32], event: &ServerEvent, action: Option<&Action>) {
        if let Some(user) = liveness::speaker(event, action) {
            let now = web_time::Instant::now();
            let mut live = self.liveness.lock().unwrap();
            live.heard(server, user, now);
            live.heard_device(server, user, &liveness::node_hex(sender), now);
        }
    }

    pub fn hear_voice_peers(&self, server: ServerId, peers: &[(UserId, String)]) {
        let now = web_time::Instant::now();
        let mut live = self.liveness.lock().unwrap();
        for (user, node) in peers {
            live.heard(server, *user, now);
            live.heard_seat(server, *user, now);
            live.heard_device(server, *user, node, now);
        }
    }

    pub fn is_shown_online(&self, server: ServerId, user: UserId) -> bool {
        let servers = self.servers.lock().unwrap();
        servers.get(&server).and_then(|s| s.profiles.get(&user)).is_some_and(|p| p.presence.is_visible_online())
    }

    pub fn here(&self, server: ServerId, node: &[u8; 32], seat: Option<Seat>) -> Vec<WirePayload> {
        let Some((profile, identity)) = self.me.lock().unwrap().clone() else { return Vec::new() };
        if profile.presence == Presence::Invisible {
            return Vec::new();
        }
        let presence = ServerEvent::PresenceUpdate { user: profile.id, presence: profile.presence };
        let mut events = vec![self.device_news(server, profile.id, node, seat), presence];
        events.extend(seat.map(|seat| seat.voice_state(profile.id)));
        sign_all(server, &profile, &identity, events)
    }

    pub fn device_payload(&self, server: ServerId, node: &[u8; 32], seat: Option<Seat>) -> Option<WirePayload> {
        let (profile, identity) = self.me.lock().unwrap().clone()?;
        sign_all(server, &profile, &identity, [self.device_news(server, profile.id, node, seat)]).pop()
    }

    fn device_news(&self, server: ServerId, me: UserId, node: &[u8; 32], seat: Option<Seat>) -> ServerEvent {
        let screen = self.screen_room(server).filter(|_| seat.is_none());
        self.device_event(server, me, node, seat, screen)
    }

    fn device_event(&self, server: ServerId, me: UserId, node: &[u8; 32], seat: Option<Seat>, screen: Option<ChannelId>) -> ServerEvent {
        let (voice, since) = (seat.map(|s| s.channel), seat.map(|s| s.since_ms));
        let announce = ServerEvent::DeviceAnnounce { server, user: me, node: liveness::node_hex(node), voice, since, screen };
        if let Some(state) = self.servers.lock().unwrap().get_mut(&server) {
            let _ = state.apply(announce.clone());
        }
        announce
    }

    pub fn picture_back(&self, server: ServerId, node: &[u8; 32], seat: Seat) -> Option<WirePayload> {
        let (profile, identity) = self.me.lock().unwrap().clone()?;
        sign_all(server, &profile, &identity, [self.device_event(server, profile.id, node, Some(seat), Some(seat.channel))]).pop()
    }

    pub fn screen_place(&self) -> Option<(ServerId, ChannelId)> {
        *self.screen.lock().unwrap()
    }

    pub fn screen_room(&self, server: ServerId) -> Option<ChannelId> {
        self.screen_place().filter(|(at, _)| *at == server).map(|(_, room)| room)
    }

    pub fn set_screen(&self, place: Option<(ServerId, ChannelId)>) -> Option<(ServerId, ChannelId)> {
        std::mem::replace(&mut *self.screen.lock().unwrap(), place)
    }

    pub fn can_screen(&self, server: ServerId, channel: ChannelId, ours: &str) -> bool {
        let Some(me) = self.me_id() else { return false };
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return false };
        state.voice_states.get(&me) == Some(&channel) && state.voice_device(me).is_none_or(|node| !node.eq_ignore_ascii_case(ours))
    }

    pub fn screen_fate(&self, server: ServerId, channel: ChannelId, ours: &str, now_ms: i64) -> ScreenFate {
        let Some(me) = self.me_id() else { return ScreenFate::Left };
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return ScreenFate::Left };
        match state.voice_states.get(&me) {
            None => ScreenFate::Left,
            Some(room) if *room != channel => ScreenFate::Moved(*room),
            Some(_) if state.screen_device(me, now_ms).is_some_and(|node| node.eq_ignore_ascii_case(ours)) => ScreenFate::Kept,
            Some(_) => ScreenFate::Taken,
        }
    }

    pub fn voice_state(&self, server: ServerId, channel: Option<ChannelId>, muted: bool, deafened: bool, since: Option<i64>) -> Result<WirePayload, String> {
        self.act(server, |state, me, _, _| {
            if let Some(channel) = channel {
                act::join_voice(state, me.perms, me.user, channel)?;
            }
            Ok(ServerEvent::VoiceState { user: me.user, channel, muted, deafened, since })
        })
    }

    pub fn voice_targets(&self, server: ServerId, channel: ChannelId) -> Vec<(UserId, String)> {
        let Some(me) = self.me_id() else { return Vec::new() };
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return Vec::new() };
        state
            .voice_members(channel)
            .into_iter()
            .filter(|user| *user != me)
            .filter_map(|user| Some((user, state.voice_node(user)?)))
            .collect()
    }

    pub fn voice_join(&self, server: ServerId, user: UserId) -> Option<i64> {
        self.servers.lock().unwrap().get(&server).and_then(|state| state.voice_device_since(user))
    }

    pub fn caller(&self, server: ServerId, user: UserId) -> commy_view::pet::Caller {
        self.servers.lock().unwrap().get(&server).map(|state| commy_view::pet::Caller::of(state, user)).unwrap_or_default()
    }

    pub fn voice_peer_ok(&self, server: ServerId, user: UserId, node: &str, channel: ChannelId) -> bool {
        let servers = self.servers.lock().unwrap();
        servers.get(&server).is_some_and(|state| state.media_peer_ok(user, node, channel, true))
    }

    pub fn sibling_greeting(&self, event: &ServerEvent, ours: &str) -> Option<String> {
        let ServerEvent::DeviceAnnounce { user, node, voice: None, .. } = event else { return None };
        (Some(*user) == self.me_id() && !node.eq_ignore_ascii_case(ours)).then(|| node.to_ascii_lowercase())
    }

    pub fn seat_taken_elsewhere(&self, event: &ServerEvent, ours: &str, joined_ms: i64) -> bool {
        let ServerEvent::DeviceAnnounce { user, node, voice: Some(_), since: Some(since), .. } = event else { return false };
        Some(*user) == self.me_id() && !node.eq_ignore_ascii_case(ours) && *since > joined_ms
    }

    pub fn voice_moved_away(&self, server: ServerId, ours: &str) -> bool {
        let Some(me) = self.me_id() else { return false };
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return false };
        state.voice_states.contains_key(&me) && state.voice_device(me).is_some_and(|node| !node.eq_ignore_ascii_case(ours))
    }

    pub fn start_group(&self, server: ServerId) -> Result<Vec<WirePayload>, String> {
        self.start(server, commy_core::Server::group)
    }

    pub fn start(&self, server: ServerId, make: impl FnOnce(UserId) -> commy_core::Server) -> Result<Vec<WirePayload>, String> {
        let (profile, _) = self.me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let mut made = make(profile.id);
        made.id = server;
        let mut state = ServerState::new(made);
        state.profiles.insert(profile.id, profile.clone());
        let mut servers = self.servers.lock().unwrap();
        if servers.contains_key(&server) {
            return Err("that server already exists".into());
        }
        servers.insert(server, state);
        drop(servers);
        Ok(self.tend_scope(server, KeyScope::Community))
    }

    pub fn key_records_missing(&self, server: ServerId, handed_key: bool) -> bool {
        self.servers.lock().unwrap().get(&server).is_some_and(|state| commy_view::keys::key_records_missing(state, handed_key))
    }

    pub fn key_work(&self, server: ServerId, handed_key: bool) -> Vec<KeyScope> {
        let Some(me) = self.me_id() else { return Vec::new() };
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server).filter(|s| s.server.owner == me && !s.is_deleted()) else { return Vec::new() };
        if commy_view::keys::key_records_missing(state, handed_key) {
            return Vec::new();
        }
        let holder = self.keys();
        let mut scopes = holder.scopes_with_work(state);
        if !scopes.contains(&KeyScope::Community) && holder.bot_keys_owed(state, &streams::CommunityLanes(server)) {
            scopes.push(KeyScope::Community);
        }
        scopes
    }

    pub fn tend_scope(&self, server: ServerId, scope: KeyScope) -> Vec<WirePayload> {
        let Some((profile, identity)) = self.me.lock().unwrap().clone() else { return Vec::new() };
        let holder = KeyHolder::new(Some((profile.id, identity.clone())));
        let mut servers = self.servers.lock().unwrap();
        let Some(state) = servers.get_mut(&server) else { return Vec::new() };
        let mut out = Vec::new();
        let mut events = holder.scope_events(state, scope);
        if events.is_empty() && scope == KeyScope::Community {
            events = holder.bot_key_events(state, &streams::CommunityLanes(server));
        }
        let mut applied = Vec::new();
        for event in events {
            let at = state.signing_time(&event, Utc::now().timestamp_millis());
            let signed = SignedEvent::sign(server, profile.id, at, event.clone(), &identity);
            if state.apply_own(&signed).is_err() {
                break;
            }
            applied.push(event);
            out.push(WirePayload::Signed(signed));
        }
        let mut records: Vec<WirePayload> = streams::records_for_grants(state, &applied).into_iter().filter(|record| !out.contains(record)).collect();
        records.extend(out);
        records
    }

    pub fn writes_behind(&self, server: ServerId, given: Option<(KeyId, ChannelSecret)>) -> bool {
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return false };
        let Some(ring) = self.keys().community_ring(state, given) else { return false };
        streams::writes_behind(state, &ring, Utc::now().timestamp_millis())
    }

    pub fn holds_messages_in(&self, server: ServerId, channel: ChannelId, given: Option<(KeyId, ChannelSecret)>) -> bool {
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return false };
        let holder = self.keys();
        let Some(ring) = holder.community_ring(state, given) else { return false };
        streams::holds_messages_in(state, channel, &ring, &holder.day_ring(state), Utc::now().timestamp_millis())
    }

    pub fn shut_invite_server_name(&self, server: ServerId, given: KeyId) -> Option<String> {
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server)?;
        streams::invite_shut(state, given, Utc::now().timestamp_millis()).then(|| state.server.name.clone())
    }

    pub fn owner_copy(&self, server: ServerId) -> Vec<WirePayload> {
        let Some((profile, identity)) = self.me.lock().unwrap().clone() else { return Vec::new() };
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server).filter(|s| s.server.owner == profile.id && !s.is_deleted()) else { return Vec::new() };
        let mut snapshot = build_sync_response_within(state, 0, profile.id, streams::SNAPSHOT_BYTES);
        sign_sync_response(&mut snapshot, Utc::now().timestamp_millis(), &identity);
        std::iter::once(snapshot).chain(streams::owner_key_records(state)).collect()
    }

    pub fn owner_checkpoints(&self, server: ServerId, covers: &[u64]) -> Vec<Vec<Vec<u8>>> {
        let Some((profile, identity)) = self.me.lock().unwrap().clone() else { return Vec::new() };
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server).filter(|s| s.server.owner == profile.id && !s.is_deleted()) else { return Vec::new() };
        let snapshot = commy_net::checkpoint::snapshot_of(state, profile.id, Utc::now().timestamp_millis(), &identity);
        covers.iter().map(|covers| commy_net::checkpoint::records(&snapshot, *covers, &identity).unwrap_or_default()).collect()
    }

    pub fn ticket_owner_key(&self, server: ServerId) -> Option<IdentityKey> {
        self.tickets.get(&server)?.owner.map(|(_, key)| key)
    }

    pub fn newest_community_key(&self, server: ServerId) -> Option<(KeyId, ChannelSecret)> {
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server)?;
        let ring = self.keys().community_ring(state, None)?;
        ring.newest_in(state, KeyScope::Community).map(|(id, secret)| (id, secret.clone()))
    }

    pub fn gone(&self, server: ServerId) -> Option<(String, &'static str)> {
        let me = self.me_id()?;
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server)?;
        let notice = if state.is_deleted() {
            "server-deleted"
        } else if state.server.is_banned(me) {
            "banned"
        } else if state.server.is_member(me) {
            return None;
        } else if state.home_refused(me) {
            "home-blocked"
        } else if state.signed_actions().iter().any(|s| s.action.by != me && s.event == ServerEvent::MemberLeave { server, user: me }) {
            "kicked"
        } else {
            "left"
        };
        Some((state.server.name.clone(), notice))
    }

    pub fn sync_hosts(&self) -> HashMap<ServerId, Option<String>> {
        self.servers.lock().unwrap().iter().map(|(sid, state)| (*sid, state.server.sync_host.clone())).collect()
    }

    pub fn ready_for_days(&self, server: ServerId) -> Option<WirePayload> {
        let (profile, identity) = self.me.lock().unwrap().clone()?;
        let mut servers = self.servers.lock().unwrap();
        let state = servers.get_mut(&server).filter(|state| state.server.owner != profile.id && !state.is_deleted())?;
        let event = commy_core::day_chain::ready_event(&state.server, profile.id)?;
        let at = state.signing_time(&event, Utc::now().timestamp_millis());
        let signed = SignedEvent::sign(server, profile.id, at, event, &identity);
        state.apply_own(&signed).ok()?;
        Some(WirePayload::Signed(signed))
    }

    pub fn joined_servers(&self) -> Vec<ServerId> {
        self.servers.lock().unwrap().keys().copied().collect()
    }

    pub fn owned_servers(&self) -> Vec<ServerId> {
        let Some(me) = self.me_id() else { return Vec::new() };
        self.servers.lock().unwrap().iter().filter(|(_, s)| s.server.owner == me && !s.is_deleted()).map(|(id, _)| *id).collect()
    }

    pub fn claimable_servers(&self) -> HashSet<ServerId> {
        let Some((me, ours)) = self.me.lock().unwrap().as_ref().map(|(profile, identity)| (profile.id, identity.public())) else { return HashSet::new() };
        let servers = self.servers.lock().unwrap();
        let speaks_for_owner = |state: &ServerState| state.identity_of(me).is_none_or(|known| known == ours);
        servers.iter().filter(|(_, s)| s.server.owner == me && !s.is_deleted() && speaks_for_owner(s)).map(|(id, _)| *id).collect()
    }

    pub fn handed_on_servers(&self) -> HashSet<ServerId> {
        let Some(me) = self.me_id() else { return HashSet::new() };
        self.servers.lock().unwrap().iter().filter(|(_, s)| s.server.owner != me && !s.is_deleted()).map(|(id, _)| *id).collect()
    }

    pub fn summary(&self, server: ServerId) -> Option<ServerSummary> {
        let me = self.me_id();
        self.servers.lock().unwrap().get(&server).map(|state| ServerSummary::from_state(state, me))
    }

    pub fn is_group(&self, server: ServerId) -> bool {
        self.servers.lock().unwrap().get(&server).is_some_and(|s| s.server.group)
    }

    pub fn join_payload(&self, server: ServerId, details: bool) -> Option<WirePayload> {
        let (profile, identity) = self.me.lock().unwrap().clone()?;
        let mut shown = profile.as_seen_by_others();
        if !details {
            shown = shown.without_details();
        }
        let event = ServerEvent::MemberJoin { server, profile: shown };
        Some(WirePayload::Signed(SignedEvent::sign(server, profile.id, Utc::now().timestamp_millis(), event, &identity)))
    }

    pub fn join_ask(&self, server: ServerId, note: &str, asked_at: i64) -> Option<commy_net::KnockRequest> {
        let (profile, identity) = self.me.lock().unwrap().clone()?;
        let event = commy_view::join_requests::ask(server, &profile, note, asked_at).ok()?;
        Some(commy_net::KnockRequest { server, ask: SignedEvent::sign(server, profile.id, asked_at, event, &identity) })
    }

    pub fn edit_me(&self, edit: impl FnOnce(&mut UserProfile)) -> Result<UserProfile, String> {
        let mut me = self.me.lock().unwrap();
        let (profile, _) = me.as_mut().ok_or("Your servers are not unlocked yet")?;
        edit(profile);
        Ok(profile.clone())
    }

    pub fn edit_me_if(&self, edit: impl FnOnce(&mut UserProfile) -> bool) -> Option<UserProfile> {
        let mut me = self.me.lock().unwrap();
        let (profile, _) = me.as_mut()?;
        edit(profile).then(|| profile.clone())
    }

    pub fn announce_profile(&self, details: bool) -> Vec<(ServerId, WirePayload)> {
        let Some((profile, identity)) = self.me.lock().unwrap().clone() else { return Vec::new() };
        let mut shown = profile.as_seen_by_others();
        if !details {
            shown = shown.without_details();
        }
        let at = Utc::now().timestamp_millis();
        let mut servers = self.servers.lock().unwrap();
        servers
            .iter_mut()
            .filter(|(_, state)| state.server.is_current_member(profile.id))
            .map(|(server, state)| {
                let _ = state.apply(ServerEvent::ProfileUpdate { profile: profile.clone() });
                let signed = SignedEvent::sign(*server, profile.id, at, ServerEvent::ProfileUpdate { profile: shown.clone() }, &identity);
                let payload = if action::self_signed(&signed.event) { WirePayload::Event(signed.event) } else { WirePayload::Signed(signed) };
                (*server, payload)
            })
            .collect()
    }

    pub fn own_pronouns(&self) -> Option<String> {
        let me = self.me_id()?;
        self.servers.lock().unwrap().values().find_map(|state| state.server.pronouns.get(&me).cloned())
    }

    pub fn pronoun_updates(&self, pronouns: Option<String>) -> Vec<(ServerId, WirePayload)> {
        let Some((profile, identity)) = self.me.lock().unwrap().clone() else { return Vec::new() };
        let now = Utc::now();
        let mut servers = self.servers.lock().unwrap();
        servers
            .iter_mut()
            .filter(|(_, state)| state.server.is_current_member(profile.id))
            .filter_map(|(server, state)| {
                let me = act::Me { user: profile.id, perms: state.server.permissions_for(profile.id), now };
                let event = ServerEvent::PronounsSet { server: *server, user: profile.id, pronouns: pronouns.clone() };
                Some((*server, sign_own(state, *server, &me, &identity, event).ok()?))
            })
            .collect()
    }

    pub fn group_invite_from(&self, server: ServerId, given: Option<(KeyId, ChannelSecret)>) -> Result<(ServerTicket, Option<(KeyId, ChannelSecret)>), String> {
        if !self.is_group(server) {
            return Err("that is not a group you are in".into());
        }
        self.invite_ticket(server, given)
    }

    pub fn invite_ticket(&self, server: ServerId, given: Option<(KeyId, ChannelSecret)>) -> Result<(ServerTicket, Option<(KeyId, ChannelSecret)>), String> {
        let me = self.me_id().ok_or("Your servers are not unlocked yet")?;
        let ticket = self.tickets.get(&server).filter(|t| t.owner.is_some()).cloned().ok_or("no invite available; you may be offline")?;
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).filter(|s| s.server.is_current_member(me)).ok_or("that is not a server you are in")?;
        Ok((ticket, self.keys().invite_key(state, given)))
    }

    pub fn farewell(&self) -> Vec<(ServerId, WirePayload)> {
        match self.me.lock().unwrap().as_ref() {
            Some((profile, _)) if profile.presence != Presence::Invisible => {}
            _ => return Vec::new(),
        }
        self.presence_everywhere(|_| Presence::Offline)
    }

    pub fn will(&self, server: ServerId) -> Option<WirePayload> {
        let (profile, identity) = self.me.lock().unwrap().clone()?;
        if profile.presence == Presence::Invisible {
            return None;
        }
        let gone = ServerEvent::PresenceUpdate { user: profile.id, presence: Presence::Offline };
        let after_greeting = Utc::now().timestamp_millis() + 1;
        Some(WirePayload::Signed(SignedEvent::sign(server, profile.id, after_greeting, gone, &identity)))
    }

    pub fn presence_now(&self) -> Vec<(ServerId, WirePayload)> {
        self.presence_everywhere(|profile| profile.presence.as_seen_by_others())
    }

    fn presence_everywhere(&self, presence: impl Fn(&UserProfile) -> Presence) -> Vec<(ServerId, WirePayload)> {
        let Some((profile, identity)) = self.me.lock().unwrap().clone() else { return Vec::new() };
        let event = ServerEvent::PresenceUpdate { user: profile.id, presence: presence(&profile) };
        let at = Utc::now().timestamp_millis();
        let servers: Vec<ServerId> = self.servers.lock().unwrap().keys().copied().collect();
        servers
            .into_iter()
            .map(|server| (server, WirePayload::Signed(SignedEvent::sign(server, profile.id, at, event.clone(), &identity))))
            .collect()
    }

    pub fn sweep_presence(&self, wall_ms: i64) -> Vec<ServerId> {
        let Some(me) = self.me_id() else { return Vec::new() };
        let mut servers = self.servers.lock().unwrap();
        let mut live = self.liveness.lock().unwrap();
        live.sweep(servers.iter_mut(), me, web_time::Instant::now(), wall_ms, liveness::EXPIRE)
    }

    pub fn install_mirror(&self, server: ServerId, bytes: &[u8]) -> Result<bool, String> {
        let snapshot: Snapshot = serde_json::from_slice(bytes).map_err(|_| "That server copy is damaged".to_string())?;
        if snapshot.server.id != server {
            return Err("That server copy is for another server".into());
        }
        self.install_copy(snapshot)
    }

    pub fn install_copy(&self, snapshot: Snapshot) -> Result<bool, String> {
        let server = snapshot.server.id;
        let me = self.me_id().ok_or("Your servers are not unlocked yet")?;
        if !snapshot.server.is_member(me) {
            return Err("You are not a member of that server".into());
        }
        let mut servers = self.servers.lock().unwrap();
        if servers.contains_key(&server) {
            return Ok(false);
        }
        servers.insert(server, ServerState::from_snapshot(snapshot));
        Ok(true)
    }

    pub fn install_owner_snapshot(&self, server: ServerId, payload: WirePayload) -> Result<bool, String> {
        self.install_snapshot(server, payload, SNAPSHOT_MAX_AGE_MS, None)
    }

    pub fn install_service_snapshot(&self, server: ServerId, payload: WirePayload, joined_ms: Option<i64>) -> Result<bool, String> {
        self.install_snapshot(server, payload, streams::RETENTION_MS, joined_ms)
    }

    pub fn vouched(&self, server: ServerId, payload: &WirePayload, max_age_ms: i64) -> Result<(), String> {
        let ticket = self.tickets.get(&server).ok_or("No invite for that server")?;
        let (owner, key) = ticket.owner.ok_or("That invite does not name its owner")?;
        let WirePayload::SyncResponse { server: remote, by, at, .. } = payload else {
            return Err("That is not a server copy".into());
        };
        let fresh = (Utc::now().timestamp_millis() - *at).abs() <= max_age_ms;
        if remote.id != server || *by != owner || remote.owner != owner || !fresh || !verify_sync_response(payload, &key) {
            return Err("Ignored a server copy its owner did not sign".into());
        }
        Ok(())
    }

    fn install_snapshot(&self, server: ServerId, payload: WirePayload, max_age_ms: i64, joined_ms: Option<i64>) -> Result<bool, String> {
        if !matches!(payload, WirePayload::SyncResponse { .. }) {
            return Ok(false);
        }
        self.vouched(server, &payload, max_age_ms)?;
        let WirePayload::SyncResponse { server: mut remote, members, profiles, recent_messages, at, .. } = payload else {
            return Ok(false);
        };
        let me = self.profile().ok_or("Your servers are not unlocked yet")?;
        remote.members = members.into_iter().map(member_of).collect();
        let expressions = commy_net::catchup::Expressions::take_from(&mut remote);
        let member = remote.is_member(me.id);
        let before_i_joined = joined_ms.is_some_and(|joined| at < joined);
        if remote.is_banned(me.id) || (!member && !before_i_joined) {
            return Err("You are not a member of that server yet".into());
        }
        let mut servers = self.servers.lock().unwrap();
        if servers.contains_key(&server) {
            return Ok(false);
        }
        let mut state = ServerState::new(remote);
        state.set_action_floor(at);
        expressions.adopt_unheard(&mut state);
        for profile in profiles {
            state.profiles.insert(profile.id, profile.as_seen_by_others());
        }
        let joined = state.join_as_of(me, joined_ms.unwrap_or_else(|| Utc::now().timestamp_millis()));
        if !member && joined != Ok(true) {
            return Err("Could not join that server from its copy".into());
        }
        for message in recent_messages {
            let _ = state.apply(ServerEvent::MessageCreate { message });
        }
        servers.insert(server, state);
        Ok(true)
    }

    pub fn learn_from_snapshot(&self, server: ServerId, payload: &WirePayload) -> bool {
        if self.vouched(server, payload, streams::RETENTION_MS).is_err() {
            return false;
        }
        let WirePayload::SyncResponse { server: remote, profiles, .. } = payload else { return false };
        let mut servers = self.servers.lock().unwrap();
        let Some(state) = servers.get_mut(&server) else { return false };
        let learned_profiles = !commy_net::catchup::apply_profiles(state, profiles.clone()).is_empty();
        let learned_expressions = commy_net::catchup::Expressions::of(remote).adopt_unheard(state);
        learned_profiles || learned_expressions
    }

    pub fn forget(&mut self, server: ServerId) {
        self.tickets.remove(&server);
        self.servers.lock().unwrap().remove(&server);
    }

    pub fn sync_wants(&self, given: &HashMap<ServerId, (KeyId, ChannelSecret)>, now_ms: i64) -> HashMap<ServerId, Vec<Want>> {
        let Some((me, identity)) = self.me.lock().unwrap().as_ref().map(|(profile, identity)| (profile.id, identity.clone())) else {
            return HashMap::new();
        };
        let holder = KeyHolder::new(Some((me, identity.clone())));
        let servers = self.servers.lock().unwrap();
        self.tickets
            .keys()
            .filter_map(|sid| {
                let given = given.get(sid).cloned();
                let Some(state) = servers.get(sid) else {
                    let (key, secret) = given?;
                    return Some((*sid, vec![streams::bootstrap(*sid, key, &secret)]));
                };
                let community = holder.community_ring(state, given.clone())?;
                let locked = |channel| Keyring::unlock(state, channel, me, &identity);
                let mut wants = streams::wanted_with_days(state, me, &community, &holder.day_ring(state), locked, now_ms);
                let stranded = !wants.iter().any(|w| w.lane == Lane::State) && state.server.is_current_member(me) && !state.is_deleted();
                if let Some((key, secret)) = given.filter(|_| stranded) {
                    wants.push(streams::bootstrap(*sid, key, &secret));
                }
                (!wants.is_empty()).then_some((*sid, wants))
            })
            .collect()
    }

    pub fn identity_secret(&self) -> Option<[u8; 32]> {
        self.me.lock().unwrap().as_ref().map(|(_, identity)| identity.to_bytes())
    }

    pub fn every_stream(&self, server: ServerId, given: &HashMap<ServerId, (KeyId, ChannelSecret)>) -> Vec<StreamKeys> {
        let Some((me, identity)) = self.me.lock().unwrap().as_ref().map(|(profile, identity)| (profile.id, identity.clone())) else {
            return Vec::new();
        };
        let holder = KeyHolder::new(Some((me, identity.clone())));
        let servers = self.servers.lock().unwrap();
        let Some(state) = servers.get(&server) else { return Vec::new() };
        let Some(community) = holder.community_ring(state, given.get(&server).cloned()) else { return Vec::new() };
        let locked = |channel| Keyring::unlock(state, channel, me, &identity);
        streams::every_stream_with_days(state, &community, &holder.day_ring(state), locked).into_iter().map(|(_, keys)| keys).collect()
    }

    pub fn day_keys(&self, server: ServerId) -> Option<commy_net::gossip_seal::DayKeys> {
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server).filter(|state| commy_core::day_chain::is_on(&state.server))?;
        let ring = self.keys().day_ring(state);
        Some(commy_net::gossip_seal::DayKeys { sealer: ring.sealer(state), ring })
    }

    pub fn own_inboxes(&self, given: &HashMap<ServerId, (KeyId, ChannelSecret)>, now_ms: i64) -> Vec<(Option<ServerId>, StreamKeys)> {
        let Some(me) = self.me_id() else { return Vec::new() };
        let holder = self.keys();
        let servers = self.servers.lock().unwrap();
        servers
            .iter()
            .filter_map(|(sid, state)| {
                let ring = holder.community_ring(state, given.get(sid).cloned())?;
                Some(inbox::inboxes(state, me, &ring, now_ms).into_iter().map(|keys| (Some(*sid), keys)).collect::<Vec<_>>())
            })
            .flatten()
            .collect()
    }

    pub fn inbox_to(&self, given: &HashMap<ServerId, (KeyId, ChannelSecret)>, to: UserId) -> Option<StreamKeys> {
        let me = self.me_id()?;
        let holder = self.keys();
        let servers = self.servers.lock().unwrap();
        let mut sids: Vec<&ServerId> = servers.keys().collect();
        sids.sort();
        sids.into_iter().find_map(|sid| {
            let state = servers.get(sid)?;
            let ring = holder.community_ring(state, given.get(sid).cloned())?;
            inbox::writable(state, me, to, &ring)
        })
    }

    pub fn message_created_payload(&self, server: ServerId, message: &Message) -> Option<serde_json::Value> {
        let me = self.profile();
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server)?;
        let channel = state.server.channel(message.channel);
        let mentions = me.map(|me| mentions_of_me(state, &me, message)).unwrap_or_default();
        Some(serde_json::json!({
            "server": server.to_string(),
            "server_name": state.server.name,
            "channel": message.channel.to_string(),
            "channel_name": channel.map(|c| c.name.clone()).unwrap_or_default(),
            "announcement": channel.is_some_and(|c| c.kind == ChannelKind::Announcement),
            "sensitive": channel.is_some_and(|c| c.sensitive),
            "author": message.author.to_string(),
            "author_name": state.profiles.get(&message.author).map(|p| p.visible_name().to_string()).unwrap_or_else(|| "Someone".into()),
            "mentioned": mentions.any(),
            "mentions": mentions.kinds(),
            "content": message.content,
            "has_attachments": message.files().next().is_some(),
            "voice_message": commy_core::message::only_a_voice_message(&message.content, message.attachments.iter()),
            "tts": message.speaks_for(state.server.permissions_for(message.author)),
            "id": message.id.to_string(),
            "at_ms": message.created_at.timestamp_millis(),
        }))
    }

    pub fn wake_whos(&self, server: ServerId, message: &Message, due: impl FnOnce() -> server_wake::RingDue) -> Option<(bool, server_wake::RingWhos, String)> {
        let keys = self.keys();
        let me = keys.user().filter(|me| *me == message.author)?;
        let servers = self.servers.lock().unwrap();
        let state = servers.get(&server)?;
        let private = state.server.channel(message.channel).is_some_and(|c| c.is_private());
        let opened = keys.open(state, message)?;
        let text = match commy_net::private_group::is_private(message) {
            true => String::new(),
            false => server_wake::wake_text(&opened.content, &message.attachments),
        };
        Some((private, server_wake::ring_plan(state, me, message.channel, &opened.content, due()), text))
    }
}

fn mentions_of_me(state: &ServerState, me: &UserProfile, message: &Message) -> commy_core::mention::Mentions {
    let names = state.server.names_that_mention(me);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    state.server.mentions_of(message.author, &message.content, me.id, &names)
}

fn sign_own(state: &mut ServerState, server: ServerId, me: &act::Me, identity: &Identity, event: ServerEvent) -> Result<WirePayload, String> {
    let signed = SignedEvent::sign(server, me.user, me.now.timestamp_millis(), event, identity);
    state.apply_own(&signed).map_err(|e| e.to_string())?;
    Ok(if action::self_signed(&signed.event) { WirePayload::Event(signed.event) } else { WirePayload::Signed(signed) })
}

pub fn clean_message(content: &str) -> Result<String, String> {
    let content = content.trim();
    if content.is_empty() || content.len() > MAX_MESSAGE_LEN {
        return Err(format!("Messages must be 1 to {MAX_MESSAGE_LEN} characters"));
    }
    Ok(content.to_string())
}

fn check_can_post(state: &ServerState, user: UserId, channel: ChannelId) -> Result<(), String> {
    let perms = state.server.permissions_for(user);
    let exempt = user == state.server.owner || perms.allows(Permissions::MANAGE_SERVER);
    if state.server.rules.is_some() && !exempt && !state.server.rules_accepted.contains(&user) {
        return Err("read and accept the server rules before posting".into());
    }
    state.server.channel(channel).ok_or("That channel no longer exists")?;
    act::can_post(state, perms, user, channel, Utc::now())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seat {
    pub channel: ChannelId,
    pub since_ms: i64,
    pub muted: bool,
    pub deafened: bool,
}

impl Seat {
    fn voice_state(self, user: UserId) -> ServerEvent {
        let since = Some(self.since_ms.div_euclid(1000));
        ServerEvent::VoiceState { user, channel: Some(self.channel), muted: self.muted, deafened: self.deafened, since }
    }
}

fn sign_all(server: ServerId, profile: &UserProfile, identity: &Identity, events: impl IntoIterator<Item = ServerEvent>) -> Vec<WirePayload> {
    let at = Utc::now().timestamp_millis();
    events.into_iter().map(|event| WirePayload::Signed(SignedEvent::sign(server, profile.id, at, event, identity))).collect()
}

pub struct PollForm {
    pub question: String,
    pub options: Vec<String>,
    pub multi: bool,
    pub hours: Option<u32>,
}

fn seal_sign_apply(state: &mut ServerState, keys: &KeyHolder, identity: &Identity, mut message: Message) -> Result<(Message, MessageView), String> {
    let server = state.server.id;
    keys.seal_outgoing(state, &mut message)?;
    message.sign(server, identity);
    if !fits_one_gossip_frame(&message) {
        return Err("That message is too long to send; try splitting it up".into());
    }
    if let Some(hold) = keys.hold(state, &message) {
        return Err(hold.refusal().into());
    }
    state.apply(ServerEvent::MessageCreate { message: message.clone() }).map_err(|e| e.to_string())?;
    let view = MessageView::build(&message, state, keys);
    Ok((message, view))
}

fn fits_one_gossip_frame(message: &Message) -> bool {
    let wire = WirePayload::Event(ServerEvent::MessageCreate { message: message.clone() });
    gossip_size(&wire) <= MAX_GOSSIP_BYTES
}

fn member_of(m: SyncMember) -> commy_core::Member {
    let joined_at = chrono::DateTime::from_timestamp_millis(m.joined_ms).unwrap_or_default();
    commy_core::Member { user: m.user, nickname: m.nickname, roles: m.roles, joined_at, timeout: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::Server;
    use commy_net::protocol::{build_sync_response, sign_sync_response};

    struct World {
        client: Client,
        owner: (UserProfile, Identity),
        server: ServerId,
        channel: ChannelId,
        state: ServerState,
    }

    fn world() -> World {
        let owner_identity = Identity::generate();
        let mut owner = UserProfile::new("owner");
        owner.identity = Some(owner_identity.public());
        let my_identity = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(my_identity.public());
        let server = Server::new("Hangout", owner.id);
        let (sid, channel) = (server.id, server.channels[0].id);
        let mut state = ServerState::new(server);
        state.profiles.insert(owner.id, owner.clone());
        state.apply(ServerEvent::MemberJoin { server: sid, profile: me.clone() }).unwrap();
        let mut hello = Message::new(channel, owner.id, "hello");
        hello.sign(sid, &owner_identity);
        state.apply(ServerEvent::MessageCreate { message: hello }).unwrap();
        let client = Client::default();
        *client.me.lock().unwrap() = Some((me, my_identity));
        World { client, owner: (owner, owner_identity), server: sid, channel, state }
    }

    #[test]
    fn a_group_started_in_the_browser_has_a_key_and_an_owner_copy_an_invited_friend_can_open() {
        let mine = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(mine.public());
        let creator = Client::default();
        *creator.me.lock().unwrap() = Some((me.clone(), mine.clone()));
        let group = ServerId::new();
        assert!(!creator.start_group(group).unwrap().is_empty());
        assert!(creator.start_group(group).is_err());
        assert!(creator.is_group(group));
        assert_eq!(creator.owned_servers(), vec![group]);
        for _ in 0..3 {
            creator.tend_scope(group, KeyScope::Community);
        }
        assert!(creator.key_work(group, true).is_empty(), "the new key needs nothing more");
        let servers = creator.servers.lock().unwrap();
        assert!(commy_core::day_chain::is_on(&servers[&group].server), "a group of one is ready for day keys straight away");
        assert!(servers[&group].day_chain().newest().is_some());
        drop(servers);
        let mut ticket = ServerTicket::new(group, "", [0u8; 32], Vec::new());
        ticket.owner = Some((me.id, mine.public()));
        let mut creator = creator;
        creator.tickets.insert(group, ticket.clone());
        let (key, _) = creator.newest_community_key(group).unwrap();
        let (_, invited) = creator.group_invite_from(group, None).unwrap();
        assert_eq!(invited.map(|(id, _)| id), Some(key));
        let copy = creator.owner_copy(group);
        assert!(matches!(copy[0], WirePayload::SyncResponse { .. }));
        assert!(copy[1..].iter().any(|p| matches!(p, WirePayload::Signed(s) if matches!(s.event, ServerEvent::CommunityKeyAdd { .. }))));

        let theirs = Identity::generate();
        let mut friend_profile = UserProfile::new("friend");
        friend_profile.identity = Some(theirs.public());
        let mut friend = Client::default();
        *friend.me.lock().unwrap() = Some((friend_profile.clone(), theirs));
        friend.tickets.insert(group, ticket);
        let joined = Utc::now().timestamp_millis() + 1_000;
        assert!(friend.install_service_snapshot(group, copy[0].clone(), Some(joined)).unwrap());
        assert!(friend.is_group(group));
        assert!(friend.servers.lock().unwrap()[&group].server.is_current_member(friend_profile.id));
        assert!(friend.owned_servers().is_empty());
    }

    #[test]
    fn a_new_members_grant_goes_out_after_the_key_it_opens() {
        let mine = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(mine.public());
        let owner = Client::default();
        *owner.me.lock().unwrap() = Some((me, mine));
        let server = ServerId::new();
        let first = owner.start(server, |id| commy_core::Server::new("Reach", id)).unwrap();
        let new_keys = first.iter().filter(|payload| matches!(payload, WirePayload::Signed(s) if matches!(s.event, ServerEvent::CommunityKeyAdd { .. }))).count();
        assert_eq!(new_keys, 1, "a brand new key goes out once");
        let ben_identity = Identity::generate();
        let mut ben = UserProfile::new("ben");
        ben.identity = Some(ben_identity.public());
        let joined = SignedEvent::sign(server, ben.id, Utc::now().timestamp_millis(), ServerEvent::MemberJoin { server, profile: ben.clone() }, &ben_identity);
        assert_eq!(owner.apply_stored(server, joined.event, Some(joined.action), true), Applied::Changed);

        let handed = owner.tend_scope(server, KeyScope::Community);
        let kinds: Vec<&str> = handed
            .iter()
            .map(|payload| match payload {
                WirePayload::Signed(signed) => match &signed.event {
                    ServerEvent::CommunityKeyAdd { .. } => "key",
                    ServerEvent::CommunityKeyGrant { user, .. } if *user == ben.id => "grant",
                    _ => "other",
                },
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, vec!["key", "grant"], "someone reading an older stream can open the grant");
    }

    #[test]
    fn a_template_servers_rules_go_out_as_a_signed_event_for_joiners() {
        let mine = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(mine.public());
        let creator = Client::default();
        *creator.me.lock().unwrap() = Some((me, mine));
        let server = ServerId::new();
        let template = commy_view::templates::resolve(Some("community")).unwrap();
        creator.start(server, |owner| template.build("Town Square", owner)).unwrap();
        let founding = {
            let servers = creator.servers.lock().unwrap();
            commy_core::template::ServerTemplate::founding_events(&servers[&server].server)
        };
        assert_eq!(founding.len(), 1);
        for event in founding {
            let payload = creator.act(server, |_, _, _, _| Ok(event)).unwrap();
            assert!(matches!(payload, WirePayload::Signed(ref s) if matches!(s.event, ServerEvent::RulesSet { rules: Some(_), .. })));
        }
    }

    #[test]
    fn a_server_made_in_the_browser_follows_its_template_and_its_owner_can_rearrange_it() {
        let mine = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(mine.public());
        let creator = Client::default();
        *creator.me.lock().unwrap() = Some((me.clone(), mine));
        let server = ServerId::new();
        let template = commy_view::templates::resolve(Some("gaming")).unwrap();
        assert!(!creator.start(server, |owner| template.build("Game Night", owner)).unwrap().is_empty());
        assert!(!creator.is_group(server));
        assert_eq!(creator.owned_servers(), vec![server]);
        let view = creator.get_server(server).unwrap();
        assert_eq!(view.name, "Game Night");

        let made = creator.act(server, |state, me, _, _| commy_view::manage::create_channel(state, me.perms, "Speed Runs", "text", None)).unwrap();
        assert!(matches!(made, WirePayload::Signed(ref s) if matches!(s.event, ServerEvent::ChannelCreate { .. })));
        let renamed = creator.act(server, |state, me, _, _| commy_view::manage::rename(state, me.perms, "Late Night")).unwrap();
        assert!(matches!(renamed, WirePayload::Signed(_)));
        let (runs, others) = {
            let servers = creator.servers.lock().unwrap();
            let state = &servers[&server];
            assert_eq!(state.server.name, "Late Night");
            let runs = state.server.channels.iter().find(|c| c.name == "speed-runs").map(|c| c.id).unwrap();
            (runs, state.server.channels.iter().filter(|c| c.id != runs).count())
        };
        let moves = vec![commy_view::manage::ChannelMove { channel: runs, parent: None, position: 0 }];
        let moved = creator.act_all(server, |state, me| commy_view::manage::move_channels(state, me.perms, moves)).unwrap();
        assert_eq!(moved.len(), 1);
        assert_eq!(creator.servers.lock().unwrap()[&server].server.channel(runs).unwrap().position, 0);
        assert!(others > 0);
    }

    #[test]
    fn a_member_cannot_manage_a_server_they_do_not_run() {
        let w = world();
        w.client.servers.lock().unwrap().insert(w.server, w.state.clone());
        assert!(w.client.act(w.server, |state, me, _, _| commy_view::manage::rename(state, me.perms, "Mine now")).is_err());
        assert!(w.client.act(w.server, |state, me, _, _| commy_view::manage::delete_channel(state, me.perms, w.channel)).is_err());
        assert_eq!(w.client.servers.lock().unwrap()[&w.server].server.name, "Hangout");
    }

    #[test]
    fn a_member_can_invite_to_a_server_but_not_through_the_group_path() {
        let mut w = world();
        w.client.servers.lock().unwrap().insert(w.server, w.state.clone());
        assert!(w.client.invite_ticket(w.server, None).is_err(), "no ticket from the owner yet");
        let mut ticket = ServerTicket::new(w.server, "Hangout", [0u8; 32], Vec::new());
        ticket.owner = Some((w.owner.0.id, w.owner.1.public()));
        w.client.tickets.insert(w.server, ticket);
        let (ticket, _) = w.client.invite_ticket(w.server, None).unwrap();
        assert_eq!(ticket.server_name, "Hangout");
        assert!(w.client.group_invite_from(w.server, None).is_err());
        assert!(w.client.invite_ticket(ServerId::new(), None).is_err());
    }

    fn mirror(world: &World) -> Vec<u8> {
        serde_json::to_vec(&world.state.snapshot()).unwrap()
    }

    #[test]
    fn a_mirrored_server_lists_and_shows_its_history() {
        let w = world();
        assert!(w.client.install_mirror(w.server, &mirror(&w)).unwrap());
        assert_eq!(w.client.list_servers()[0].name, "Hangout");
        assert_eq!(w.client.get_server(w.server).unwrap().id, w.server.to_string());
        let messages = w.client.get_messages(w.server, w.channel, None).unwrap();
        assert_eq!(messages.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["hello"]);
        assert!(!w.client.install_mirror(w.server, &mirror(&w)).unwrap(), "only the first copy is taken");
    }

    #[test]
    fn a_copy_this_browser_kept_opens_with_its_history_and_shows_nobody_online() {
        let mut w = world();
        let me = w.client.profile().unwrap().id;
        w.state.profiles.get_mut(&me).unwrap().presence = Presence::Online;
        let key = commy_net::sealed::SealKey::generate();
        let account = commy_sync::StreamId([5; 32]);
        let copy = crate::browser_copy::ServerCopy { server: w.server, socket: "s".into(), cursors: Default::default(), snapshot: w.state.snapshot() };
        let sealed = crate::browser_copy::seal_server(&key, account, &copy).unwrap();
        let back = crate::browser_copy::restore(&key, account, &[(crate::browser_copy::server_name(w.server), sealed)].into());
        let kept = back.servers.into_iter().next().unwrap();
        assert!(w.client.install_copy(kept.snapshot.clone()).unwrap());
        let messages = w.client.get_messages(w.server, w.channel, None).unwrap();
        assert_eq!(messages.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["hello"]);
        assert!(!w.client.is_shown_online(w.server, me), "presence comes fresh from the sync service");
        assert!(!w.client.install_copy(kept.snapshot).unwrap(), "a server already open is left alone");
    }

    #[test]
    fn a_kept_copy_of_a_server_we_left_is_not_opened() {
        let w = world();
        let mut snapshot = w.state.snapshot();
        let me = w.client.profile().unwrap().id;
        snapshot.server.members.retain(|member| member.user != me);
        assert!(w.client.install_copy(snapshot).is_err());
        assert!(!w.client.has(w.server));
    }

    fn voice_channel(w: &World) -> ChannelId {
        w.state.server.channels.iter().find(|c| c.kind.is_voice()).map(|c| c.id).unwrap()
    }

    fn heard(observer: &mut ServerState, payloads: &[WirePayload]) {
        for payload in payloads {
            let WirePayload::Signed(signed) = payload else { panic!("voice changes are signed") };
            assert!(observer.admits_signed(signed).is_ok());
            observer.apply(signed.event.clone()).unwrap();
        }
    }

    #[test]
    fn a_second_device_sits_as_the_screen_beside_the_one_in_voice() {
        let w = world();
        assert!(w.client.install_mirror(w.server, &mirror(&w)).unwrap());
        let voice = voice_channel(&w);
        let other_room = w.state.server.channels.iter().find(|c| c.kind.is_voice() && c.id != voice).map(|c| c.id).unwrap();
        let me = w.client.profile().unwrap().id;
        let tv = [7u8; 32];
        let (ours, phone) = (liveness::node_hex(&tv), liveness::node_hex(&[8u8; 32]));
        let now = Utc::now().timestamp_millis();
        let from_phone = |room, since, screen| ServerEvent::DeviceAnnounce { server: w.server, user: me, node: phone.clone(), voice: room, since: room.map(|_| since), screen };
        let hears = |event: ServerEvent| {
            w.client.servers.lock().unwrap().get_mut(&w.server).unwrap().apply(event).unwrap();
        };
        assert!(!w.client.can_screen(w.server, voice, &ours), "no device of this account is in voice yet");
        hears(from_phone(Some(voice), 1_000, None));
        assert!(w.client.can_screen(w.server, voice, &ours));
        assert!(!w.client.can_screen(w.server, voice, &phone), "the device in voice is not a second seat");
        assert!(!w.client.can_screen(w.server, other_room, &ours));

        let mut observer = w.state.clone();
        observer.apply(from_phone(Some(voice), 1_000, None)).unwrap();
        w.client.set_screen(Some((w.server, voice)));
        heard(&mut observer, &[w.client.device_payload(w.server, &tv, None).unwrap()]);
        assert_eq!(observer.voice_device(me), Some(phone.as_str()), "the phone keeps the voice seat");
        assert_eq!(observer.screen_device(me, now), Some(ours.as_str()));
        assert_eq!(w.client.screen_fate(w.server, voice, &ours, now), ScreenFate::Kept);
        assert_eq!(w.client.screen_fate(w.server, voice, &ours, now + commy_core::devices::SCREEN_EXPIRE_MS + 5_000), ScreenFate::Taken, "a screen that stops saying so lapses");

        hears(from_phone(Some(voice), 1_000, Some(voice)));
        assert_eq!(w.client.screen_fate(w.server, voice, &ours, now), ScreenFate::Taken, "the phone took the picture back");
        let again = w.client.device_payload(w.server, &tv, None).unwrap();
        assert_eq!(w.client.screen_fate(w.server, voice, &ours, now), ScreenFate::Kept);
        heard(&mut observer, &[again]);

        hears(from_phone(Some(other_room), 2_000, None));
        assert_eq!(w.client.screen_fate(w.server, voice, &ours, now), ScreenFate::Moved(other_room));
        hears(from_phone(None, 0, None));
        assert_eq!(w.client.screen_fate(w.server, voice, &ours, now), ScreenFate::Left);

        w.client.set_screen(None);
        heard(&mut observer, &[w.client.device_payload(w.server, &tv, None).unwrap()]);
        assert!(observer.devices_of(me).iter().all(|d| d.screen.is_none()));
    }

    #[test]
    fn a_greeting_from_another_device_of_ours_is_told_where_we_sit() {
        let w = world();
        let me = w.client.profile().unwrap().id;
        let voice = voice_channel(&w);
        let (ours, phone) = (liveness::node_hex(&[7u8; 32]), liveness::node_hex(&[8u8; 32]));
        let announce = |user, node: &str, room| ServerEvent::DeviceAnnounce { server: w.server, user, node: node.to_string(), voice: room, since: room.map(|_| 1_000), screen: None };
        assert_eq!(w.client.sibling_greeting(&announce(me, &phone, None), &ours), Some(phone.clone()));
        assert_eq!(w.client.sibling_greeting(&announce(me, &phone.to_uppercase(), None), &ours), Some(phone.clone()));
        assert_eq!(w.client.sibling_greeting(&announce(me, &phone, Some(voice)), &ours), None, "it joined voice itself");
        assert_eq!(w.client.sibling_greeting(&announce(me, &ours.to_uppercase(), None), &ours), None, "that is us");
        assert_eq!(w.client.sibling_greeting(&announce(UserId::new(), &phone, None), &ours), None, "someone else");
    }

    #[test]
    fn a_later_join_by_another_device_of_ours_takes_the_seat_from_any_server() {
        let w = world();
        let me = w.client.profile().unwrap().id;
        let voice = voice_channel(&w);
        let (ours, phone) = (liveness::node_hex(&[7u8; 32]), liveness::node_hex(&[8u8; 32]));
        let announce = |user, node: &str, room, since| ServerEvent::DeviceAnnounce { server: ServerId::new(), user, node: node.to_string(), voice: room, since, screen: None };
        assert!(w.client.seat_taken_elsewhere(&announce(me, &phone, Some(voice), Some(2_000)), &ours, 1_000));
        assert!(!w.client.seat_taken_elsewhere(&announce(me, &phone, Some(voice), Some(500)), &ours, 1_000), "we joined after it did");
        assert!(!w.client.seat_taken_elsewhere(&announce(me, &phone, None, None), &ours, 1_000), "a greeting is not a join");
        assert!(!w.client.seat_taken_elsewhere(&announce(me, &ours.to_uppercase(), Some(voice), Some(2_000)), &ours, 1_000), "that is us");
        assert!(!w.client.seat_taken_elsewhere(&announce(UserId::new(), &phone, Some(voice), Some(2_000)), &ours, 1_000), "someone else");
    }

    #[test]
    fn joining_voice_names_this_tab_as_the_device_others_dial() {
        let w = world();
        assert!(w.client.install_mirror(w.server, &mirror(&w)).unwrap());
        let voice = voice_channel(&w);
        let me = w.client.profile().unwrap().id;
        let node = [7u8; 32];
        let hex = liveness::node_hex(&node);
        assert!(w.client.voice_state(w.server, Some(w.channel), false, false, Some(1)).is_err(), "a text channel has no voice");
        let joined = w.client.voice_state(w.server, Some(voice), false, false, Some(1)).unwrap();
        let mut observer = w.state.clone();
        heard(&mut observer, &[joined]);
        let seat = Seat { channel: voice, since_ms: 1_000, muted: false, deafened: false };
        heard(&mut observer, &w.client.here(w.server, &node, Some(seat)));
        assert_eq!(observer.voice_states.get(&me), Some(&voice));
        assert_eq!(observer.voice_node(me), Some(hex.clone()));
        assert!(observer.media_peer_ok(me, &hex, voice, true));
        assert!(!w.client.voice_moved_away(w.server, &hex));
        assert!(w.client.voice_moved_away(w.server, &liveness::node_hex(&[8u8; 32])), "another device of mine took the call");
        let other_room = w.state.server.channels.iter().find(|c| c.kind.is_voice() && c.id != voice).map(|c| c.id).unwrap();
        {
            let mut servers = w.client.servers.lock().unwrap();
            let state = servers.get_mut(&w.server).unwrap();
            state.apply(ServerEvent::VoiceState { user: me, channel: Some(other_room), muted: false, deafened: false, since: Some(2) }).unwrap();
            let desktop = liveness::node_hex(&[9u8; 32]);
            state.apply(ServerEvent::DeviceAnnounce { server: w.server, user: me, node: desktop, voice: Some(other_room), since: Some(2_000), screen: None }).unwrap();
        }
        assert!(w.client.voice_moved_away(w.server, &hex), "another device of mine joined a different room");

        let left = w.client.voice_state(w.server, None, false, false, None).unwrap();
        heard(&mut observer, std::slice::from_ref(&left));
        assert_eq!(observer.voice_states.get(&me), Some(&voice), "a leave alone does not unseat the device in voice");
        let stood_up = w.client.device_payload(w.server, &node, None).unwrap();
        heard(&mut observer, &[stood_up, left]);
        assert_eq!(observer.voice_states.get(&me), None);
    }

    #[test]
    fn someone_arriving_later_sees_the_browser_in_voice_from_its_greeting() {
        let w = world();
        assert!(w.client.install_mirror(w.server, &mirror(&w)).unwrap());
        let voice = voice_channel(&w);
        let me = w.client.profile().unwrap().id;
        let node = [7u8; 32];
        let seat = Seat { channel: voice, since_ms: 61_000, muted: true, deafened: false };
        let mut newcomer = w.state.clone();
        heard(&mut newcomer, &w.client.here(w.server, &node, Some(seat)));
        assert_eq!(newcomer.voice_states.get(&me), Some(&voice));
        assert_eq!(newcomer.voice_flags(me), (true, false));
        assert_eq!(newcomer.voice_since(me), Some(61));
        assert_eq!(newcomer.voice_node(me), Some(liveness::node_hex(&node)));
    }

    #[test]
    fn the_browser_dials_the_voice_device_of_everyone_else_in_the_channel_and_admits_only_them() {
        let w = world();
        assert!(w.client.install_mirror(w.server, &mirror(&w)).unwrap());
        let voice = voice_channel(&w);
        let (owner, identity) = w.owner.clone();
        let theirs = [3u8; 32];
        let at = Utc::now().timestamp_millis();
        for event in [
            ServerEvent::VoiceState { user: owner.id, channel: Some(voice), muted: false, deafened: false, since: Some(1) },
            ServerEvent::DeviceAnnounce { server: w.server, user: owner.id, node: liveness::node_hex(&theirs), voice: Some(voice), since: Some(at), screen: None },
        ] {
            let signed = SignedEvent::sign(w.server, owner.id, at, event, &identity);
            w.client.apply_signal(w.server, &theirs, signed.event, Some(signed.action));
        }
        w.client.voice_state(w.server, Some(voice), false, false, Some(1)).unwrap();
        assert_eq!(w.client.voice_targets(w.server, voice), vec![(owner.id, liveness::node_hex(&theirs))]);
        assert!(w.client.voice_peer_ok(w.server, owner.id, &liveness::node_hex(&theirs), voice));
        assert!(!w.client.voice_peer_ok(w.server, owner.id, &liveness::node_hex(&[4u8; 32]), voice), "not their device");
        assert!(!w.client.voice_peer_ok(w.server, owner.id, &liveness::node_hex(&theirs), w.channel), "not this channel");
    }

    #[test]
    fn the_browser_says_it_is_here_and_a_friend_stays_online_while_one_of_their_devices_is() {
        let w = world();
        assert!(w.client.install_mirror(w.server, &mirror(&w)).unwrap());
        let node = [7u8; 32];
        let said = w.client.here(w.server, &node, None);
        assert_eq!(said.len(), 2);
        let me = w.client.profile().unwrap().id;
        let mut observer = w.state.clone();
        for payload in &said {
            let WirePayload::Signed(signed) = payload else { panic!("presence is signed") };
            assert!(observer.admits_signed(signed).is_ok());
            observer.apply(signed.event.clone()).unwrap();
        }
        assert!(observer.devices_of(me).iter().any(|d| d.node == liveness::node_hex(&node)));

        let (owner, identity) = w.owner.clone();
        let (desk, phone) = ([1u8; 32], [2u8; 32]);
        let at = Utc::now().timestamp_millis();
        let signed = |event: ServerEvent| {
            let signed = SignedEvent::sign(w.server, owner.id, at, event, &identity);
            (signed.event, Some(signed.action))
        };
        for node in [desk, phone] {
            let announce = ServerEvent::DeviceAnnounce { server: w.server, user: owner.id, node: liveness::node_hex(&node), voice: None, since: None, screen: None };
            let (event, action) = signed(announce);
            w.client.apply_signal(w.server, &node, event, action);
        }
        let online = |presence| ServerEvent::PresenceUpdate { user: owner.id, presence };
        let (event, action) = signed(online(Presence::Online));
        w.client.apply_signal(w.server, &desk, event, action);
        let (event, action) = signed(online(Presence::Online));
        w.client.apply_signal(w.server, &phone, event, action);
        let (event, action) = signed(online(Presence::Offline));
        w.client.apply_signal(w.server, &phone, event, action);
        assert!(w.client.is_shown_online(w.server, owner.id), "the desk is still on");
        let (event, action) = signed(online(Presence::Offline));
        w.client.apply_signal(w.server, &desk, event, action);
        assert!(!w.client.is_shown_online(w.server, owner.id));
        assert!(w.client.farewell().iter().all(|(_, p)| matches!(p, WirePayload::Signed(s) if s.event == ServerEvent::PresenceUpdate { user: me, presence: Presence::Offline })));
        w.client.edit_me(|p| p.presence = Presence::DoNotDisturb).unwrap();
        assert!(w.client.presence_now().iter().all(|(_, p)| matches!(p, WirePayload::Signed(s) if s.event == ServerEvent::PresenceUpdate { user: me, presence: Presence::DoNotDisturb })));
        w.client.edit_me(|p| p.presence = Presence::Invisible).unwrap();
        assert!(w.client.farewell().is_empty());
        assert!(w.client.presence_now().iter().all(|(_, p)| matches!(p, WirePayload::Signed(s) if s.event == ServerEvent::PresenceUpdate { user: me, presence: Presence::Offline })));
    }

    #[test]
    fn a_ban_or_a_deletion_from_the_owner_marks_the_server_gone() {
        for deleted in [false, true] {
            let w = world();
            w.client.install_mirror(w.server, &mirror(&w)).unwrap();
            assert_eq!(w.client.gone(w.server), None);
            let (owner, identity) = w.owner.clone();
            let me = w.client.me_id().unwrap();
            let event = if deleted { ServerEvent::ServerDelete { server: w.server } } else { ServerEvent::MemberBan { server: w.server, user: me } };
            let signed = SignedEvent::sign(w.server, owner.id, Utc::now().timestamp_millis(), event, &identity);
            assert_eq!(w.client.apply_live(w.server, signed.event, Some(signed.action)), Applied::Changed);
            let name = w.client.servers.lock().unwrap()[&w.server].server.name.clone();
            assert_eq!(w.client.gone(w.server), Some((name, if deleted { "server-deleted" } else { "banned" })));
        }
    }

    #[test]
    fn a_server_that_stops_letting_in_my_home_says_so() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let (owner, identity) = w.owner.clone();
        let event = ServerEvent::HomesBlocked { server: w.server, homes: vec![], require_home: true };
        let signed = SignedEvent::sign(w.server, owner.id, Utc::now().timestamp_millis(), event, &identity);
        assert_eq!(w.client.apply_live(w.server, signed.event, Some(signed.action)), Applied::Changed);
        let name = w.client.servers.lock().unwrap()[&w.server].server.name.clone();
        assert_eq!(w.client.gone(w.server), Some((name, "home-blocked")));
    }

    #[test]
    fn a_kick_marks_the_server_gone_and_leaving_elsewhere_does_not_say_kicked() {
        for kicked in [true, false] {
            let w = world();
            w.client.install_mirror(w.server, &mirror(&w)).unwrap();
            let (owner, identity) = w.owner.clone();
            let me = w.client.me_id().unwrap();
            let mine = w.client.me.lock().unwrap().as_ref().unwrap().1.clone();
            let (by, key) = if kicked { (owner.id, identity) } else { (me, mine) };
            let signed = SignedEvent::sign(w.server, by, Utc::now().timestamp_millis(), ServerEvent::MemberLeave { server: w.server, user: me }, &key);
            assert_eq!(w.client.apply_live(w.server, signed.event, Some(signed.action)), Applied::Changed);
            let name = w.client.servers.lock().unwrap()[&w.server].server.name.clone();
            assert_eq!(w.client.gone(w.server), Some((name, if kicked { "kicked" } else { "left" })));
        }
    }

    #[test]
    fn a_profile_edit_reaches_every_server_and_hides_details_when_asked() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let me = w.client.edit_me(|p| {
            p.display_name = Some("Sammy".into());
            p.about = Some("hello".into());
            p.presence = Presence::Invisible;
        }).unwrap();
        for details in [true, false] {
            let sent = w.client.announce_profile(details);
            assert_eq!(sent.len(), 1);
            let (server, payload) = &sent[0];
            assert_eq!(*server, w.server);
            let shown = match streams::event_of(payload) {
                Some((ServerEvent::ProfileUpdate { profile }, action)) => {
                    assert!(w.client.admits(w.server, &ServerEvent::ProfileUpdate { profile: profile.clone() }, action));
                    profile.clone()
                }
                other => panic!("expected a profile update, got {other:?}"),
            };
            assert_eq!(shown.display_name.as_deref(), Some("Sammy"));
            assert_eq!(shown.presence, Presence::Offline);
            assert_eq!(shown.about.is_some(), details);
        }
        let held = w.client.servers.lock().unwrap()[&w.server].profiles[&me.id].clone();
        assert_eq!(held.display_name.as_deref(), Some("Sammy"));
    }

    #[test]
    fn pronouns_go_to_every_server_and_read_back() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        assert_eq!(w.client.own_pronouns(), None);
        let sent = w.client.pronoun_updates(Some("they/them".into()));
        assert_eq!(sent.len(), 1);
        assert!(matches!(streams::event_of(&sent[0].1), Some((ServerEvent::PronounsSet { .. }, _))));
        assert_eq!(w.client.own_pronouns().as_deref(), Some("they/them"));
        std::thread::sleep(std::time::Duration::from_millis(2));
        w.client.pronoun_updates(None);
        assert_eq!(w.client.own_pronouns(), None);
    }

    #[test]
    fn a_mirror_for_another_server_or_a_stranger_is_refused() {
        let w = world();
        assert!(w.client.install_mirror(ServerId::new(), &mirror(&w)).is_err());
        let stranger = Client::default();
        let mut profile = UserProfile::new("stranger");
        let identity = Identity::generate();
        profile.identity = Some(identity.public());
        *stranger.me.lock().unwrap() = Some((profile, identity));
        assert!(stranger.install_mirror(w.server, &mirror(&w)).is_err());
    }

    #[test]
    fn sending_signs_stores_and_shows_the_message() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let (message, view) = w.client.compose(w.server, w.channel, "  hi there ", None, false, None).unwrap();
        assert_eq!(view.content, "hi there");
        let me = w.client.profile().unwrap();
        assert!(message.verify(w.server, &me.identity.unwrap()));
        let messages = w.client.get_messages(w.server, w.channel, None).unwrap();
        assert_eq!(messages.last().unwrap().content, "hi there");
    }

    #[test]
    fn a_bot_command_is_sent_as_a_command_the_bot_can_read() {
        use commy_core::BotCommand;
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let bot = UserProfile::new("Orbit FM");
        let bot_id = bot.id;
        {
            let mut servers = w.client.servers.lock().unwrap();
            let state = servers.get_mut(&w.server).unwrap();
            state.apply(ServerEvent::MemberJoin { server: w.server, profile: bot }).unwrap();
            state.apply(ServerEvent::BotSet { server: w.server, user: bot_id, bot: true }).unwrap();
            let queue = BotCommand { name: "queue".into(), description: "Show the queue".into(), options: vec![] };
            state.apply(ServerEvent::BotCommandsSet { server: w.server, bot: bot_id, commands: vec![queue], by: bot_id }).unwrap();
        }
        let (message, view) = w.client.compose(w.server, w.channel, "/queue", None, false, Some(CommandUse::new(bot_id, "queue"))).unwrap();
        let used = message.command_use().expect("the sent message carries the command");
        assert_eq!((used.bot, used.command.as_str()), (bot_id, "queue"));
        let shown = view.command.expect("the view shows it as a command");
        assert_eq!((shown.bot_name.as_str(), shown.name.as_str()), ("Orbit FM", "queue"));
        let (plain, _) = w.client.compose(w.server, w.channel, "/queue", None, false, None).unwrap();
        assert!(plain.command_use().is_none());
        let unknown = w.client.compose(w.server, w.channel, "/rank", None, false, Some(CommandUse::new(bot_id, "rank")));
        assert_eq!(unknown.unwrap_err(), "that bot has no such command, or an option does not fit");
        assert_eq!(w.client.get_messages(w.server, w.channel, None).unwrap().iter().filter(|m| m.command.is_some()).count(), 1);
    }

    #[test]
    fn text_to_speech_messages_carry_their_marker() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let (message, view) = w.client.compose(w.server, w.channel, "read this aloud", None, true, None).unwrap();
        assert!(message.is_tts());
        assert!(view.tts);
        w.client.servers.lock().unwrap().get_mut(&w.server).unwrap().server.tts_off = true;
        assert_eq!(w.client.compose(w.server, w.channel, "again", None, true, None).unwrap_err(), "text-to-speech is turned off in this server");
    }

    #[test]
    fn a_poll_posts_and_takes_a_vote_and_search_finds_messages() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let form = |options: Vec<&str>| PollForm { question: "Lunch?".into(), options: options.into_iter().map(String::from).collect(), multi: false, hours: Some(1) };
        assert!(w.client.compose_poll(w.server, w.channel, form(vec!["only one"])).is_err());
        let (poll, _) = w.client.compose_poll(w.server, w.channel, form(vec!["Soup", "Salad"])).unwrap();
        let vote = w.client.act(w.server, |state, me, _, _| act::poll_vote(state, me, poll.id, &[1]));
        assert!(matches!(vote, Ok(WirePayload::Signed(_))));
        let query = SearchQuery::new(&["hello".to_string()], None, None, None);
        let found = w.client.search(w.server, &query, Page::newest()).unwrap();
        assert_eq!(found.hits.iter().map(|h| h.message.content.as_str()).collect::<Vec<_>>(), ["hello"]);
    }

    #[test]
    fn sending_refuses_empty_and_oversized_text() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        assert!(w.client.compose(w.server, w.channel, "   ", None, false, None).is_err());
        let long = "a".repeat(MAX_MESSAGE_LEN + 1);
        assert!(w.client.compose(w.server, w.channel, &long, None, false, None).is_err());
    }

    #[test]
    fn live_messages_from_members_are_applied_once() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let (owner, identity) = &w.owner;
        let mut message = Message::new(w.channel, owner.id, "live");
        message.sign(w.server, identity);
        let event = ServerEvent::MessageCreate { message: message.clone() };
        assert_eq!(w.client.apply_live(w.server, event.clone(), None), Applied::Created(message.clone()));
        assert_eq!(w.client.apply_live(w.server, event, None), Applied::Nothing);
        let payload = w.client.message_created_payload(w.server, &message).unwrap();
        assert_eq!(payload["author_name"], "owner");
    }

    #[test]
    fn a_live_message_tells_the_page_how_it_mentions_us_like_the_desktop_does() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let (owner, identity) = &w.owner;
        let payload = |content: &str| {
            let mut message = Message::new(w.channel, owner.id, content);
            message.sign(w.server, identity);
            w.client.message_created_payload(w.server, &message).unwrap()
        };
        let named = payload("hey @me");
        assert_eq!(named["mentioned"], true);
        assert_eq!(named["mentions"], serde_json::json!(["name"]));
        assert_eq!(named["sensitive"], false);
        assert_eq!(payload("@everyone lunch")["mentions"], serde_json::json!(["everyone"]), "the owner may wake everyone");
        let plain = payload("hello all");
        assert_eq!(plain["mentioned"], false);
        assert_eq!(plain["mentions"], serde_json::json!([]));
    }

    #[test]
    fn a_message_sent_from_the_browser_rings_the_members_it_names() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let (sent, _) = w.client.compose(w.server, w.channel, "hi @owner", None, false, None).unwrap();
        let quiet = || server_wake::RingDue { server: false, channel: false };
        let busy = || server_wake::RingDue { server: true, channel: true };
        let (private, whos, text) = w.client.wake_whos(w.server, &sent, quiet).unwrap();
        assert!(!private);
        assert!(whos.broad.is_empty());
        assert_eq!(whos.direct, vec![w.owner.0.id.to_string()]);
        assert_eq!(whos.hush, vec![server_wake::hush_who(w.channel)], "the ring names its channel so phones can hush it");
        assert_eq!(text, "hi @owner", "the sealed preview shows what was written");
        let (_, rung, _) = w.client.wake_whos(w.server, &sent, busy).unwrap();
        assert_eq!(rung.broad.len(), 2, "the once a minute rings for the server and the channel ride along");
        assert_eq!(rung.direct.len(), 1);
        let (owner, identity) = &w.owner;
        let mut theirs = Message::new(w.channel, owner.id, "hi @me");
        theirs.sign(w.server, identity);
        assert!(w.client.wake_whos(w.server, &theirs, busy).is_none(), "only the author rings");
    }

    #[test]
    fn a_forged_live_message_is_dropped() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let (owner, _) = &w.owner;
        let mut forged = Message::new(w.channel, owner.id, "forged");
        forged.sign(w.server, &Identity::generate());
        assert_eq!(w.client.apply_live(w.server, ServerEvent::MessageCreate { message: forged }, None), Applied::Nothing);
    }

    fn with_ticket(w: &mut World, owner_key: commy_core::IdentityKey) {
        let mut ticket = ServerTicket::new(w.server, "Hangout", [7; 32], vec![]);
        ticket.owner = Some((w.owner.0.id, owner_key));
        w.client.tickets.insert(w.server, ticket);
    }

    #[test]
    fn an_owner_signed_snapshot_installs_the_server() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let mut payload = build_sync_response(&w.state, 50, w.owner.0.id);
        sign_sync_response(&mut payload, Utc::now().timestamp_millis(), &w.owner.1);
        assert!(w.client.install_owner_snapshot(w.server, payload).unwrap());
        let messages = w.client.get_messages(w.server, w.channel, None).unwrap();
        assert_eq!(messages[0].content, "hello");
    }

    #[test]
    fn after_an_ownership_transfer_the_ticket_follows_the_new_owner() {
        let mut w = world();
        let heir_identity = Identity::generate();
        let mut heir = UserProfile::new("heir");
        heir.identity = Some(heir_identity.public());
        w.state.apply(ServerEvent::MemberJoin { server: w.server, profile: heir.clone() }).unwrap();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let copy_by = |state: &ServerState, by: UserId, identity: &Identity| {
            let mut payload = build_sync_response(state, 50, by);
            sign_sync_response(&mut payload, Utc::now().timestamp_millis(), identity);
            payload
        };
        assert_eq!(w.client.follow_owner(w.server), None, "nothing installed yet");
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        assert_eq!(w.client.follow_owner(w.server), None, "the owner has not changed");
        let transfer = SignedEvent::sign(w.server, w.owner.0.id, Utc::now().timestamp_millis(), ServerEvent::OwnerTransfer { server: w.server, user: heir.id }, &w.owner.1);
        assert_eq!(w.client.apply_live(w.server, transfer.event.clone(), Some(transfer.action)), Applied::Changed);
        let handed = Some((heir.id, heir_identity.public()));
        assert_eq!(w.client.follow_owner(w.server), handed);
        assert_eq!(w.client.tickets[&w.server].owner, handed);
        w.state.apply(transfer.event).unwrap();
        assert!(w.client.vouched(w.server, &copy_by(&w.state, heir.id, &heir_identity), SNAPSHOT_MAX_AGE_MS).is_ok());
        assert!(w.client.vouched(w.server, &copy_by(&w.state, w.owner.0.id, &w.owner.1), SNAPSHOT_MAX_AGE_MS).is_err());

        w.client.forget(w.server);
        with_ticket(&mut w, owner_key);
        w.client.adopt_owner(w.server, handed.unwrap());
        assert_eq!(w.client.tickets[&w.server].owner, handed, "a server not yet loaded takes the owner our other devices shared");
    }

    #[test]
    fn a_snapshot_not_signed_by_the_owner_is_refused() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let mut payload = build_sync_response(&w.state, 50, w.owner.0.id);
        sign_sync_response(&mut payload, Utc::now().timestamp_millis(), &Identity::generate());
        assert!(w.client.install_owner_snapshot(w.server, payload).is_err());
        assert!(!w.client.has(w.server));
    }

    fn signed_snapshot(w: &World, at: i64) -> WirePayload {
        let mut payload = build_sync_response(&w.state, 50, w.owner.0.id);
        sign_sync_response(&mut payload, at, &w.owner.1);
        payload
    }

    #[test]
    fn a_service_snapshot_installs_a_listed_server_even_before_i_appear_in_it() {
        let mut w = world();
        let me = w.client.profile().unwrap();
        w.state.server.members.retain(|m| m.user != me.id);
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let week_old = Utc::now().timestamp_millis() - 7 * 24 * 3600 * 1000;
        assert!(w.client.install_owner_snapshot(w.server, signed_snapshot(&w, week_old)).is_err(), "too old for a live copy");
        assert!(w.client.install_service_snapshot(w.server, signed_snapshot(&w, week_old), None).is_err(), "not in it and no later join");
        let joined_after = Some(week_old + 1);
        assert!(w.client.install_service_snapshot(w.server, signed_snapshot(&w, week_old), joined_after).unwrap());
        assert!(w.client.servers.lock().unwrap()[&w.server].server.is_member(me.id));
        assert_eq!(w.client.get_messages(w.server, w.channel, None).unwrap()[0].content, "hello");
    }

    #[test]
    fn a_service_snapshot_past_retention_or_from_a_stranger_is_refused() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let ancient = Utc::now().timestamp_millis() - streams::RETENTION_MS - 60_000;
        assert!(w.client.install_service_snapshot(w.server, signed_snapshot(&w, ancient), None).is_err());
        let mut forged = build_sync_response(&w.state, 50, w.owner.0.id);
        sign_sync_response(&mut forged, Utc::now().timestamp_millis(), &Identity::generate());
        assert!(w.client.install_service_snapshot(w.server, forged, None).is_err());
        assert!(!w.client.has(w.server));
    }

    #[test]
    fn a_kick_from_before_my_rejoin_does_not_put_me_out_again() {
        let mut w = world();
        let me = w.client.profile().unwrap();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let now = Utc::now().timestamp_millis();
        let copy = signed_snapshot(&w, now - 2 * 3_600_000);
        let kick = SignedEvent::sign(w.server, w.owner.0.id, now - 3_600_000, ServerEvent::MemberLeave { server: w.server, user: me.id }, &w.owner.1);
        assert!(w.client.install_service_snapshot(w.server, copy, Some(now - 60_000)).unwrap());
        w.client.apply_stored(w.server, kick.event, Some(kick.action), false);
        assert!(w.client.servers.lock().unwrap()[&w.server].server.is_current_member(me.id), "the stored kick is older than my rejoin");
    }

    #[test]
    fn a_service_snapshot_that_bans_me_is_refused() {
        let mut w = world();
        let me = w.client.profile().unwrap();
        w.state.server.members.retain(|m| m.user != me.id);
        w.state.server.banned.push(me.id);
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let now = Utc::now().timestamp_millis();
        assert!(w.client.install_service_snapshot(w.server, signed_snapshot(&w, now), Some(now + 1)).is_err());
        assert!(!w.client.has(w.server));
    }

    fn custom_emoji(server: ServerId, name: &str) -> ServerEvent {
        let emoji = commy_core::server::CustomEmoji { name: name.into(), blob: format!("{}@{}", "b".repeat(52), "0".repeat(64)) };
        ServerEvent::EmojiAdd { server, emoji }
    }

    #[test]
    fn a_service_snapshot_brings_the_servers_custom_emojis() {
        let mut w = world();
        w.state.apply(custom_emoji(w.server, "pepodancels")).unwrap();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let now = Utc::now().timestamp_millis();
        assert!(w.client.install_service_snapshot(w.server, signed_snapshot(&w, now), None).unwrap());
        assert_eq!(w.client.servers.lock().unwrap()[&w.server].server.emojis, w.state.server.emojis);
    }

    #[test]
    fn a_vouched_snapshot_fills_in_custom_emojis_an_installed_server_missed() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        w.state.apply(custom_emoji(w.server, "artie_bucco")).unwrap();
        assert!(w.client.learn_from_snapshot(w.server, &signed_snapshot(&w, Utc::now().timestamp_millis())));
        assert_eq!(w.client.servers.lock().unwrap()[&w.server].server.emojis, w.state.server.emojis);
    }

    #[test]
    fn a_vouched_snapshot_teaches_profiles_of_an_installed_server() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let mut newcomer = UserProfile::new("newcomer");
        newcomer.identity = Some(Identity::generate().public());
        w.state.apply(ServerEvent::MemberJoin { server: w.server, profile: newcomer.clone() }).unwrap();
        assert!(w.client.learn_from_snapshot(w.server, &signed_snapshot(&w, Utc::now().timestamp_millis())));
        assert!(w.client.servers.lock().unwrap()[&w.server].identity_of(newcomer.id).is_some());
        let mut forged = build_sync_response(&w.state, 50, w.owner.0.id);
        sign_sync_response(&mut forged, Utc::now().timestamp_millis(), &Identity::generate());
        assert!(!w.client.learn_from_snapshot(w.server, &forged));
    }

    #[test]
    fn a_member_who_joins_while_we_watch_shows_online_and_one_replayed_from_history_does_not() {
        let w = world();
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let joiner = |name: &str| {
            let identity = Identity::generate();
            let mut profile = UserProfile::new(name);
            profile.identity = Some(identity.public());
            profile.presence = Presence::Online;
            (profile, identity)
        };
        let ((old, old_key), (new, new_key)) = (joiner("from history"), joiner("just joined"));
        for (profile, key, fresh) in [(&old, &old_key, false), (&new, &new_key, true)] {
            let event = ServerEvent::MemberJoin { server: w.server, profile: profile.clone() };
            let signed = SignedEvent::sign(w.server, profile.id, Utc::now().timestamp_millis(), event, key);
            assert_eq!(w.client.apply_stored(w.server, signed.event, Some(signed.action), fresh), Applied::Changed);
        }
        assert!(!w.client.is_shown_online(w.server, old.id));
        assert!(w.client.is_shown_online(w.server, new.id));
        let soon = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap().as_millis() as i64;
        assert!(w.client.sweep_presence(soon).is_empty(), "a fresh join counts as hearing from them");
    }

    fn community_key(w: &mut World) -> (KeyId, ChannelSecret) {
        let (owner, identity) = (w.owner.0.id, w.owner.1.clone());
        let ring = Keyring::unlock_community(&w.state, owner, &identity);
        let task = commy_core::channel_key::community_key_task(&w.state, owner, &ring).unwrap();
        let mut ring = ring;
        for event in ring.task_events(&w.state, commy_core::channel_key::KeyScope::Community, task, Utc::now().timestamp_millis()) {
            let signed = commy_core::action::SignedEvent::sign(w.server, owner, Utc::now().timestamp_millis(), event, &identity);
            w.state.apply_signed(&signed).unwrap();
        }
        let ring = Keyring::unlock_community(&w.state, owner, &identity);
        ring.newest_in(&w.state, commy_core::channel_key::KeyScope::Community).map(|(k, s)| (k, s.clone())).unwrap()
    }

    #[test]
    fn an_owners_new_device_does_no_key_work_until_the_key_records_arrive() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let mut fresh = Client::default();
        fresh.tickets = w.client.tickets.clone();
        *fresh.me.lock().unwrap() = Some(w.owner.clone());
        let mut copy = build_sync_response(&w.state, 50, w.owner.0.id);
        sign_sync_response(&mut copy, Utc::now().timestamp_millis(), &w.owner.1);
        let real = community_key(&mut w).0;
        assert!(fresh.install_owner_snapshot(w.server, copy).unwrap());

        assert!(fresh.key_records_missing(w.server, true));
        assert!(fresh.key_work(w.server, true).is_empty(), "handed the key, it waits for the records");
        assert_eq!(fresh.key_work(w.server, false), vec![commy_core::channel_key::KeyScope::Community], "a server with no key at all still gets one");

        for record in streams::owner_key_records(&w.state) {
            let WirePayload::Signed(signed) = record else { continue };
            fresh.apply_stored(w.server, signed.event, Some(signed.action), false);
        }
        assert!(!fresh.key_records_missing(w.server, true));
        let servers = fresh.servers.lock().unwrap();
        assert_eq!(servers[&w.server].community_keys().newest().unwrap().id, real, "and it is on the same key as before");
    }

    fn owner_signs(w: &World, state: &mut ServerState, event: ServerEvent) {
        let signed = commy_core::action::SignedEvent::sign(w.server, w.owner.0.id, Utc::now().timestamp_millis(), event, &w.owner.1);
        state.apply_signed(&signed).unwrap();
    }

    #[test]
    fn after_a_ban_the_browser_writes_no_messages_until_the_newest_key_arrives() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let banned = commy_core::test_support::join(&mut w.state, "banned");
        community_key(&mut w);
        let mut mine = w.state.clone();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let ban = ServerEvent::MemberBan { server: w.server, user: banned };
        let mut state = w.state.clone();
        owner_signs(&w, &mut state, ban);
        w.state = state;
        std::thread::sleep(std::time::Duration::from_millis(5));
        community_key(&mut w);
        let arrived = |state: &mut ServerState, which: &dyn Fn(&ServerEvent) -> bool| {
            for signed in w.state.signed_actions().into_iter().filter(|signed| which(&signed.event)) {
                state.apply_signed(signed).unwrap();
            }
        };
        let writes_messages = || {
            let wants = w.client.sync_wants(&HashMap::new(), Utc::now().timestamp_millis());
            wants[&w.server].iter().any(|want| want.writes && want.lane == Lane::Channel(w.channel))
        };

        arrived(&mut mine, &|event| matches!(event, ServerEvent::MemberBan { .. } | ServerEvent::CommunityKeyAdd { .. }));
        w.client.servers.lock().unwrap().insert(w.server, mine.clone());
        assert!(w.client.holds_messages_in(w.server, w.channel, None));
        assert!(!writes_messages());

        arrived(&mut mine, &|event| matches!(event, ServerEvent::CommunityKeyGrant { user, .. } if *user != banned));
        w.client.servers.lock().unwrap().insert(w.server, mine);
        assert!(!w.client.holds_messages_in(w.server, w.channel, None));
        assert!(writes_messages());
    }

    #[test]
    fn a_listed_server_without_a_copy_bootstraps_from_its_state_stream() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let (key, secret) = community_key(&mut w);
        assert!(w.client.sync_wants(&HashMap::new(), 0).is_empty(), "nothing to follow without a key or a copy");
        let wants = w.client.sync_wants(&[(w.server, (key, secret))].into(), 0);
        assert_eq!(wants[&w.server].len(), 1);
        assert_eq!(wants[&w.server][0].lane, Lane::State);
        assert!(!wants[&w.server][0].writes);
    }

    #[test]
    fn an_installed_server_follows_its_state_and_every_text_channel() {
        let mut w = world();
        let owner_key = w.owner.1.public();
        with_ticket(&mut w, owner_key);
        let given = community_key(&mut w);
        w.client.install_mirror(w.server, &mirror(&w)).unwrap();
        let now = Utc::now().timestamp_millis();
        let wants = w.client.sync_wants(&[(w.server, given)].into(), now);
        let lanes: Vec<Lane> = wants[&w.server].iter().map(|w| w.lane).collect();
        assert!(lanes.contains(&Lane::State));
        assert!(lanes.contains(&Lane::Channel(w.channel)));
        assert!(wants[&w.server].iter().all(|w| w.writes));
        w.client.forget(w.server);
        assert!(w.client.sync_wants(&HashMap::new(), now).is_empty());
    }
}
