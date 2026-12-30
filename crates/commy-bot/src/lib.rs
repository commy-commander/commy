pub mod actions;
pub mod bridge;
pub mod compat;
pub mod handler;
pub mod installs;
pub mod line;
pub mod moderator;
pub mod player;
pub mod radio;
pub mod replica;
pub mod runner;
pub mod storage;
pub mod voice;
pub mod store;
pub mod sync;
pub mod webhook;

pub use actions::ActError;
pub use handler::{Act, BotEvent, CommandInvoked, Ctx, Errand, Handler, PictureJob, Track, TrackSource, VoiceJob};
pub use commy_net::media::TalkOver;
pub use line::{Chat, VoiceLine};
pub use moderator::{Moderator, Policy};
pub use replica::Replica;
pub use runner::start;
pub use store::{BotStore, Outgoing};

use chrono::{DateTime, Utc};
use commy_core::channel_key::{self, KeyScope, Keyring};
use commy_core::{action, Action, BotCommand, ChannelId, Identity, Message, MessageId, Presence, ServerEvent, ServerId, ServerState, SignedEvent, TombstoneProof, UserId, UserProfile};
use commy_net::bot_lanes::BotLanes;
use commy_net::catchup::ApplyReport;
use commy_net::community_streams::CommunityLanes;
use commy_net::WirePayload;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Instant;

pub const KEEP_HOURS: i64 = 24;
pub const MAX_ARRIVALS: usize = 50_000;
const RECENT_ARRIVAL_MINUTES: i64 = 60;

pub struct Bot {
    identity: Identity,
    profile: UserProfile,
    replicas: BTreeMap<ServerId, Replica>,
    moderator: Moderator,
    handlers: Vec<Box<dyn Handler>>,
    commands: BTreeMap<ServerId, Vec<BotCommand>>,
    arrivals: HashMap<MessageId, DateTime<Utc>>,
    pictures: Vec<PictureJob>,
    seats: BTreeMap<ServerId, Seat>,
    voice_jobs: Vec<(ServerId, VoiceJob)>,
    pub(crate) left: BTreeSet<ServerId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seat {
    pub channel: ChannelId,
}

impl Bot {
    pub fn new(identity: Identity, mut profile: UserProfile, moderator: Moderator) -> Self {
        profile.presence = Presence::Online;
        profile.identity = Some(identity.public());
        Self { identity, profile, replicas: BTreeMap::new(), moderator, handlers: Vec::new(), commands: BTreeMap::new(), arrivals: HashMap::new(), pictures: Vec::new(), seats: BTreeMap::new(), voice_jobs: Vec::new(), left: BTreeSet::new() }
    }

    pub fn with(mut self, handler: impl Handler + 'static) -> Self {
        self.handlers.push(Box::new(handler));
        self
    }

    pub fn add(&mut self, replica: Replica) {
        self.replicas.insert(replica.server(), replica);
    }

    pub fn profile(&self) -> &UserProfile {
        &self.profile
    }

    pub fn set_node(&mut self, node: String) {
        self.profile.node = Some(node);
    }

    pub fn take_picture_jobs(&mut self) -> Vec<PictureJob> {
        std::mem::take(&mut self.pictures)
    }

    pub fn take_voice_jobs(&mut self) -> Vec<(ServerId, VoiceJob)> {
        std::mem::take(&mut self.voice_jobs)
    }

    pub fn take_errands(&mut self) -> Vec<(ServerId, Errand)> {
        self.handlers.iter_mut().flat_map(|handler| handler.errands()).collect()
    }

    pub fn seat(&self, server: ServerId) -> Option<Seat> {
        self.seats.get(&server).copied()
    }

    pub fn seats(&self) -> impl Iterator<Item = (ServerId, Seat)> + '_ {
        self.seats.iter().map(|(s, seat)| (*s, *seat))
    }

    pub fn stand_up(&mut self, wall: DateTime<Utc>) -> Vec<(ServerId, WirePayload)> {
        let seated: Vec<ServerId> = self.seats.keys().copied().collect();
        let mut out = Vec::new();
        for server in seated {
            if let Ok(payload) = self.perform(server, Act::LeaveVoice, wall) {
                out.push((server, payload));
            }
            self.sit(server, None);
        }
        out
    }

    pub fn on_track_ended(&mut self, server: ServerId, id: u64, error: Option<String>, wall: DateTime<Utc>) -> Vec<WirePayload> {
        self.review(server, vec![BotEvent::TrackEnded { id, error }], wall)
    }

    pub fn answer_rings(&mut self, wall: DateTime<Utc>) -> Vec<(ServerId, WirePayload)> {
        let rung: BTreeSet<ServerId> = self.handlers.iter_mut().flat_map(|handler| handler.rings()).collect();
        rung.into_iter().flat_map(|server| self.review(server, vec![BotEvent::Rung], wall).into_iter().map(move |payload| (server, payload))).collect()
    }

    pub fn pick_up(&mut self, server: ServerId, user: UserId, wall: DateTime<Utc>) -> Result<Chat, TalkOver> {
        let me = self.profile.id;
        let seat = self.seats.get(&server).ok_or(TalkOver::Unavailable)?.channel;
        let state = self.replicas.get(&server).and_then(|r| r.state.as_ref()).ok_or(TalkOver::Unavailable)?;
        if state.voice_states.get(&user) != Some(&seat) || state.is_bot(user) {
            return Err(TalkOver::Unavailable);
        }
        let ctx = Ctx { server, state, me, now: wall };
        self.handlers.iter_mut().find_map(|handler| handler.pick_up(&ctx, user)).unwrap_or(Err(TalkOver::Unavailable))
    }

    pub fn on_talk_ended(&mut self, server: ServerId, user: UserId, seconds: u32, wall: DateTime<Utc>) -> Vec<WirePayload> {
        self.review(server, vec![BotEvent::TalkEnded { user, seconds }], wall)
    }

    fn sit(&mut self, server: ServerId, channel: Option<ChannelId>) {
        match channel {
            Some(channel) => {
                if self.seats.insert(server, Seat { channel }).map(|s| s.channel) != Some(channel) {
                    self.voice_jobs.push((server, VoiceJob::Join(channel)));
                }
            }
            None => {
                if self.seats.remove(&server).is_some() {
                    self.voice_jobs.push((server, VoiceJob::Leave));
                }
            }
        }
    }

    fn voice_beats(&mut self, server: ServerId, wall: DateTime<Utc>) -> Vec<WirePayload> {
        let me = self.profile.id;
        let Some(seat) = self.seats.get(&server).copied() else { return Vec::new() };
        let seated = self.replicas.get(&server).and_then(|r| r.state.as_ref()).and_then(|s| s.voice_states.get(&me).copied());
        if seated.is_some_and(|room| room != seat.channel) {
            self.sit(server, seated);
            return Vec::new();
        }
        match self.perform(server, Act::JoinVoice { channel: seat.channel }, wall) {
            Ok(payload) => vec![payload],
            Err(e) => {
                tracing::warn!("left voice: {e}");
                self.sit(server, None);
                Vec::new()
            }
        }
    }

    pub fn replica(&self, server: ServerId) -> Option<&Replica> {
        self.replicas.get(&server)
    }

    pub fn replicas(&self) -> impl Iterator<Item = &Replica> {
        self.replicas.values()
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn moderator(&self) -> &Moderator {
        &self.moderator
    }

    pub fn commands(&self, server: ServerId) -> &[BotCommand] {
        self.commands.get(&server).map_or(&[], Vec::as_slice)
    }

    pub fn register_commands(&mut self, server: ServerId, commands: Vec<BotCommand>, wall: DateTime<Utc>) -> Result<WirePayload, ActError> {
        self.perform(server, Act::SetCommands { commands }, wall)
    }

    pub fn introductions(&mut self, server: ServerId, now_ms: i64) -> Vec<WirePayload> {
        let me = self.profile.as_seen_by_others();
        let Some(replica) = self.replicas.get_mut(&server).filter(|r| !r.banned(me.id)) else { return Vec::new() };
        let commands = self.commands.get(&server).filter(|c| !c.is_empty()).cloned();
        let limited_at = replica.state.as_ref().and_then(|state| state.action_time(&commy_core::bot_keys::scope_subject(me.id)));
        let now_ms = limited_at.map_or(now_ms, |at| now_ms.max(at.saturating_add(1)));
        let join = ServerEvent::MemberJoin { server, profile: me.clone() };
        let join_ms = replica.state.as_ref().and_then(|state| rejoin_time(state, &join, limited_at)).unwrap_or(now_ms);
        let events = [
            Some((join, join_ms)),
            Some((ServerEvent::BotSet { server, user: me.id, bot: true }, now_ms)),
            commands.map(|commands| (ServerEvent::BotCommandsSet { server, bot: me.id, commands, by: me.id }, now_ms)),
            Some((ServerEvent::PresenceUpdate { user: me.id, presence: Presence::Online }, now_ms)),
        ];
        events
            .into_iter()
            .flatten()
            .map(|(event, at)| {
                let payload = replica.signed(&me, &self.identity, event, at);
                replica.apply_own(&payload);
                payload
            })
            .collect()
    }

    pub fn announcements(&mut self, server: ServerId, now_ms: i64) -> Vec<WirePayload> {
        let me = self.profile.id;
        let mut out = self.introductions(server, now_ms);
        let Some(replica) = self.replicas.get(&server).filter(|r| !r.banned(me)) else { return out };
        match &replica.state {
            Some(state) => {
                let relayed = state.signed_actions().into_iter().filter(|s| s.action.by != me);
                out.extend(relayed.cloned().map(WirePayload::Signed));
            }
            None => out.push(WirePayload::SyncRequest),
        }
        out
    }

    pub fn community_ring(&self, server: ServerId) -> Option<Keyring> {
        let replica = self.replicas.get(&server)?;
        let state = replica.state.as_ref()?;
        let mut ring = Keyring::unlock_community(state, self.profile.id, &self.identity);
        if let Some((id, secret)) = &replica.arrival.key {
            ring.admit(state, KeyScope::Community, *id, secret.clone());
        }
        Some(ring)
    }

    pub fn lanes(&self, server: ServerId) -> BotLanes {
        let Some(replica) = self.replicas.get(&server) else { return BotLanes::default() };
        match replica.state.as_ref() {
            Some(state) => BotLanes::unlock(state, self.profile.id, &self.identity, &replica.arrival.lanes),
            None => BotLanes::from_letter(&replica.arrival.lanes),
        }
    }

    pub fn presence(&mut self, server: ServerId, presence: Presence, now_ms: i64) -> Option<WirePayload> {
        let me = self.profile.clone();
        let replica = self.replicas.get_mut(&server).filter(|r| !r.banned(me.id))?;
        let payload = replica.signed(&me, &self.identity, ServerEvent::PresenceUpdate { user: me.id, presence }, now_ms);
        replica.apply_own(&payload);
        Some(payload)
    }

    pub fn on_snapshot(
        &mut self,
        server: ServerId,
        payload: WirePayload,
        now: Instant,
        wall: DateTime<Utc>,
    ) -> Option<Vec<WirePayload>> {
        self.on_snapshot_within(server, payload, now, wall, replica::SNAPSHOT_MAX_AGE_MS)
    }

    pub fn on_service_snapshot(
        &mut self,
        server: ServerId,
        payload: WirePayload,
        now: Instant,
        wall: DateTime<Utc>,
    ) -> Option<Vec<WirePayload>> {
        let replica = self.replicas.get_mut(&server)?;
        if replica.state.is_none() {
            return self.on_snapshot_within(server, payload, now, wall, commy_net::community_streams::RETENTION_MS);
        }
        if !replica.vouched_within(&payload, wall.timestamp_millis(), commy_net::community_streams::RETENTION_MS) {
            return None;
        }
        let WirePayload::SyncResponse { profiles, .. } = payload else { return None };
        Some(self.on_profiles(server, profiles, now, wall))
    }

    fn on_snapshot_within(
        &mut self,
        server: ServerId,
        payload: WirePayload,
        now: Instant,
        wall: DateTime<Utc>,
        max_age_ms: i64,
    ) -> Option<Vec<WirePayload>> {
        let me = self.profile.as_seen_by_others();
        let fresh = self.replicas.get_mut(&server)?.accept_snapshot_within(payload, &me, now, wall.timestamp_millis(), max_age_ms)?;
        let mut out = self.announcements(server, wall.timestamp_millis());
        out.extend(self.review(server, fresh, wall));
        out.extend(self.tend_community_key(server, wall));
        out.extend(self.tend_channel_keys(server, wall));
        out.extend(self.say_day_keys_ready(server, wall));
        Some(out)
    }

    pub fn on_event(
        &mut self,
        server: ServerId,
        event: ServerEvent,
        action: Option<Action>,
        now: Instant,
        wall: DateTime<Utc>,
    ) -> Vec<WirePayload> {
        let Some(replica) = self.replicas.get_mut(&server) else { return Vec::new() };
        if matches!(&event, ServerEvent::MessageCreate { message } if !replica.in_limit(self.profile.id, message.channel)) {
            return Vec::new();
        }
        let banned = matches!(event, ServerEvent::MemberBan { .. });
        if let Some(message) = arriving(&event) {
            note_arrival(&mut self.arrivals, message, wall);
        }
        let moved = match &event {
            ServerEvent::VoiceMove { user, channel, .. } if *user == self.profile.id => Some(*channel),
            _ => None,
        };
        let me = self.profile.id;
        let removes_me = matches!(&event, ServerEvent::MemberLeave { user, .. } | ServerEvent::MemberBan { user, .. } if *user == me);
        let was_member = is_member(replica, me);
        let fresh = replica.apply(event, action, now);
        if removes_me && replica.state.as_ref().is_some_and(|state| !state.server.is_current_member(me)) {
            tracing::info!("removed from {}, so the bot forgets it", replica.name());
            self.left.insert(server);
        }
        let let_in = !was_member && is_member(replica, me);
        let mut out = self.review(server, fresh, wall);
        if let_in {
            out.extend(self.arrive_after_let_in(server, wall));
        }
        if banned {
            out.extend(self.tend_community_key(server, wall));
        }
        if let Some(moved) = moved {
            out.extend(self.follow_move(server, moved, wall));
        }
        out
    }

    fn arrive_after_let_in(&mut self, server: ServerId, wall: DateTime<Utc>) -> Vec<WirePayload> {
        tracing::info!("let in to {}", self.replicas.get(&server).map_or("", |r| r.name()));
        let mut out = self.introductions(server, wall.timestamp_millis());
        out.extend(self.review(server, vec![BotEvent::Ready], wall));
        out
    }

    fn follow_move(&mut self, server: ServerId, moved: Option<ChannelId>, wall: DateTime<Utc>) -> Vec<WirePayload> {
        let me = self.profile.id;
        let seated = self.replicas.get(&server).and_then(|r| r.state.as_ref()).and_then(|s| s.voice_states.get(&me).copied());
        if seated != moved || self.seats.get(&server).map(|s| s.channel) == moved {
            return Vec::new();
        }
        let act = match moved {
            Some(channel) => Act::JoinVoice { channel },
            None => Act::LeaveVoice,
        };
        let out = self.perform(server, act, wall).into_iter().collect();
        self.sit(server, moved);
        out
    }

    pub fn gossip_keys(&self, server: ServerId) -> Option<commy_net::gossip_seal::ServerKeys> {
        let state = self.replicas.get(&server)?.state.as_ref()?;
        let ring = self.community_ring(server)?;
        let days = commy_core::day_keys::DayKeyring::unlock(state, self.profile.id, &self.identity);
        Some(commy_net::gossip_seal::server_keys_with_days(state, &ring, &days))
    }

    pub fn say_day_keys_ready(&mut self, server: ServerId, wall: DateTime<Utc>) -> Vec<WirePayload> {
        let me = self.profile.id;
        let Some(state) = self.replicas.get_mut(&server).and_then(|r| r.state.as_mut()) else { return Vec::new() };
        let Some(ready) = commy_core::day_chain::ready_event(&state.server, me) else { return Vec::new() };
        let at = state.signing_time(&ready, wall.timestamp_millis());
        let signed = SignedEvent::sign(server, me, at, ready, &self.identity);
        if !action::authorized(&state.server, me, &signed.event) || state.apply_signed(&signed).is_err() {
            return Vec::new();
        }
        vec![WirePayload::Signed(signed)]
    }

    pub fn tend_community_key(&mut self, server: ServerId, wall: DateTime<Utc>) -> Vec<WirePayload> {
        let me = self.profile.id;
        let Some(state) = self.replicas.get_mut(&server).and_then(|r| r.state.as_mut()) else { return Vec::new() };
        if commy_core::bot_scope::limited(&state.server, me) {
            return Vec::new();
        }
        let mut ring = Keyring::unlock_community(state, me, &self.identity);
        let at = wall.timestamp_millis();
        let events = match channel_key::community_key_task(state, me, &ring) {
            Some(task) => ring.task_events(state, KeyScope::Community, task, at),
            None => {
                let days = commy_core::day_keys::DayKeyring::unlock(state, me, &self.identity);
                commy_core::bot_keys::bot_key_events(state, me, &ring, &days, &CommunityLanes(server), at)
            }
        };
        let mut out = Vec::new();
        for event in events {
            let signed = SignedEvent::sign(server, me, state.signing_time(&event, at), event, &self.identity);
            if !action::authorized(&state.server, me, &signed.event) || state.apply_signed(&signed).is_err() {
                break;
            }
            out.push(WirePayload::Signed(signed));
        }
        out
    }

    pub fn tend_channel_keys(&mut self, server: ServerId, wall: DateTime<Utc>) -> Vec<WirePayload> {
        let me = self.profile.id;
        let Some(state) = self.replicas.get_mut(&server).and_then(|r| r.state.as_mut()) else { return Vec::new() };
        let private: Vec<ChannelId> = state.server.channels.iter().filter(|c| c.is_private()).map(|c| c.id).collect();
        let at = wall.timestamp_millis();
        let mut out = Vec::new();
        for channel in private {
            let mut ring = Keyring::unlock(state, channel, me, &self.identity);
            let Some(task) = channel_key::key_task(state, channel, me, &ring) else { continue };
            for event in ring.task_events(state, KeyScope::Channel(channel), task, at) {
                let signed = SignedEvent::sign(server, me, state.signing_time(&event, at), event, &self.identity);
                if !action::authorized(&state.server, me, &signed.event) || state.apply_signed(&signed).is_err() {
                    break;
                }
                out.push(WirePayload::Signed(signed));
            }
        }
        out
    }

    pub fn arrived_at(&self, message: MessageId) -> Option<DateTime<Utc>> {
        self.arrivals.get(&message).copied()
    }

    pub fn on_caught_up(
        &mut self,
        server: ServerId,
        messages: Vec<Message>,
        tombstones: Vec<TombstoneProof>,
        now: Instant,
        wall: DateTime<Utc>,
    ) -> (ApplyReport, Vec<WirePayload>) {
        let Some(replica) = self.replicas.get_mut(&server) else {
            let rejected = messages.iter().map(|m| m.id).chain(tombstones.iter().map(|p| p.message)).collect();
            return (ApplyReport { rejected, ..ApplyReport::default() }, Vec::new());
        };
        let me = self.profile.id;
        let messages = messages.into_iter().filter(|message| replica.in_limit(me, message.channel)).collect();
        let (report, fresh) = replica.apply_caught_up(messages, tombstones, now);
        (report, self.review(server, fresh, wall))
    }

    pub fn on_profiles(
        &mut self,
        server: ServerId,
        profiles: Vec<UserProfile>,
        now: Instant,
        wall: DateTime<Utc>,
    ) -> Vec<WirePayload> {
        let Some(replica) = self.replicas.get_mut(&server) else { return Vec::new() };
        let fresh = replica.learn_profiles(profiles, now);
        self.review(server, fresh, wall)
    }

    fn review(&mut self, server: ServerId, events: Vec<BotEvent>, wall: DateTime<Utc>) -> Vec<WirePayload> {
        let me = self.profile.id;
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for event in events {
            let acts = {
                let Some(state) = self.replicas.get(&server).and_then(|r| r.state.as_ref()) else { return out };
                let Some(event) = current(state, me, &self.identity, event, &self.arrivals, &mut seen) else { continue };
                let ctx = Ctx { server, state, me, now: wall };
                let mut acts = match event.message() {
                    Some(message) => self.moderator.review(state, me, message, wall, self.arrivals.get(&message.id).copied()),
                    None => Vec::new(),
                };
                let invoked = invocation(state, me, &event).map(BotEvent::CommandInvoked);
                for handler in &mut self.handlers {
                    acts.extend(handler.handle(&ctx, &event));
                    if let Some(invoked) = &invoked {
                        acts.extend(handler.handle(&ctx, invoked));
                    }
                }
                acts
            };
            out.extend(self.carry_out(server, acts, wall));
        }
        out
    }

    pub fn carry_out(&mut self, server: ServerId, acts: Vec<Act>, wall: DateTime<Utc>) -> Vec<WirePayload> {
        let mut out = Vec::new();
        for act in acts {
            if let Some(job) = act.picture_job() {
                self.pictures.push(job);
                continue;
            }
            if let Some(job) = act.player_job() {
                if self.seats.contains_key(&server) || matches!(job, VoiceJob::Stop) {
                    self.voice_jobs.push((server, job));
                }
                continue;
            }
            let seating = match &act {
                Act::JoinVoice { channel } => Some(Some(*channel)),
                Act::LeaveVoice => Some(None),
                _ => None,
            };
            let bans = matches!(act, Act::Ban { .. } | Act::BanFor { .. });
            let reshapes = matches!(
                act,
                Act::CreateChannel { .. } | Act::DeleteChannel { .. } | Act::AddRole { .. } | Act::RemoveRole { .. } | Act::DeleteRole { .. }
            );
            match self.perform(server, act, wall) {
                Ok(payload) => {
                    out.push(payload);
                    if let Some(channel) = seating {
                        self.sit(server, channel);
                    }
                    if bans {
                        out.extend(self.tend_community_key(server, wall));
                    }
                    if reshapes {
                        out.extend(self.tend_channel_keys(server, wall));
                    }
                }
                Err(e) => tracing::warn!("{}: {e}", self.replicas.get(&server).map_or("", |r| r.name())),
            }
        }
        out
    }

    pub fn take_left(&mut self) -> Vec<ServerId> {
        self.forget_deleted();
        let left = std::mem::take(&mut self.left);
        for server in &left {
            self.replicas.remove(server);
            self.commands.remove(server);
            for handler in &mut self.handlers {
                handler.forget(*server);
            }
        }
        left.into_iter().collect()
    }

    fn forget_deleted(&mut self) {
        for replica in self.replicas.values().filter(|r| r.state.as_ref().is_some_and(ServerState::is_deleted)) {
            tracing::info!("{} was deleted, so the bot forgets it", replica.name());
            self.left.insert(replica.server());
        }
    }

    pub fn tick(&mut self, servers: &[ServerId], wall: DateTime<Utc>) -> Vec<(ServerId, WirePayload)> {
        let mut out = Vec::new();
        for &server in servers {
            out.extend(self.review(server, vec![BotEvent::Tick], wall).into_iter().map(|p| (server, p)));
            out.extend(self.voice_beats(server, wall).into_iter().map(|p| (server, p)));
            out.extend(self.tend_channel_keys(server, wall).into_iter().map(|p| (server, p)));
        }
        out
    }

    pub fn readable(&self, state: &ServerState, message: &Message) -> Option<Message> {
        readable(state, self.profile.id, &self.identity, message)
    }

    pub fn tidy(&mut self, wall: DateTime<Utc>) {
        self.moderator.tidy(wall);
        let kept_since = wall - chrono::Duration::hours(KEEP_HOURS);
        self.arrivals.retain(|_, at| *at >= kept_since);
        for handler in &mut self.handlers {
            handler.tidy(wall);
        }
        let floor = wall - chrono::Duration::hours(KEEP_HOURS);
        let handlers = &self.handlers;
        for (server, state) in self.replicas.iter_mut().filter_map(|(id, r)| Some((*id, r.state.as_mut()?))) {
            let kept: HashSet<MessageId> = handlers.iter().flat_map(|h| h.keeps(server)).collect();
            state.prune_expired(wall);
            state.roll_off_keeping(Some(floor), &kept);
        }
    }
}

fn rejoin_time(state: &ServerState, join: &ServerEvent, limited_at: Option<i64>) -> Option<i64> {
    let ServerEvent::MemberJoin { profile, .. } = join else { return None };
    if !state.server.is_current_member(profile.id) {
        return None;
    }
    let joined_at = action::subject(join).and_then(|subject| state.action_time(&subject))?;
    Some(joined_at.max(limited_at.unwrap_or(joined_at)).saturating_add(1))
}

fn is_member(replica: &Replica, me: UserId) -> bool {
    replica.state.as_ref().is_some_and(|state| state.server.is_current_member(me))
}

fn arriving(event: &ServerEvent) -> Option<MessageId> {
    match event {
        ServerEvent::MessageCreate { message } => Some(message.id),
        ServerEvent::MessageEdit { message, .. } => Some(*message),
        _ => None,
    }
}

fn note_arrival(arrivals: &mut HashMap<MessageId, DateTime<Utc>>, message: MessageId, wall: DateTime<Utc>) {
    if arrivals.len() >= MAX_ARRIVALS {
        let recent = wall - chrono::Duration::minutes(RECENT_ARRIVAL_MINUTES);
        arrivals.retain(|_, at| *at >= recent);
    }
    if arrivals.len() >= MAX_ARRIVALS {
        arrivals.clear();
    }
    arrivals.insert(message, wall);
}

fn current(
    state: &ServerState,
    me: UserId,
    identity: &Identity,
    event: BotEvent,
    arrivals: &HashMap<MessageId, DateTime<Utc>>,
    seen: &mut HashSet<MessageId>,
) -> Option<BotEvent> {
    match &event {
        BotEvent::ReactionAdd { user, .. } | BotEvent::ReactionRemove { user, .. } if *user == me => return None,
        _ => {}
    }
    let Some(message) = event.message() else { return Some(event) };
    let joined = state.server.member(me)?.joined_at;
    if !seen.insert(message.id) || message.author == me {
        return None;
    }
    let message = readable(state, me, identity, state.message(message.id)?)?;
    if !arrivals.contains_key(&message.id) && handler::written(&message) < joined {
        return None;
    }
    Some(match event {
        BotEvent::MessageUpdate(_) => BotEvent::MessageUpdate(message),
        _ => BotEvent::MessageCreate(message),
    })
}

fn invocation(state: &ServerState, me: UserId, event: &BotEvent) -> Option<CommandInvoked> {
    let BotEvent::MessageCreate(message) = event else { return None };
    let used = message.command_use().filter(|u| u.bot == me)?;
    let command = state.command_of(&used)?;
    if !state.server.can_post_in(message.channel, message.author) {
        return None;
    }
    Some(CommandInvoked { message: message.clone(), command: command.name.clone(), options: used.options })
}

pub(crate) fn readable(state: &ServerState, me: UserId, identity: &Identity, message: &Message) -> Option<Message> {
    if !channel_key::is_sealed(&message.content) {
        return Some(message.clone());
    }
    let ring = Keyring::unlock(state, message.channel, me, identity);
    channel_key::read_message(state.server.id, message, &ring)
}
