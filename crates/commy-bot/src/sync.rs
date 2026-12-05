use crate::{Bot, Replica};
use commy_core::channel_key::{KeyId, Keyring};
use commy_core::day_keys::{DayKeyring, DaySealer};
use commy_core::sync_host::chosen_socket;
use commy_core::{ServerEvent, ServerId, UserId};
use commy_net::bot_lanes::BotLanes;
use commy_net::community_streams::{self as streams, Lane, Want};
use commy_net::WirePayload;
use commy_sync::wire::WATCH_SINCE;
use commy_sync::{AppendError, ErrorCode, Pool, StreamId, StreamKeys, SyncClient, SyncEvent};
use data_encoding::HEXLOWER;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub const SYNC_ENV: &str = "COMMY_SYNC_URL";
pub const REFRESH_EVERY: Duration = Duration::from_secs(30);
pub const REFRESH_SOON: Duration = Duration::from_millis(800);
pub const DOZE_AFTER: Duration = Duration::from_secs(10 * 60);
pub const MAX_UNSENT: usize = 500;
pub const UNSENT_FOR_MS: i64 = 60 * 60 * 1000;
pub const MAX_PARKED: usize = 2_000;

pub fn socket_of(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(origin) = commy_core::sync_host::clean_sync_host(text) {
        return commy_core::sync_host::socket_url(&origin);
    }
    let local = text.strip_prefix("ws://").or_else(|| text.strip_prefix("wss://")).filter(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace));
    local.map(|_| text.to_string())
}

pub fn socket_from_env() -> Option<String> {
    let text = std::env::var(SYNC_ENV).ok().filter(|text| !text.trim().is_empty())?;
    let socket = socket_of(&text);
    if socket.is_none() {
        tracing::warn!("{SYNC_ENV} is not a sync address, so this bot only talks to members who are online");
    }
    socket
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub after: BTreeMap<String, u64>,
    #[serde(default)]
    pub told: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unsent {
    pub server: ServerId,
    pub payload: WirePayload,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    Entry { server: ServerId, payload: WirePayload, live: bool },
    Signal { server: ServerId, node: [u8; 32], payload: WirePayload },
    Copy { server: ServerId, snapshot: WirePayload },
    Linked { server: ServerId },
}

pub struct Inbox {
    pub events: mpsc::UnboundedReceiver<SyncEvent>,
    pub unsent: mpsc::UnboundedReceiver<Unsent>,
}

struct Write {
    held: Unsent,
    sends: Vec<(StreamId, SyncClient, Vec<u8>)>,
}

async fn write_in_order(mut writes: mpsc::UnboundedReceiver<Write>, failed: mpsc::UnboundedSender<Unsent>) {
    while let Some(Write { held, sends }) = writes.recv().await {
        let mut retry = false;
        for (stream, client, body) in sends {
            if let Err(e) = client.append(stream, body).await {
                tracing::debug!("could not add a change to the sync service: {e}");
                retry |= worth_retrying(&e);
            }
        }
        if retry && failed.send(held).is_err() {
            return;
        }
    }
}

struct Days {
    ring: DayKeyring,
    sealer: Option<DaySealer>,
    lanes: BotLanes,
    newest: Option<(KeyId, i64)>,
}

impl Days {
    fn open(&self, server: ServerId, lane: Lane, body: &[u8]) -> Option<Vec<u8>> {
        streams::open_day_entry(&self.ring, server, lane, body).or_else(|| self.lanes.open_day_entry(server, lane, body))
    }

    fn seal(&self, server: ServerId, lane: Lane, plain: &[u8], now_ms: i64) -> Option<Vec<u8>> {
        match &self.sealer {
            Some(sealer) => streams::seal_day_entry(sealer, server, lane, plain, now_ms),
            None => self.lanes.seal_day_entry(server, lane, self.newest?, plain, now_ms),
        }
    }
}

struct Plan {
    url: String,
    wants: Vec<Want>,
    awaiting: bool,
    days: Option<Days>,
}

struct Link {
    url: String,
    wants: HashMap<StreamId, Want>,
    caught_up: HashSet<StreamId>,
    woken: HashSet<StreamId>,
    dormant: HashSet<StreamId>,
    baseline: HashMap<StreamId, u64>,
    heard: HashMap<StreamId, Instant>,
    watchless: bool,
    awaiting: bool,
    looked_back: bool,
    snapshot: Option<WirePayload>,
    parked: VecDeque<WirePayload>,
    days: Option<Days>,
}

impl Link {
    fn at(url: &str) -> Self {
        Link {
            url: url.to_string(),
            wants: HashMap::new(),
            caught_up: HashSet::new(),
            woken: HashSet::new(),
            dormant: HashSet::new(),
            baseline: HashMap::new(),
            heard: HashMap::new(),
            watchless: false,
            awaiting: false,
            looked_back: false,
            snapshot: None,
            parked: VecDeque::new(),
            days: None,
        }
    }

    fn forget(&mut self, pool: &mut Pool, stream: StreamId) {
        pool.unfollow(stream);
        pool.unwatch(stream);
        self.wants.remove(&stream);
        self.caught_up.remove(&stream);
        self.woken.remove(&stream);
        self.dormant.remove(&stream);
        self.baseline.remove(&stream);
        self.heard.remove(&stream);
    }

    fn wake(&mut self, pool: &mut Pool, stream: StreamId, after: u64) -> bool {
        if !self.dormant.remove(&stream) {
            return false;
        }
        self.baseline.remove(&stream);
        let Some(want) = self.wants.get(&stream) else { return false };
        pool.unwatch(stream);
        self.heard.insert(stream, Instant::now());
        self.woken.insert(stream);
        pool.follow_together_tail_at(&self.url, vec![(want.keys.clone(), after)], Some(tail_of(want.lane)));
        true
    }

    fn park(&mut self, payload: WirePayload) {
        match (snapshot_time(&payload), self.snapshot.as_ref().and_then(snapshot_time)) {
            (Some(at), held) => {
                if held.is_none_or(|held| at > held) {
                    self.snapshot = Some(payload);
                }
            }
            (None, _) => {
                self.parked.push_back(payload);
                while self.parked.len() > MAX_PARKED {
                    self.parked.pop_front();
                }
            }
        }
    }

    fn writes_state(&self) -> bool {
        self.wants.iter().any(|(stream, want)| want.lane == Lane::State && want.writes && self.caught_up.contains(stream))
    }

    fn targets(&self, lane: Lane, every_state: bool) -> Vec<StreamId> {
        self.wants
            .iter()
            .filter(|(stream, want)| self.caught_up.contains(*stream) && if every_state { want.lane == Lane::State } else { want.lane == lane && want.writes })
            .map(|(stream, _)| *stream)
            .collect()
    }
}

fn tail_of(lane: Lane) -> u32 {
    match lane {
        Lane::State => streams::STATE_TAIL,
        Lane::Channel(_) => streams::FRESH_TAIL,
    }
}

fn snapshot_time(payload: &WirePayload) -> Option<i64> {
    match payload {
        WirePayload::SyncResponse { at, .. } => Some(*at),
        _ => None,
    }
}

fn changed(after: u64, baseline: &mut Option<u64>, head: u64) -> bool {
    if after > 0 {
        return head != after;
    }
    match *baseline {
        Some(first) => head != first,
        None => {
            *baseline = Some(head);
            false
        }
    }
}

fn worth_retrying(error: &AppendError) -> bool {
    match error {
        AppendError::NotFollowed | AppendError::Stopped => true,
        AppendError::Refused(code) => code.is_retryable() || *code == ErrorCode::PassNeeded,
        AppendError::Seal(_) => false,
    }
}

pub fn hold_unsent(unsent: &mut VecDeque<Unsent>, held: Unsent, now_ms: i64) -> Vec<Unsent> {
    let mut dropped = Vec::new();
    let (kept, old): (VecDeque<Unsent>, VecDeque<Unsent>) = std::mem::take(unsent).into_iter().partition(|waiting| now_ms - waiting.at < UNSENT_FOR_MS);
    dropped.extend(old);
    *unsent = kept.into_iter().filter(|waiting| !(waiting.server == held.server && waiting.payload == held.payload)).collect();
    match now_ms - held.at < UNSENT_FOR_MS {
        true => unsent.push_back(held),
        false => dropped.push(held),
    }
    while unsent.len() > MAX_UNSENT {
        dropped.extend(unsent.pop_front());
    }
    dropped
}

fn told_of(server: ServerId, payload: &WirePayload) -> Option<(String, String)> {
    let (event, _) = streams::event_of(payload)?;
    let (kind, bytes) = match event {
        ServerEvent::MemberJoin { profile, .. } => {
            let mut lasting = profile.clone();
            lasting.presence = Default::default();
            ("join", serde_json::to_vec(&lasting).ok()?)
        }
        ServerEvent::BotSet { bot, .. } => ("bot", vec![u8::from(*bot)]),
        ServerEvent::BotCommandsSet { commands, .. } => ("commands", serde_json::to_vec(commands).ok()?),
        _ => return None,
    };
    Some((told_key(server, kind), HEXLOWER.encode(&Sha256::digest(&bytes))))
}

fn told_key(server: ServerId, kind: &str) -> String {
    format!("{server}:{kind}")
}

fn plan_for(bot: &Bot, replica: &Replica, earlier: Option<&BotLanes>, home: Option<&str>, now_ms: i64) -> Option<Plan> {
    let me = bot.profile().id;
    let server = replica.server();
    let invited = replica.arrival.key.as_ref();
    let mut lanes = bot.lanes(server);
    let Some(state) = replica.state.as_ref() else {
        let start = invited.map(|(key, secret)| streams::bootstrap(server, *key, secret)).or_else(|| lanes.bootstrap())?;
        let url = chosen_socket(replica.arrival.sync_host.as_deref(), home)?;
        return Some(Plan { url, wants: vec![start], awaiting: true, days: None });
    };
    if let Some(earlier) = earlier {
        lanes.keep(earlier, state);
    }
    let url = chosen_socket(state.server.sync_host.as_deref(), home)?;
    let ring = bot.community_ring(server)?;
    let days = DayKeyring::unlock(state, me, bot.identity());
    let locked = |channel| Keyring::unlock(state, channel, me, bot.identity());
    let mut wants = streams::wanted_with_days(state, me, &ring, &days, locked, now_ms);
    wants.retain(|want| match want.lane {
        Lane::Channel(channel) => state.server.can_view(channel, me),
        Lane::State => true,
    });
    for want in lanes.wants(state, me) {
        if !wants.iter().any(|known| known.keys.id == want.keys.id) {
            wants.push(want);
        }
    }
    let stranded = !wants.iter().any(|want| want.lane == Lane::State) && state.server.is_current_member(me) && !state.is_deleted();
    if stranded {
        wants.extend(invited.map(|(key, secret)| streams::bootstrap(server, *key, secret)).or_else(|| lanes.bootstrap()));
    }
    let sealer = days.sealer(state);
    let newest = state.day_chain().newest().map(|epoch| (epoch.id, epoch.at));
    (!wants.is_empty()).then_some(Plan { url, wants, awaiting: false, days: Some(Days { ring: days, sealer, lanes, newest }) })
}

pub struct Syncer {
    home: Option<String>,
    me: UserId,
    node: [u8; 32],
    pool: Pool,
    links: BTreeMap<ServerId, Link>,
    saved: Saved,
    unsaved: bool,
    unsent: VecDeque<Unsent>,
    writes: mpsc::UnboundedSender<Write>,
    stale: Option<Instant>,
    refreshed: Option<Instant>,
    doze_after: Duration,
}

fn forget_told(saved: &mut Saved, server: ServerId) -> bool {
    let prefix = format!("{server}:");
    let before = saved.told.len();
    saved.told.retain(|key, _| !key.starts_with(&prefix));
    saved.told.len() != before
}

impl Syncer {
    pub fn new(home: Option<String>, me: UserId, node: [u8; 32], saved: Saved) -> (Self, Inbox) {
        let (events, heard) = mpsc::unbounded_channel();
        let (failed, unsent) = mpsc::unbounded_channel();
        let (writes, queued) = mpsc::unbounded_channel();
        tokio::spawn(write_in_order(queued, failed));
        let pool = Pool::with_events(home.as_deref().unwrap_or_default(), events);
        let syncer = Syncer { home, me, node, pool, links: BTreeMap::new(), saved, unsaved: false, unsent: VecDeque::new(), writes, stale: None, refreshed: None, doze_after: DOZE_AFTER };
        (syncer, Inbox { events: heard, unsent })
    }

    pub fn doze_after(mut self, quiet: Duration) -> Self {
        self.doze_after = quiet;
        self
    }

    pub fn dormant(&self, server: ServerId) -> usize {
        self.links.get(&server).map_or(0, |link| link.dormant.len())
    }

    pub fn linked(&self, server: ServerId) -> bool {
        self.links.get(&server).is_some_and(|link| !link.awaiting && link.writes_state())
    }

    pub fn follows(&self, server: ServerId) -> usize {
        self.links.get(&server).map_or(0, |link| link.wants.len())
    }

    pub fn waiting(&self) -> usize {
        self.unsent.len()
    }

    pub fn mark_stale(&mut self) {
        self.stale.get_or_insert_with(Instant::now);
    }

    pub fn due(&self) -> bool {
        self.stale.is_some_and(|since| since.elapsed() >= REFRESH_SOON) || self.refreshed.is_none_or(|at| at.elapsed() >= REFRESH_EVERY)
    }

    pub fn take_unsaved(&mut self) -> Option<Saved> {
        std::mem::take(&mut self.unsaved).then(|| self.saved.clone())
    }

    fn after(&self, stream: StreamId) -> u64 {
        self.saved.after.get(&stream.to_hex()).copied().unwrap_or(0)
    }

    fn advance(&mut self, stream: StreamId, seq: u64) {
        let held = self.saved.after.entry(stream.to_hex()).or_insert(0);
        if seq > *held {
            *held = seq;
            self.unsaved = true;
        }
    }

    fn route(&self, stream: StreamId) -> Option<(ServerId, Want)> {
        self.links.iter().find_map(|(server, link)| link.wants.get(&stream).map(|want| (*server, want.clone())))
    }

    fn drop_link(&mut self, server: ServerId) {
        let Some(mut link) = self.links.remove(&server) else { return };
        let streams: Vec<StreamId> = link.wants.keys().copied().collect();
        for stream in streams {
            link.forget(&mut self.pool, stream);
        }
    }

    fn forget_told(&mut self, server: ServerId) {
        self.unsaved |= forget_told(&mut self.saved, server);
    }

    pub fn refresh(&mut self, bot: &Bot, now_ms: i64) -> Vec<Heard> {
        self.stale = None;
        self.refreshed = Some(Instant::now());
        let mut heard = Vec::new();
        let plans: BTreeMap<ServerId, Plan> = bot
            .replicas()
            .filter_map(|replica| {
                let earlier = self.links.get(&replica.server()).and_then(|link| link.days.as_ref()).map(|days| &days.lanes);
                Some((replica.server(), plan_for(bot, replica, earlier, self.home.as_deref(), now_ms)?))
            })
            .collect();
        let gone: Vec<ServerId> = self.links.keys().filter(|server| !plans.contains_key(server)).copied().collect();
        for server in gone {
            self.drop_link(server);
            self.forget_told(server);
        }
        for (server, plan) in plans {
            if self.links.get(&server).is_some_and(|link| link.url != plan.url) {
                tracing::info!("{server} moved to another sync host");
                self.drop_link(server);
            }
            let fresh = !self.links.contains_key(&server);
            let link = self.links.entry(server).or_insert_with(|| Link::at(&plan.url));
            if link.awaiting && !plan.awaiting {
                link.snapshot = None;
                self.unsaved |= forget_told(&mut self.saved, server);
                heard.extend(link.parked.drain(..).map(|payload| Heard::Entry { server, payload, live: false }));
            }
            link.awaiting = plan.awaiting;
            link.days = plan.days;
            let keep: HashSet<StreamId> = plan.wants.iter().map(|want| want.keys.id).collect();
            let dropped: Vec<StreamId> = link.wants.keys().filter(|stream| !keep.contains(stream)).copied().collect();
            for stream in dropped {
                link.forget(&mut self.pool, stream);
            }
            let (mut lasting, mut texts): (Vec<(StreamKeys, u64)>, Vec<(StreamKeys, u64)>) = (Vec::new(), Vec::new());
            for want in plan.wants {
                let stream = want.keys.id;
                if let Some(held) = link.wants.get_mut(&stream) {
                    held.writes = want.writes;
                    continue;
                }
                let after = self.saved.after.get(&stream.to_hex()).copied().unwrap_or(0);
                match want.lane {
                    Lane::State => lasting.push((want.keys.clone(), after)),
                    Lane::Channel(_) => {
                        link.heard.insert(stream, Instant::now());
                        texts.push((want.keys.clone(), after));
                    }
                }
                link.wants.insert(stream, want);
            }
            if fresh {
                tracing::info!("following {} sync streams for {server}", lasting.len() + texts.len());
            }
            if !lasting.is_empty() {
                self.pool.follow_together_tail_at(&link.url, lasting, Some(streams::STATE_TAIL));
            }
            if !texts.is_empty() {
                self.pool.follow_together_tail_at(&link.url, texts, Some(streams::FRESH_TAIL));
            }
            if !link.awaiting && link.writes_state() && !self.saved.told.contains_key(&told_key(server, "join")) {
                heard.push(Heard::Linked { server });
            }
        }
        let wanted: HashSet<String> = self.links.values().flat_map(|link| link.wants.keys()).map(StreamId::to_hex).collect();
        let before = self.saved.after.len();
        self.saved.after.retain(|stream, _| wanted.contains(stream));
        self.unsaved |= self.saved.after.len() != before;
        self.send_unsent(now_ms);
        heard
    }

    pub fn settled(&mut self, server: ServerId) -> Vec<WirePayload> {
        self.forget_told(server);
        self.mark_stale();
        let Some(link) = self.links.get_mut(&server) else { return Vec::new() };
        link.awaiting = false;
        link.snapshot = None;
        link.parked.drain(..).collect()
    }

    pub fn on_event(&mut self, event: SyncEvent) -> Vec<Heard> {
        match event {
            SyncEvent::Entry { stream, seq, plain, .. } => self.on_entry(stream, seq, &plain),
            SyncEvent::Signal { stream, plain } => self.on_signal(stream, &plain),
            SyncEvent::CaughtUp { stream, seq } => self.on_caught_up(stream, seq),
            SyncEvent::Unreadable { stream, seq } => {
                self.advance(stream, seq);
                Vec::new()
            }
            SyncEvent::Head { stream, head } => {
                let after = self.after(stream);
                if let Some(link) = self.links.values_mut().find(|link| link.dormant.contains(&stream)) {
                    let mut baseline = link.baseline.get(&stream).copied();
                    let wake = changed(after, &mut baseline, head);
                    if let Some(first) = baseline {
                        link.baseline.insert(stream, first);
                    }
                    if wake {
                        link.wake(&mut self.pool, stream, after);
                    }
                }
                Vec::new()
            }
            SyncEvent::CannotWatch { streams } => {
                for stream in streams {
                    self.cannot_watch(stream);
                }
                Vec::new()
            }
            SyncEvent::Refused { stream, code } => {
                tracing::debug!("the sync service refused a server stream {stream}: {code:?}");
                if self.links.values().any(|link| link.dormant.contains(&stream)) {
                    self.pool.forget_watch(stream);
                    self.cannot_watch(stream);
                }
                Vec::new()
            }
            SyncEvent::Connected | SyncEvent::Disconnected { .. } => Vec::new(),
        }
    }

    fn cannot_watch(&mut self, stream: StreamId) {
        let after = self.after(stream);
        if let Some(link) = self.links.values_mut().find(|link| link.dormant.contains(&stream)) {
            link.watchless = true;
            link.wake(&mut self.pool, stream, after);
        }
    }

    fn on_entry(&mut self, stream: StreamId, seq: u64, plain: &[u8]) -> Vec<Heard> {
        let Some((server, want)) = self.route(stream) else { return Vec::new() };
        self.advance(stream, seq);
        let Some(link) = self.links.get_mut(&server) else { return Vec::new() };
        if matches!(want.lane, Lane::Channel(_)) {
            link.heard.insert(stream, Instant::now());
        }
        let live = link.caught_up.contains(&stream) || link.woken.contains(&stream);
        let opened = match want.days {
            true => link.days.as_ref().and_then(|days| days.open(server, want.lane, plain)),
            false => Some(plain.to_vec()),
        };
        let Some(payload) = opened.and_then(|plain| streams::decode_entry(&plain, want.lane)) else { return Vec::new() };
        if !link.awaiting {
            return vec![Heard::Entry { server, payload, live }];
        }
        link.park(payload);
        if !link.caught_up.contains(&stream) {
            return Vec::new();
        }
        link.snapshot.take().map(|snapshot| Heard::Copy { server, snapshot }).into_iter().collect()
    }

    fn on_signal(&mut self, stream: StreamId, plain: &[u8]) -> Vec<Heard> {
        let Some((server, want)) = self.route(stream) else { return Vec::new() };
        if self.links.get(&server).is_none_or(|link| link.awaiting) {
            return Vec::new();
        }
        match streams::decode_signal(plain, want.lane) {
            Some((node, payload)) if node != self.node => vec![Heard::Signal { server, node, payload }],
            _ => Vec::new(),
        }
    }

    fn on_caught_up(&mut self, stream: StreamId, seq: u64) -> Vec<Heard> {
        let Some((server, want)) = self.route(stream) else { return Vec::new() };
        self.advance(stream, seq);
        let Some(link) = self.links.get_mut(&server) else { return Vec::new() };
        link.woken.remove(&stream);
        let first = link.caught_up.insert(stream);
        if link.awaiting {
            if want.lane != Lane::State {
                return Vec::new();
            }
            if let Some(snapshot) = link.snapshot.take() {
                return vec![Heard::Copy { server, snapshot }];
            }
            if seq > 0 && !link.looked_back {
                link.looked_back = true;
                link.parked.clear();
                link.caught_up.remove(&stream);
                self.pool.unfollow(stream);
                self.pool.follow_together_tail_at(&link.url, vec![(want.keys.clone(), 0)], None);
                tracing::info!("no recent copy of {server} from its owner, so the bot reads its whole sync history once");
            } else if first {
                tracing::info!("{server} waits for its owner's copy on the sync service");
            }
            return Vec::new();
        }
        if !first {
            return Vec::new();
        }
        let linked = want.lane == Lane::State && want.writes;
        self.send_unsent(chrono::Utc::now().timestamp_millis());
        match linked {
            true => vec![Heard::Linked { server }],
            false => Vec::new(),
        }
    }

    pub fn doze(&mut self) {
        let now = Instant::now();
        let quiet_for = self.doze_after;
        for link in self.links.values_mut().filter(|link| !link.watchless && !link.awaiting) {
            if !self.pool.greeting_at(&link.url).is_some_and(|greeting| greeting.protocol >= WATCH_SINCE) {
                continue;
            }
            let busy: HashSet<Lane> = self.unsent.iter().filter_map(|held| streams::lane_of_payload(&held.payload)).collect();
            let quiet: Vec<StreamId> = link
                .wants
                .iter()
                .filter(|(stream, want)| matches!(want.lane, Lane::Channel(_)) && !busy.contains(&want.lane) && !link.dormant.contains(*stream) && link.caught_up.contains(*stream))
                .map(|(stream, _)| *stream)
                .filter(|stream| link.heard.get(stream).is_none_or(|at| now.duration_since(*at) >= quiet_for))
                .collect();
            let keys: Vec<StreamKeys> = quiet.iter().filter_map(|stream| Some(link.wants.get(stream)?.keys.clone())).collect();
            for stream in quiet {
                self.pool.unfollow(stream);
                link.heard.remove(&stream);
                link.caught_up.remove(&stream);
                link.dormant.insert(stream);
            }
            if !keys.is_empty() {
                self.pool.watch_at(&link.url, keys);
            }
        }
    }

    fn own(&self, payload: &WirePayload) -> bool {
        match payload {
            WirePayload::Signed(signed) => signed.action.by == self.me,
            WirePayload::Event(_) => true,
            _ => false,
        }
    }

    pub fn publish(&mut self, server: ServerId, payload: &WirePayload) {
        if !self.own(payload) || self.links.get(&server).is_none_or(|link| link.awaiting) {
            return;
        }
        if streams::lane_of_payload(payload).is_none() {
            self.signal(server, payload);
            return;
        }
        if let Some((key, digest)) = told_of(server, payload) {
            if self.saved.told.get(&key) == Some(&digest) {
                return;
            }
            self.saved.told.insert(key, digest);
            self.unsaved = true;
        }
        if streams::event_of(payload).is_some_and(|(event, _)| streams::changes_lanes(event)) {
            self.mark_stale();
        }
        self.send(Unsent { server, payload: payload.clone(), at: chrono::Utc::now().timestamp_millis() });
    }

    fn signal(&self, server: ServerId, payload: &WirePayload) {
        let Some((event, _)) = streams::event_of(payload) else { return };
        let lane = streams::signal_lane(event);
        let Some(plain) = streams::encode_signal(self.node, payload) else { return };
        let Some(link) = self.links.get(&server) else { return };
        for stream in link.targets(lane, false) {
            if let Some(client) = self.pool.client_for(stream) {
                client.signal(stream, plain.clone());
            }
        }
    }

    pub fn hold(&mut self, held: Unsent) {
        let now_ms = chrono::Utc::now().timestamp_millis();
        for dropped in hold_unsent(&mut self.unsent, held, now_ms) {
            tracing::warn!("a change for {} never reached the sync service", dropped.server);
            self.untell(&dropped);
        }
    }

    fn untell(&mut self, dropped: &Unsent) {
        if let Some((key, digest)) = told_of(dropped.server, &dropped.payload) {
            if self.saved.told.get(&key) == Some(&digest) {
                self.saved.told.remove(&key);
                self.unsaved = true;
            }
        }
    }

    fn send_unsent(&mut self, now_ms: i64) {
        let waiting: Vec<Unsent> = self.unsent.drain(..).collect();
        for held in waiting {
            match now_ms - held.at < UNSENT_FOR_MS {
                true => self.send(held),
                false => self.untell(&held),
            }
        }
    }

    fn send(&mut self, held: Unsent) {
        let Some(lane) = streams::lane_of_payload(&held.payload) else { return };
        let every_state = streams::event_of(&held.payload).is_none_or(|(event, _)| streams::is_key_event(event));
        let Some(plain) = streams::encode_entry(&held.payload) else { return };
        let server = held.server;
        let Some(link) = self.links.get_mut(&server) else {
            self.hold(held);
            return;
        };
        let targets = link.targets(lane, every_state);
        if targets.is_empty() && matches!(lane, Lane::Channel(_)) {
            let asleep: Vec<StreamId> = link.dormant.iter().filter(|stream| link.wants.get(stream).is_some_and(|want| want.lane == lane)).copied().collect();
            for stream in asleep {
                let after = self.saved.after.get(&stream.to_hex()).copied().unwrap_or(0);
                link.wake(&mut self.pool, stream, after);
            }
        }
        let now_ms = chrono::Utc::now().timestamp_millis();
        let mut sends = Vec::new();
        for stream in targets {
            let Some(want) = link.wants.get(&stream) else { continue };
            let body = match want.days {
                true => link.days.as_ref().and_then(|days| days.seal(server, want.lane, &plain, now_ms)),
                false => Some(plain.clone()),
            };
            if let Some((body, client)) = body.zip(self.pool.client_for(stream)) {
                sends.push((stream, client, body));
            }
        }
        if sends.is_empty() {
            self.hold(held);
            return;
        }
        let _ = self.writes.send(Write { held, sends });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::UserProfile;

    #[test]
    fn a_sync_address_is_a_public_host_or_a_plain_socket() {
        assert_eq!(socket_of("commy.chat").as_deref(), Some("wss://commy.chat/sync"));
        assert_eq!(socket_of(" https://sync.example.org/ ").as_deref(), Some("wss://sync.example.org/sync"));
        assert_eq!(socket_of("ws://127.0.0.1:3002/sync").as_deref(), Some("ws://127.0.0.1:3002/sync"));
        assert_eq!(socket_of("wss://sync:3002/sync").as_deref(), Some("wss://sync:3002/sync"));
        assert_eq!(socket_of("http://sync.example.org"), None);
        assert_eq!(socket_of("ws://"), None);
        assert_eq!(socket_of("ws://a b"), None);
    }

    #[test]
    fn a_dormant_stream_wakes_only_when_its_head_moves() {
        let mut baseline = None;
        assert!(!changed(7, &mut baseline, 7));
        assert!(changed(7, &mut baseline, 8));
        assert!(!changed(0, &mut baseline, 3), "the first head of a stream never read is where it stands");
        assert_eq!(baseline, Some(3));
        assert!(!changed(0, &mut baseline, 3));
        assert!(changed(0, &mut baseline, 4));
    }

    #[test]
    fn held_changes_age_out_and_never_pile_up() {
        let server = ServerId::new();
        let say = |n: usize| WirePayload::Event(ServerEvent::ServerRename { server, name: format!("n{n}") });
        let mut unsent = VecDeque::new();
        assert!(hold_unsent(&mut unsent, Unsent { server, payload: say(0), at: 0 }, 1).is_empty());
        assert!(hold_unsent(&mut unsent, Unsent { server, payload: say(0), at: 5 }, 6).is_empty());
        assert_eq!(unsent.len(), 1, "the same change is held once");
        let dropped = hold_unsent(&mut unsent, Unsent { server, payload: say(1), at: UNSENT_FOR_MS + 10 }, UNSENT_FOR_MS + 10);
        assert_eq!(dropped.len(), 1, "an old change is given up");
        assert_eq!(unsent.len(), 1);
        for n in 2..MAX_UNSENT + 10 {
            hold_unsent(&mut unsent, Unsent { server, payload: say(n), at: UNSENT_FOR_MS + 10 }, UNSENT_FOR_MS + 10);
        }
        assert_eq!(unsent.len(), MAX_UNSENT);
    }

    #[test]
    fn a_join_is_told_again_only_when_the_profile_changes() {
        let server = ServerId::new();
        let mut profile = UserProfile::new("Patches");
        let join = |profile: &UserProfile| WirePayload::Event(ServerEvent::MemberJoin { server, profile: profile.clone() });
        let (key, first) = told_of(server, &join(&profile)).unwrap();
        assert_eq!(key, told_key(server, "join"));
        profile.presence = commy_core::Presence::Online;
        assert_eq!(told_of(server, &join(&profile)).unwrap().1, first, "presence passes, so it is not news");
        profile.username = "Patches 2".into();
        assert_ne!(told_of(server, &join(&profile)).unwrap().1, first);
        assert_eq!(told_of(server, &WirePayload::Event(ServerEvent::ServerRename { server, name: "x".into() })), None);
    }
}
