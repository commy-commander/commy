use crate::bot_scope;
use crate::channel_key::{self, ChannelSecret, KeyId, KeyScope, Keyring};
use crate::day_chain::{self, DayStep, KEEPS_BOT_KEYS};
use crate::day_keys::{DayEpoch, DayKeyring, DayShare};
use crate::event::ServerEvent;
use crate::identity::{Identity, IdentityKey};
use crate::ids::{ChannelId, ServerId, UserId};
use crate::server::Server;
use crate::store::ServerState;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use curve25519_dalek::montgomery::MontgomeryPoint;
use serde::{Deserialize, Serialize};
use std::fmt;

const GRANT_DOMAIN: &[u8] = b"commy-bot-lane-grant/v1";
const CHECK_DOMAIN: &[u8] = b"commy-bot-lane-check/v1";
const TAG_BYTES: usize = 16;

pub const MAX_BOT_KEYS: usize = 2048;
pub const MAX_BOT_DAYS: u32 = 16;
pub const BOT_DAYS_BACK: u32 = 1;
pub const BOT_DAYS_AHEAD: u32 = 9;
pub const BOT_DAYS_LOW: u32 = 3;
pub const MAX_BOT_KEY_EVENTS: usize = 32;

pub trait LaneSecrets {
    fn lane(&self, epoch: &ChannelSecret, lane: Option<ChannelId>) -> [u8; 32];
    fn day_lane(&self, addressing: &ChannelSecret, channel: ChannelId) -> [u8; 32];
    fn day_entry(&self, step: &DayStep, channel: ChannelId) -> [u8; 32];
}

#[derive(Clone, PartialEq, Eq)]
pub struct LaneKeys {
    pub stream: [u8; 32],
    pub first_day: u32,
    pub entries: Vec<[u8; 32]>,
}

impl fmt::Debug for LaneKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LaneKeys({} days from day {}, ..)", self.entries.len(), self.first_day)
    }
}

impl LaneKeys {
    pub fn plain(stream: [u8; 32]) -> Self {
        Self { stream, first_day: 0, entries: Vec::new() }
    }

    pub fn days(&self) -> Option<(u32, u32)> {
        let count = u32::try_from(self.entries.len()).ok()?;
        (count > 0).then(|| (self.first_day, self.first_day.saturating_add(count - 1)))
    }

    pub fn entry(&self, day: u32) -> Option<&[u8; 32]> {
        self.entries.get(usize::try_from(day.checked_sub(self.first_day)?).ok()?)
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 * (1 + self.entries.len()));
        out.extend_from_slice(&self.stream);
        for entry in &self.entries {
            out.extend_from_slice(entry);
        }
        out
    }

    fn from_bytes(bytes: &[u8], days: Option<(u32, u32)>) -> Option<Self> {
        if bytes.len() != plain_bytes(days)? {
            return None;
        }
        let stream: [u8; 32] = bytes[..32].try_into().ok()?;
        let entries = bytes[32..].chunks_exact(32).filter_map(|chunk| chunk.try_into().ok()).collect();
        Some(Self { stream, first_day: days.map_or(0, |(first, _)| first), entries })
    }

    fn check(&self, server: ServerId, lane: Option<ChannelId>, key: KeyId) -> [u8; 8] {
        check_of(&self.stream, self.entries.last(), server, lane, key, self.days())
    }
}

fn check_of(stream: &[u8; 32], last: Option<&[u8; 32]>, server: ServerId, lane: Option<ChannelId>, key: KeyId, days: Option<(u32, u32)>) -> [u8; 8] {
    let last: &[u8] = last.map_or(&[], |entry| entry.as_slice());
    let full = day_chain::derive(stream, &[CHECK_DOMAIN, &encode(&(server, lane, key, days)), last]);
    full[..8].try_into().expect("eight of thirty two bytes")
}

fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_stdvec(value).expect("postcard encodes plain tuples")
}

fn plain_bytes(days: Option<(u32, u32)>) -> Option<usize> {
    let count = match days {
        None => 0,
        Some((first, last)) => last.checked_sub(first)?.checked_add(1).filter(|count| *count <= MAX_BOT_DAYS)?,
    };
    Some(32 * (1 + count as usize))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotKey {
    pub key: KeyId,
    pub days: Option<(u32, u32)>,
    pub check: [u8; 8],
    pub ephemeral: [u8; 32],
    pub nonce: [u8; 12],
    pub sealed: Vec<u8>,
}

impl BotKey {
    fn info(server: ServerId, bot: UserId, lane: Option<ChannelId>, key: KeyId, days: Option<(u32, u32)>, ephemeral: [u8; 32], point: [u8; 32]) -> Vec<u8> {
        encode(&(server, bot, lane, key, days, ephemeral, point))
    }

    pub fn seal(server: ServerId, bot: UserId, lane: Option<ChannelId>, recipient: &IdentityKey, key: KeyId, given: &LaneKeys) -> Option<Self> {
        let days = given.days();
        plain_bytes(days)?;
        let point = recipient.agreement_point()?;
        let ephemeral_secret: [u8; 32] = rand::random();
        let ephemeral = MontgomeryPoint::mul_base_clamped(ephemeral_secret).to_bytes();
        let shared = MontgomeryPoint(point).mul_clamped(ephemeral_secret).to_bytes();
        if shared == [0u8; 32] {
            return None;
        }
        let wrap = day_chain::derive(&shared, &[GRANT_DOMAIN, &Self::info(server, bot, lane, key, days, ephemeral, point)]);
        let nonce: [u8; 12] = rand::random();
        let cipher = Aes256Gcm::new_from_slice(&wrap).expect("32 byte key");
        let sealed = cipher.encrypt(&Nonce::from(nonce), Payload { msg: &given.to_bytes(), aad: &[] }).expect("in-memory encryption cannot fail");
        Some(Self { key, days, check: given.check(server, lane, key), ephemeral, nonce, sealed })
    }

    pub fn open(&self, server: ServerId, bot: UserId, lane: Option<ChannelId>, identity: &Identity) -> Option<LaneKeys> {
        let point = identity.public().agreement_point()?;
        let shared = identity.agree(self.ephemeral)?;
        let wrap = day_chain::derive(&shared, &[GRANT_DOMAIN, &Self::info(server, bot, lane, self.key, self.days, self.ephemeral, point)]);
        let cipher = Aes256Gcm::new_from_slice(&wrap).expect("32 byte key");
        let plain = cipher.decrypt(&Nonce::from(self.nonce), Payload { msg: &self.sealed, aad: &[] }).ok()?;
        LaneKeys::from_bytes(&plain, self.days).filter(|keys| keys.check(server, lane, self.key) == self.check)
    }

    pub fn carries(&self, server: ServerId, lane: Option<ChannelId>, expected: &LaneKeys) -> bool {
        self.days == expected.days() && self.check == expected.check(server, lane, self.key)
    }

    pub fn well_formed(&self, lane: Option<ChannelId>) -> bool {
        let fits = plain_bytes(self.days).is_some_and(|plain| self.sealed.len() == plain + TAG_BYTES);
        fits && (lane.is_some() || self.days.is_none())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotKeyEntry {
    pub bot: UserId,
    pub lane: Option<ChannelId>,
    pub grant: BotKey,
}

impl BotKeyEntry {
    fn slot(&self) -> (UserId, Option<ChannelId>, bool) {
        (self.bot, self.lane, self.grant.days.is_some())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotKeys {
    pub entries: Vec<BotKeyEntry>,
}

impl BotKeys {
    pub fn get(&self, bot: UserId, lane: Option<ChannelId>, days: bool) -> Option<&BotKey> {
        self.entries.iter().find(|e| e.slot() == (bot, lane, days)).map(|e| &e.grant)
    }

    pub fn of(&self, bot: UserId) -> impl Iterator<Item = &BotKeyEntry> {
        self.entries.iter().filter(move |e| e.bot == bot)
    }

    pub(crate) fn retain(&mut self, keep: impl FnMut(&BotKeyEntry) -> bool) -> bool {
        let before = self.entries.len();
        self.entries.retain(keep);
        self.entries.len() != before
    }

    pub(crate) fn set(&mut self, entry: BotKeyEntry) -> Option<bool> {
        let full = self.entries.len() >= MAX_BOT_KEYS;
        match self.entries.iter_mut().find(|held| held.slot() == entry.slot()) {
            Some(held) if *held == entry => Some(false),
            Some(held) => {
                *held = entry;
                Some(true)
            }
            None if full => None,
            None => {
                self.entries.push(entry);
                Some(true)
            }
        }
    }
}

pub fn subject(bot: UserId, lane: Option<ChannelId>, days: bool) -> String {
    let kind = if days { "days" } else { "lane" };
    match lane {
        Some(channel) => format!("bot.key:{bot}:{channel}:{kind}"),
        None => format!("bot.key:{bot}:state:{kind}"),
    }
}

pub fn scope_subject(bot: UserId) -> String {
    format!("bot_scope:{bot}")
}

pub fn keeps_bot_keys(server: &Server, user: UserId) -> bool {
    server.day_keys_ready.get(&user).is_some_and(|level| *level >= KEEPS_BOT_KEYS)
}

pub fn still_to_update(server: &Server) -> Vec<UserId> {
    server
        .members
        .iter()
        .map(|m| m.user)
        .filter(|user| server.is_current_member(*user) && !bot_scope::limited(server, *user) && !keeps_bot_keys(server, *user))
        .collect()
}

pub fn limited_bots(server: &Server) -> Vec<UserId> {
    server.members.iter().map(|m| m.user).filter(|user| server.is_current_member(*user) && bot_scope::limited(server, *user)).collect()
}

pub fn lanes_of(server: &Server, bot: UserId) -> Vec<ChannelId> {
    if !bot_scope::limited(server, bot) {
        return Vec::new();
    }
    server.channels.iter().filter(|c| c.kind.holds_messages() && !c.is_private() && server.can_view(c.id, bot)).map(|c| c.id).collect()
}

pub fn may_hold(server: &Server, bot: UserId, lane: Option<ChannelId>) -> bool {
    bot_scope::limited(server, bot) && server.is_current_member(bot) && lane.is_none_or(|channel| lanes_of(server, bot).contains(&channel))
}

fn overreaches(server: &Server, entry: &BotKeyEntry) -> bool {
    if channel_key::community_closed_to(server, entry.bot) {
        return true;
    }
    let open = |channel: ChannelId| server.channel(channel).is_some_and(|c| !c.is_private());
    bot_scope::limited(server, entry.bot) && entry.lane.is_some_and(|channel| open(channel) && !bot_scope::in_scope(server, entry.bot, channel))
}

pub fn lane_keys_exposed(state: &ServerState) -> bool {
    let heads = state.community_keys().heads();
    state.bot_keys().entries.iter().any(|e| e.grant.days.is_none() && heads.contains(&e.grant.key) && overreaches(&state.server, e))
}

pub fn day_keys_exposed(state: &ServerState) -> bool {
    let Some(newest) = state.day_chain().newest().map(|epoch| epoch.id) else { return false };
    state.bot_keys().entries.iter().any(|e| e.grant.days.is_some() && e.grant.key == newest && overreaches(&state.server, e))
}

fn unrecorded_limit_change(state: &ServerState, bot: UserId) -> Option<i64> {
    let changed = state.action_time(&scope_subject(bot))?;
    let arrived = state.action_time(&format!("member:{bot}"))?;
    let heads = state.community_keys().heads();
    let on_head = state.bot_keys().get(bot, None, false).is_some_and(|grant| heads.contains(&grant.key));
    let recorded = on_head && state.action_time(&subject(bot, None, false)).is_some_and(|at| at < changed);
    (changed > arrived && !recorded).then_some(changed)
}

fn latest_unrecorded_limit_change(state: &ServerState) -> Option<i64> {
    limited_bots(&state.server).into_iter().filter_map(|bot| unrecorded_limit_change(state, bot)).max()
}

pub fn limit_changed_since(state: &ServerState, made_at: i64) -> bool {
    latest_unrecorded_limit_change(state).is_some_and(|changed| changed >= made_at)
}

pub fn after_limit_changes(state: &ServerState, at: i64) -> i64 {
    latest_unrecorded_limit_change(state).map_or(at, |changed| at.max(changed.saturating_add(1)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Handed {
    pub by: Option<UserId>,
    pub at: i64,
}

fn handed(state: &ServerState, subject: &str, bot: UserId) -> Option<Handed> {
    let by = state.signer_of(subject);
    (by != Some(bot)).then(|| Handed { by, at: state.action_time(subject).unwrap_or(i64::MIN) })
}

pub fn server_key_held(state: &ServerState, bot: UserId) -> Option<Handed> {
    let keys = state.community_keys();
    let grant = keys.grant_for(bot).filter(|grant| keys.record(grant.key).is_some())?;
    let found = handed(state, &channel_key::community_grant_subject(bot), bot)?;
    (keys.heads().contains(&grant.key) || keys.newest().is_some_and(|newest| found.at >= newest.at)).then_some(found)
}

pub fn day_share_held(state: &ServerState, bot: UserId) -> Option<Handed> {
    let chain = state.day_chain();
    let newest = chain.newest()?;
    let grant = chain.grant_for(bot).filter(|grant| chain.epoch(grant.key).is_some())?;
    let found = handed(state, &crate::day_keys::grant_subject(bot), bot)?;
    (grant.key == newest.id || found.at >= newest.at).then_some(found)
}

fn taken_back(state: &ServerState, bot: UserId, found: Handed) -> bool {
    let server = &state.server;
    let before = |subject: String| state.action_time(&subject).is_some_and(|at| found.at < at);
    if before(scope_subject(bot)) {
        return true;
    }
    found.by.is_some_and(|by| !server.is_current_member(by) || (keeps_bot_keys(server, by) && before(day_chain::ready_subject(by))))
}

pub fn server_key_overheld(state: &ServerState) -> bool {
    limited_bots(&state.server).into_iter().any(|bot| server_key_held(state, bot).is_some_and(|found| taken_back(state, bot, found)))
}

pub fn day_share_overheld(state: &ServerState) -> bool {
    limited_bots(&state.server).into_iter().any(|bot| day_share_held(state, bot).is_some_and(|found| taken_back(state, bot, found)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    NotLimited,
    ByKeys { older_apps: usize },
    HoldsServerKey { given_by: Option<UserId> },
}

pub fn kept(state: &ServerState, bot: UserId) -> Kept {
    let server = &state.server;
    if !bot_scope::limited(server, bot) {
        return Kept::NotLimited;
    }
    match server_key_held(state, bot).or_else(|| day_share_held(state, bot)) {
        Some(found) => Kept::HoldsServerKey { given_by: found.by },
        None => Kept::ByKeys { older_apps: still_to_update(server).len() },
    }
}

fn day_range(first_held: u32, today: u32) -> (u32, u32) {
    (today.saturating_sub(BOT_DAYS_BACK).max(first_held), today.saturating_add(BOT_DAYS_AHEAD))
}

pub fn lane_keys(lanes: &impl LaneSecrets, epoch: &ChannelSecret, lane: Option<ChannelId>) -> LaneKeys {
    LaneKeys::plain(lanes.lane(epoch, lane))
}

pub fn day_lane_keys(lanes: &impl LaneSecrets, share: &DayShare, channel: ChannelId, today: u32) -> Option<LaneKeys> {
    let (first, last) = day_range(share.first_day(), today);
    let entries: Option<Vec<[u8; 32]>> = (first..=last).map(|day| share.step(day).map(|step| lanes.day_entry(&step, channel))).collect();
    Some(LaneKeys { stream: lanes.day_lane(share.addressing(), channel), first_day: first, entries: entries? })
}

fn day_grant_good(held: &BotKey, server: ServerId, channel: ChannelId, epoch: KeyId, share: &DayShare, lanes: &impl LaneSecrets, today: u32) -> bool {
    let Some((first, last)) = held.days else { return false };
    if held.key != epoch || first > today || last < today.saturating_add(BOT_DAYS_LOW) {
        return false;
    }
    let Some(step) = share.step(last) else { return false };
    let stream = lanes.day_lane(share.addressing(), channel);
    held.check == check_of(&stream, Some(&lanes.day_entry(&step, channel)), server, Some(channel), epoch, held.days)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owed {
    pub bot: UserId,
    pub lane: Option<ChannelId>,
    pub key: KeyId,
    pub keys: LaneKeys,
}

struct Held<'a> {
    epoch: Option<(KeyId, &'a ChannelSecret)>,
    days: Option<(&'a DayEpoch, &'a DayShare)>,
    today: u32,
}

impl<'a> Held<'a> {
    fn by(state: &'a ServerState, community: &'a Keyring, days: &'a DayKeyring, now_ms: i64) -> Self {
        let epoch = community.newest_in(state, KeyScope::Community);
        let days = if day_chain::is_on(&state.server) { days.newest(state) } else { None };
        let today = days.map_or(0, |(epoch, _)| day_chain::day_of(epoch.at, now_ms));
        Self { epoch, days, today }
    }

    fn all_for(&self, server: &Server, bot: UserId, lanes: &impl LaneSecrets) -> Vec<Owed> {
        let open = lanes_of(server, bot);
        let mut out = Vec::new();
        if let Some((key, secret)) = self.epoch {
            let every = std::iter::once(None).chain(open.iter().copied().map(Some));
            out.extend(every.map(|lane| Owed { bot, lane, key, keys: lane_keys(lanes, secret, lane) }));
        }
        if let Some((epoch, share)) = self.days {
            let dated = open.iter().filter_map(|channel| Some((*channel, day_lane_keys(lanes, share, *channel, self.today)?)));
            out.extend(dated.map(|(channel, keys)| Owed { bot, lane: Some(channel), key: epoch.id, keys }));
        }
        out
    }

    fn settled(&self, state: &ServerState, owed: &Owed, lanes: &impl LaneSecrets) -> bool {
        let dated = owed.keys.days().is_some();
        let Some(held) = state.bot_keys().get(owed.bot, owed.lane, dated) else { return false };
        match (owed.lane, self.days) {
            (Some(channel), Some((epoch, share))) if dated => day_grant_good(held, state.server.id, channel, epoch.id, share, lanes, self.today),
            _ => held.key == owed.key && held.carries(state.server.id, owed.lane, &owed.keys),
        }
    }
}

pub fn has_limited_bots(server: &Server) -> bool {
    !server.bot_scopes.is_empty() && !limited_bots(server).is_empty()
}

pub fn owed(state: &ServerState, me: UserId, community: &Keyring, days: &DayKeyring, lanes: &impl LaneSecrets, now_ms: i64) -> Vec<Owed> {
    let server = &state.server;
    if !server.is_current_member(me) || bot_scope::limited(server, me) || state.is_deleted() {
        return Vec::new();
    }
    let held = Held::by(state, community, days, now_ms);
    let mut out = Vec::new();
    for bot in limited_bots(server) {
        if state.identity_of(bot).is_none() {
            continue;
        }
        out.extend(held.all_for(server, bot, lanes).into_iter().filter(|owed| !held.settled(state, owed, lanes)));
        if out.len() >= MAX_BOT_KEY_EVENTS {
            break;
        }
    }
    out.truncate(MAX_BOT_KEY_EVENTS);
    out
}

pub fn keys_for_arrival(state: &ServerState, bot: UserId, community: &Keyring, days: &DayKeyring, lanes: &impl LaneSecrets, now_ms: i64) -> Vec<Owed> {
    if !bot_scope::limited(&state.server, bot) {
        return Vec::new();
    }
    Held::by(state, community, days, now_ms).all_for(&state.server, bot, lanes)
}

pub fn bot_key_events(state: &ServerState, me: UserId, community: &Keyring, days: &DayKeyring, lanes: &impl LaneSecrets, now_ms: i64) -> Vec<ServerEvent> {
    let server = state.server.id;
    owed(state, me, community, days, lanes, now_ms)
        .into_iter()
        .filter_map(|Owed { bot, lane, key, keys }| {
            let grant = BotKey::seal(server, bot, lane, &state.identity_of(bot)?, key, &keys)?;
            Some(ServerEvent::BotKeyGrant { server, bot, lane, grant })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::SignedEvent;
    use crate::bot_scope::BotScope;
    use crate::channel_key::{community_key_task, KeyTask};
    use crate::day_keys::{day_key_task, DayTask};
    use crate::server::{Channel, ChannelKind};
    use crate::store::StoreError;
    use crate::test_support::{fixture, identity_for, join, keyed_profile};

    struct Lanes;

    impl LaneSecrets for Lanes {
        fn lane(&self, epoch: &ChannelSecret, lane: Option<ChannelId>) -> [u8; 32] {
            day_chain::derive(epoch.bytes(), &[b"lane", &encode(&lane)])
        }

        fn day_lane(&self, addressing: &ChannelSecret, channel: ChannelId) -> [u8; 32] {
            day_chain::derive(addressing.bytes(), &[b"day-lane", &encode(&channel)])
        }

        fn day_entry(&self, step: &DayStep, channel: ChannelId) -> [u8; 32] {
            step.entry_key("day-lane", &encode(&channel))
        }
    }

    struct Clock(i64);

    impl Clock {
        fn start() -> Self {
            Self(chrono::Utc::now().timestamp_millis() - 3_600_000)
        }

        fn tick(&mut self) -> i64 {
            self.0 += 1_000;
            self.0
        }
    }

    fn act(state: &mut ServerState, by: UserId, at: i64, event: ServerEvent) -> Result<bool, StoreError> {
        let at = state.signing_time(&event, at);
        state.apply_signed(&SignedEvent::sign(state.server.id, by, at, event, &identity_for(by)))
    }

    fn ring(state: &ServerState, user: UserId) -> Keyring {
        Keyring::unlock_community(state, user, &identity_for(user))
    }

    fn days(state: &ServerState, user: UserId) -> DayKeyring {
        DayKeyring::unlock(state, user, &identity_for(user))
    }

    fn tend(state: &mut ServerState, me: UserId, clock: &mut Clock) -> usize {
        let mut rotations = 0;
        for _ in 0..8 {
            let mut held = ring(state, me);
            let Some(task) = community_key_task(state, me, &held) else { break };
            rotations += usize::from(matches!(task, KeyTask::Rotate { .. }));
            let at = clock.tick();
            for event in held.task_events(state, KeyScope::Community, task, at) {
                act(state, me, at, event).unwrap();
            }
        }
        for _ in 0..8 {
            let mut held = days(state, me);
            let now = clock.tick();
            let Some(task) = day_key_task(state, me, &held, now) else { break };
            rotations += usize::from(matches!(task, DayTask::Rotate { .. }));
            for event in held.task_events(state, task, now) {
                act(state, me, now, event).unwrap();
            }
        }
        let now = clock.tick();
        for event in bot_key_events(state, me, &ring(state, me), &days(state, me), &Lanes, now) {
            act(state, me, now, event).unwrap();
        }
        rotations
    }

    fn channel(state: &mut ServerState, name: &str) -> ChannelId {
        let channel = Channel::new(name, ChannelKind::Text, 5);
        let id = channel.id;
        state.apply(ServerEvent::ChannelCreate { server: state.server.id, channel }).unwrap();
        id
    }

    fn limit(state: &mut ServerState, owner: UserId, bot: UserId, channels: &[ChannelId], clock: &mut Clock) {
        let scope = Some(BotScope { channels: channels.to_vec(), role: None });
        act(state, owner, clock.tick(), ServerEvent::BotScopeSet { server: state.server.id, bot, scope }).unwrap();
    }

    fn add_bot(state: &mut ServerState, owner: UserId, channels: &[ChannelId], clock: &mut Clock) -> UserId {
        let profile = keyed_profile("orbit");
        let bot = profile.id;
        if !channels.is_empty() {
            limit(state, owner, bot, channels, clock);
        }
        let server = state.server.id;
        act(state, bot, clock.tick(), ServerEvent::MemberJoin { server, profile }).unwrap();
        act(state, bot, clock.tick(), ServerEvent::BotSet { server, user: bot, bot: true }).unwrap();
        bot
    }

    fn updated(state: &mut ServerState, user: UserId, clock: &mut Clock) {
        let event = day_chain::ready_event(&state.server, user).unwrap();
        act(state, user, clock.tick(), event).unwrap();
    }

    fn opened(state: &ServerState, bot: UserId, lane: Option<ChannelId>, days: bool) -> Option<LaneKeys> {
        state.bot_keys().get(bot, lane, days)?.open(state.server.id, bot, lane, &identity_for(bot))
    }

    fn newest_secret(state: &ServerState, user: UserId) -> (KeyId, ChannelSecret) {
        let held = ring(state, user);
        let (id, secret) = held.newest_in(state, KeyScope::Community).unwrap();
        (id, secret.clone())
    }

    #[test]
    fn a_limited_bot_gets_the_keys_of_its_channels_and_never_the_server_key() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let other = channel(&mut state, "other");
        let member = join(&mut state, "member");
        updated(&mut state, owner, &mut clock);
        let bot = add_bot(&mut state, owner, &[general], &mut clock);
        tend(&mut state, owner, &mut clock);

        assert!(state.community_keys().grant_for(member).is_some());
        assert!(state.community_keys().grant_for(bot).is_none(), "the server key is not handed to a limited bot");
        assert!(ring(&state, bot).newest_in(&state, KeyScope::Community).is_none());
        let (key, secret) = newest_secret(&state, owner);
        for lane in [None, Some(general)] {
            let held = state.bot_keys().get(bot, lane, false).unwrap();
            assert_eq!(held.key, key);
            assert_eq!(opened(&state, bot, lane, false).unwrap().stream, Lanes.lane(&secret, lane));
            assert_eq!(held.open(state.server.id, bot, lane, &identity_for(member)), None, "only the bot opens it");
        }
        assert!(state.bot_keys().get(bot, Some(other), false).is_none(), "nothing for a channel outside its limit");
        assert_eq!(state.bot_keys().of(bot).count(), 2);
        assert_eq!(kept(&state, bot), Kept::ByKeys { older_apps: 1 });
        assert_eq!(kept(&state, member), Kept::NotLimited);
        assert!(bot_key_events(&state, owner, &ring(&state, owner), &days(&state, owner), &Lanes, clock.tick()).is_empty(), "nothing to hand out twice");
        assert!(bot_key_events(&state, bot, &ring(&state, owner), &days(&state, owner), &Lanes, clock.tick()).is_empty(), "a limited bot hands out nothing");
    }

    #[test]
    fn a_grant_opens_only_for_its_bot_lane_and_contents() {
        let server = ServerId::new();
        let (bot, other) = (UserId::new(), UserId::new());
        let lane = Some(ChannelId::new());
        let key = KeyId::random();
        let given = LaneKeys { stream: [3; 32], first_day: 4, entries: vec![[5; 32], [6; 32]] };
        let grant = BotKey::seal(server, bot, lane, &identity_for(bot).public(), key, &given).unwrap();
        assert_eq!(grant.days, Some((4, 5)));
        assert!(grant.well_formed(lane) && !grant.well_formed(None), "the server lane has no days");
        let back = grant.open(server, bot, lane, &identity_for(bot)).unwrap();
        assert_eq!(back, given);
        assert_eq!((back.entry(4), back.entry(5), back.entry(6), back.entry(3)), (Some(&[5; 32]), Some(&[6; 32]), None, None));
        assert_eq!(grant.open(server, other, lane, &identity_for(bot)), None);
        assert_eq!(grant.open(server, bot, None, &identity_for(bot)), None);
        assert_eq!(grant.open(ServerId::new(), bot, lane, &identity_for(bot)), None);
        assert_eq!(BotKey { check: [0; 8], ..grant.clone() }.open(server, bot, lane, &identity_for(bot)), None);
        assert_eq!(BotKey { days: Some((5, 6)), ..grant.clone() }.open(server, bot, lane, &identity_for(bot)), None);
        assert!(grant.carries(server, lane, &given));
        assert!(!grant.carries(server, lane, &LaneKeys { stream: [9; 32], ..given.clone() }));
        assert!(!format!("{given:?}").contains('5'), "keys are never printed");
        let long = LaneKeys { stream: [1; 32], first_day: 0, entries: vec![[2; 32]; MAX_BOT_DAYS as usize + 1] };
        assert!(BotKey::seal(server, bot, lane, &identity_for(bot).public(), key, &long).is_none());
        let signed = SignedEvent::sign(server, other, 1, ServerEvent::BotKeyGrant { server, bot, lane, grant: BotKey::seal(server, bot, lane, &identity_for(bot).public(), key, &LaneKeys { entries: vec![[2; 32]; MAX_BOT_DAYS as usize], ..long }).unwrap() }, &identity_for(other));
        assert!(postcard::to_stdvec(&signed).unwrap().len() < 1_200, "the largest grant fits one frame with room to spare");
    }

    #[test]
    fn grants_are_refused_for_anyone_who_may_not_hold_them() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let other = channel(&mut state, "other");
        let locked = channel(&mut state, "locked");
        let voice = Channel::new("lounge", ChannelKind::Voice, 9);
        let lounge = voice.id;
        let server = state.server.id;
        state.apply(ServerEvent::ChannelCreate { server, channel: voice }).unwrap();
        let member = join(&mut state, "member");
        let bot = add_bot(&mut state, owner, &[general, locked, lounge], &mut clock);
        state.server.channel_mut(locked).unwrap().view_roles = vec![crate::ids::RoleId::new()];
        tend(&mut state, owner, &mut clock);
        let (key, _) = newest_secret(&state, owner);
        let to = |user: UserId, lane: Option<ChannelId>, key: KeyId, given: &LaneKeys| ServerEvent::BotKeyGrant { server, bot: user, lane, grant: BotKey::seal(server, user, lane, &identity_for(user).public(), key, given).unwrap() };
        let plain = LaneKeys::plain([1; 32]);
        let dated = LaneKeys { stream: [1; 32], first_day: 0, entries: vec![[2; 32]] };

        assert_eq!(state.apply(to(member, None, key, &plain)), Ok(false), "people are not handed lane keys");
        assert_eq!(state.apply(to(UserId::new(), None, key, &plain)), Ok(false));
        assert_eq!(state.apply(to(bot, Some(other), key, &plain)), Ok(false), "outside its limit");
        assert_eq!(state.apply(to(bot, Some(locked), key, &plain)), Ok(false), "private channels keep their own keys");
        assert_eq!(state.apply(to(bot, Some(lounge), key, &plain)), Ok(false), "a voice channel has no message lane");
        assert_eq!(state.apply(to(bot, Some(ChannelId::new()), key, &plain)), Err(StoreError::UnknownChannel));
        assert_eq!(state.apply(to(bot, Some(general), KeyId::random(), &plain)), Ok(false), "a key nobody made");
        assert_eq!(state.apply(to(bot, Some(general), key, &dated)), Ok(false), "daily keys are off, so there is no day to name");
        let mut cut = to(bot, Some(general), key, &plain);
        if let ServerEvent::BotKeyGrant { grant, .. } = &mut cut {
            grant.sealed.pop();
        }
        assert_eq!(state.apply(cut), Ok(false));
        assert_eq!(state.bot_keys().of(bot).count(), 2);
        assert_eq!(state.apply(to(bot, Some(general), key, &plain)), Ok(true), "a member may replace a grant");

        let by_the_bot = to(bot, Some(general), key, &plain);
        assert_eq!(act(&mut state, bot, clock.tick(), by_the_bot), Err(StoreError::NotAllowed), "a limited bot hands out nothing");
        let stranger = keyed_profile("stranger");
        state.profiles.insert(stranger.id, stranger.clone());
        assert_eq!(act(&mut state, stranger.id, clock.tick(), to(bot, None, key, &plain)), Err(StoreError::NotAllowed));
        assert_eq!(subject(bot, None, false), format!("bot.key:{bot}:state:lane"));
        assert_ne!(subject(bot, Some(general), false), subject(bot, Some(general), true));
        assert!(crate::action::snapshot_omits(&subject(bot, None, false)));
    }

    #[test]
    fn narrowing_the_limit_changes_the_keys() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let other = channel(&mut state, "other");
        updated(&mut state, owner, &mut clock);
        let bot = add_bot(&mut state, owner, &[general, other], &mut clock);
        assert_eq!(tend(&mut state, owner, &mut clock), 1, "the first key");
        let (before, _) = newest_secret(&state, owner);
        assert!(opened(&state, bot, Some(other), false).is_some());
        assert_eq!(tend(&mut state, owner, &mut clock), 0);

        limit(&mut state, owner, bot, &[general], &mut clock);
        assert!(lane_keys_exposed(&state));
        assert_eq!(tend(&mut state, owner, &mut clock), 1, "the bot held a key for a channel it no longer has");
        let (after, secret) = newest_secret(&state, owner);
        assert_ne!(before, after);
        assert!(state.bot_keys().get(bot, Some(other), false).is_none(), "the spent grant is dropped");
        assert_eq!(opened(&state, bot, Some(general), false).unwrap().stream, Lanes.lane(&secret, Some(general)));
        assert_eq!(state.bot_keys().get(bot, None, false).unwrap().key, after);
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "once is enough");

        limit(&mut state, owner, bot, &[general, other], &mut clock);
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "widening needs no new key");
        assert!(opened(&state, bot, Some(other), false).is_some());
    }

    #[test]
    fn a_limit_changed_before_the_bots_keys_were_written_down_changes_the_keys() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let other = channel(&mut state, "other");
        updated(&mut state, owner, &mut clock);
        assert_eq!(tend(&mut state, owner, &mut clock), 1, "the first key");
        let (first, _) = newest_secret(&state, owner);

        let bot = add_bot(&mut state, owner, &[general, other], &mut clock);
        assert_eq!(state.bot_keys().of(bot).count(), 0, "its keys came with its invite and no member has written them down");
        limit(&mut state, owner, bot, &[general], &mut clock);
        assert!(!lane_keys_exposed(&state));
        assert_eq!(tend(&mut state, owner, &mut clock), 1, "the invite may have held the other channel's key");
        let (second, _) = newest_secret(&state, owner);
        assert_ne!(first, second);
        assert!(opened(&state, bot, Some(general), false).is_some() && state.bot_keys().get(bot, Some(other), false).is_none());
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "once is enough");

        let ahead = clock.0 + 600_000;
        let server = state.server.id;
        let scope = Some(BotScope { channels: vec![general, other], role: None });
        act(&mut state, owner, ahead, ServerEvent::BotScopeSet { server, bot, scope }).unwrap();
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "a change made after the keys were written down is judged by those keys");

        let late = add_bot(&mut state, owner, &[general], &mut clock);
        let scope = Some(BotScope { channels: vec![other], role: None });
        act(&mut state, owner, ahead, ServerEvent::BotScopeSet { server, bot: late, scope }).unwrap();
        assert_eq!(tend(&mut state, owner, &mut clock), 1);
        assert!(state.community_keys().newest().unwrap().at > ahead, "the new key is dated after the change, whatever the clocks say");
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "a clock that runs ahead does not make key after key");

        add_bot(&mut state, owner, &[general], &mut clock);
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "a limit set before the bot arrives needs no new key");
    }

    #[test]
    fn a_removed_bot_loses_its_keys() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let bot = add_bot(&mut state, owner, &[general], &mut clock);
        tend(&mut state, owner, &mut clock);
        let (before, _) = newest_secret(&state, owner);
        let server = state.server.id;
        act(&mut state, owner, clock.tick(), ServerEvent::MemberLeave { server, user: bot }).unwrap();
        assert!(lane_keys_exposed(&state));
        assert_eq!(tend(&mut state, owner, &mut clock), 1);
        assert_ne!(newest_secret(&state, owner).0, before);
        assert_eq!(state.bot_keys().of(bot).count(), 0);
        assert_eq!(tend(&mut state, owner, &mut clock), 0);
    }

    fn hand_server_key(state: &mut ServerState, by: UserId, bot: UserId, clock: &mut Clock) {
        let held = ring(state, by);
        let (key, _) = newest_secret(state, by);
        let at = clock.tick();
        for event in held.grant_events(state, KeyScope::Community, key, &[bot]) {
            act(state, by, at, event).unwrap();
        }
    }

    #[test]
    fn a_key_handed_over_by_an_older_app_is_taken_back_once_that_member_updates() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let member = join(&mut state, "member");
        updated(&mut state, owner, &mut clock);
        let bot = add_bot(&mut state, owner, &[general], &mut clock);
        tend(&mut state, owner, &mut clock);
        assert_eq!(still_to_update(&state.server), vec![member]);
        assert_eq!(kept(&state, bot), Kept::ByKeys { older_apps: 1 });

        hand_server_key(&mut state, member, bot, &mut clock);
        assert!(ring(&state, bot).newest_in(&state, KeyScope::Community).is_some());
        assert_eq!(kept(&state, bot), Kept::HoldsServerKey { given_by: Some(member) });
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "changing the key now would only have the older app hand it over again");

        updated(&mut state, member, &mut clock);
        assert!(server_key_overheld(&state));
        assert_eq!(tend(&mut state, owner, &mut clock), 1);
        assert!(ring(&state, bot).newest_in(&state, KeyScope::Community).is_none());
        assert_eq!(kept(&state, bot), Kept::ByKeys { older_apps: 0 });
        assert!(opened(&state, bot, Some(general), false).is_some());

        hand_server_key(&mut state, member, bot, &mut clock);
        assert_eq!(kept(&state, bot), Kept::HoldsServerKey { given_by: Some(member) });
        assert_eq!(tend(&mut state, owner, &mut clock), 0, "an older device of an updated member does not start a loop");

        let server = state.server.id;
        act(&mut state, member, clock.tick(), ServerEvent::MemberLeave { server, user: member }).unwrap();
        assert_eq!(tend(&mut state, owner, &mut clock), 1, "whoever handed it over has left");
        assert_eq!(kept(&state, bot), Kept::ByKeys { older_apps: 0 });
    }

    #[test]
    fn limiting_a_bot_that_holds_the_server_key_changes_the_key() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        updated(&mut state, owner, &mut clock);
        let bot = add_bot(&mut state, owner, &[], &mut clock);
        tend(&mut state, owner, &mut clock);
        assert!(ring(&state, bot).newest_in(&state, KeyScope::Community).is_some(), "a bot with no limit is a member like any other");
        assert_eq!(state.bot_keys().entries.len(), 0);

        limit(&mut state, owner, bot, &[general], &mut clock);
        assert_eq!(kept(&state, bot), Kept::HoldsServerKey { given_by: Some(owner) });
        assert_eq!(tend(&mut state, owner, &mut clock), 1);
        assert!(ring(&state, bot).newest_in(&state, KeyScope::Community).is_none());
        assert_eq!(kept(&state, bot), Kept::ByKeys { older_apps: 0 });
        assert!(opened(&state, bot, None, false).is_some());

        let server = state.server.id;
        act(&mut state, owner, clock.tick(), ServerEvent::BotScopeSet { server, bot, scope: None }).unwrap();
        assert_eq!(tend(&mut state, owner, &mut clock), 0);
        assert!(ring(&state, bot).newest_in(&state, KeyScope::Community).is_some(), "lifting the limit hands the server key back");
        assert_eq!(kept(&state, bot), Kept::NotLimited);
    }

    #[test]
    fn a_bot_asking_for_the_server_key_changes_nothing() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        updated(&mut state, owner, &mut clock);
        let bot = add_bot(&mut state, owner, &[general], &mut clock);
        tend(&mut state, owner, &mut clock);
        let mut empty = Keyring::default();
        let at = clock.tick();
        for event in empty.task_events(&state, KeyScope::Community, KeyTask::Release { me: bot }, at) {
            act(&mut state, bot, at, event).unwrap();
        }
        assert_eq!(tend(&mut state, owner, &mut clock), 0);
        assert!(state.community_keys().grant_for(bot).is_some_and(|grant| state.community_keys().record(grant.key).is_none()), "its ask stays unanswered");
        assert_eq!(kept(&state, bot), Kept::ByKeys { older_apps: 0 });
    }

    #[test]
    fn daily_keys_reach_a_limited_bot_one_channel_and_a_few_days_at_a_time() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let other = channel(&mut state, "other");
        updated(&mut state, owner, &mut clock);
        let server = state.server.id;
        let since = clock.tick();
        act(&mut state, owner, since, ServerEvent::DayKeysSet { server, on: true, since, history_days: 30 }).unwrap();
        let bot = add_bot(&mut state, owner, &[general], &mut clock);
        tend(&mut state, owner, &mut clock);

        assert!(state.day_chain().grant_for(bot).is_none(), "the day share opens every channel, so the bot is not handed it");
        assert!(!days(&state, bot).holds(state.day_chain().newest().unwrap().id));
        let owners = days(&state, owner);
        let (epoch, share) = owners.newest(&state).map(|(epoch, share)| (epoch.clone(), share.clone())).unwrap();
        let held = state.bot_keys().get(bot, Some(general), true).unwrap().clone();
        assert_eq!((held.key, held.days), (epoch.id, Some((0, BOT_DAYS_AHEAD))));
        let keys = opened(&state, bot, Some(general), true).unwrap();
        assert_eq!(keys.stream, Lanes.day_lane(share.addressing(), general));
        for day in [0, 3, BOT_DAYS_AHEAD] {
            assert_eq!(keys.entry(day), Some(&Lanes.day_entry(&share.step(day).unwrap(), general)));
        }
        assert_eq!(keys.entry(BOT_DAYS_AHEAD + 1), None, "later days come with a later grant");
        assert_ne!(keys.entry(0), Some(&Lanes.day_entry(&share.step(0).unwrap(), other)));
        assert!(state.bot_keys().get(bot, Some(other), true).is_none() && state.bot_keys().get(bot, None, true).is_none());
        assert!(opened(&state, bot, Some(general), false).is_some(), "the lane from before daily keys stays readable");

        let began = epoch.at;
        let later = |days_on: i64| began + days_on * day_chain::DAY_MS + 1;
        let again = |state: &ServerState, now: i64| bot_key_events(state, owner, &ring(state, owner), &days(state, owner), &Lanes, now);
        assert!(again(&state, later(i64::from(BOT_DAYS_AHEAD - BOT_DAYS_LOW))).is_empty(), "enough days are left");
        let renewed = again(&state, later(i64::from(BOT_DAYS_AHEAD - BOT_DAYS_LOW) + 1));
        assert_eq!(renewed.len(), 1);
        let today = BOT_DAYS_AHEAD - BOT_DAYS_LOW + 1;
        assert!(matches!(&renewed[0], ServerEvent::BotKeyGrant { lane, grant, .. } if *lane == Some(general) && grant.days == Some((today - BOT_DAYS_BACK, today + BOT_DAYS_AHEAD))));
        state.apply(renewed[0].clone()).unwrap();
        assert!(again(&state, later(i64::from(today))).is_empty());
        assert_eq!(state.bot_keys().of(bot).count(), 3);
    }

    #[test]
    fn narrowing_the_limit_changes_the_daily_keys_too() {
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let other = channel(&mut state, "other");
        updated(&mut state, owner, &mut clock);
        let server = state.server.id;
        let since = clock.tick();
        act(&mut state, owner, since, ServerEvent::DayKeysSet { server, on: true, since, history_days: 30 }).unwrap();
        let bot = add_bot(&mut state, owner, &[general, other], &mut clock);
        tend(&mut state, owner, &mut clock);
        let before = state.day_chain().newest().unwrap().id;
        assert!(opened(&state, bot, Some(other), true).is_some());

        limit(&mut state, owner, bot, &[general], &mut clock);
        assert!(day_keys_exposed(&state));
        assert_eq!(tend(&mut state, owner, &mut clock), 2, "the server key and the daily keys both change");
        let after = state.day_chain().newest().unwrap().id;
        assert_ne!(before, after);
        assert!(state.bot_keys().get(bot, Some(other), true).is_none());
        assert_eq!(state.bot_keys().get(bot, Some(general), true).unwrap().key, after);
        assert_eq!(tend(&mut state, owner, &mut clock), 0);
    }

    #[test]
    fn apps_say_once_that_they_keep_bot_keys() {
        let (mut state, _, owner) = fixture();
        let mut clock = Clock::start();
        let member = join(&mut state, "member");
        let server = state.server.id;
        act(&mut state, member, clock.tick(), ServerEvent::DayKeysReady { server, user: member, level: day_chain::READS_DAY_KEYS }).unwrap();
        assert!(day_chain::reads_day_keys(&state.server, member) && !keeps_bot_keys(&state.server, member));
        assert_eq!(day_chain::ready_event(&state.server, member), Some(ServerEvent::DayKeysReady { server, user: member, level: KEEPS_BOT_KEYS }));
        updated(&mut state, member, &mut clock);
        updated(&mut state, owner, &mut clock);
        assert_eq!(day_chain::ready_event(&state.server, member), None);
        assert!(day_chain::waiting_on(&state.server).is_empty() && still_to_update(&state.server).is_empty());
    }

    #[test]
    fn bot_keys_travel_in_snapshots_and_older_layouts_skip_them() {
        use crate::store::{older_apps_read_event, Snapshot};
        let (mut state, general, owner) = fixture();
        let mut clock = Clock::start();
        let bot = add_bot(&mut state, owner, &[general], &mut clock);
        tend(&mut state, owner, &mut clock);
        let snapshot = state.snapshot();
        assert_eq!(snapshot.bot_keys.entries.len(), 2);
        assert!(snapshot.signed_actions.iter().all(|signed| older_apps_read_event(&signed.event)));
        let bytes = crate::wire_layout::encode(&snapshot).unwrap();
        let old: Snapshot = crate::wire_layout::read_as_first_layout(&bytes).unwrap();
        assert!(old.bot_keys.entries.is_empty());
        assert_eq!(old.community_keys, snapshot.community_keys);
        let back = ServerState::from_snapshot(crate::wire_layout::decode(&bytes).unwrap());
        assert_eq!(back.bot_keys(), state.bot_keys());
        assert_eq!(opened(&back, bot, Some(general), false), opened(&state, bot, Some(general), false));
        assert!(back.signer_of(&subject(bot, None, false)) == Some(owner));
        let from_disk = ServerState::from_snapshot(serde_json::from_str(&serde_json::to_string(&snapshot).unwrap()).unwrap());
        assert_eq!(from_disk.bot_keys(), state.bot_keys());
    }
}
