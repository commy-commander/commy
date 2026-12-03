use crate::lock_or_recover::LockOrRecover;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::{IdentityKey, ServerId, UserId, UserProfile};
use commy_net::entry_list::EntryList;
use commy_net::sync_streams;
use commy_sync::{AppendError, StreamId, SyncEvent};
use commy_view::safety::{self, RelationPiece};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::community_sync::SharedKey;
use crate::entry_list;
use crate::read_state::ReadMark;
use crate::state::App;
use crate::sync_link::{self, Pool};

pub const FILE: &str = "sync-state.json";
const MAX_RECORD_BYTES: usize = 48 * 1024;
const MAX_MARKS_PER_RECORD: usize = 300;
const MAX_OUTBOX: usize = 400;
const MAX_PREF_KEY: usize = 200;
const MAX_PREFS_PER_CALL: usize = 500;
const FLUSH_DELAY: Duration = Duration::from_secs(2);
const SERVERS_DELAY: Duration = Duration::from_secs(1);

pub use commy_view::reads::PrefPiece;

pub use commy_view::saved::SavedOp;
pub fn forget() {
    *STATE.lock_or_recover() = None;
    *IN_FLIGHT.lock_or_recover() = None;
    *HOSTS_WRITTEN.lock_or_recover() = None;
    FLUSH_PENDING.store(false, Ordering::SeqCst);
    SERVERS_PENDING.store(false, Ordering::SeqCst);
}

#[cfg(test)]
use commy_view::saved::SavedMessage;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Record {
    Servers { list: EntryList },
    Read { marks: BTreeMap<String, ReadMark> },
    Saved { ops: Vec<SavedOp> },
    Prefs { set: BTreeMap<String, PrefPiece> },
    DmPartner {
        profile: UserProfile,
        at: i64,
        #[serde(default)]
        accepted: bool,
    },
    CommunityKey {
        server: ServerId,
        key: SharedKey,
        at: i64,
        #[serde(default)]
        owner: Option<(UserId, IdentityKey)>,
    },
    Relations { set: BTreeMap<UserId, RelationPiece> },
    SyncHost {
        server: ServerId,
        host: Option<String>,
        at: i64,
    },
    PlexLink {
        #[serde(default)]
        token: Option<String>,
        at: i64,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Queued {
    pub id: u64,
    pub record: Record,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncState {
    #[serde(default)]
    pub stream: String,
    #[serde(default)]
    pub after: u64,
    #[serde(default)]
    pub seeded: bool,
    #[serde(default)]
    pub servers: EntryList,
    #[serde(default)]
    pub prefs: BTreeMap<String, PrefPiece>,
    #[serde(default)]
    pub saved: BTreeMap<String, i64>,
    #[serde(default)]
    pub partners: BTreeMap<UserId, i64>,
    #[serde(default)]
    pub accepted_partners: std::collections::BTreeSet<UserId>,
    #[serde(default)]
    pub dm_cursors: BTreeMap<String, u64>,
    #[serde(default)]
    pub community: BTreeMap<ServerId, (SharedKey, i64)>,
    #[serde(default)]
    pub owners: BTreeMap<ServerId, (UserId, IdentityKey)>,
    #[serde(default)]
    pub sync_hosts: BTreeMap<ServerId, (Option<String>, i64)>,
    #[serde(default)]
    pub relations: BTreeMap<UserId, i64>,
    #[serde(default)]
    pub relations_seeded: bool,
    #[serde(default)]
    pub plex_at: i64,
    #[serde(default)]
    pub outbox: Vec<Queued>,
    #[serde(default)]
    pub next_id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Nothing,
    Servers,
    Read(BTreeMap<String, ReadMark>),
    Saved(Vec<SavedOp>),
    Prefs(BTreeMap<String, PrefPiece>),
    Partner(Box<UserProfile>, bool),
    CommunityKey(ServerId),
    Relations(BTreeMap<UserId, RelationPiece>),
    PlexLink(Option<String>, i64),
}

impl SyncState {
    pub fn start_stream(&mut self, stream: &str) {
        if self.stream != stream {
            *self = SyncState { stream: stream.to_string(), prefs: std::mem::take(&mut self.prefs), dm_cursors: std::mem::take(&mut self.dm_cursors), ..Default::default() };
        }
    }

    pub fn log_restarted(&mut self) {
        let kept = std::mem::take(self);
        *self = SyncState {
            stream: kept.stream,
            prefs: kept.prefs,
            dm_cursors: kept.dm_cursors,
            community: kept.community,
            owners: kept.owners,
            sync_hosts: kept.sync_hosts,
            outbox: kept.outbox,
            next_id: kept.next_id,
            ..Default::default()
        };
    }

    pub fn should_note(&self, partner: UserId, accepted: bool, now: i64) -> bool {
        self.partners.get(&partner).is_none_or(|at| now - at > PARTNER_RENOTE_MS)
            || (accepted && !self.accepted_partners.contains(&partner))
    }

    pub fn entry_at(&mut self, seq: u64) {
        if seq <= self.after {
            self.log_restarted();
        }
        self.after = seq;
    }

    pub fn caught_up_at(&mut self, seq: u64) -> bool {
        if seq < self.after {
            self.log_restarted();
        }
        self.after = seq;
        !std::mem::replace(&mut self.seeded, true)
    }

    pub fn fold(&mut self, record: Record) -> Change {
        match record {
            Record::Servers { mut list } => {
                list.identity = None;
                let next = EntryList::merge(&self.servers, &list);
                if next == self.servers {
                    return Change::Nothing;
                }
                self.servers = next;
                Change::Servers
            }
            Record::Read { marks } if !marks.is_empty() => Change::Read(marks),
            Record::Saved { ops } => {
                let taken: Vec<SavedOp> = ops
                    .into_iter()
                    .filter(|op| op.saved.as_ref().is_none_or(|s| s.entry.message == op.message))
                    .filter(|op| {
                        let newer = self.saved.get(&op.message).is_none_or(|at| op.at > *at);
                        if newer {
                            self.saved.insert(op.message.clone(), op.at);
                        }
                        newer
                    })
                    .collect();
                if taken.is_empty() { Change::Nothing } else { Change::Saved(taken) }
            }
            Record::Prefs { set } => {
                let taken: BTreeMap<String, PrefPiece> = set.into_iter().filter(|(key, piece)| piece.beats(self.prefs.get(key))).collect();
                for (key, piece) in &taken {
                    self.prefs.insert(key.clone(), piece.clone());
                }
                if taken.is_empty() { Change::Nothing } else { Change::Prefs(taken) }
            }
            Record::DmPartner { profile, at, accepted } if profile.identity.is_some() => {
                let newer = self.partners.get(&profile.id).is_none_or(|seen| at > *seen);
                let newly_accepted = accepted && !self.accepted_partners.contains(&profile.id);
                if !newer && !newly_accepted {
                    return Change::Nothing;
                }
                let seen = self.partners.entry(profile.id).or_insert(at);
                *seen = (*seen).max(at);
                if accepted {
                    self.accepted_partners.insert(profile.id);
                }
                let accepted = self.accepted_partners.contains(&profile.id);
                Change::Partner(Box::new(profile), accepted)
            }
            Record::CommunityKey { server, key, at, owner } => {
                let mut changed = false;
                if let Some(owner) = owner.filter(|owner| self.owners.get(&server) != Some(owner)) {
                    self.owners.insert(server, owner);
                    changed = true;
                }
                let known = self.community.get(&server);
                if known.is_none_or(|(_, seen)| at > *seen) {
                    changed |= known.is_none_or(|(held, _)| *held != key);
                    self.community.insert(server, (key, at));
                }
                if changed { Change::CommunityKey(server) } else { Change::Nothing }
            }
            Record::SyncHost { server, host, at } => {
                let host = host.filter(|h| commy_core::sync_host::is_sync_host(h));
                let known = self.sync_hosts.get(&server);
                if known.is_some_and(|(_, seen)| at <= *seen) {
                    return Change::Nothing;
                }
                let moved = known.map_or(host.is_some(), |(held, _)| *held != host);
                self.sync_hosts.insert(server, (host, at));
                if moved { Change::CommunityKey(server) } else { Change::Nothing }
            }
            Record::Relations { set } => {
                let mut taken = BTreeMap::new();
                for (user, mut piece) in set {
                    if self.relations.get(&user).is_some_and(|seen| piece.at <= *seen) {
                        continue;
                    }
                    self.relations.insert(user, piece.at);
                    piece.profile = piece.profile.filter(|p| p.id == user);
                    taken.insert(user, piece);
                }
                if taken.is_empty() { Change::Nothing } else { Change::Relations(taken) }
            }
            Record::PlexLink { token, at } if at > self.plex_at => {
                self.plex_at = at;
                Change::PlexLink(token.filter(|t| !t.is_empty()), at)
            }
            _ => Change::Nothing,
        }
    }

    pub fn enqueue(&mut self, record: Record, busy: Option<u64>) {
        if let (Record::Read { marks }, Some(last)) = (&record, self.outbox.last_mut()) {
            if let Record::Read { marks: queued } = &mut last.record {
                if Some(last.id) != busy && queued.len() + marks.len() <= MAX_MARKS_PER_RECORD {
                    queued.extend(marks.clone());
                    return;
                }
            }
        }
        self.next_id += 1;
        self.outbox.push(Queued { id: self.next_id, record });
        let excess = self.outbox.len().saturating_sub(MAX_OUTBOX);
        self.outbox.drain(..excess);
    }

    pub fn forget_queued(&mut self, id: u64) {
        self.outbox.retain(|q| q.id != id);
    }
}

fn record_bytes(record: &Record) -> usize {
    serde_json::to_vec(record).map_or(usize::MAX, |bytes| bytes.len())
}

fn is_empty(list: &EntryList) -> bool {
    list.profile.is_none() && list.servers.is_empty() && list.left.is_empty()
}

pub fn servers_delta(log: &EntryList, merged: &EntryList) -> Vec<Record> {
    let mut delta = EntryList::default();
    if merged.profile.is_some() && (log.profile.is_none() || merged.profile_at > log.profile_at) {
        delta.profile = merged.profile.clone();
        delta.profile_at = merged.profile_at;
    }
    for (id, entry) in &merged.servers {
        if log.servers.get(id) != Some(entry) {
            delta.servers.insert(*id, entry.clone());
        }
    }
    for (id, at) in &merged.left {
        if log.left.get(id).is_none_or(|known| at > known) {
            delta.left.insert(*id, *at);
        }
    }
    if is_empty(&delta) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut current = EntryList { profile: delta.profile.take(), profile_at: delta.profile_at, ..Default::default() };
    let over = |list: &EntryList| record_bytes(&Record::Servers { list: list.clone() }) > MAX_RECORD_BYTES;
    for (id, entry) in delta.servers {
        current.servers.insert(id, entry.clone());
        if over(&current) && current.servers.len() + current.left.len() > 1 {
            current.servers.remove(&id);
            out.push(std::mem::take(&mut current));
            current.servers.insert(id, entry);
        }
    }
    for (id, at) in delta.left {
        current.left.insert(id, at);
        if over(&current) && current.servers.len() + current.left.len() > 1 {
            current.left.remove(&id);
            out.push(std::mem::take(&mut current));
            current.left.insert(id, at);
        }
    }
    if !is_empty(&current) {
        out.push(current);
    }
    out.into_iter().map(|list| Record::Servers { list }).collect()
}

pub fn read_records(marks: BTreeMap<String, ReadMark>) -> Vec<Record> {
    let mut out = Vec::new();
    let mut current = BTreeMap::new();
    for (channel, mark) in marks {
        current.insert(channel, mark);
        if current.len() >= MAX_MARKS_PER_RECORD {
            out.push(Record::Read { marks: std::mem::take(&mut current) });
        }
    }
    if !current.is_empty() {
        out.push(Record::Read { marks: current });
    }
    out
}

pub fn saved_records(ops: Vec<SavedOp>) -> Vec<Record> {
    let mut out = Vec::new();
    let mut current: Vec<SavedOp> = Vec::new();
    for op in ops {
        current.push(op);
        if current.len() > 1 && record_bytes(&Record::Saved { ops: current.clone() }) > MAX_RECORD_BYTES {
            let last = current.pop().expect("just pushed");
            out.push(Record::Saved { ops: std::mem::take(&mut current) });
            current.push(last);
        }
    }
    if !current.is_empty() {
        out.push(Record::Saved { ops: current });
    }
    out
}

struct Live {
    url: String,
    dir: PathBuf,
    stream: StreamId,
    pool: Pool,
    caught_up: bool,
    task: tauri::async_runtime::JoinHandle<()>,
}

static HANDLE: OnceLock<AppHandle> = OnceLock::new();
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static STATE: Mutex<Option<(PathBuf, SyncState)>> = Mutex::new(None);
static IN_FLIGHT: Mutex<Option<u64>> = Mutex::new(None);
static FLUSH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static FLUSH_PENDING: AtomicBool = AtomicBool::new(false);
static SERVERS_PENDING: AtomicBool = AtomicBool::new(false);
static STARTING: AtomicUsize = AtomicUsize::new(0);

fn load(dir: &Path) -> SyncState {
    entry_list::read(&dir.join(FILE)).unwrap_or_default()
}

pub fn with_state<R>(app: &App, change: impl FnOnce(&mut SyncState) -> R) -> Option<R> {
    let dir = app.data_dir()?.clone();
    let mut guard = STATE.lock_or_recover();
    if guard.as_ref().is_none_or(|(loaded, _)| *loaded != dir) {
        *guard = Some((dir.clone(), load(&dir)));
    }
    guard.as_mut().map(|(_, state)| change(state))
}

fn persist(app: &App) {
    let guard = STATE.lock_or_recover();
    if let Some((dir, state)) = guard.as_ref() {
        if app.data_dir() == Some(dir) {
            entry_list::write(&dir.join(FILE), state);
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

struct Starting;

impl Starting {
    fn begin() -> Self {
        STARTING.fetch_add(1, Ordering::SeqCst);
        Starting
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        STARTING.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn is_starting() -> bool {
    STARTING.load(Ordering::SeqCst) > 0
}

pub fn ensure(handle: &AppHandle) {
    let _ = HANDLE.set(handle.clone());
    let handle = handle.clone();
    let starting = Starting::begin();
    crate::account_session::spawn(async move {
        start(&handle);
        drop(starting);
    });
}

pub fn stop() {
    if let Some(old) = LIVE.lock_or_recover().take() {
        old.task.abort();
    }
    crate::dm_sync::stop();
}

pub fn nudge() {
    if let Some(live) = LIVE.lock_or_recover().as_ref() {
        live.pool.nudge();
    }
}

fn start(handle: &AppHandle) {
    let app = handle.state::<App>();
    let (Some(url), Some(s)) = (sync_link::url(), entry_list::session(&app)) else {
        stop();
        return;
    };
    let Some(dir) = app.data_dir().cloned() else { return };
    let Some(key) = entry_list::load_key(&dir, &s.server, &s.account) else { return };
    let keys = sync_streams::account_stream(&key);
    let mut live = LIVE.lock_or_recover();
    if live.as_ref().is_some_and(|l| l.url == url && l.dir == dir && l.stream == keys.id) {
        return;
    }
    if let Some(old) = live.take() {
        old.task.abort();
    }
    let stream = keys.id;
    let Some(after) = with_state(&app, |state| {
        state.start_stream(&stream.to_hex());
        state.after
    }) else {
        return;
    };
    persist(&app);
    let (mut pool, events) = Pool::new(&url);
    pool.follow(keys, after);
    let task = crate::account_session::spawn(run(handle.clone(), events, stream));
    *live = Some(Live { url, dir, stream, pool, caught_up: false, task });
    drop(live);
    crate::dm_sync::ensure(handle);
}

async fn run(handle: AppHandle, mut events: tokio::sync::mpsc::UnboundedReceiver<SyncEvent>, stream: StreamId) {
    while let Some(event) = events.recv().await {
        let app = handle.state::<App>();
        match event {
            SyncEvent::Entry { stream: from, seq, plain, .. } if from == stream => {
                let record = serde_json::from_slice::<Record>(&plain).unwrap_or(Record::Unknown);
                let change = with_state(&app, |state| {
                    state.entry_at(seq);
                    state.fold(record)
                });
                if let Some(change) = change {
                    apply(&handle, change);
                }
                if caught_up() {
                    persist(&app);
                }
            }
            SyncEvent::Unreadable { stream: from, seq } if from == stream => {
                with_state(&app, |state| state.after = seq);
            }
            SyncEvent::CaughtUp { stream: from, seq } if from == stream => {
                let first = with_state(&app, |state| state.caught_up_at(seq)).unwrap_or(false);
                persist(&app);
                let was = LIVE.lock_or_recover().as_mut().map(|l| std::mem::replace(&mut l.caught_up, true));
                if first {
                    seed(&handle);
                }
                seed_relations(&app);
                crate::plex::share_link_if_newer(&handle);
                if first || was == Some(false) {
                    schedule_servers(&handle);
                    flush_soon();
                }
            }
            SyncEvent::Connected => flush_soon(),
            SyncEvent::Refused { stream: from, code } if from == stream => {
                tracing::warn!("the sync service refused the account log: {code:?}");
            }
            _ => {}
        }
    }
}

pub fn is_live(app: &App) -> bool {
    let dir = app.data_dir();
    LIVE.lock_or_recover().as_ref().is_some_and(|l| Some(&l.dir) == dir)
}

pub(crate) fn caught_up() -> bool {
    LIVE.lock_or_recover().as_ref().is_some_and(|l| l.caught_up)
}

fn apply(handle: &AppHandle, change: Change) {
    match change {
        Change::Nothing => {}
        Change::Servers => schedule_servers(handle),
        Change::Read(marks) => crate::read_state::absorb_remote(handle, marks),
        Change::Saved(ops) => crate::saved::apply_remote(handle, ops),
        Change::Prefs(set) => {
            let _ = handle.emit("sync-prefs-changed", set);
            crate::push_wake::register(handle);
        }
        Change::Partner(profile, accepted) => crate::dm_sync::adopt_partner(handle, *profile, accepted),
        Change::CommunityKey(server) => {
            crate::community_sync::adopt_owner(handle, server);
            crate::community_sync::refresh_soon(handle);
        }
        Change::Relations(set) => adopt_relations(handle, set),
        Change::PlexLink(token, at) => crate::plex::adopt_link(handle, token, at),
    }
}

fn adopt_relations(handle: &AppHandle, set: BTreeMap<UserId, RelationPiece>) {
    let app = handle.state::<App>();
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let set: Vec<(UserId, RelationPiece)> = set.into_iter().filter(|(user, _)| Some(*user) != me).collect();
    let remembered = {
        let mut dms = app.dms.lock_or_recover();
        let mut remembered = false;
        for (user, piece) in &set {
            if let Some(profile) = piece.profile.clone().filter(|_| !dms.contacts.contains_key(user)) {
                remembered |= dms.remember_contact(profile);
            }
        }
        remembered
    };
    if remembered {
        app.persist_dms();
    }
    let (changed, block_changed) = {
        let mut safety = app.safety.lock_or_recover();
        let (mut changed, mut block_changed) = (false, false);
        for (user, piece) in set {
            let was_blocked = safety.is_blocked(user);
            changed |= safety.set_relation(user, piece.relation, piece.note);
            block_changed |= was_blocked != safety.is_blocked(user);
        }
        (changed, block_changed)
    };
    if !changed {
        return;
    }
    app.persist_safety();
    let _ = handle.emit("friends-changed", serde_json::json!({}));
    if block_changed {
        let _ = handle.emit("safety-changed", ());
    }
}

fn relation_piece(app: &App, user: UserId, at: i64) -> RelationPiece {
    let (relation, note) = {
        let safety = app.safety.lock_or_recover();
        (safety.relation(user), safety.friend_notes.get(&user).cloned())
    };
    let profile = crate::dm_sync::partner_profile(app, user).map(|mut p| {
        p.activity = None;
        p.activity_cover = None;
        p.activity_since = None;
        p
    });
    RelationPiece { relation, at, note, profile }
}

pub fn relation_records(pieces: BTreeMap<UserId, RelationPiece>) -> Vec<Record> {
    let mut out = Vec::new();
    let mut current = BTreeMap::new();
    for (user, piece) in pieces {
        current.insert(user, piece);
        if current.len() > 1 && record_bytes(&Record::Relations { set: current.clone() }) > MAX_RECORD_BYTES {
            let last = current.pop_last().expect("just inserted");
            out.push(Record::Relations { set: std::mem::take(&mut current) });
            current.insert(last.0, last.1);
        }
    }
    if !current.is_empty() {
        out.push(Record::Relations { set: current });
    }
    out
}

pub fn prefs_records(set: BTreeMap<String, PrefPiece>) -> Vec<Record> {
    let mut out = Vec::new();
    let mut current = BTreeMap::new();
    for (key, piece) in set {
        current.insert(key, piece);
        if current.len() > 1 && record_bytes(&Record::Prefs { set: current.clone() }) > MAX_RECORD_BYTES {
            let last = current.pop_last().expect("just inserted");
            out.push(Record::Prefs { set: std::mem::take(&mut current) });
            current.insert(last.0, last.1);
        }
    }
    if !current.is_empty() {
        out.push(Record::Prefs { set: current });
    }
    out
}

fn seed_relations(app: &App) {
    if with_state(app, |state| state.relations_seeded).unwrap_or(true) {
        return;
    }
    let mine: Vec<UserId> = {
        let safety = app.safety.lock_or_recover();
        safety.friends.iter().chain(&safety.friend_out).chain(&safety.friend_in).chain(&safety.blocked).copied().collect()
    };
    let unsynced: Vec<UserId> =
        with_state(app, |state| mine.into_iter().filter(|user| !state.relations.contains_key(user)).collect()).unwrap_or_default();
    let now = now_ms();
    let records = relation_records(unsynced.into_iter().map(|user| (user, relation_piece(app, user, now))).collect());
    with_state(app, |state| {
        for record in records {
            state.fold(record.clone());
            state.enqueue(record, None);
        }
        state.relations_seeded = true;
    });
    persist(app);
    flush_soon();
}

pub fn relation_changed_at(app: &App, user: UserId) -> Option<i64> {
    with_state(app, |state| state.relations.get(&user).copied()).flatten()
}

pub fn note_relation(app: &App, user: UserId) {
    let at = safety::next_relation_time(relation_changed_at(app, user), now_ms());
    queue_relation(app, user, at);
}

pub fn note_relation_from_signal(app: &App, user: UserId, sent: chrono::DateTime<chrono::Utc>) {
    let at = safety::relation_time_of_signal(sent, now_ms());
    if relation_changed_at(app, user).is_some_and(|known| at <= known) {
        return;
    }
    queue_relation(app, user, at);
}

fn queue_relation(app: &App, user: UserId, at: i64) {
    queue(app, Record::Relations { set: BTreeMap::from([(user, relation_piece(app, user, at))]) });
}

fn seed(handle: &AppHandle) {
    let app = handle.state::<App>();
    let marks = crate::read_state::all_marks(&app);
    let saved = app.data_dir().map(|dir| crate::saved::load(dir).saved).unwrap_or_default();
    with_state(&app, |state| {
        for record in read_records(marks) {
            state.enqueue(record, None);
        }
        let ops: Vec<SavedOp> = saved
            .into_iter()
            .filter(|s| state.saved.get(&s.entry.message).is_none_or(|at| s.saved_at > *at))
            .map(|s| SavedOp { message: s.entry.message.clone(), at: s.saved_at, saved: Some(s) })
            .collect();
        for record in saved_records(ops) {
            state.fold(record.clone());
            state.enqueue(record, None);
        }
        for record in prefs_records(state.prefs.clone()) {
            state.enqueue(record, None);
        }
        let keys: Vec<Record> = state
            .community
            .iter()
            .map(|(server, (key, at))| Record::CommunityKey { server: *server, key: key.clone(), at: *at, owner: state.owners.get(server).copied() })
            .collect();
        for record in keys {
            state.enqueue(record, None);
        }
        let hosts: Vec<Record> = state.sync_hosts.iter().map(|(server, (host, at))| Record::SyncHost { server: *server, host: host.clone(), at: *at }).collect();
        for record in hosts {
            state.enqueue(record, None);
        }
    });
    persist(&app);
    crate::dm_sync::seed(handle);
}

pub fn servers(app: &App) -> Option<EntryList> {
    let dir = app.data_dir()?;
    let live = LIVE.lock_or_recover();
    let ready = live.as_ref().is_some_and(|l| l.caught_up && &l.dir == dir);
    drop(live);
    if !ready {
        return None;
    }
    with_state(app, |state| state.servers.clone())
}

pub fn publish_servers(app: &App, log: &EntryList, merged: &EntryList) {
    let records = servers_delta(log, merged);
    if records.is_empty() {
        return;
    }
    for record in records {
        queue(app, record);
    }
}

pub fn queue(app: &App, record: Record) {
    let offered = sync_link::url().is_some();
    let keeps_settings = matches!(record, Record::Prefs { .. });
    let busy = *IN_FLIGHT.lock_or_recover();
    let Some(enabled) = with_state(app, |state| {
        let enabled = offered || !state.stream.is_empty();
        if enabled || keeps_settings {
            state.fold(record.clone());
        }
        if enabled {
            state.enqueue(record, busy);
        }
        enabled
    }) else {
        return;
    };
    if enabled || keeps_settings {
        persist(app);
    }
    if enabled {
        flush_soon();
    }
}

pub fn note_partner(app: &App, mut profile: UserProfile, accepted: bool) {
    if profile.identity.is_none() {
        return;
    }
    let now = now_ms();
    let fresh = with_state(app, |state| state.should_note(profile.id, accepted, now)).unwrap_or(false);
    if !fresh {
        return;
    }
    profile.activity = None;
    profile.activity_cover = None;
    profile.activity_since = None;
    queue(app, Record::DmPartner { profile, at: now, accepted });
}

pub fn community_key(app: &App, server: ServerId) -> Option<(KeyId, ChannelSecret)> {
    with_state(app, |state| state.community.get(&server).and_then(|(key, _)| key.open())).flatten()
}

pub fn shared_community_key(app: &App, server: ServerId) -> Option<KeyId> {
    with_state(app, |state| state.community.get(&server).and_then(|(key, _)| key.open()).map(|(id, _)| id)).flatten()
}

pub fn shared_owner(app: &App, server: ServerId) -> Option<(UserId, IdentityKey)> {
    with_state(app, |state| state.owners.get(&server).copied()).flatten()
}

pub fn community_host(app: &App, server: ServerId) -> Option<String> {
    with_state(app, |state| state.sync_hosts.get(&server).and_then(|(host, _)| host.clone())).flatten()
}

pub fn host_to_record(recorded: Option<&(Option<String>, i64)>, mine: Option<&str>, last_written: Option<&Option<String>>) -> bool {
    let recorded_host = recorded.and_then(|(host, _)| host.as_deref());
    recorded_host != mine && last_written.is_none_or(|written| written.as_deref() != mine)
}

static HOSTS_WRITTEN: std::sync::Mutex<Option<BTreeMap<ServerId, Option<String>>>> = std::sync::Mutex::new(None);

pub fn record_sync_hosts(app: &App, hosts: Vec<(ServerId, Option<String>)>) {
    let due: Vec<(ServerId, Option<String>)> = {
        let mut written = HOSTS_WRITTEN.lock_or_recover();
        let written = written.get_or_insert_with(BTreeMap::new);
        let Some(due) = with_state(app, |state| {
            hosts.into_iter().filter(|(server, host)| host_to_record(state.sync_hosts.get(server), host.as_deref(), written.get(server))).collect::<Vec<_>>()
        }) else {
            return;
        };
        for (server, host) in &due {
            written.insert(*server, host.clone());
        }
        due
    };
    for (server, host) in due {
        queue(app, Record::SyncHost { server, host, at: now_ms() });
    }
}

pub fn share_community_key(app: &App, server: ServerId, key: KeyId, secret: &ChannelSecret, owner: Option<(UserId, IdentityKey)>) {
    queue(app, Record::CommunityKey { server, key: SharedKey::of(key, secret), at: now_ms(), owner });
}

pub const PARTNER_RENOTE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub fn dm_cursor(app: &App, stream: &str) -> u64 {
    with_state(app, |state| state.dm_cursors.get(stream).copied()).flatten().unwrap_or(0)
}

pub fn set_dm_cursor(app: &App, stream: String, seq: u64, save: bool) {
    with_state(app, |state| state.dm_cursors.insert(stream, seq));
    if save {
        persist(app);
    }
}

pub fn pref_values(app: &App) -> BTreeMap<String, serde_json::Value> {
    with_state(app, |state| state.prefs.iter().map(|(key, piece)| (key.clone(), piece.value.clone())).collect()).unwrap_or_default()
}

pub fn plex_link_at(app: &App) -> Option<i64> {
    with_state(app, |state| state.plex_at)
}

pub fn share_plex_link(app: &App, token: Option<String>, at: i64) {
    queue(app, Record::PlexLink { token, at });
}

pub fn partners(app: &App) -> BTreeMap<UserId, i64> {
    with_state(app, |state| state.partners.clone()).unwrap_or_default()
}

fn schedule_servers(handle: &AppHandle) {
    if SERVERS_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        tokio::time::sleep(SERVERS_DELAY).await;
        SERVERS_PENDING.store(false, Ordering::SeqCst);
        entry_list::schedule(&handle);
    });
}

fn flush_soon() {
    let Some(handle) = HANDLE.get().cloned() else { return };
    if FLUSH_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::account_session::spawn(async move {
        tokio::time::sleep(FLUSH_DELAY).await;
        FLUSH_PENDING.store(false, Ordering::SeqCst);
        flush(&handle).await;
    });
}

async fn flush(handle: &AppHandle) {
    let _guard = FLUSH.lock().await;
    loop {
        let app = handle.state::<App>();
        let Some(next) = with_state(&app, |state| state.outbox.first().cloned()).flatten() else { return };
        let target = LIVE.lock_or_recover().as_ref().map(|l| (l.stream, l.pool.client_for(l.stream)));
        let Some((stream, client)) = target else { return };
        let Ok(plain) = serde_json::to_vec(&next.record) else {
            with_state(&app, |state| state.forget_queued(next.id));
            continue;
        };
        *IN_FLIGHT.lock_or_recover() = Some(next.id);
        let result = sync_link::append(client, stream, plain).await;
        *IN_FLIGHT.lock_or_recover() = None;
        match result {
            Ok(_) => {}
            Err(AppendError::Refused(code)) if code.is_retryable() => return,
            Err(AppendError::Seal(e)) => tracing::warn!("dropped an account log entry: {e}"),
            Err(AppendError::Refused(code)) => tracing::warn!("the sync service refused an account log entry: {code:?}"),
            Err(_) => return,
        }
        with_state(&app, |state| state.forget_queued(next.id));
        persist(&app);
    }
}

#[tauri::command]
pub fn sync_prefs_load(app: tauri::State<'_, App>) -> BTreeMap<String, PrefPiece> {
    with_state(&app, |state| state.prefs.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn sync_prefs_set(app: tauri::State<'_, App>, handle: AppHandle, changes: BTreeMap<String, serde_json::Value>) {
    let at = now_ms();
    let set: BTreeMap<String, PrefPiece> = changes
        .into_iter()
        .filter(|(key, _)| !key.is_empty() && key.len() <= MAX_PREF_KEY)
        .take(MAX_PREFS_PER_CALL)
        .map(|(key, value)| (key, PrefPiece { value, at }))
        .collect();
    if !set.is_empty() {
        queue(&app, Record::Prefs { set });
        crate::push_wake::register(&handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use commy_core::ServerId;
    use commy_net::entry_list::Entry;

    #[test]
    fn a_log_that_lost_its_history_is_filled_again() {
        let mut state = SyncState { stream: "s".into(), ..Default::default() };
        state.entry_at(1);
        state.entry_at(2);
        assert!(state.caught_up_at(2), "the first catch-up fills the log");
        let friend = UserId::new();
        state.partners.insert(friend, 5);
        state.saved.insert("m".into(), 5);
        state.servers.servers.insert(ServerId::new(), entry("a", 1));
        state.prefs.insert("notify.level".into(), PrefPiece { value: "all".into(), at: 1 });
        state.dm_cursors.insert("dm".into(), 7);
        state.enqueue(Record::Read { marks: BTreeMap::from([("c".to_string(), mark(1))]) }, None);
        assert!(!state.caught_up_at(2), "an ordinary reconnect does not");

        state.entry_at(3);
        assert!(!state.partners.is_empty(), "a new entry is not a restart");
        state.entry_at(1);
        assert!(state.partners.is_empty() && state.saved.is_empty() && state.servers.servers.is_empty());
        assert_eq!((state.stream.as_str(), state.after, state.seeded), ("s", 1, false));
        assert_eq!(state.prefs.len(), 1);
        assert_eq!(state.dm_cursors["dm"], 7);
        assert_eq!(state.outbox.len(), 1, "unsent entries still go out");
        assert!(state.caught_up_at(1), "and the device fills the log again");

        state.partners.insert(friend, 5);
        assert!(!state.caught_up_at(4));
        assert!(state.caught_up_at(0), "an emptied log is filled again");
        assert!(state.partners.is_empty());
    }

    #[test]
    fn the_newest_plex_link_wins_and_a_restarted_log_forgets_it() {
        let mut state = SyncState::default();
        let link = |token: Option<&str>, at| Record::PlexLink { token: token.map(str::to_string), at };
        assert_eq!(state.fold(link(Some("tok"), 5)), Change::PlexLink(Some("tok".into()), 5));
        assert_eq!(state.fold(link(Some("tok"), 5)), Change::Nothing, "its echo stays quiet");
        assert_eq!(state.fold(link(Some("old"), 3)), Change::Nothing);
        assert_eq!(state.fold(link(None, 9)), Change::PlexLink(None, 9), "a sign-out reaches every device");
        assert_eq!(state.fold(link(Some(""), 10)), Change::PlexLink(None, 10));
        assert_eq!(state.plex_at, 10);
        let record = serde_json::to_string(&link(Some("tok"), 11)).unwrap();
        assert_eq!(record, r#"{"k":"plex_link","token":"tok","at":11}"#);
        assert_eq!(serde_json::from_str::<Record>(r#"{"k":"plex_link","at":12}"#).unwrap(), link(None, 12));
        state.log_restarted();
        assert_eq!(state.plex_at, 0, "an emptied log is filled again from this device");
    }

    #[test]
    fn the_newest_community_key_wins_and_its_echo_stays_quiet() {
        let mut state = SyncState::default();
        let server = ServerId::new();
        let first = SharedKey::of(KeyId::random(), &ChannelSecret::random());
        let second = SharedKey::of(KeyId::random(), &ChannelSecret::random());
        let key = |key: &SharedKey, at| Record::CommunityKey { server, key: key.clone(), at, owner: None };
        assert_eq!(state.fold(key(&first, 1)), Change::CommunityKey(server));
        assert_eq!(state.fold(key(&first, 1)), Change::Nothing);
        assert_eq!(state.fold(key(&second, 0)), Change::Nothing);
        assert_eq!(state.fold(key(&first, 2)), Change::Nothing);
        assert_eq!(state.fold(key(&second, 3)), Change::CommunityKey(server));
        assert_eq!(state.community.get(&server).map(|(key, _)| key), Some(&second));
        let owner = (UserId::new(), commy_core::Identity::generate().public());
        let vouched = Record::CommunityKey { server, key: second.clone(), at: 3, owner: Some(owner) };
        assert_eq!(state.fold(vouched.clone()), Change::CommunityKey(server), "an older device learns who owns the server");
        assert_eq!(state.fold(vouched), Change::Nothing);
        assert_eq!(state.owners.get(&server), Some(&owner));
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<SyncState>(&json).unwrap(), state);
        let record = serde_json::to_string(&key(&second, 3)).unwrap();
        assert!(record.contains("\"k\":\"community_key\""));
        let without_owner = record.replace(",\"owner\":null", "");
        assert_eq!(serde_json::from_str::<Record>(&without_owner).unwrap(), key(&second, 3));
    }

    fn entry(name: &str, minute: i64) -> Entry {
        Entry { name: name.into(), ticket: format!("ticket-{name}"), since: Utc.timestamp_opt(1_760_000_000 + minute * 60, 0).unwrap() }
    }

    fn mark(at: i64) -> ReadMark {
        ReadMark { id: Some(format!("m{at}")), at, set: at, back: false }
    }

    fn saved(message: &str, at: i64) -> SavedMessage {
        SavedMessage { saved_at: at, entry: crate::saved::Entry { message: message.into(), content: "hi".into(), ..Default::default() } }
    }

    #[test]
    fn records_keep_their_shape_and_unknown_kinds_are_skipped() {
        let record = Record::Prefs { set: BTreeMap::from([("notify.level".to_string(), PrefPiece { value: "mentions".into(), at: 5 })]) };
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(json, r#"{"k":"prefs","set":{"notify.level":{"value":"mentions","at":5}}}"#);
        assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), record);
        assert_eq!(serde_json::from_str::<Record>(r#"{"k":"from_a_newer_build","x":1}"#).unwrap(), Record::Unknown);
        let mut state = SyncState::default();
        assert_eq!(state.fold(Record::Unknown), Change::Nothing);
    }

    #[test]
    fn server_lists_fold_like_the_vault_and_never_carry_the_identity() {
        let (a, b) = (ServerId::new(), ServerId::new());
        let mut state = SyncState::default();
        let mut list = EntryList::default();
        list.servers.insert(a, entry("a", 1));
        list.identity = Some("secret".into());
        assert_eq!(state.fold(Record::Servers { list: list.clone() }), Change::Servers);
        assert_eq!(state.servers.identity, None);
        assert_eq!(state.fold(Record::Servers { list }), Change::Nothing, "folding twice changes nothing");

        let mut later = EntryList::default();
        later.servers.insert(b, entry("b", 2));
        later.left.insert(a, Utc.timestamp_opt(1_760_000_000 + 600, 0).unwrap());
        assert_eq!(state.fold(Record::Servers { list: later }), Change::Servers);
        assert!(!state.servers.servers.contains_key(&a));
        assert!(state.servers.servers.contains_key(&b));
    }

    #[test]
    fn only_what_the_log_lacks_is_published() {
        let (a, b, c) = (ServerId::new(), ServerId::new(), ServerId::new());
        let mut log = EntryList::default();
        log.servers.insert(a, entry("a", 1));
        let mut merged = log.clone();
        merged.servers.insert(b, entry("b", 2));
        merged.left.insert(c, Utc.timestamp_opt(1_760_000_000, 0).unwrap());
        let records = servers_delta(&log, &merged);
        assert_eq!(records.len(), 1);
        let Record::Servers { list } = &records[0] else { panic!("servers record") };
        assert_eq!(list.servers.keys().collect::<Vec<_>>(), vec![&b]);
        assert_eq!(list.left.keys().collect::<Vec<_>>(), vec![&c]);
        assert!(list.profile.is_none());
        assert!(servers_delta(&merged, &merged).is_empty());
    }

    #[test]
    fn big_lists_are_split_under_the_entry_size() {
        let mut merged = EntryList::default();
        for n in 0..400 {
            let mut e = entry(&format!("server {n}"), n);
            e.ticket = "t".repeat(400);
            merged.servers.insert(ServerId::new(), e);
        }
        let records = servers_delta(&EntryList::default(), &merged);
        assert!(records.len() > 1);
        let mut state = SyncState::default();
        for record in records {
            assert!(record_bytes(&record) <= MAX_RECORD_BYTES);
            state.fold(record);
        }
        assert_eq!(state.servers.servers.len(), 400);
    }

    #[test]
    fn saved_messages_follow_the_latest_change() {
        let mut state = SyncState::default();
        let save = |at| Record::Saved { ops: vec![SavedOp { message: "m".into(), at, saved: Some(saved("m", at)) }] };
        let unsave = |at| Record::Saved { ops: vec![SavedOp { message: "m".into(), at, saved: None }] };
        assert!(matches!(state.fold(save(10)), Change::Saved(_)));
        assert!(matches!(state.fold(unsave(20)), Change::Saved(_)));
        assert_eq!(state.fold(save(15)), Change::Nothing, "an older save does not undo a later removal");
        assert!(matches!(state.fold(save(30)), Change::Saved(_)));
        let mismatched = Record::Saved { ops: vec![SavedOp { message: "x".into(), at: 99, saved: Some(saved("m", 99)) }] };
        assert_eq!(state.fold(mismatched), Change::Nothing);
    }

    #[test]
    fn settings_take_the_latest_write_per_key() {
        let mut state = SyncState::default();
        let set = |key: &str, value: &str, at| Record::Prefs { set: BTreeMap::from([(key.to_string(), PrefPiece { value: value.into(), at })]) };
        assert!(matches!(state.fold(set("notify.level", "all", 5)), Change::Prefs(_)));
        assert_eq!(state.fold(set("notify.level", "none", 4)), Change::Nothing);
        let Change::Prefs(taken) = state.fold(set("notify.level", "mentions", 6)) else { panic!("newer wins") };
        assert_eq!(taken["notify.level"].value, "mentions");
        assert_eq!(state.fold(set("notify.level", "mentions", 6)), Change::Nothing);
    }

    #[test]
    fn friends_and_blocks_follow_the_latest_change_on_any_device() {
        use commy_view::safety::Relation;
        let mut state = SyncState::default();
        let user = UserId::new();
        let piece = |relation, at| RelationPiece { relation, at, note: None, profile: None };
        let set = |relation, at| Record::Relations { set: BTreeMap::from([(user, piece(relation, at))]) };
        let Change::Relations(taken) = state.fold(set(Relation::Outgoing, 5)) else { panic!("a new relation lands") };
        assert_eq!(taken[&user].relation, Relation::Outgoing);
        assert_eq!(state.fold(set(Relation::None, 4)), Change::Nothing);
        assert!(matches!(state.fold(set(Relation::Friend, 9)), Change::Relations(_)));
        assert_eq!(state.fold(set(Relation::Friend, 9)), Change::Nothing);
        let stranger = UserProfile::new("someone else");
        let mismatched = Record::Relations { set: BTreeMap::from([(user, RelationPiece { profile: Some(stranger), ..piece(Relation::Blocked, 10) })]) };
        let Change::Relations(taken) = state.fold(mismatched) else { panic!("newer wins") };
        assert!(taken[&user].profile.is_none());
        let json = serde_json::to_string(&set(Relation::Incoming, 11)).unwrap();
        assert!(json.contains(r#""k":"relations""#) && json.contains(r#""relation":"incoming""#));
    }

    #[test]
    fn a_long_friends_list_is_shared_in_few_records_under_the_entry_size() {
        use commy_view::safety::Relation;
        let pieces: BTreeMap<UserId, RelationPiece> = (0..300)
            .map(|n| {
                let mut profile = UserProfile::new(format!("friend {n}"));
                profile.custom_status = Some("s".repeat(200));
                (profile.id, RelationPiece { relation: Relation::Friend, at: 1, note: None, profile: Some(profile) })
            })
            .collect();
        let records = relation_records(pieces);
        assert!(records.len() > 1 && records.len() < 10);
        let mut state = SyncState::default();
        let mut seen = 0;
        for record in records {
            assert!(record_bytes(&record) <= MAX_RECORD_BYTES);
            if let Change::Relations(taken) = state.fold(record) {
                seen += taken.len();
            }
        }
        assert_eq!(seen, 300);
    }

    #[test]
    fn partners_need_an_identity_and_are_noted_once_per_change() {
        let mut state = SyncState::default();
        let mut friend = UserProfile::new("friend");
        assert_eq!(state.fold(Record::DmPartner { profile: friend.clone(), at: 1, accepted: false }), Change::Nothing);
        friend.identity = Some(commy_core::Identity::generate().public());
        assert!(matches!(state.fold(Record::DmPartner { profile: friend.clone(), at: 1, accepted: false }), Change::Partner(..)));
        assert_eq!(state.fold(Record::DmPartner { profile: friend.clone(), at: 1, accepted: false }), Change::Nothing);
        assert!(state.should_note(friend.id, true, 2), "accepting later is noted again");
        assert!(!state.should_note(friend.id, false, 2));
        assert_eq!(state.fold(Record::DmPartner { profile: friend.clone(), at: 2, accepted: true }), Change::Partner(Box::new(friend.clone()), true));
        assert!(!state.should_note(friend.id, true, 3));
        assert_eq!(state.fold(Record::DmPartner { profile: friend.clone(), at: 1, accepted: true }), Change::Nothing);
        assert_eq!(state.fold(Record::DmPartner { profile: friend.clone(), at: 9, accepted: false }), Change::Partner(Box::new(friend.clone()), true), "a later note keeps the acceptance");
        assert!(state.should_note(friend.id, false, 9 + PARTNER_RENOTE_MS + 1));
        let older_build: Record = serde_json::from_value(serde_json::json!({ "k": "dm_partner", "profile": friend, "at": 1 })).unwrap();
        assert!(matches!(older_build, Record::DmPartner { accepted: false, .. }));
    }

    #[test]
    fn the_outbox_merges_read_positions_but_not_one_already_sending() {
        let mut state = SyncState::default();
        state.enqueue(Record::Read { marks: BTreeMap::from([("a".to_string(), mark(1))]) }, None);
        state.enqueue(Record::Read { marks: BTreeMap::from([("b".to_string(), mark(2))]) }, None);
        assert_eq!(state.outbox.len(), 1);
        let sending = state.outbox[0].id;
        state.enqueue(Record::Read { marks: BTreeMap::from([("c".to_string(), mark(3))]) }, Some(sending));
        assert_eq!(state.outbox.len(), 2);
        state.forget_queued(sending);
        assert_eq!(state.outbox.len(), 1);
        for n in 0..(MAX_OUTBOX + 10) {
            state.enqueue(Record::Prefs { set: BTreeMap::from([(format!("k{n}"), PrefPiece { value: 1.into(), at: 1 })]) }, None);
        }
        assert_eq!(state.outbox.len(), MAX_OUTBOX);
    }

    #[test]
    fn a_new_entry_key_starts_a_new_log_but_keeps_settings_and_dm_cursors() {
        let mut state = SyncState { stream: "old".into(), after: 9, seeded: true, ..Default::default() };
        state.prefs.insert("notify.level".into(), PrefPiece { value: "all".into(), at: 1 });
        state.dm_cursors.insert("dm".into(), 4);
        state.saved.insert("m".into(), 1);
        state.start_stream("new");
        assert_eq!((state.stream.as_str(), state.after, state.seeded), ("new", 0, false));
        assert_eq!(state.prefs.len(), 1);
        assert_eq!(state.dm_cursors["dm"], 4);
        assert!(state.saved.is_empty());
        state.start_stream("new");
        assert_eq!(state.stream, "new");
    }

    #[test]
    fn read_and_saved_batches_stay_small() {
        let marks: BTreeMap<String, ReadMark> = (0..700).map(|n| (format!("c{n}"), mark(n))).collect();
        let records = read_records(marks);
        assert_eq!(records.len(), 3);
        let ops: Vec<SavedOp> = (0..500).map(|n| SavedOp { message: format!("m{n}"), at: n, saved: Some(saved(&format!("m{n}"), n)) }).collect();
        for record in saved_records(ops) {
            assert!(record_bytes(&record) <= MAX_RECORD_BYTES);
        }
    }

    #[test]
    fn many_settings_split_into_records_that_fit() {
        let set: BTreeMap<String, PrefPiece> =
            (0..2000).map(|n| (format!("pins.seen.{n:036}"), PrefPiece { value: (1_800_000_000_000_i64 + n).into(), at: n })).collect();
        let records = prefs_records(set.clone());
        assert!(records.len() > 1);
        let mut back = BTreeMap::new();
        for record in records {
            assert!(record_bytes(&record) <= MAX_RECORD_BYTES);
            let Record::Prefs { set } = record else { panic!("not a settings record") };
            back.extend(set);
        }
        assert_eq!(back, set);
    }

    #[test]
    fn the_newest_sync_host_record_wins_and_survives_a_restarted_log() {
        let server = ServerId::new();
        let mut state = SyncState::default();
        let host = |h: Option<&str>, at| Record::SyncHost { server, host: h.map(str::to_string), at };
        assert_eq!(state.fold(host(None, 1)), Change::Nothing, "the default is what an unrecorded server already uses");
        assert_eq!(state.fold(host(Some("https://sync.example.org"), 5)), Change::CommunityKey(server));
        assert_eq!(state.fold(host(None, 3)), Change::Nothing, "an older record does not move it back");
        assert_eq!(state.sync_hosts[&server].0.as_deref(), Some("https://sync.example.org"));
        assert_eq!(state.fold(host(Some("http://bad.example.org"), 9)), Change::CommunityKey(server), "a bad host counts as the default");
        assert_eq!(state.sync_hosts[&server].0, None);
        state.fold(host(Some("https://sync.example.org"), 12));
        state.log_restarted();
        assert_eq!(state.sync_hosts[&server], (Some("https://sync.example.org".into()), 12));
        let json = serde_json::to_string(&host(Some("https://sync.example.org"), 4)).unwrap();
        assert!(json.contains(r#""k":"sync_host""#));
        assert_eq!(serde_json::from_str::<Record>(r#"{"k":"some_later_kind","x":1}"#).unwrap(), Record::Unknown);
    }

    #[test]
    fn each_device_writes_a_host_change_once() {
        let away = "https://sync.example.org";
        let recorded = |h: Option<&str>| (h.map(str::to_string), 1);
        assert!(!host_to_record(None, None, None), "nothing to say about a server that never moved");
        assert!(host_to_record(None, Some(away), None));
        assert!(!host_to_record(Some(&recorded(Some(away))), Some(away), None), "already recorded");
        assert!(host_to_record(Some(&recorded(Some(away))), None, None), "moving back home is recorded too");
        assert!(!host_to_record(Some(&recorded(Some(away))), None, Some(&None)), "this device already said so once");
        assert!(host_to_record(Some(&recorded(None)), Some(away), Some(&None)), "a new move is said again");
    }
}
