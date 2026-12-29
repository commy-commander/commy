use std::collections::{HashMap, HashSet};

use commy_core::action::Action;
use commy_core::channel_key::{ChannelSecret, KeyId, KeyScope, Keyring};
use commy_core::day_keys::{DayKeyring, DaySealed, DaySealer};
use commy_core::{ChannelId, MessageId, ServerEvent, ServerId, ServerState, UserId};
use commy_sync::wire::ERASE_EVERYTHING;
use commy_sync::{StreamId, StreamKeys, StreamSecret};
use serde::{Deserialize, Serialize};

use crate::protocol::{WirePayload, PROTOCOL_VERSION};

const COMMUNITY_STATE: &str = "commy-community-state/v1";
const COMMUNITY_CHANNEL: &str = "commy-community-channel/v1";
const LOCKED_CHANNEL: &str = "commy-locked-channel/v1";
pub(crate) const DAY_CHANNEL: &str = "commy-community-day-channel/v1";
pub const MAX_DAY_EPOCHS_READ: usize = 5;
pub const MAX_INVITE_EPOCHS: usize = 4;
pub const REMOVAL_CLOCK_MARGIN_MS: i64 = 5 * 60 * 1000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

pub const SERVICE_SENDER: [u8; 32] = [0; 32];
pub const OLDER_EPOCH_MS: i64 = 14 * DAY_MS;
pub const RETENTION_MS: i64 = 90 * DAY_MS;
pub const FRESH_TAIL: u32 = 200;
pub const STATE_TAIL: u32 = 1_000;
pub const SNAPSHOT_BYTES: usize = 48 * 1024;
pub const BACKFILL_PER_CHANNEL: usize = 100;
pub const RINGS_FOR_SECS: i64 = 10 * 60;

pub const COPY_EVERY_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Debug, Default)]
pub struct CopyLog(HashMap<ServerId, (i64, HashSet<StreamId>)>);

impl CopyLog {
    pub fn due(&self, server: ServerId, writes: &[StreamId], now_ms: i64) -> bool {
        match self.0.get(&server) {
            Some((at, held)) => now_ms - at >= COPY_EVERY_MS || writes.iter().any(|stream| !held.contains(stream)),
            None => true,
        }
    }

    pub fn wrote(&mut self, server: ServerId, writes: &[StreamId], now_ms: i64) {
        self.0.insert(server, (now_ms, writes.iter().copied().collect()));
    }

    pub fn forget(&mut self, server: ServerId) {
        self.0.remove(&server);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lane {
    State,
    Channel(ChannelId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub lane: Lane,
    pub scope: KeyScope,
    pub key: KeyId,
    pub keys: StreamKeys,
    pub writes: bool,
    pub days: bool,
}

fn place(server: ServerId, channel: Option<ChannelId>) -> Vec<u8> {
    postcard::to_stdvec(&(server, channel)).expect("ids always encode")
}

pub fn stream_for(secret: &ChannelSecret, server: ServerId, scope: KeyScope, lane: Lane) -> StreamKeys {
    match (scope, lane) {
        (KeyScope::Community, Lane::State) => lane_secret(secret, server, None).keys(),
        (KeyScope::Community, Lane::Channel(channel)) => lane_secret(secret, server, Some(channel)).keys(),
        (KeyScope::Channel(channel), _) => StreamSecret::derive(secret.bytes(), LOCKED_CHANNEL, &place(server, Some(channel))).keys(),
    }
}

fn lane_secret(secret: &ChannelSecret, server: ServerId, lane: Option<ChannelId>) -> StreamSecret {
    let label = if lane.is_some() { COMMUNITY_CHANNEL } else { COMMUNITY_STATE };
    StreamSecret::derive(secret.bytes(), label, &place(server, lane))
}

fn day_lane_secret(addressing: &ChannelSecret, server: ServerId, channel: ChannelId) -> StreamSecret {
    StreamSecret::derive(addressing.bytes(), DAY_CHANNEL, &place(server, Some(channel)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommunityLanes(pub ServerId);

impl commy_core::bot_keys::LaneSecrets for CommunityLanes {
    fn lane(&self, epoch: &ChannelSecret, lane: Option<ChannelId>) -> [u8; 32] {
        *lane_secret(epoch, self.0, lane).bytes()
    }

    fn day_lane(&self, addressing: &ChannelSecret, channel: ChannelId) -> [u8; 32] {
        *day_lane_secret(addressing, self.0, channel).bytes()
    }

    fn day_entry(&self, step: &commy_core::day_chain::DayStep, channel: ChannelId) -> [u8; 32] {
        step.entry_key(DAY_CHANNEL, &place(self.0, Some(channel)))
    }
}

pub fn epochs(state: &ServerState, scope: KeyScope, ring: &Keyring, now_ms: i64) -> Vec<(KeyId, ChannelSecret)> {
    let Some(chain) = state.key_chain(scope) else { return Vec::new() };
    let newest = chain.newest().map(|record| record.id);
    let mut held = ring.held_records(state, scope);
    held.sort_by_key(|(record, _)| (Some(record.id) != newest, std::cmp::Reverse((record.at, record.id))));
    let Some((first, secret)) = held.first() else { return Vec::new() };
    let mut out = vec![(first.id, (*secret).clone())];
    if now_ms - first.at < OLDER_EPOCH_MS {
        if let Some((older, secret)) = held.get(1) {
            out.push((older.id, (*secret).clone()));
        }
    }
    out
}

pub fn invite_epochs(state: &ServerState, ring: &Keyring, now_ms: i64) -> Vec<(KeyId, ChannelSecret)> {
    let Some(oldest_invite) = state.tracked_invites(now_ms).iter().map(|invite| invite.created_at).min() else { return Vec::new() };
    let read: Vec<KeyId> = epochs(state, KeyScope::Community, ring, now_ms).into_iter().map(|(key, _)| key).collect();
    let records = &state.community_keys().keys;
    let replaced_at = |key: &commy_core::channel_key::KeyRecord| records.iter().filter(|r| (r.at, r.id) > (key.at, key.id)).map(|r| r.at).min();
    let shut = shut_up_to(state);
    ring.held_records(state, KeyScope::Community)
        .into_iter()
        .filter(|(record, _)| shut.is_none_or(|at| record.at > at))
        .filter(|(record, _)| !read.contains(&record.id) && replaced_at(record).is_none_or(|at| at > oldest_invite))
        .take(MAX_INVITE_EPOCHS)
        .map(|(record, secret)| (record.id, secret.clone()))
        .collect()
}

pub fn last_removal_at(state: &ServerState) -> Option<i64> {
    let server = &state.server;
    let removal = |signed: &&commy_core::action::SignedEvent| match &signed.event {
        ServerEvent::MemberLeave { user, .. } => {
            !server.is_current_member(*user) && (signed.action.by != *user || commy_core::channel_key::community_closed_to(server, *user))
        }
        ServerEvent::MemberBan { .. } | ServerEvent::MemberBanUntil { .. } => true,
        ServerEvent::MemberUnban { user, .. } => !server.is_current_member(*user),
        _ => false,
    };
    state.signed_actions().into_iter().filter(removal).map(|signed| signed.action.at).max()
}

fn shut_up_to(state: &ServerState) -> Option<i64> {
    last_removal_at(state).map(|at| at.saturating_add(REMOVAL_CLOCK_MARGIN_MS))
}

fn read_by_members(state: &ServerState, now_ms: i64) -> Vec<KeyId> {
    let keys = state.community_keys();
    let Some(newest) = keys.newest() else { return Vec::new() };
    let older = keys.keys.iter().filter(|r| (r.at, r.id) < (newest.at, newest.id)).max_by_key(|r| (r.at, r.id));
    let fresh = now_ms - newest.at < OLDER_EPOCH_MS;
    std::iter::once(newest.id).chain(older.filter(|_| fresh).map(|r| r.id)).collect()
}

pub fn invite_shut(state: &ServerState, given: KeyId, now_ms: i64) -> bool {
    let Some(shut) = shut_up_to(state) else { return false };
    let Some(record) = state.community_keys().record(given) else { return false };
    record.at <= shut && !read_by_members(state, now_ms).contains(&given)
}

pub fn writes_behind(state: &ServerState, ring: &Keyring, now_ms: i64) -> bool {
    let Some(newest) = state.community_keys().newest().map(|record| record.id) else { return false };
    epochs(state, KeyScope::Community, ring, now_ms).first().is_some_and(|(writes, _)| *writes != newest)
}

pub fn holds_messages(state: &ServerState, community: &Keyring, days: &DayKeyring, now_ms: i64) -> bool {
    let keys = state.community_keys();
    let Some(newest) = keys.newest().map(|record| record.id) else { return false };
    let Some((writes, _)) = epochs(state, KeyScope::Community, community, now_ms).into_iter().next() else { return false };
    if writes == newest {
        return false;
    }
    let Some(shut) = shut_up_to(state) else { return false };
    if !commy_core::day_chain::is_on(&state.server) {
        return keys.record(writes).is_some_and(|record| record.at <= shut);
    }
    state.day_chain().newest().is_none_or(|epoch| !days.holds(epoch.id) || epoch.at <= shut)
}

pub fn holds_messages_in(state: &ServerState, channel: ChannelId, community: &Keyring, days: &DayKeyring, now_ms: i64) -> bool {
    let has_its_own_key = state.server.channel(channel).is_some_and(|c| c.is_private());
    !has_its_own_key && holds_messages(state, community, days, now_ms)
}

pub fn records_for_grants(state: &ServerState, events: &[ServerEvent]) -> Vec<WirePayload> {
    let granted: HashSet<KeyId> = events
        .iter()
        .filter_map(|event| match event {
            ServerEvent::CommunityKeyGrant { grant, .. } => Some(grant.key),
            _ => None,
        })
        .collect();
    state
        .signed_actions()
        .into_iter()
        .filter(|signed| matches!(&signed.event, ServerEvent::CommunityKeyAdd { key, .. } if granted.contains(&key.id)))
        .map(|signed| WirePayload::Signed(signed.clone()))
        .collect()
}

fn wants_of(state: &ServerState, scope: KeyScope, lanes: &[Lane], ring: &Keyring, now_ms: i64) -> Vec<Want> {
    let server = state.server.id;
    let mut out = Vec::new();
    for (at, (key, secret)) in epochs(state, scope, ring, now_ms).into_iter().enumerate() {
        for lane in lanes {
            out.push(Want { lane: *lane, scope, key, keys: stream_for(&secret, server, scope, *lane), writes: at == 0, days: false });
        }
    }
    out
}

pub fn day_stream_for(addressing: &ChannelSecret, server: ServerId, channel: ChannelId) -> StreamKeys {
    day_lane_secret(addressing, server, channel).keys()
}

pub fn day_epochs(state: &ServerState, days: &DayKeyring, now_ms: i64) -> Vec<(KeyId, ChannelSecret)> {
    if !commy_core::day_chain::is_on(&state.server) {
        return Vec::new();
    }
    let chain = state.day_chain();
    let window_opens = now_ms - i64::from(commy_core::day_chain::history_days(&state.server)) * DAY_MS;
    days.held(state)
        .into_iter()
        .enumerate()
        .filter(|(at, (epoch, _))| *at == 0 || chain.epochs.iter().filter(|e| (e.at, e.id) > (epoch.at, epoch.id)).map(|e| e.at).min().is_none_or(|ended| ended > window_opens))
        .take(MAX_DAY_EPOCHS_READ)
        .map(|(_, (epoch, share))| (epoch.id, share.addressing().clone()))
        .collect()
}

fn writes_newest(state: &ServerState, days: &DayKeyring, key: KeyId) -> bool {
    state.day_chain().newest().is_some_and(|newest| newest.id == key && days.holds(key))
}

pub fn wanted(state: &ServerState, me: UserId, community: &Keyring, locked: impl Fn(ChannelId) -> Keyring, now_ms: i64) -> Vec<Want> {
    wanted_with_days(state, me, community, &DayKeyring::default(), locked, now_ms)
}

pub fn wanted_with_days(state: &ServerState, me: UserId, community: &Keyring, days: &DayKeyring, locked: impl Fn(ChannelId) -> Keyring, now_ms: i64) -> Vec<Want> {
    let server = &state.server;
    if !server.is_current_member(me) || state.is_deleted() {
        return Vec::new();
    }
    let texts = server.channels.iter().filter(|c| c.kind.holds_messages());
    let open: Vec<ChannelId> = texts.clone().filter(|c| !c.is_private()).map(|c| c.id).collect();
    let lanes: Vec<Lane> = std::iter::once(Lane::State).chain(open.iter().map(|c| Lane::Channel(*c))).collect();
    let mut out = wants_of(state, KeyScope::Community, &lanes, community, now_ms);
    for (key, secret) in invite_epochs(state, community, now_ms) {
        let keys = stream_for(&secret, server.id, KeyScope::Community, Lane::State);
        out.push(Want { lane: Lane::State, scope: KeyScope::Community, key, keys, writes: false, days: false });
    }
    let epochs = day_epochs(state, days, now_ms);
    let days_on = commy_core::day_chain::is_on(server);
    for want in out.iter_mut().filter(|w| days_on && matches!(w.lane, Lane::Channel(_))) {
        want.writes = false;
    }
    for (key, addressing) in &epochs {
        let writes = writes_newest(state, days, *key);
        for channel in &open {
            let keys = day_stream_for(addressing, server.id, *channel);
            out.push(Want { lane: Lane::Channel(*channel), scope: KeyScope::Community, key: *key, keys, writes, days: true });
        }
    }
    if holds_messages(state, community, days, now_ms) {
        for want in out.iter_mut().filter(|w| matches!(w.lane, Lane::Channel(_))) {
            want.writes = false;
        }
    }
    for channel in texts.filter(|c| c.is_private() && server.can_view(c.id, me)) {
        let scope = KeyScope::Channel(channel.id);
        out.extend(wants_of(state, scope, &[Lane::Channel(channel.id)], &locked(channel.id), now_ms));
    }
    out
}

pub fn every_stream(state: &ServerState, community: &Keyring, locked: impl Fn(ChannelId) -> Keyring) -> Vec<(Lane, StreamKeys)> {
    every_stream_with_days(state, community, &DayKeyring::default(), locked)
}

pub fn every_stream_with_days(state: &ServerState, community: &Keyring, days: &DayKeyring, locked: impl Fn(ChannelId) -> Keyring) -> Vec<(Lane, StreamKeys)> {
    let server = state.server.id;
    let texts: Vec<&commy_core::Channel> = state.server.channels.iter().filter(|c| c.kind.holds_messages()).collect();
    let lanes: Vec<Lane> = std::iter::once(Lane::State).chain(texts.iter().map(|c| Lane::Channel(c.id))).collect();
    let mut out: Vec<(Lane, StreamKeys)> = Vec::new();
    let mut add = |lane: Lane, keys: StreamKeys| {
        if !out.iter().any(|(_, known)| known.id == keys.id) {
            out.push((lane, keys));
        }
    };
    for (_, secret) in community.held_records(state, KeyScope::Community) {
        for lane in &lanes {
            let keys = stream_for(secret, server, KeyScope::Community, *lane);
            let checkpoint = (*lane == Lane::State).then(|| crate::checkpoint::keys_for(&keys));
            add(*lane, keys);
            if let Some(checkpoint) = checkpoint {
                add(Lane::State, checkpoint);
            }
        }
    }
    for (_, share) in days.held(state) {
        for channel in texts.iter().filter(|c| !c.is_private()) {
            add(Lane::Channel(channel.id), day_stream_for(share.addressing(), server, channel.id));
        }
    }
    for channel in texts.iter().filter(|c| c.is_private()) {
        let scope = KeyScope::Channel(channel.id);
        let ring = locked(channel.id);
        for (_, secret) in ring.held_records(state, scope) {
            add(Lane::Channel(channel.id), stream_for(secret, server, scope, Lane::Channel(channel.id)));
        }
    }
    out
}

pub fn erase_through(stream: StreamId, notices: &[(StreamId, u64)]) -> u64 {
    match notices.iter().find(|(held, _)| *held == stream) {
        Some((_, seq)) => seq.saturating_sub(1),
        None => ERASE_EVERYTHING,
    }
}

pub fn lane_of(event: &ServerEvent) -> Option<Lane> {
    use ServerEvent as E;
    match event {
        E::MessageCreate { message } => Some(Lane::Channel(message.channel)),
        E::MessageEdit { channel, .. }
        | E::MessageDelete { channel, .. }
        | E::ReactionSet { channel, .. }
        | E::MessagePin { channel, .. }
        | E::PollVote { channel, .. }
        | E::PollClose { channel, .. }
        | E::ThreadSet { channel, .. }
        | E::ForumPost { channel, .. } => Some(Lane::Channel(*channel)),
        E::TypingStart { .. }
        | E::PresenceUpdate { .. }
        | E::VoiceState { .. }
        | E::ScreenShare { .. }
        | E::CameraState { .. }
        | E::SoundboardPlay { .. }
        | E::SharedSoundPlay { .. }
        | E::VoiceModerate { .. }
        | E::VoiceMove { .. }
        | E::VoiceStatusSet { .. }
        | E::StageSet { .. }
        | E::HandRaise { .. }
        | E::ActivitySet { .. }
        | E::ActivityInput { .. }
        | E::ActivityQueue { .. }
        | E::MediaWatchSet { .. }
        | E::DoorbellSet { .. }
        | E::DeviceAnnounce { .. }
        | E::ReactionToggle { .. } => None,
        _ => Some(Lane::State),
    }
}

pub fn is_key_event(event: &ServerEvent) -> bool {
    matches!(
        event,
        ServerEvent::CommunityKeyAdd { .. }
            | ServerEvent::CommunityKeyGrant { .. }
            | ServerEvent::ChannelKeyAdd { .. }
            | ServerEvent::ChannelKeyGrant { .. }
            | ServerEvent::DayEpochAdd { .. }
            | ServerEvent::DayKeyGrant { .. }
            | ServerEvent::BotKeyGrant { .. }
    )
}

pub fn owner_key_records(state: &ServerState) -> Vec<WirePayload> {
    let owner = state.server.owner;
    state.signed_actions().into_iter().filter(|signed| republished_key_record(&signed.event, owner)).map(|signed| WirePayload::Signed(signed.clone())).collect()
}

fn republished_key_record(event: &ServerEvent, owner: UserId) -> bool {
    match event {
        ServerEvent::CommunityKeyAdd { .. } => true,
        ServerEvent::CommunityKeyGrant { user, .. } => *user == owner,
        _ => false,
    }
}

pub fn changes_lanes(event: &ServerEvent) -> bool {
    is_key_event(event)
        || matches!(
            event,
            ServerEvent::ChannelCreate { .. }
                | ServerEvent::ChannelDelete { .. }
                | ServerEvent::ChannelKindSet { .. }
                | ServerEvent::ChannelAccessSet { .. }
                | ServerEvent::DayKeysSet { .. }
                | ServerEvent::BotScopeSet { .. }
        )
}

#[derive(Serialize, Deserialize)]
struct Entry {
    version: u16,
    payload: WirePayload,
}

#[derive(Serialize, Deserialize)]
struct SignalEntry {
    version: u16,
    node: [u8; 32],
    payload: WirePayload,
}

pub fn signals(event: &ServerEvent) -> bool {
    use ServerEvent as E;
    matches!(
        event,
        E::PresenceUpdate { .. }
            | E::TypingStart { .. }
            | E::VoiceState { .. }
            | E::ScreenShare { .. }
            | E::CameraState { .. }
            | E::VoiceStatusSet { .. }
            | E::VoiceModerate { .. }
            | E::VoiceMove { .. }
            | E::StageSet { .. }
            | E::HandRaise { .. }
            | E::ActivitySet { .. }
            | E::ActivityInput { .. }
            | E::ActivityQueue { .. }
            | E::MediaWatchSet { .. }
            | E::DeviceAnnounce { .. }
    )
}

pub fn signal_lane(event: &ServerEvent) -> Lane {
    match event {
        ServerEvent::TypingStart { channel, .. } => Lane::Channel(*channel),
        _ => Lane::State,
    }
}

pub fn encode_signal(node: [u8; 32], payload: &WirePayload) -> Option<Vec<u8>> {
    let (event, _) = event_of(payload)?;
    if !signals(event) {
        return None;
    }
    commy_core::wire_layout::encode(&SignalEntry { version: PROTOCOL_VERSION, node, payload: payload.clone() }).ok()
}

pub fn decode_signal(plain: &[u8], lane: Lane) -> Option<([u8; 32], WirePayload)> {
    let entry: SignalEntry = commy_core::wire_layout::decode(plain).ok()?;
    let (event, _) = event_of(&entry.payload)?;
    let fits = entry.version == PROTOCOL_VERSION && signals(event) && signal_lane(event) == lane && entry.node != SERVICE_SENDER;
    fits.then_some((entry.node, entry.payload))
}

pub fn event_of(payload: &WirePayload) -> Option<(&ServerEvent, Option<Action>)> {
    match payload {
        WirePayload::Event(event) => Some((event, None)),
        WirePayload::Signed(signed) => Some((&signed.event, Some(signed.action))),
        _ => None,
    }
}

pub fn lane_of_payload(payload: &WirePayload) -> Option<Lane> {
    match payload {
        WirePayload::SyncResponse { .. } => Some(Lane::State),
        _ => lane_of(event_of(payload)?.0),
    }
}

pub fn encode_entry(payload: &WirePayload) -> Option<Vec<u8>> {
    lane_of_payload(payload)?;
    commy_core::wire_layout::encode(&Entry { version: PROTOCOL_VERSION, payload: payload.clone() }).ok()
}

pub fn decode_entry(plain: &[u8], lane: Lane) -> Option<WirePayload> {
    let entry: Entry = commy_core::wire_layout::decode(plain).ok()?;
    if entry.version != PROTOCOL_VERSION {
        return None;
    }
    (lane_of_payload(&entry.payload) == Some(lane)).then_some(entry.payload)
}

#[derive(Serialize, Deserialize)]
struct DayEntry {
    version: u16,
    sealed: DaySealed,
}

pub(crate) fn day_place(server: ServerId, channel: ChannelId) -> Vec<u8> {
    place(server, Some(channel))
}

pub(crate) fn day_entry_bytes(sealed: DaySealed) -> Option<Vec<u8>> {
    commy_core::wire_layout::encode(&DayEntry { version: PROTOCOL_VERSION, sealed }).ok()
}

pub(crate) fn day_entry_parts(body: &[u8]) -> Option<DaySealed> {
    let entry: DayEntry = commy_core::wire_layout::decode(body).ok()?;
    (entry.version == PROTOCOL_VERSION).then_some(entry.sealed)
}

pub fn seal_day_entry(sealer: &DaySealer, server: ServerId, lane: Lane, plain: &[u8], now_ms: i64) -> Option<Vec<u8>> {
    let Lane::Channel(channel) = lane else { return None };
    day_entry_bytes(sealer.seal(DAY_CHANNEL, &day_place(server, channel), plain, now_ms)?)
}

pub fn open_day_entry(days: &DayKeyring, server: ServerId, lane: Lane, body: &[u8]) -> Option<Vec<u8>> {
    let Lane::Channel(channel) = lane else { return None };
    days.open(server, &day_entry_parts(body)?, DAY_CHANNEL, &day_place(server, channel))
}

pub fn rings(live_now: bool, created_at: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Utc>) -> bool {
    live_now && (now - created_at).num_seconds() < RINGS_FOR_SECS
}

pub fn wake_point(want: &Want) -> Option<Option<ChannelId>> {
    if !want.writes {
        return None;
    }
    match (want.scope, want.lane) {
        (KeyScope::Community, Lane::State) => Some(None),
        (KeyScope::Channel(channel), _) => Some(Some(channel)),
        _ => None,
    }
}

pub fn bootstrap(server: ServerId, key: KeyId, secret: &ChannelSecret) -> Want {
    let scope = KeyScope::Community;
    Want { lane: Lane::State, scope, key, keys: stream_for(secret, server, scope, Lane::State), writes: false, days: false }
}

pub fn backfill_messages(state: &ServerState, channel: ChannelId, seen: &HashSet<MessageId>, now_ms: i64) -> Vec<WirePayload> {
    let oldest = now_ms - RETENTION_MS;
    let recent: Vec<&commy_core::Message> = state
        .messages(channel)
        .iter()
        .rev()
        .filter(|m| m.sig.is_some() && m.created_at.timestamp_millis() > oldest)
        .take(BACKFILL_PER_CHANNEL)
        .collect();
    recent
        .into_iter()
        .rev()
        .filter(|m| !seen.contains(&m.id))
        .map(|m| WirePayload::Event(ServerEvent::MessageCreate { message: m.clone() }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::channel_key::{community_key_task, KeyTask};
    use commy_core::test_support::{fixture, identity_for, join, post, post_at};
    use commy_core::{Permissions, Role, RoleId};

    fn settle(state: &mut ServerState, me: UserId) -> Keyring {
        loop {
            let mut ring = Keyring::unlock_community(state, me, &identity_for(me));
            let Some(task) = community_key_task(state, me, &ring) else { return ring };
            for event in ring.task_events(state, KeyScope::Community, task, chrono::Utc::now().timestamp_millis()) {
                state.apply(event).unwrap();
            }
        }
    }

    fn now() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    #[test]
    fn a_member_who_moves_finds_the_owners_copy_despite_a_stray_key_they_made() {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        let member = join(&mut state, "ben");
        settle(&mut state, owner);
        let first = state.community_keys().newest().unwrap().id;
        let mut ring = Keyring::unlock_community(&state, owner, &identity_for(owner));
        for event in ring.task_events(&state, KeyScope::Community, KeyTask::Rotate { links: vec![first] }, now()) {
            state.apply(event).unwrap();
        }
        let owner_ring = settle(&mut state, owner);
        let mut empty_copy = Keyring::default();
        let stray = empty_copy.rotate(server, KeyScope::Community, &[], now() + 60_000);
        state.apply(ServerEvent::CommunityKeyAdd { server, key: stray.clone() }).unwrap();
        let mut member_ring = Keyring::unlock_community(&state, member, &identity_for(member));
        member_ring.admit(&state, KeyScope::Community, stray.id, empty_copy.secret(stray.id).unwrap().clone());

        let writes = |ring: &Keyring| epochs(&state, KeyScope::Community, ring, now())[0].0;
        let rotated = writes(&owner_ring);
        assert_ne!(rotated, stray.id);
        assert_eq!(writes(&member_ring), rotated, "the member reads and writes where the owner does");

        let (saved, secret) = member_ring.newest_in(&state, KeyScope::Community).expect("the key the member saves to their account");
        assert_eq!(saved, rotated);
        let after_move = bootstrap(server, saved, secret);
        let owners = wanted(&state, owner, &owner_ring, |_| Keyring::default(), now());
        let owners_state = owners.iter().find(|w| w.lane == Lane::State && w.writes).unwrap();
        assert_eq!(after_move.keys.id, owners_state.keys.id, "a fresh folder after a move opens the stream the owner's copy is on");
    }

    fn act_as(state: &mut ServerState, by: UserId, event: ServerEvent) {
        let signed = commy_core::test_support::signed_event(state, by, chrono::Utc::now(), event);
        state.apply_signed(&signed).unwrap();
    }

    fn settle_signed(state: &mut ServerState, me: UserId) -> Vec<ServerEvent> {
        let mut sent = Vec::new();
        loop {
            let mut ring = Keyring::unlock_community(state, me, &identity_for(me));
            let Some(task) = community_key_task(state, me, &ring) else { return sent };
            for event in ring.task_events(state, KeyScope::Community, task, now()) {
                act_as(state, me, event.clone());
                sent.push(event);
            }
        }
    }

    fn new_key(state: &mut ServerState, owner: UserId) {
        let mut ring = Keyring::unlock_community(state, owner, &identity_for(owner));
        let held = vec![state.community_keys().newest().unwrap().id];
        for event in ring.task_events(state, KeyScope::Community, KeyTask::Rotate { links: held }, now()) {
            act_as(state, owner, event);
        }
        settle_signed(state, owner);
    }

    fn track_invite(state: &mut ServerState, owner: UserId, code: &str, expires_at: Option<i64>) {
        let invite = commy_core::invites::TrackedInvite {
            origin: "https://commy.chat".into(),
            code: code.into(),
            creator: owner,
            created_at: now() - 1,
            expires_at,
            revoke_key: "k".repeat(commy_core::invites::REVOKE_KEY_CHARS),
        };
        act_as(state, owner, ServerEvent::InviteTrack { server: state.server.id, invite });
    }

    fn reads(state: &ServerState, user: UserId) -> Vec<StreamId> {
        let ring = Keyring::unlock_community(state, user, &identity_for(user));
        wanted(state, user, &ring, |_| Keyring::default(), now()).into_iter().map(|w| w.keys.id).collect()
    }

    struct OldInvite {
        state: ServerState,
        owner: UserId,
        key: KeyId,
        secret: ChannelSecret,
    }

    fn invite_then_new_keys(changes: usize) -> OldInvite {
        let (mut state, _, owner) = fixture();
        settle_signed(&mut state, owner);
        let ring = Keyring::unlock_community(&state, owner, &identity_for(owner));
        let (key, secret) = ring.newest_in(&state, KeyScope::Community).map(|(k, s)| (k, s.clone())).unwrap();
        track_invite(&mut state, owner, "old", None);
        std::thread::sleep(std::time::Duration::from_millis(5));
        for _ in 0..changes {
            new_key(&mut state, owner);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        OldInvite { state, owner, key, secret }
    }

    #[test]
    fn members_still_hear_joins_through_an_invite_made_two_keys_ago() {
        let old = invite_then_new_keys(2);
        let server = old.state.server.id;
        let joins_land_on = bootstrap(server, old.key, &old.secret).keys.id;
        assert!(reads(&old.state, old.owner).contains(&joins_land_on));
        let heard = wanted(&old.state, old.owner, &Keyring::unlock_community(&old.state, old.owner, &identity_for(old.owner)), |_| Keyring::default(), now());
        let only_heard = heard.iter().find(|w| w.keys.id == joins_land_on).unwrap();
        assert_eq!((only_heard.lane, only_heard.writes), (Lane::State, false), "the old key's settings stream is read, never written");
        assert!(!heard.iter().any(|w| w.key == old.key && matches!(w.lane, Lane::Channel(_))), "its channels stay unread");

        let mut revoked = old.state.clone();
        act_as(&mut revoked, old.owner, ServerEvent::InviteRevoke { server, origin: "https://commy.chat".into(), code: "old".into(), creator: old.owner });
        assert!(!reads(&revoked, old.owner).contains(&joins_land_on), "with the invite gone nobody can arrive that way");
    }

    #[test]
    fn invites_keep_only_a_few_old_keys_heard() {
        let old = invite_then_new_keys(MAX_INVITE_EPOCHS + 3);
        let ring = Keyring::unlock_community(&old.state, old.owner, &identity_for(old.owner));
        assert_eq!(invite_epochs(&old.state, &ring, now()).len(), MAX_INVITE_EPOCHS);
        let expired = {
            let (mut state, _, owner) = fixture();
            settle_signed(&mut state, owner);
            track_invite(&mut state, owner, "soon", Some(now() + 50));
            std::thread::sleep(std::time::Duration::from_millis(5));
            new_key(&mut state, owner);
            std::thread::sleep(std::time::Duration::from_millis(5));
            new_key(&mut state, owner);
            std::thread::sleep(std::time::Duration::from_millis(60));
            let ring = Keyring::unlock_community(&state, owner, &identity_for(owner));
            invite_epochs(&state, &ring, now())
        };
        assert!(expired.is_empty(), "an expired invite brings nobody");
    }

    #[test]
    fn someone_joining_with_an_old_invite_is_handed_the_newest_key_where_they_read() {
        let mut old = invite_then_new_keys(2);
        let server = old.state.server.id;
        let mut theirs = old.state.clone();
        let joiner = commy_core::test_support::keyed_profile("ben");
        let ben = joiner.id;
        let joined = ServerEvent::MemberJoin { server, profile: joiner };
        act_as(&mut old.state, ben, joined.clone());
        act_as(&mut theirs, ben, joined);
        let mut bens_ring = Keyring::default();
        bens_ring.admit(&theirs, KeyScope::Community, old.key, old.secret.clone());
        assert!(writes_behind(&theirs, &bens_ring, now()), "the invite's key is not the one others write with");
        let bens_writes = |state: &ServerState, ring: &Keyring| -> Vec<StreamId> {
            wanted(state, ben, ring, |_| Keyring::default(), now()).into_iter().filter(|w| w.writes).map(|w| w.keys.id).collect()
        };
        let owners_reads = reads(&old.state, old.owner);
        assert!(bens_writes(&theirs, &bens_ring).iter().any(|stream| !owners_reads.contains(stream)), "before the hand-over Ben writes where the others no longer read");

        let handed = settle_signed(&mut old.state, old.owner);
        assert!(handed.iter().any(|e| matches!(e, ServerEvent::CommunityKeyGrant { user, .. } if *user == ben)));
        let mut old_stream: Vec<WirePayload> = records_for_grants(&old.state, &handed);
        assert!(!old_stream.is_empty(), "the grant goes out with the key it opens");
        for signed in old.state.signed_actions() {
            if handed.contains(&signed.event) {
                old_stream.push(WirePayload::Signed(signed.clone()));
            }
        }
        for payload in old_stream {
            let WirePayload::Signed(signed) = payload else { unreachable!() };
            theirs.apply_signed(&signed).unwrap();
        }
        let bens_ring = Keyring::unlock_community(&theirs, ben, &identity_for(ben));
        assert!(!writes_behind(&theirs, &bens_ring, now()));
        let owners_reads = reads(&old.state, old.owner);
        let writes = bens_writes(&theirs, &bens_ring);
        assert!(!writes.is_empty() && writes.iter().all(|stream| owners_reads.contains(stream)), "now everything Ben writes is read");
    }

    fn invite_removal_then_new_keys(removed_by_owner: bool) -> (OldInvite, UserId) {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        if !removed_by_owner {
            act_as(&mut state, owner, ServerEvent::PublicSet { server, public: true });
        }
        let member = commy_core::test_support::keyed_profile("member");
        let gone = member.id;
        act_as(&mut state, gone, ServerEvent::MemberJoin { server, profile: member });
        settle_signed(&mut state, owner);
        let ring = Keyring::unlock_community(&state, owner, &identity_for(owner));
        let (key, secret) = ring.newest_in(&state, KeyScope::Community).map(|(k, s)| (k, s.clone())).unwrap();
        track_invite(&mut state, owner, "old", None);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let by = if removed_by_owner { owner } else { gone };
        act_as(&mut state, by, ServerEvent::MemberLeave { server, user: gone });
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            new_key(&mut state, owner);
        }
        (OldInvite { state, owner, key, secret }, gone)
    }

    #[test]
    fn after_a_removal_and_a_key_change_nobody_reads_an_older_invites_stream() {
        let (old, _) = invite_removal_then_new_keys(true);
        let server = old.state.server.id;
        let ring = Keyring::unlock_community(&old.state, old.owner, &identity_for(old.owner));
        assert!(invite_epochs(&old.state, &ring, now()).is_empty());
        assert!(!reads(&old.state, old.owner).contains(&bootstrap(server, old.key, &old.secret).keys.id), "the removed member's key hears nothing more");
        assert!(invite_shut(&old.state, old.key, now()), "someone arriving with that invite is told to ask for a new one");
        let newest = old.state.community_keys().newest().unwrap().id;
        assert!(!invite_shut(&old.state, newest, now()), "an invite made after the change still works");

        let no_removal = invite_then_new_keys(2);
        assert!(!invite_shut(&no_removal.state, no_removal.key, now()), "key changes for other reasons keep old invites working");
    }

    fn invite_then_removal(removal: fn(ServerId, UserId) -> ServerEvent, removal_clock_behind_ms: i64) -> (OldInvite, UserId) {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        let member = commy_core::test_support::keyed_profile("member");
        let gone = member.id;
        let joined_at = chrono::Utc::now() - chrono::Duration::minutes(10);
        let joined = commy_core::test_support::signed_event(&state, gone, joined_at, ServerEvent::MemberJoin { server, profile: member });
        state.apply_signed(&joined).unwrap();
        settle_signed(&mut state, owner);
        let ring = Keyring::unlock_community(&state, owner, &identity_for(owner));
        let (key, secret) = ring.newest_in(&state, KeyScope::Community).map(|(k, s)| (k, s.clone())).unwrap();
        track_invite(&mut state, owner, "old", None);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let removed_at = chrono::Utc::now() - chrono::Duration::milliseconds(removal_clock_behind_ms);
        let signed = commy_core::test_support::signed_event(&state, owner, removed_at, removal(server, gone));
        state.apply_signed(&signed).unwrap();
        (OldInvite { state, owner, key, secret }, gone)
    }

    fn two_new_keys(state: &mut ServerState, owner: UserId) {
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            new_key(state, owner);
        }
    }

    fn older_invite_shut(old: &OldInvite) -> bool {
        let ring = Keyring::unlock_community(&old.state, old.owner, &identity_for(old.owner));
        invite_epochs(&old.state, &ring, now()).is_empty() && invite_shut(&old.state, old.key, now())
    }

    #[test]
    fn ban_key_change_then_unban_keeps_the_older_invite_stream_shut() {
        let (mut old, gone) = invite_then_removal(|server, user| ServerEvent::MemberBan { server, user }, 0);
        let server = old.state.server.id;
        two_new_keys(&mut old.state, old.owner);
        assert!(older_invite_shut(&old));
        std::thread::sleep(std::time::Duration::from_millis(5));
        act_as(&mut old.state, old.owner, ServerEvent::MemberUnban { server, user: gone });
        assert!(!old.state.server.is_current_member(gone));
        assert!(older_invite_shut(&old), "lifting the ban does not take the old key back from them");
    }

    #[test]
    fn a_removal_signed_on_a_slow_clock_still_shuts_keys_made_before_it() {
        let (mut old, _) = invite_then_removal(|server, user| ServerEvent::MemberLeave { server, user }, 2 * 60 * 1000);
        assert!(old.state.community_keys().record(old.key).unwrap().at > last_removal_at(&old.state).unwrap(), "the clocks disagree on the order");
        two_new_keys(&mut old.state, old.owner);
        assert!(older_invite_shut(&old));
    }

    #[test]
    fn someone_leaving_an_open_server_on_their_own_keeps_older_invites_heard() {
        let (old, gone) = invite_removal_then_new_keys(false);
        assert!(old.state.server.public, "anyone may come back to an open server");
        assert!(last_removal_at(&old.state).is_none(), "{gone} left on their own");
        assert!(reads(&old.state, old.owner).contains(&bootstrap(old.state.server.id, old.key, &old.secret).keys.id));
        assert!(!invite_shut(&old.state, old.key, now()));
    }

    struct KeyChange {
        state: ServerState,
        theirs: ServerState,
        owner: UserId,
        member: UserId,
        channel: ChannelId,
    }

    impl KeyChange {
        fn ring(&self) -> Keyring {
            Keyring::unlock_community(&self.theirs, self.member, &identity_for(self.member))
        }

        fn days(&self) -> DayKeyring {
            DayKeyring::unlock(&self.theirs, self.member, &identity_for(self.member))
        }

        fn wants(&self) -> Vec<Want> {
            wanted_with_days(&self.theirs, self.member, &self.ring(), &self.days(), |_| Keyring::default(), now())
        }

        fn message_streams_written(&self) -> Vec<StreamId> {
            self.wants().into_iter().filter(|w| w.writes && w.lane == Lane::Channel(self.channel)).map(|w| w.keys.id).collect()
        }

        fn deliver(&mut self, which: impl Fn(&ServerEvent) -> bool) {
            let missing: Vec<_> = self.state.signed_actions().into_iter().filter(|signed| which(&signed.event)).cloned().collect();
            for signed in missing {
                self.theirs.apply_signed(&signed).unwrap();
            }
        }
    }

    fn joined_signed(state: &mut ServerState, name: &str) -> UserId {
        let profile = commy_core::test_support::keyed_profile(name);
        let user = profile.id;
        act_as(state, user, ServerEvent::MemberJoin { server: state.server.id, profile });
        user
    }

    fn a_pause() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    fn a_server_with_two_members(days_on: bool) -> (KeyChange, UserId) {
        let (mut state, channel, owner) = fixture();
        let server = state.server.id;
        let member = joined_signed(&mut state, "stays");
        let leaver = joined_signed(&mut state, "leaver");
        settle_signed(&mut state, owner);
        if days_on {
            act_as(&mut state, owner, ServerEvent::DayKeysSet { server, on: true, since: now(), history_days: 30 });
            settle_days_signed(&mut state, owner);
        }
        a_pause();
        (KeyChange { theirs: state.clone(), state, owner, member, channel }, leaver)
    }

    fn settle_days_signed(state: &mut ServerState, me: UserId) {
        for _ in 0..8 {
            let mut ring = DayKeyring::unlock(state, me, &identity_for(me));
            let Some(task) = commy_core::day_keys::day_key_task(state, me, &ring, now()) else { return };
            for event in ring.task_events(state, task, now()) {
                act_as(state, me, event);
            }
        }
    }

    fn removal_with_a_key_change_still_on_its_way(days_on: bool) -> KeyChange {
        let (mut change, leaver) = a_server_with_two_members(days_on);
        let (server, owner) = (change.state.server.id, change.owner);
        act_as(&mut change.state, owner, ServerEvent::MemberLeave { server, user: leaver });
        a_pause();
        settle_signed(&mut change.state, owner);
        change.deliver(|event| matches!(event, ServerEvent::MemberLeave { .. } | ServerEvent::CommunityKeyAdd { .. }));
        change
    }

    #[test]
    fn after_a_removal_messages_wait_for_the_newest_key_and_then_go_out_once() {
        let mut change = removal_with_a_key_change_still_on_its_way(false);
        assert!(writes_behind(&change.theirs, &change.ring(), now()));
        assert!(holds_messages(&change.theirs, &change.ring(), &change.days(), now()));
        assert!(change.message_streams_written().is_empty(), "nothing is written to a channel until the key arrives");
        assert!(change.wants().iter().any(|w| w.lane == Lane::Channel(change.channel)), "earlier messages stay readable");
        assert!(change.wants().iter().any(|w| w.lane == Lane::State && w.writes), "server changes and key requests still go out");

        change.deliver(|event| matches!(event, ServerEvent::CommunityKeyGrant { .. }));
        assert!(!holds_messages(&change.theirs, &change.ring(), &change.days(), now()));
        let owner_ring = Keyring::unlock_community(&change.state, change.owner, &identity_for(change.owner));
        let newest = wanted(&change.state, change.owner, &owner_ring, |_| Keyring::default(), now());
        let newest: Vec<StreamId> = newest.into_iter().filter(|w| w.writes && w.lane == Lane::Channel(change.channel)).map(|w| w.keys.id).collect();
        assert_eq!(newest.len(), 1);
        assert_eq!(change.message_streams_written(), newest, "one stream, the one the owner writes to");
    }

    #[test]
    fn a_key_change_without_a_removal_keeps_messages_flowing() {
        let (mut change, _) = a_server_with_two_members(false);
        let before = change.message_streams_written();
        new_key(&mut change.state, change.owner);
        change.deliver(|event| matches!(event, ServerEvent::CommunityKeyAdd { .. }));
        assert!(writes_behind(&change.theirs, &change.ring(), now()));
        assert!(!holds_messages(&change.theirs, &change.ring(), &change.days(), now()));
        assert_eq!((before.len(), change.message_streams_written()), (1, before));
    }

    #[test]
    fn a_removal_whose_key_change_is_not_known_yet_keeps_messages_flowing() {
        let (mut change, leaver) = a_server_with_two_members(false);
        let server = change.state.server.id;
        act_as(&mut change.state, change.owner, ServerEvent::MemberLeave { server, user: leaver });
        change.deliver(|event| matches!(event, ServerEvent::MemberLeave { .. }));
        assert!(!holds_messages(&change.theirs, &change.ring(), &change.days(), now()));
        assert_eq!(change.message_streams_written().len(), 1);
    }

    #[test]
    fn with_day_keys_on_messages_also_wait_for_the_newest_key_after_a_removal() {
        let mut change = removal_with_a_key_change_still_on_its_way(true);
        let newest_day = change.theirs.day_chain().newest().unwrap().id;
        assert!(change.days().holds(newest_day), "the newest day key this device knows of is in hand");
        assert!(change.message_streams_written().is_empty());

        settle_days_signed(&mut change.state, change.owner);
        change.deliver(|event| is_key_event(event));
        assert_eq!(change.message_streams_written().len(), 1);
    }

    #[test]
    fn live_signals_carry_only_passing_state_on_its_own_lane() {
        let (state, channel, owner) = fixture();
        let server = state.server.id;
        let node = [4; 32];
        let typing = WirePayload::Event(ServerEvent::TypingStart { channel, user: owner });
        let plain = encode_signal(node, &typing).unwrap();
        assert_eq!(decode_signal(&plain, Lane::Channel(channel)), Some((node, typing.clone())));
        assert_eq!(decode_signal(&plain, Lane::State), None, "typing travels on its channel only");
        let online = WirePayload::Event(ServerEvent::PresenceUpdate { user: owner, presence: commy_core::Presence::Online });
        assert!(decode_signal(&encode_signal(node, &online).unwrap(), Lane::State).is_some());
        let rename = WirePayload::Event(ServerEvent::ServerRename { server, name: "x".into() });
        assert_eq!(encode_signal(node, &rename), None, "lasting changes are stored, never signalled");
        let sound = WirePayload::Event(ServerEvent::SoundboardPlay { server, channel, user: owner, name: "x".into() });
        assert!(!signals(streams_event(&sound)), "a sound would play twice when it also arrives from a peer");
        let input = WirePayload::Event(ServerEvent::ActivityInput { server, channel, seq: 3, input: commy_core::ActivityInput::Join, by: owner, quiz: None });
        assert_eq!(decode_signal(&encode_signal(node, &input).unwrap(), Lane::State), Some((node, input.clone())), "numbered activity inputs reach the browser app, which hears no peers");
        let change = commy_core::QueueChange::Skip { run: "run-1".into() };
        let queue = WirePayload::Event(ServerEvent::ActivityQueue { server, channel, seq: 4, change, by: owner });
        assert_eq!(decode_signal(&encode_signal(node, &queue).unwrap(), Lane::State), Some((node, queue.clone())));
        assert_eq!(encode_signal(SERVICE_SENDER, &online).and_then(|p| decode_signal(&p, Lane::State)), None);
        assert_eq!(decode_signal(b"junk", Lane::State), None);
    }

    fn streams_event(payload: &WirePayload) -> &ServerEvent {
        event_of(payload).unwrap().0
    }

    #[test]
    fn members_of_one_server_meet_on_the_same_streams_and_others_do_not() {
        let (mut state, channel, owner) = fixture();
        let member = join(&mut state, "member");
        settle(&mut state, owner);
        let ring = |user| Keyring::unlock_community(&state, user, &identity_for(user));
        let none = |_| Keyring::default();
        let ours = wanted(&state, owner, &ring(owner), none, now());
        let theirs = wanted(&state, member, &ring(member), none, now());
        assert!(!ours.is_empty());
        assert_eq!(ours.iter().map(|w| w.keys.id).collect::<Vec<_>>(), theirs.iter().map(|w| w.keys.id).collect::<Vec<_>>());
        assert!(ours.iter().any(|w| w.lane == Lane::State));
        assert!(ours.iter().any(|w| w.lane == Lane::Channel(channel)));
        assert!(ours.iter().all(|w| w.writes));
        let voice = state.server.channels[1].id;
        assert!(!ours.iter().any(|w| w.lane == Lane::Channel(voice)), "voice channels hold no text");
        let stranger = UserId::new();
        assert!(wanted(&state, stranger, &ring(stranger), none, now()).is_empty());

        let (mut other, _, other_owner) = fixture();
        settle(&mut other, other_owner);
        let elsewhere = wanted(&other, other_owner, &Keyring::unlock_community(&other, other_owner, &identity_for(other_owner)), none, now());
        assert!(elsewhere.iter().all(|w| !ours.iter().any(|o| o.keys.id == w.keys.id)));
    }

    #[test]
    fn a_new_channel_changes_the_lanes_to_follow() {
        let (mut state, channel, owner) = fixture();
        let server = state.server.id;
        settle(&mut state, owner);
        let lanes = |state: &ServerState| {
            let ring = Keyring::unlock_community(state, owner, &identity_for(owner));
            wanted(state, owner, &ring, |_| Keyring::default(), now()).into_iter().map(|w| w.lane).collect::<Vec<_>>()
        };
        let forum = commy_core::Channel::new("ideas", commy_core::ChannelKind::Forum, 9);
        let made = ServerEvent::ChannelCreate { server, channel: forum.clone() };
        assert!(changes_lanes(&made));
        assert!(!lanes(&state).contains(&Lane::Channel(forum.id)));
        state.apply(made).unwrap();
        assert!(lanes(&state).contains(&Lane::Channel(forum.id)));
        assert!(changes_lanes(&ServerEvent::ChannelDelete { server, channel: forum.id }));
        let message = post(&state, channel, owner, "hi");
        assert!(!changes_lanes(&ServerEvent::MessageCreate { message }));
        assert!(!changes_lanes(&ServerEvent::ServerRename { server, name: "x".into() }));
    }

    #[test]
    fn a_rotation_moves_writes_to_the_new_key_and_keeps_reading_the_last_one() {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        let banned = join(&mut state, "banned");
        settle(&mut state, owner);
        let before: Vec<Want> = wanted(&state, owner, &Keyring::unlock_community(&state, owner, &identity_for(owner)), |_| Keyring::default(), now());
        state.apply(ServerEvent::MemberBan { server, user: banned }).unwrap();
        let ring = settle(&mut state, owner);
        let after = wanted(&state, owner, &ring, |_| Keyring::default(), now());
        let writes: Vec<_> = after.iter().filter(|w| w.writes).map(|w| w.keys.id).collect();
        let reads: Vec<_> = after.iter().filter(|w| !w.writes).map(|w| w.keys.id).collect();
        assert_eq!(reads, before.iter().map(|w| w.keys.id).collect::<Vec<_>>());
        assert!(writes.iter().all(|id| !reads.contains(id)));
        let later = wanted(&state, owner, &ring, |_| Keyring::default(), now() + OLDER_EPOCH_MS + 1);
        assert!(later.iter().all(|w| w.writes), "the older key is dropped after two weeks");
        assert!(wanted(&state, banned, &Keyring::unlock_community(&state, banned, &identity_for(banned)), |_| Keyring::default(), now()).is_empty());
    }

    #[test]
    fn the_owners_copy_is_due_again_when_a_new_server_key_moves_the_writes() {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        settle(&mut state, owner);
        let state_writes = |state: &ServerState| -> Vec<StreamId> {
            let ring = Keyring::unlock_community(state, owner, &identity_for(owner));
            wanted(state, owner, &ring, |_| Keyring::default(), now()).iter().filter(|w| w.writes && w.lane == Lane::State).map(|w| w.keys.id).collect()
        };
        let before = state_writes(&state);
        assert_eq!(before.len(), 1);
        let mut log = CopyLog::default();
        let first_copy_at = now();
        assert!(log.due(server, &before, first_copy_at), "nothing written yet");
        log.wrote(server, &before, first_copy_at);
        assert!(!log.due(server, &before, first_copy_at + COPY_EVERY_MS - 1));
        assert!(log.due(server, &before, first_copy_at + COPY_EVERY_MS), "and again every six hours");

        state.apply(ServerEvent::JoinApprovalSet { server, on: true, at: now() + 1 }).unwrap();
        settle(&mut state, owner);
        let after = state_writes(&state);
        assert_ne!(after, before, "Ask to join makes a new server key, and the settings move to its stream");
        let second_copy_at = now();
        assert!(log.due(server, &after, second_copy_at), "the new stream has no copy yet");
        log.wrote(server, &after, second_copy_at);
        assert!(!log.due(server, &after, second_copy_at));
        log.forget(server);
        assert!(log.due(server, &after, second_copy_at));
    }

    #[test]
    fn locked_channels_get_streams_only_for_their_readers() {
        let (mut state, channel, owner) = fixture();
        let server = state.server.id;
        let member = join(&mut state, "member");
        settle(&mut state, owner);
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
        let mut locked = Keyring::default();
        let record = locked.rotate(server, channel, &[], now());
        state.apply(ServerEvent::ChannelKeyAdd { server, channel, key: record }).unwrap();
        let community = Keyring::unlock_community(&state, owner, &identity_for(owner));
        let ours = wanted(&state, owner, &community, |_| locked.clone(), now());
        let lane = ours.iter().find(|w| w.lane == Lane::Channel(channel)).unwrap();
        assert_eq!(lane.scope, KeyScope::Channel(channel));
        let theirs = wanted(&state, member, &Keyring::unlock_community(&state, member, &identity_for(member)), |_| locked.clone(), now());
        assert!(!theirs.iter().any(|w| w.lane == Lane::Channel(channel)), "members outside the role get no stream for it");
    }

    #[test]
    fn a_deleted_server_still_names_every_stream_its_owner_can_erase() {
        let (mut state, channel, owner) = fixture();
        let server = state.server.id;
        let banned = join(&mut state, "banned");
        settle(&mut state, owner);
        let first = wanted(&state, owner, &Keyring::unlock_community(&state, owner, &identity_for(owner)), |_| Keyring::default(), now());
        state.apply(ServerEvent::MemberBan { server, user: banned }).unwrap();
        let ring = settle(&mut state, owner);
        let later = now() + OLDER_EPOCH_MS + 1;
        let current = wanted(&state, owner, &ring, |_| Keyring::default(), later);
        state.apply(ServerEvent::ServerDelete { server }).unwrap();
        assert!(wanted(&state, owner, &ring, |_| Keyring::default(), later).is_empty(), "nobody follows a deleted server");

        let every = every_stream(&state, &ring, |_| Keyring::default());
        let ids: Vec<StreamId> = every.iter().map(|(_, keys)| keys.id).collect();
        for want in first.iter().chain(&current) {
            assert!(ids.contains(&want.keys.id), "{:?} of every key ever used is covered", want.lane);
        }
        assert!(every.iter().any(|(lane, _)| *lane == Lane::Channel(channel)));
        for want in current.iter().filter(|w| w.lane == Lane::State) {
            assert!(ids.contains(&crate::checkpoint::keys_for(&want.keys).id), "the checkpoint copy is erased with the server too");
        }
        let voice = state.server.channels[1].id;
        assert!(!every.iter().any(|(lane, _)| *lane == Lane::Channel(voice)));
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len());
    }

    #[test]
    fn the_deletion_notice_survives_its_own_erase() {
        let (a, b) = (StreamSecret::random().keys().id, StreamSecret::random().keys().id);
        let notices = [(a, 42)];
        assert_eq!(erase_through(a, &notices), 41, "everything before the notice goes");
        assert_eq!(erase_through(b, &notices), ERASE_EVERYTHING);
        assert_eq!(erase_through(a, &[(a, 0)]), 0);
    }

    #[test]
    fn stream_ids_depend_on_the_key_the_server_and_the_lane() {
        let secret = ChannelSecret::random();
        let (server, channel) = (ServerId::new(), ChannelId::new());
        let state = stream_for(&secret, server, KeyScope::Community, Lane::State).id;
        let text = stream_for(&secret, server, KeyScope::Community, Lane::Channel(channel)).id;
        let locked = stream_for(&secret, server, KeyScope::Channel(channel), Lane::Channel(channel)).id;
        assert!(state != text && text != locked && state != locked);
        assert_ne!(stream_for(&secret, ServerId::new(), KeyScope::Community, Lane::State).id, state);
        assert_ne!(stream_for(&ChannelSecret::random(), server, KeyScope::Community, Lane::State).id, state);
        assert_eq!(stream_for(&ChannelSecret::from_bytes(*secret.bytes()), server, KeyScope::Community, Lane::State).id, state);
    }

    #[test]
    fn a_key_alone_finds_the_server_state_stream() {
        let (mut state, _, owner) = fixture();
        let ring = settle(&mut state, owner);
        let (key, secret) = ring.newest_in(&state, KeyScope::Community).unwrap();
        let start = bootstrap(state.server.id, key, secret);
        let wants = wanted(&state, owner, &ring, |_| Keyring::default(), now());
        let lasting = wants.iter().find(|w| w.lane == Lane::State && w.writes).unwrap();
        assert_eq!(start.keys.id, lasting.keys.id);
        assert!(!start.writes);
    }

    #[test]
    fn only_lasting_events_are_stored_and_they_come_back_on_their_lane() {
        let (state, channel, owner) = fixture();
        let server = state.server.id;
        let message = post(&state, channel, owner, "hello");
        let payload = WirePayload::Event(ServerEvent::MessageCreate { message: message.clone() });
        let plain = encode_entry(&payload).unwrap();
        assert_eq!(decode_entry(&plain, Lane::Channel(channel)), Some(payload.clone()));
        assert_eq!(decode_entry(&plain, Lane::State), None);
        assert_eq!(decode_entry(&plain, Lane::Channel(ChannelId::new())), None);
        assert_eq!(decode_entry(b"junk", Lane::State), None);

        let rename = ServerEvent::ServerRename { server, name: "new".into() };
        let signed = commy_core::action::SignedEvent::sign(server, owner, 5, rename.clone(), &identity_for(owner));
        let plain = encode_entry(&WirePayload::Signed(signed.clone())).unwrap();
        assert_eq!(decode_entry(&plain, Lane::State), Some(WirePayload::Signed(signed.clone())));

        let snapshot = crate::protocol::build_sync_response(&state, 10, owner);
        let plain = encode_entry(&snapshot).unwrap();
        assert_eq!(decode_entry(&plain, Lane::State), Some(snapshot));
        assert_eq!(decode_entry(&plain, Lane::Channel(channel)), None);

        let typing = WirePayload::Event(ServerEvent::TypingStart { channel, user: owner });
        assert_eq!(encode_entry(&typing), None);
        assert_eq!(encode_entry(&WirePayload::SyncRequest), None);
        let presence = ServerEvent::PresenceUpdate { user: owner, presence: commy_core::Presence::Online };
        assert_eq!(lane_of(&presence), None);
        assert!(is_key_event(&ServerEvent::CommunityKeyGrant {
            server,
            user: owner,
            grant: commy_core::channel_key::SealedKey::seal(server, KeyScope::Community, owner, &identity_for(owner).public(), KeyId::random(), &ChannelSecret::random()).unwrap(),
        }));
    }

    #[test]
    fn backfill_takes_recent_signed_messages_the_stream_lacks() {
        let (mut state, channel, owner) = fixture();
        let old = post_at(&state, channel, owner, "old", chrono::Utc::now() - chrono::Duration::days(120));
        state.apply(ServerEvent::MessageCreate { message: old }).unwrap();
        let mut ids = Vec::new();
        for n in 0..(BACKFILL_PER_CHANNEL + 5) {
            let message = post(&state, channel, owner, &format!("m{n}"));
            ids.push(message.id);
            state.apply(ServerEvent::MessageCreate { message }).unwrap();
        }
        let seen: HashSet<MessageId> = ids[ids.len() - 3..].iter().copied().collect();
        let picked: Vec<MessageId> = backfill_messages(&state, channel, &seen, now())
            .into_iter()
            .map(|p| match p {
                WirePayload::Event(ServerEvent::MessageCreate { message }) => message.id,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(picked.len(), BACKFILL_PER_CHANNEL - 3);
        assert_eq!(picked, ids[5..ids.len() - 3].to_vec(), "oldest first, without the ones already there");
    }

    #[test]
    fn only_fresh_live_messages_ring() {
        let now = chrono::Utc::now();
        assert!(rings(true, now - chrono::Duration::seconds(5), now));
        assert!(!rings(false, now - chrono::Duration::seconds(5), now));
        assert!(!rings(true, now - chrono::Duration::hours(1), now));
    }

    fn day_settle(state: &mut ServerState, me: UserId) -> DayKeyring {
        for _ in 0..8 {
            let mut held = DayKeyring::unlock(state, me, &identity_for(me));
            let Some(task) = commy_core::day_keys::day_key_task(state, me, &held, now()) else { return held };
            for event in held.task_events(state, task, now()) {
                state.apply(event).unwrap();
            }
        }
        panic!("the day key task never settled");
    }

    fn switch_on(state: &mut ServerState) {
        let server = state.server.id;
        state.apply(ServerEvent::DayKeysSet { server, on: true, since: now(), history_days: 30 }).unwrap();
    }

    #[test]
    fn with_day_keys_messages_move_to_day_streams_and_state_stays_where_it_was() {
        let (mut state, channel, owner) = fixture();
        let member = join(&mut state, "member");
        let community = settle(&mut state, owner);
        let none = |_| Keyring::default();
        let before = wanted(&state, owner, &community, none, now());
        assert_eq!(wanted_with_days(&state, owner, &community, &DayKeyring::default(), none, now()), before);
        switch_on(&mut state);
        let days = day_settle(&mut state, owner);
        let ours = wanted_with_days(&state, owner, &community, &days, none, now());
        let theirs_ring = DayKeyring::unlock(&state, member, &identity_for(member));
        let member_community = Keyring::unlock_community(&state, member, &identity_for(member));
        let theirs = wanted_with_days(&state, member, &member_community, &theirs_ring, none, now());
        assert_eq!(ours.iter().map(|w| w.keys.id).collect::<Vec<_>>(), theirs.iter().map(|w| w.keys.id).collect::<Vec<_>>());

        let writers: Vec<&Want> = ours.iter().filter(|w| w.writes).collect();
        assert!(writers.iter().any(|w| w.lane == Lane::State && !w.days), "state still goes on the community stream");
        let channel_writers: Vec<&Want> = writers.iter().copied().filter(|w| w.lane == Lane::Channel(channel)).collect();
        assert_eq!(channel_writers.len(), 1);
        assert!(channel_writers[0].days, "messages are written only to the day stream");
        let old = before.iter().find(|w| w.lane == Lane::Channel(channel)).unwrap();
        assert!(ours.iter().any(|w| w.keys.id == old.keys.id && !w.writes), "earlier messages stay readable");
        assert!(every_stream_with_days(&state, &community, &days, none).iter().any(|(_, keys)| *keys == channel_writers[0].keys));
    }

    #[test]
    fn until_a_day_key_arrives_messages_wait_instead_of_using_the_community_stream() {
        let (mut state, channel, owner) = fixture();
        let member = join(&mut state, "member");
        let community = settle(&mut state, owner);
        switch_on(&mut state);
        let none = |_| Keyring::default();
        let waiting = wanted_with_days(&state, member, &Keyring::unlock_community(&state, member, &identity_for(member)), &DayKeyring::default(), none, now());
        assert!(waiting.iter().any(|w| w.lane == Lane::Channel(channel) && !w.days), "earlier messages stay readable");
        assert!(!waiting.iter().any(|w| w.lane == Lane::Channel(channel) && w.writes), "nothing writes messages where older apps read them");
        assert!(waiting.iter().any(|w| w.lane == Lane::State && w.writes));
        day_settle(&mut state, owner);
        let ours = wanted_with_days(&state, owner, &community, &DayKeyring::unlock(&state, owner, &identity_for(owner)), none, now());
        assert!(ours.iter().any(|w| w.lane == Lane::Channel(channel) && w.days));
    }

    #[test]
    fn day_entries_open_only_with_the_day_keys_and_on_their_own_lane() {
        let (mut state, channel, owner) = fixture();
        let member = join(&mut state, "member");
        settle(&mut state, owner);
        switch_on(&mut state);
        let days = day_settle(&mut state, owner);
        let server = state.server.id;
        let message = post(&state, channel, owner, "the plan for friday");
        let plain = encode_entry(&WirePayload::Event(ServerEvent::MessageCreate { message })).unwrap();
        let sealer = days.sealer(&state).unwrap();
        let sealed = seal_day_entry(&sealer, server, Lane::Channel(channel), &plain, now()).unwrap();
        assert!(!sealed.windows(6).any(|w| w == b"friday"));
        let theirs = DayKeyring::unlock(&state, member, &identity_for(member));
        assert_eq!(open_day_entry(&theirs, server, Lane::Channel(channel), &sealed), Some(plain.clone()));
        let other = state.server.channels.iter().find(|c| c.id != channel).unwrap().id;
        assert_eq!(open_day_entry(&theirs, server, Lane::Channel(other), &sealed), None);
        assert_eq!(open_day_entry(&DayKeyring::default(), server, Lane::Channel(channel), &sealed), None);
        assert_eq!(seal_day_entry(&sealer, server, Lane::State, &plain, now()), None, "state entries are not day sealed");
    }
    #[test]
    fn a_bot_lane_key_is_the_key_of_that_one_stream() {
        use commy_core::bot_keys::LaneSecrets;
        let server = ServerId::new();
        let (general, other) = (ChannelId::new(), ChannelId::new());
        let secret = ChannelSecret::random();
        let lanes = CommunityLanes(server);
        let keys = |bytes: [u8; 32]| StreamSecret::from_bytes(bytes).keys().id;
        assert_eq!(keys(lanes.lane(&secret, None)), stream_for(&secret, server, KeyScope::Community, Lane::State).id);
        assert_eq!(keys(lanes.lane(&secret, Some(general))), stream_for(&secret, server, KeyScope::Community, Lane::Channel(general)).id);
        assert_ne!(lanes.lane(&secret, Some(general)), lanes.lane(&secret, Some(other)));
        assert_ne!(lanes.lane(&secret, Some(general)), lanes.lane(&secret, None));
        assert_ne!(lanes.lane(&secret, Some(general)), *secret.bytes(), "a lane key is not the server key");
        assert_ne!(lanes.lane(&secret, Some(general)), CommunityLanes(ServerId::new()).lane(&secret, Some(general)));

        let share = commy_core::day_keys::DayShare::fresh();
        assert_eq!(keys(lanes.day_lane(share.addressing(), general)), day_stream_for(share.addressing(), server, general).id);
        let step = share.step(4).unwrap();
        assert_eq!(lanes.day_entry(&step, general), step.entry_key(DAY_CHANNEL, &place(server, Some(general))));
        assert_ne!(lanes.day_entry(&step, general), lanes.day_entry(&step, other));
        assert_ne!(lanes.day_entry(&step, general), lanes.day_entry(&share.step(5).unwrap(), general));

        let grant = commy_core::bot_keys::BotKey { key: KeyId::random(), days: None, check: [0; 8], ephemeral: [0; 32], nonce: [0; 12], sealed: Vec::new() };
        let granted = ServerEvent::BotKeyGrant { server, bot: UserId::new(), lane: Some(general), grant };
        assert!(is_key_event(&granted) && changes_lanes(&granted), "it rides every settings stream, so a bot on the older key finds it");
        assert_eq!(lane_of(&granted), Some(Lane::State));
        assert!(changes_lanes(&ServerEvent::BotScopeSet { server, bot: UserId::new(), scope: None }));
    }
}
