use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use chrono::{DateTime, Utc};

use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::{ChannelId, IdentityKey, ServerId, UserId, UserProfile};
use commy_net::community_streams::{wake_point, Lane, Want};
use commy_net::entry_list::{Entry, EntryList};
use commy_net::sync_streams::SharedKey;
use commy_net::voice_gate::{link_of, StateLink};
use commy_net::{ServerTicket, WirePayload};
use commy_sync::{StreamId, StreamKeys};
use commy_view::reads::{PrefPiece, ReadMark, ReadState};
use commy_view::safety::RelationPiece;
use commy_view::saved::{SavedOp, SavedStore};
use commy_view::sync_host::HostRemovals;
use serde::Deserialize;

pub const MAX_PARKED: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Record {
    Servers { list: Box<EntryList> },
    CommunityKey {
        server: ServerId,
        key: SharedKey,
        at: i64,
        #[serde(default)]
        owner: Option<(UserId, IdentityKey)>,
    },
    Read { marks: BTreeMap<String, ReadMark> },
    Prefs { set: BTreeMap<String, PrefPiece> },
    Saved { ops: Vec<SavedOp> },
    DmPartner {
        profile: Box<UserProfile>,
        at: i64,
        #[serde(default)]
        accepted: bool,
    },
    Relations { set: BTreeMap<UserId, RelationPiece> },
    SyncHost {
        server: ServerId,
        #[serde(default)]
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

impl Record {
    pub fn parse(plain: &[u8]) -> Record {
        serde_json::from_slice(plain).unwrap_or(Record::Unknown)
    }
}

pub fn read_record(marks: &BTreeMap<String, ReadMark>) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "read", "marks": marks })).expect("read marks encode")
}

pub fn prefs_record(set: &BTreeMap<String, PrefPiece>) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "prefs", "set": set })).expect("prefs encode")
}

pub fn partner_record(profile: &UserProfile, at: i64, accepted: bool) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "dm_partner", "profile": profile, "at": at, "accepted": accepted })).expect("partner encode")
}

pub fn relation_record(user: UserId, piece: &RelationPiece) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "relations", "set": { user.to_string(): piece } })).expect("relation encode")
}

pub fn joined_record(server: ServerId, entry: &Entry) -> Vec<u8> {
    let list = EntryList { servers: [(server, entry.clone())].into(), ..Default::default() };
    serde_json::to_vec(&serde_json::json!({ "k": "servers", "list": list })).expect("servers encode")
}

pub fn left_record(server: ServerId, at: DateTime<Utc>) -> Vec<u8> {
    let list = EntryList { left: [(server, at)].into(), ..Default::default() };
    serde_json::to_vec(&serde_json::json!({ "k": "servers", "list": list })).expect("servers encode")
}

pub fn community_key_record(server: ServerId, key: &SharedKey, at: i64, owner: Option<(UserId, IdentityKey)>) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "community_key", "server": server, "key": key, "at": at, "owner": owner }))
        .expect("community key encode")
}

pub fn sync_host_record(server: ServerId, host: Option<&str>, at: i64) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "sync_host", "server": server, "host": host, "at": at })).expect("sync host encode")
}

pub fn plex_link_record(token: Option<&str>, at: i64) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "plex_link", "token": token, "at": at })).expect("plex link encode")
}

pub fn tail_may_hide_copy(last_seq: u64, tail: u32) -> bool {
    last_seq > u64::from(tail)
}

pub fn host_to_record(recorded: Option<&(Option<String>, i64)>, mine: Option<&str>, last_written: Option<&Option<String>>) -> bool {
    let recorded_host = recorded.and_then(|(host, _)| host.as_deref());
    recorded_host != mine && last_written.is_none_or(|written| written.as_deref() != mine)
}

pub fn profile_record(profile: &UserProfile, at: DateTime<Utc>) -> Vec<u8> {
    let list = EntryList { profile: Some(profile.clone()), profile_at: Some(at), ..Default::default() };
    serde_json::to_vec(&serde_json::json!({ "k": "servers", "list": list })).expect("servers encode")
}

pub fn saved_record(ops: &[SavedOp]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "k": "saved", "ops": ops })).expect("saved encode")
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Nothing,
    Servers,
    Keys,
    Read(Vec<String>),
    Prefs(BTreeMap<String, PrefPiece>),
    Saved,
    Partner(Box<UserProfile>, i64, bool),
    Relations(BTreeMap<UserId, RelationPiece>),
    PlexLink(Option<String>, i64),
}

impl Change {
    pub fn counts_while_catching_up(&self) -> bool {
        matches!(self, Change::Partner(..) | Change::Relations(_) | Change::PlexLink(..))
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    pub follow: Vec<(Lane, StreamKeys, u64, Option<String>)>,
    pub unfollow: Vec<StreamId>,
}

#[derive(Default)]
pub struct Book {
    list: EntryList,
    keys: HashMap<ServerId, (SharedKey, i64)>,
    owners: HashMap<ServerId, (UserId, IdentityKey)>,
    recorded_hosts: HashMap<ServerId, (Option<String>, i64)>,
    hosts: HashMap<ServerId, Option<String>>,
    after: HashMap<StreamId, u64>,
    routes: HashMap<StreamId, (ServerId, Want)>,
    live: HashSet<StreamId>,
    current: HashSet<StreamId>,
    lost: HashSet<StreamId>,
    refused: HashSet<StreamId>,
    removed: HostRemovals,
    snapshots: HashMap<ServerId, (i64, WirePayload)>,
    parked: HashMap<ServerId, VecDeque<WirePayload>>,
    reads: ReadState,
    prefs: BTreeMap<String, PrefPiece>,
    saved: SavedStore,
    saved_at: HashMap<String, i64>,
    relations: HashMap<UserId, i64>,
    restored: HashMap<ServerId, (Option<String>, HashMap<StreamId, u64>)>,
    dirty: HashSet<ServerId>,
}

impl Book {
    pub fn new(list: EntryList) -> Self {
        Self { list, ..Default::default() }
    }

    pub fn fold(&mut self, record: Record) -> Change {
        match record {
            Record::Servers { mut list } => {
                list.identity = None;
                let next = EntryList::merge(&self.list, list.as_ref());
                if next == self.list {
                    return Change::Nothing;
                }
                self.list = next;
                Change::Servers
            }
            Record::CommunityKey { server, key, at, owner } => {
                let owned = owner.filter(|owner| self.owners.get(&server) != Some(owner)).map(|owner| self.owners.insert(server, owner)).is_some();
                let known = self.keys.get(&server);
                if known.is_some_and(|(_, seen)| at <= *seen) {
                    return if owned { Change::Keys } else { Change::Nothing };
                }
                let same = known.is_some_and(|(held, _)| *held == key);
                self.keys.insert(server, (key, at));
                if same && !owned { Change::Nothing } else { Change::Keys }
            }
            Record::Read { marks } => {
                let changed = self.note_reads(marks);
                if changed.is_empty() { Change::Nothing } else { Change::Read(changed) }
            }
            Record::Prefs { set } => {
                let taken = self.note_prefs(set);
                if taken.is_empty() { Change::Nothing } else { Change::Prefs(taken) }
            }
            Record::Saved { ops } => {
                if self.note_saved(ops).is_empty() { Change::Nothing } else { Change::Saved }
            }
            Record::DmPartner { profile, at, accepted } => Change::Partner(profile, at, accepted),
            Record::Relations { set } => {
                let taken: BTreeMap<UserId, RelationPiece> = set
                    .into_iter()
                    .filter(|(user, piece)| self.note_relation(*user, piece.at))
                    .map(|(user, mut piece)| {
                        piece.profile = piece.profile.filter(|p| p.id == user);
                        (user, piece)
                    })
                    .collect();
                if taken.is_empty() { Change::Nothing } else { Change::Relations(taken) }
            }
            Record::SyncHost { server, host, at } => {
                let host = host.filter(|h| commy_core::sync_host::is_sync_host(h));
                let known = self.recorded_hosts.get(&server);
                if known.is_some_and(|(_, seen)| at <= *seen) {
                    return Change::Nothing;
                }
                let moved = known.map_or(host.is_some(), |(held, _)| *held != host);
                self.recorded_hosts.insert(server, (host, at));
                if moved { Change::Keys } else { Change::Nothing }
            }
            Record::PlexLink { token, at } => Change::PlexLink(token.filter(|t| !t.is_empty()), at),
            Record::Unknown => Change::Nothing,
        }
    }

    pub fn recorded_host(&self, server: ServerId) -> Option<String> {
        self.recorded_hosts.get(&server).and_then(|(host, _)| host.clone())
    }

    pub fn recorded(&self, server: ServerId) -> Option<&(Option<String>, i64)> {
        self.recorded_hosts.get(&server)
    }

    pub fn host_of(&self, server: ServerId) -> Option<String> {
        self.hosts.get(&server).cloned().flatten()
    }

    pub fn placed(&self, server: ServerId) -> Option<Option<String>> {
        self.hosts.get(&server).cloned()
    }

    pub fn relation_changed_at(&self, user: UserId) -> Option<i64> {
        self.relations.get(&user).copied()
    }

    pub fn note_relation(&mut self, user: UserId, at: i64) -> bool {
        if self.relations.get(&user).is_some_and(|seen| at <= *seen) {
            return false;
        }
        self.relations.insert(user, at);
        true
    }

    pub fn note_saved(&mut self, ops: Vec<SavedOp>) -> Vec<SavedOp> {
        let taken: Vec<SavedOp> = ops
            .into_iter()
            .filter(|op| op.saved.as_ref().is_none_or(|s| s.entry.message == op.message))
            .filter(|op| {
                let newer = self.saved_at.get(&op.message).is_none_or(|at| op.at > *at);
                if newer {
                    self.saved_at.insert(op.message.clone(), op.at);
                }
                newer
            })
            .collect();
        if !taken.is_empty() {
            self.saved.apply_ops(taken.clone());
        }
        taken
    }

    pub fn saved(&self) -> &SavedStore {
        &self.saved
    }

    pub fn note_reads(&mut self, marks: BTreeMap<String, ReadMark>) -> Vec<String> {
        let next = ReadState::merge(&self.reads, &ReadState { channels: marks });
        let changed = next.changed_from(&self.reads);
        self.reads = next;
        changed
    }

    pub fn note_prefs(&mut self, set: BTreeMap<String, PrefPiece>) -> BTreeMap<String, PrefPiece> {
        let taken: BTreeMap<String, PrefPiece> = set.into_iter().filter(|(key, piece)| piece.beats(self.prefs.get(key))).collect();
        self.prefs.extend(taken.clone());
        taken
    }

    pub fn reads(&self) -> &ReadState {
        &self.reads
    }

    pub fn prefs(&self) -> &BTreeMap<String, PrefPiece> {
        &self.prefs
    }

    pub fn tickets(&self) -> HashMap<ServerId, ServerTicket> {
        self.list
            .servers
            .values()
            .filter_map(|entry| ServerTicket::decode(&entry.ticket).ok())
            .map(|mut ticket| {
                ticket.owner = self.owner(ticket.server_id).or(ticket.owner);
                (ticket.server_id, ticket)
            })
            .collect()
    }

    pub fn listed(&self) -> std::collections::BTreeSet<ServerId> {
        self.list.servers.keys().copied().collect()
    }

    pub fn owner(&self, server: ServerId) -> Option<(UserId, IdentityKey)> {
        self.owners.get(&server).copied()
    }

    pub fn shared_key(&self, server: ServerId) -> Option<SharedKey> {
        self.keys.get(&server).map(|(key, _)| key.clone())
    }

    pub fn join(&mut self, server: ServerId, entry: Entry, key: SharedKey, at: i64) -> bool {
        if self.list.servers.contains_key(&server) {
            return false;
        }
        self.list.left.retain(|id, left| *id != server || *left > entry.since);
        if self.list.left.contains_key(&server) {
            return false;
        }
        self.list.servers.insert(server, entry);
        self.take_key(server, key, at);
        true
    }

    pub fn rejoin(&mut self, server: ServerId, entry: Entry, key: SharedKey, at: i64) -> bool {
        if self.join(server, entry.clone(), key.clone(), at) {
            return true;
        }
        let Some(current) = self.list.servers.get_mut(&server) else { return false };
        if entry.since > current.since {
            *current = entry;
        }
        self.take_key(server, key, at);
        true
    }

    pub fn note_profile(&mut self, profile: UserProfile, at: DateTime<Utc>) {
        self.list.profile = Some(profile);
        self.list.profile_at = Some(at);
    }

    pub fn profile(&self) -> Option<&UserProfile> {
        self.list.profile.as_ref()
    }

    pub fn forget_cursors(&mut self, server: ServerId) {
        let streams: Vec<StreamId> = self.routes.iter().filter(|(_, (sid, _))| *sid == server).map(|(stream, _)| *stream).collect();
        for stream in streams {
            self.after.remove(&stream);
        }
        self.restored.remove(&server);
        self.dirty.insert(server);
    }

    pub fn leave(&mut self, server: ServerId, at: DateTime<Utc>) {
        self.list.servers.remove(&server);
        self.list.left.insert(server, at);
    }

    pub fn take_key(&mut self, server: ServerId, key: SharedKey, at: i64) -> bool {
        let changed = self.keys.get(&server).is_none_or(|(held, _)| *held != key);
        self.keys.insert(server, (key, at));
        changed
    }

    pub fn offer_key(&mut self, server: ServerId, key: SharedKey, at: i64) -> bool {
        if self.keys.contains_key(&server) {
            return false;
        }
        self.keys.insert(server, (key, at));
        true
    }

    pub fn joined_ms(&self, server: ServerId) -> Option<i64> {
        self.list.servers.get(&server).map(|entry| entry.since.timestamp_millis())
    }

    pub fn given(&self) -> HashMap<ServerId, (KeyId, ChannelSecret)> {
        self.keys.iter().filter_map(|(server, (key, _))| Some((*server, key.open()?))).collect()
    }

    pub fn replan(&mut self, wanted: HashMap<ServerId, Vec<Want>>) -> Plan {
        self.replan_at(wanted, &HashMap::new())
    }

    fn move_server(&mut self, server: ServerId, plan: &mut Plan) {
        self.removed.forget(server);
        let streams: Vec<StreamId> = self.routes.iter().filter(|(_, (sid, _))| *sid == server).map(|(stream, _)| *stream).collect();
        for stream in streams {
            self.routes.remove(&stream);
            self.after.remove(&stream);
            self.live.remove(&stream);
            self.current.remove(&stream);
            self.lost.remove(&stream);
            self.refused.remove(&stream);
            plan.unfollow.push(stream);
        }
    }

    pub fn replan_at(&mut self, wanted: HashMap<ServerId, Vec<Want>>, sockets: &HashMap<ServerId, String>) -> Plan {
        let mut plan = Plan::default();
        self.hosts.retain(|server, _| wanted.contains_key(server));
        for server in wanted.keys() {
            let socket = sockets.get(server).cloned();
            match self.hosts.get(server) {
                Some(held) if *held != socket => self.move_server(*server, &mut plan),
                _ => {}
            }
            self.take_restored(*server, &socket);
            self.hosts.insert(*server, socket);
        }
        let keep: HashSet<StreamId> = wanted.values().flatten().map(|w| w.keys.id).collect();
        let gone: Vec<StreamId> = self.routes.keys().filter(|id| !keep.contains(id)).copied().collect();
        for stream in gone {
            self.routes.remove(&stream);
            self.live.remove(&stream);
            self.current.remove(&stream);
            self.lost.remove(&stream);
            self.refused.remove(&stream);
            plan.unfollow.push(stream);
        }
        self.snapshots.retain(|server, _| wanted.contains_key(server));
        self.parked.retain(|server, _| wanted.contains_key(server));
        for (server, wants) in wanted {
            for want in wants {
                let stream = want.keys.id;
                if let Some((_, held)) = self.routes.get_mut(&stream) {
                    held.writes = want.writes;
                    continue;
                }
                plan.follow.push((want.lane, want.keys.clone(), self.after(stream), self.hosts.get(&server).cloned().flatten()));
                self.routes.insert(stream, (server, want));
            }
        }
        plan
    }

    pub fn streams_by_server(&self) -> HashMap<ServerId, Vec<StreamKeys>> {
        let mut out: HashMap<ServerId, Vec<StreamKeys>> = HashMap::new();
        for (server, want) in self.routes.values() {
            out.entry(*server).or_default().push(want.keys.clone());
        }
        out
    }

    pub fn route(&self, stream: StreamId) -> Option<(ServerId, Want)> {
        self.routes.get(&stream).cloned()
    }

    pub fn after(&self, stream: StreamId) -> u64 {
        self.after.get(&stream).copied().unwrap_or(0)
    }

    pub fn rewind(&mut self, stream: StreamId) -> Option<StreamKeys> {
        let (_, want) = self.routes.get(&stream)?;
        let keys = want.keys.clone();
        self.after.insert(stream, 0);
        self.live.remove(&stream);
        Some(keys)
    }

    pub fn start_at(&mut self, stream: StreamId, seq: u64) {
        let start = self.after.get(&stream).map_or(seq, |held| (*held).min(seq));
        self.after.insert(stream, start);
    }

    pub fn advance(&mut self, stream: StreamId, seq: u64) {
        let slot = self.after.entry(stream).or_default();
        if seq <= *slot {
            return;
        }
        *slot = seq;
        if let Some((server, _)) = self.routes.get(&stream) {
            self.dirty.insert(*server);
        }
    }

    pub fn restore(&mut self, server: ServerId, socket: Option<String>, cursors: HashMap<StreamId, u64>) {
        self.restored.insert(server, (socket, cursors));
    }

    fn take_restored(&mut self, server: ServerId, socket: &Option<String>) {
        let Some((saved, cursors)) = self.restored.remove(&server) else { return };
        if saved != *socket {
            return;
        }
        for (stream, seq) in cursors {
            let slot = self.after.entry(stream).or_default();
            *slot = (*slot).max(seq);
        }
    }

    pub fn cursors_of(&self, server: ServerId) -> HashMap<StreamId, u64> {
        self.routes
            .iter()
            .filter(|(_, (sid, _))| *sid == server)
            .filter_map(|(stream, _)| Some((*stream, *self.after.get(stream).filter(|seq| **seq > 0)?)))
            .collect()
    }

    pub fn touch(&mut self, server: ServerId) {
        self.dirty.insert(server);
    }

    pub fn take_dirty(&mut self) -> HashSet<ServerId> {
        std::mem::take(&mut self.dirty)
    }

    pub fn caught_up(&mut self, stream: StreamId, seq: u64) -> bool {
        if seq < self.after(stream) {
            self.after.insert(stream, seq);
            if let Some((server, _)) = self.routes.get(&stream) {
                self.dirty.insert(*server);
            }
        }
        self.advance(stream, seq);
        if !self.routes.contains_key(&stream) {
            return false;
        }
        self.lost.remove(&stream);
        self.current.insert(stream);
        self.live.insert(stream)
    }

    pub fn note_lost(&mut self, streams: &[StreamId]) {
        for stream in streams.iter().filter(|stream| self.routes.contains_key(stream)) {
            self.current.remove(stream);
            self.lost.insert(*stream);
        }
    }

    pub fn note_refused(&mut self, stream: StreamId) {
        self.current.remove(&stream);
        self.refused.insert(stream);
    }

    pub fn note_removed(&mut self, stream: StreamId) -> Option<ServerId> {
        self.note_refused(stream);
        let (server, _) = self.route(stream)?;
        let socket = self.host_of(server).unwrap_or_default();
        self.removed.note(server, &socket).then_some(server)
    }

    pub fn host_removed(&self, server: ServerId) -> bool {
        self.removed.holds(server, &self.host_of(server).unwrap_or_default())
    }

    pub fn answered(&self, server: ServerId) -> bool {
        self.host_removed(server) || self.state_link(server) == StateLink::Current
    }

    pub fn state_link(&self, server: ServerId) -> StateLink {
        let usable: Vec<StreamId> = self
            .routes
            .iter()
            .filter(|(stream, (sid, want))| *sid == server && want.lane == Lane::State && !self.refused.contains(stream))
            .map(|(stream, _)| *stream)
            .collect();
        link_of(&usable, &self.current, &self.lost)
    }

    pub fn is_live(&self, stream: StreamId) -> bool {
        self.live.contains(&stream)
    }

    pub fn deepen(&mut self, server: ServerId, channel: Option<ChannelId>) -> Vec<StreamKeys> {
        let picked: Vec<StreamKeys> = self
            .routes
            .iter()
            .filter(|(_, (sid, want))| *sid == server && matches!(want.lane, Lane::Channel(c) if channel.is_none_or(|wanted| wanted == c)))
            .map(|(_, (_, want))| want.keys.clone())
            .collect();
        for keys in &picked {
            self.live.remove(&keys.id);
        }
        picked
    }

    pub fn holds_state(&self, server: ServerId) -> bool {
        self.routes.iter().any(|(stream, (sid, want))| *sid == server && want.lane == Lane::State && want.writes && self.live.contains(stream))
    }

    pub fn state_writers(&self, server: ServerId) -> Vec<StreamId> {
        self.routes
            .iter()
            .filter(|(stream, (sid, want))| *sid == server && want.lane == Lane::State && want.writes && self.live.contains(*stream))
            .map(|(stream, _)| *stream)
            .collect()
    }

    pub fn state_streams(&self, server: ServerId) -> Vec<StreamId> {
        self.routes.iter().filter(|(_, (sid, want))| *sid == server && want.lane == Lane::State).map(|(stream, _)| *stream).collect()
    }

    pub fn writers(&self, server: ServerId, lane: Lane) -> Vec<StreamId> {
        self.routes
            .iter()
            .filter(|(_, (sid, want))| *sid == server && want.lane == lane && want.writes)
            .map(|(stream, _)| *stream)
            .collect()
    }

    pub fn wake_keys(&self, server: ServerId, private: Option<ChannelId>) -> Option<StreamKeys> {
        self.routes.values().find(|(sid, want)| *sid == server && wake_point(want) == Some(private)).map(|(_, want)| want.keys.clone())
    }

    pub fn park(&mut self, server: ServerId, payload: WirePayload) {
        if let WirePayload::SyncResponse { at, .. } = &payload {
            if self.snapshots.get(&server).is_none_or(|(held, _)| at > held) {
                self.snapshots.insert(server, (*at, payload));
            }
            return;
        }
        let parked = self.parked.entry(server).or_default();
        parked.push_back(payload);
        while parked.len() > MAX_PARKED {
            parked.pop_front();
        }
    }

    pub fn take_snapshot(&mut self, server: ServerId) -> Option<WirePayload> {
        self.snapshots.remove(&server).map(|(_, payload)| payload)
    }

    pub fn take_parked(&mut self, server: ServerId) -> Vec<WirePayload> {
        self.parked.remove(&server).map(Vec::from).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use commy_core::{Server, ServerEvent, UserProfile};
    use commy_net::community_streams as streams;
    use commy_net::entry_list::Entry;

    fn entry(server: ServerId, since: chrono::DateTime<Utc>) -> Entry {
        Entry { name: "Hangout".into(), ticket: ServerTicket::new(server, "Hangout", [7; 32], vec![]).encode(), since }
    }

    fn want(server: ServerId, lane: Lane, writes: bool) -> Want {
        let mut want = streams::bootstrap(server, KeyId::random(), &ChannelSecret::random());
        want.lane = lane;
        want.writes = writes;
        want
    }

    #[test]
    fn a_checkpoint_moves_a_state_cursor_back_but_never_forward() {
        let mut book = Book::new(EntryList::default());
        let stream = commy_sync::StreamSecret::random().keys().id;
        book.start_at(stream, 40);
        assert_eq!(book.after(stream), 40);
        book.advance(stream, 90);
        book.start_at(stream, 60);
        assert_eq!(book.after(stream), 60);
        book.start_at(stream, 75);
        assert_eq!(book.after(stream), 60);
    }

    #[test]
    fn rewinding_a_state_stream_reads_it_again_from_the_start() {
        let server = ServerId::new();
        let mut book = Book::new(EntryList::default());
        let state = want(server, Lane::State, true);
        let id = state.keys.id;
        book.replan([(server, vec![state])].into());
        book.advance(id, 1_400);
        book.caught_up(id, 1_400);
        assert!(book.is_live(id));
        assert_eq!(book.rewind(id).map(|keys| keys.id), Some(id));
        assert_eq!(book.after(id), 0);
        assert!(!book.is_live(id));
        assert_eq!(book.rewind(want(server, Lane::Channel(commy_core::ChannelId::new()), true).keys.id), None);
    }

    #[test]
    fn only_a_stream_longer_than_its_tail_can_hide_an_older_copy() {
        assert!(!tail_may_hide_copy(0, 1_000));
        assert!(!tail_may_hide_copy(1_000, 1_000));
        assert!(tail_may_hide_copy(1_001, 1_000));
    }

    #[test]
    fn deepening_a_channel_reloads_only_its_message_streams_and_waits_for_them_again() {
        let server = ServerId::new();
        let (general, other) = (ChannelId::new(), ChannelId::new());
        let mut book = Book::new(EntryList::default());
        let wants = vec![want(server, Lane::State, true), want(server, Lane::Channel(general), true), want(server, Lane::Channel(other), true)];
        let ids: Vec<StreamId> = wants.iter().map(|w| w.keys.id).collect();
        book.replan([(server, wants)].into());
        for id in &ids {
            book.caught_up(*id, 300);
        }
        let deeper = book.deepen(server, Some(general));
        assert_eq!(deeper.iter().map(|k| k.id).collect::<Vec<_>>(), vec![ids[1]]);
        assert!(!book.is_live(ids[1]));
        assert!(book.is_live(ids[0]) && book.is_live(ids[2]));
        assert!(book.caught_up(ids[1], 300));
        assert_eq!(book.deepen(server, None).len(), 2);
        assert!(book.deepen(ServerId::new(), None).is_empty());
    }

    #[test]
    fn reads_the_desktop_records_it_needs_and_skips_the_rest() {
        let server = ServerId::new();
        let shared = SharedKey::of(KeyId::random(), &ChannelSecret::random());
        let json = serde_json::json!({ "k": "community_key", "server": server, "key": shared, "at": 5 }).to_string();
        assert_eq!(Record::parse(json.as_bytes()), Record::CommunityKey { server, key: shared, at: 5, owner: None });
        let list = EntryList { servers: [(server, entry(server, Utc::now()))].into(), ..Default::default() };
        let json = serde_json::json!({ "k": "servers", "list": list }).to_string();
        assert_eq!(Record::parse(json.as_bytes()), Record::Servers { list: Box::new(list) });
        assert_eq!(Record::parse(br#"{"k":"read","marks":{}}"#), Record::Read { marks: BTreeMap::new() });
        assert_eq!(Record::parse(br#"{"k":"prefs","set":{}}"#), Record::Prefs { set: BTreeMap::new() });
        assert_eq!(Record::parse(br#"{"k":"saved","ops":[]}"#), Record::Saved { ops: Vec::new() });
        assert_eq!(Record::parse(br#"{"k":"plex_link","token":"tok","at":11}"#), Record::PlexLink { token: Some("tok".into()), at: 11 });
        assert_eq!(Record::parse(&plex_link_record(None, 12)), Record::PlexLink { token: None, at: 12 });
        assert_eq!(Book::default().fold(Record::parse(&plex_link_record(Some(""), 13))), Change::PlexLink(None, 13));
        assert!(Change::PlexLink(Some("tok".into()), 11).counts_while_catching_up(), "a device that signs in later still gets the Plex sign-in made before it");
        assert!(!Change::Servers.counts_while_catching_up());
        assert!(!Change::Saved.counts_while_catching_up());
        assert_eq!(Record::parse(br#"{"k":"dm_partner","at":1}"#), Record::Unknown);
        let friend = commy_core::UserProfile::new("friend");
        let older_build = serde_json::json!({ "k": "dm_partner", "profile": friend, "at": 3 }).to_string();
        assert_eq!(Record::parse(older_build.as_bytes()), Record::DmPartner { profile: Box::new(friend.clone()), at: 3, accepted: false });
        let ours = Record::parse(&partner_record(&friend, 4, true));
        assert_eq!(ours, Record::DmPartner { profile: Box::new(friend), at: 4, accepted: true });
        assert_eq!(Record::parse(b"not json"), Record::Unknown);
    }

    #[test]
    fn friends_and_blocks_from_any_device_land_once_and_newest_wins() {
        use commy_view::safety::Relation;
        let mut book = Book::default();
        let friend = UserProfile::new("friend");
        let user = friend.id;
        let piece = |relation, at, profile: &UserProfile| RelationPiece { relation, at, note: None, profile: Some(profile.clone()) };
        let record = |relation, at| Record::parse(&relation_record(user, &piece(relation, at, &friend)));
        let Change::Relations(taken) = book.fold(record(Relation::Friend, 5)) else { panic!("a new relation lands") };
        assert_eq!(taken[&user].relation, Relation::Friend);
        assert_eq!(taken[&user].profile.as_ref().map(|p| p.id), Some(user));
        assert_eq!(book.fold(record(Relation::None, 4)), Change::Nothing);
        assert_eq!(book.fold(record(Relation::Friend, 5)), Change::Nothing);
        assert!(book.note_relation(user, 7), "our own change is noted");
        assert_eq!(book.fold(record(Relation::Blocked, 7)), Change::Nothing, "and its echo stays quiet");
        let stranger = UserProfile::new("stranger");
        let mismatched = Record::parse(&relation_record(user, &piece(Relation::Blocked, 9, &stranger)));
        let Change::Relations(taken) = book.fold(mismatched) else { panic!("newer wins") };
        assert_eq!(taken[&user].profile, None);
        let desktop = serde_json::json!({ "k": "relations", "set": { user.to_string(): { "relation": "friend", "at": 10 } } }).to_string();
        assert!(matches!(book.fold(Record::parse(desktop.as_bytes())), Change::Relations(_)));
    }

    #[test]
    fn saved_messages_from_any_device_keep_the_newest_change() {
        use commy_view::saved::{Entry, SavedMessage};
        let save = |at| SavedOp { message: "m".into(), at, saved: Some(SavedMessage { saved_at: at, entry: Entry { message: "m".into(), ..Entry::default() } }) };
        let unsave = |at| SavedOp { message: "m".into(), at, saved: None };
        let mut book = Book::default();
        assert_eq!(book.note_saved(vec![save(5)]).len(), 1);
        let echo = serde_json::from_slice(&saved_record(&[save(5)])).unwrap();
        assert_eq!(book.fold(echo), Change::Nothing, "our own change coming back is not news");
        assert_eq!(book.fold(Record::Saved { ops: vec![unsave(3)] }), Change::Nothing, "an older change loses");
        assert_eq!(book.saved().saved.len(), 1);
        assert_eq!(book.fold(Record::Saved { ops: vec![unsave(9)] }), Change::Saved);
        assert!(book.saved().saved.is_empty());
    }

    #[test]
    fn server_lists_from_the_log_join_and_leave_servers() {
        let (kept, joined) = (ServerId::new(), ServerId::new());
        let base = EntryList { identity: Some("id".into()), servers: [(kept, entry(kept, Utc::now() - Duration::days(1)))].into(), ..Default::default() };
        let mut book = Book::new(base);
        let joining = EntryList { identity: Some("other".into()), servers: [(joined, entry(joined, Utc::now()))].into(), ..Default::default() };
        assert_eq!(book.fold(Record::Servers { list: Box::new(joining.clone()) }), Change::Servers);
        assert_eq!(book.fold(Record::Servers { list: Box::new(joining) }), Change::Nothing);
        assert_eq!(book.tickets().len(), 2);
        let leaving = EntryList { left: [(kept, Utc::now())].into(), ..Default::default() };
        assert_eq!(book.fold(Record::Servers { list: Box::new(leaving) }), Change::Servers);
        assert_eq!(book.tickets().keys().copied().collect::<Vec<_>>(), vec![joined]);
    }

    #[test]
    fn a_profile_edit_echoes_quietly_and_a_newer_one_from_another_device_wins() {
        let mut me = UserProfile::new("sam");
        let mut book = Book::new(EntryList { profile: Some(me.clone()), profile_at: Some(Utc::now() - Duration::days(1)), ..Default::default() });
        me.display_name = Some("Sammy".into());
        let at = Utc::now();
        book.note_profile(me.clone(), at);
        assert_eq!(book.fold(Record::parse(&profile_record(&me, at))), Change::Nothing);
        let mut older = me.clone();
        older.display_name = Some("Old".into());
        assert_eq!(book.fold(Record::parse(&profile_record(&older, at - Duration::hours(1)))), Change::Nothing);
        let mut newer = me.clone();
        newer.display_name = Some("Sam B".into());
        assert_eq!(book.fold(Record::parse(&profile_record(&newer, at + Duration::hours(1)))), Change::Servers);
        assert_eq!(book.profile().and_then(|p| p.display_name.as_deref()), Some("Sam B"));
    }

    #[test]
    fn joining_from_an_invite_lists_the_server_with_its_key_and_reads_back_as_our_own_records() {
        let mut book = Book::new(EntryList::default());
        let server = ServerId::new();
        let key = SharedKey::of(KeyId::random(), &ChannelSecret::random());
        let joined = entry(server, Utc::now());
        assert!(book.join(server, joined.clone(), key.clone(), 5));
        assert!(!book.join(server, joined.clone(), key.clone(), 6), "joining twice changes nothing");
        assert!(!book.offer_key(server, key.clone(), 7), "a key we hold is kept");
        let listed = ServerId::new();
        let mut from_log = Book::new(EntryList { servers: [(listed, entry(listed, Utc::now()))].into(), ..Default::default() });
        assert!(!from_log.join(listed, entry(listed, Utc::now()), key.clone(), 5), "another device listed it first");
        assert!(from_log.offer_key(listed, key.clone(), 5), "but the invite still hands over its key");
        assert!(from_log.given().contains_key(&listed));
        assert!(book.given().contains_key(&server));
        assert_eq!(book.joined_ms(server), Some(joined.since.timestamp_millis()));
        assert_eq!(book.fold(Record::parse(&joined_record(server, &joined))), Change::Nothing, "our own server record echoes back quietly");
        assert_eq!(book.fold(Record::parse(&community_key_record(server, &key, 5, None))), Change::Nothing);
        let mut left = Book::new(EntryList { left: [(server, Utc::now() + Duration::days(1))].into(), ..Default::default() });
        assert!(!left.join(server, joined, key, 5), "a server we left after this invite stays left");
    }

    #[test]
    fn rejoining_a_server_we_were_removed_from_takes_the_invites_key() {
        let server = ServerId::new();
        let (old, new) = (KeyId::random(), KeyId::random());
        let mut book = Book::new(EntryList::default());
        let key = |id| SharedKey::of(id, &ChannelSecret::random());
        assert!(book.join(server, entry(server, Utc::now() - Duration::hours(2)), key(old), 5));
        book.leave(server, Utc::now() - Duration::hours(1));
        assert!(book.join(server, entry(server, Utc::now()), key(new), 10));
        assert_eq!(book.given()[&server].0, new, "the old key would follow streams the server no longer reads");
        let newer = KeyId::random();
        assert!(book.take_key(server, key(newer), 11));
        assert_eq!(book.given()[&server].0, newer);
    }

    #[test]
    fn rejoining_from_an_invite_while_still_listed_moves_the_join_time_up() {
        let server = ServerId::new();
        let key = |id| SharedKey::of(id, &ChannelSecret::random());
        let mut book = Book::new(EntryList::default());
        let first = Utc::now() - Duration::hours(2);
        assert!(book.join(server, entry(server, first), key(KeyId::random()), 5));
        let now = Utc::now();
        let new = KeyId::random();
        assert!(!book.join(server, entry(server, now), key(new), 10), "a plain join leaves a listed server alone");
        assert!(book.rejoin(server, entry(server, now), key(new), 10));
        assert_eq!(book.joined_ms(server), Some(now.timestamp_millis()), "snapshots from before the rejoin no longer put us out");
        assert_eq!(book.given()[&server].0, new);
        assert!(book.rejoin(server, entry(server, first), key(new), 11));
        assert_eq!(book.joined_ms(server), Some(now.timestamp_millis()), "an older invite never moves it back");

        let gone = ServerId::new();
        book.leave(gone, now);
        assert!(!book.rejoin(gone, entry(gone, first), key(KeyId::random()), 12), "a server we left after this invite stays left");
    }

    #[test]
    fn the_newest_community_key_wins() {
        let server = ServerId::new();
        let (old, new) = (KeyId::random(), KeyId::random());
        let mut book = Book::new(EntryList::default());
        let key = |id| SharedKey::of(id, &ChannelSecret::random());
        assert_eq!(book.fold(Record::CommunityKey { server, key: key(new), at: 10, owner: None }), Change::Keys);
        assert_eq!(book.fold(Record::CommunityKey { server, key: key(old), at: 5, owner: None }), Change::Nothing);
        assert_eq!(book.given()[&server].0, new);
    }

    #[test]
    fn the_server_list_names_the_owner_another_device_last_shared() {
        let server = ServerId::new();
        let mut list = EntryList::default();
        let old_owner = (UserId::new(), commy_core::Identity::generate().public());
        let heir = (UserId::new(), commy_core::Identity::generate().public());
        let mut ticket = ServerTicket::new(server, "s", [0; 32], Vec::new());
        ticket.owner = Some(old_owner);
        list.servers.insert(server, Entry { name: "s".into(), ticket: ticket.encode(), since: Utc::now() });
        let mut book = Book::new(list);
        assert_eq!(book.tickets()[&server].owner, Some(old_owner));
        let shared = SharedKey::of(KeyId::random(), &ChannelSecret::random());
        assert_eq!(book.fold(Record::parse(&community_key_record(server, &shared, 10, Some(heir)))), Change::Keys);
        assert_eq!(book.tickets()[&server].owner, Some(heir));
        assert_eq!(book.fold(Record::parse(&community_key_record(server, &shared, 5, Some(heir)))), Change::Nothing, "nothing new");
        let other = (UserId::new(), commy_core::Identity::generate().public());
        assert_eq!(book.fold(Record::parse(&community_key_record(server, &shared, 5, Some(other)))), Change::Keys, "an older key record still names the owner");
        assert_eq!(book.owner(server), Some(other));
    }

    #[test]
    fn read_positions_and_prefs_from_any_device_merge_and_report_what_moved() {
        let mut book = Book::default();
        let mark = |id: &str, at: i64| ReadMark { id: Some(id.into()), at, set: at, back: false };
        let read = |marks: Vec<(&str, ReadMark)>| Record::parse(&read_record(&marks.into_iter().map(|(c, m)| (c.to_string(), m)).collect()));
        assert_eq!(book.fold(read(vec![("a", mark("m2", 2)), ("b", mark("m1", 1))])), Change::Read(vec!["a".into(), "b".into()]));
        assert_eq!(book.fold(read(vec![("a", mark("m1", 1))])), Change::Nothing, "an older position never moves a channel back");
        assert_eq!(book.reads().channels["a"].id.as_deref(), Some("m2"));
        let piece = |value: &str, at| PrefPiece { value: value.into(), at };
        let prefs = |set: Vec<(&str, PrefPiece)>| Record::parse(&prefs_record(&set.into_iter().map(|(k, p)| (k.to_string(), p)).collect()));
        let newer = BTreeMap::from([("notify.level".to_string(), piece("mentions", 5))]);
        assert_eq!(book.fold(prefs(vec![("notify.level", piece("mentions", 5))])), Change::Prefs(newer));
        assert_eq!(book.fold(prefs(vec![("notify.level", piece("all", 1))])), Change::Nothing);
    }

    #[test]
    fn replanning_follows_new_streams_once_and_drops_the_rest() {
        let server = ServerId::new();
        let channel = commy_core::ChannelId::new();
        let (state, text) = (want(server, Lane::State, true), want(server, Lane::Channel(channel), true));
        let mut book = Book::new(EntryList::default());
        let plan = book.replan([(server, vec![state.clone(), text.clone()])].into());
        assert_eq!(plan.follow.len(), 2);
        assert!(book.caught_up(text.keys.id, 9), "the first catch-up turns a stream live");
        assert!(book.is_live(text.keys.id));
        assert!(!book.caught_up(text.keys.id, 10), "each live entry after it is not news");
        assert_eq!(book.writers(server, Lane::Channel(channel)), vec![text.keys.id]);
        let plan = book.replan([(server, vec![state.clone()])].into());
        assert!(plan.follow.is_empty());
        assert_eq!(plan.unfollow, vec![text.keys.id]);
        assert!(!book.is_live(text.keys.id));
        let plan = book.replan([(server, vec![state, text.clone()])].into());
        assert_eq!(plan.follow[0].2, 10, "a stream picks up where it left off");
    }

    #[test]
    fn the_owners_copy_goes_out_again_once_a_new_settings_stream_is_live() {
        use commy_net::community_streams::CopyLog;
        let server = ServerId::new();
        let (first, old) = (want(server, Lane::State, true), want(server, Lane::State, false));
        let mut book = Book::new(EntryList::default());
        book.replan([(server, vec![first.clone()])].into());
        assert!(book.state_writers(server).is_empty(), "nothing to write to until the stream is live");
        book.caught_up(first.keys.id, 3);
        let mut copies = CopyLog::default();
        assert!(copies.due(server, &book.state_writers(server), 1));
        copies.wrote(server, &book.state_writers(server), 1);
        assert!(!copies.due(server, &book.state_writers(server), 2));

        let next = want(server, Lane::State, true);
        let kept = Want { keys: first.keys.clone(), ..old };
        book.replan([(server, vec![kept, next.clone()])].into());
        assert!(!copies.due(server, &book.state_writers(server), 2), "the new stream is not live yet");
        book.caught_up(next.keys.id, 0);
        assert_eq!(book.state_writers(server), vec![next.keys.id]);
        assert!(copies.due(server, &book.state_writers(server), 2), "a new server key has no copy under it yet");
    }

    #[test]
    fn a_server_left_and_joined_again_is_read_from_the_start() {
        let server = ServerId::new();
        let state = want(server, Lane::State, true);
        let mut book = Book::new(EntryList::default());
        book.replan([(server, vec![state.clone()])].into());
        book.caught_up(state.keys.id, 12);
        book.forget_cursors(server);
        book.replan(HashMap::new());
        let plan = book.replan([(server, vec![state])].into());
        assert_eq!(plan.follow[0].2, 0, "the server's state comes again after a fresh join");
    }

    #[test]
    fn wake_ups_use_the_keys_desktop_phones_listen_on() {
        let server = ServerId::new();
        let locked = commy_core::ChannelId::new();
        let state = want(server, Lane::State, true);
        let mut secret = want(server, Lane::Channel(locked), true);
        secret.scope = commy_core::channel_key::KeyScope::Channel(locked);
        let mut book = Book::new(EntryList::default());
        book.replan([(server, vec![state.clone(), secret.clone()])].into());
        assert_eq!(book.wake_keys(server, None).map(|k| k.id), Some(state.keys.id));
        assert_eq!(book.wake_keys(server, Some(locked)).map(|k| k.id), Some(secret.keys.id));
        assert!(book.wake_keys(ServerId::new(), None).is_none());
        let mut reader = Book::new(EntryList::default());
        reader.replan([(server, vec![want(server, Lane::State, false)])].into());
        assert!(reader.wake_keys(server, None).is_none(), "a stream we may not write to rings nobody");
    }

    #[test]
    fn a_server_its_sync_server_removed_is_marked_until_it_moves() {
        let server = ServerId::new();
        let state = want(server, Lane::State, true);
        let mut book = Book::new(EntryList::default());
        book.replan([(server, vec![state.clone()])].into());
        assert!(!book.host_removed(server));
        assert_eq!(book.note_removed(state.keys.id), Some(server));
        assert!(book.host_removed(server));
        assert_eq!(book.note_removed(state.keys.id), None, "told once");
        assert_eq!(book.note_removed(want(ServerId::new(), Lane::State, true).keys.id), None, "a stream of no server we follow");
        let sockets: HashMap<ServerId, String> = [(server, "wss://sync.example.org/sync".to_string())].into();
        book.replan_at([(server, vec![state])].into(), &sockets);
        assert!(!book.host_removed(server), "moving to another sync server lifts it");
    }

    #[test]
    fn a_server_counts_as_answered_once_its_state_is_read_or_its_host_removed_it() {
        let (read, removed, waiting) = (ServerId::new(), ServerId::new(), ServerId::new());
        let (read_state, removed_state) = (want(read, Lane::State, false), want(removed, Lane::State, false));
        let mut book = Book::new(EntryList::default());
        book.replan([(read, vec![read_state.clone()]), (removed, vec![removed_state.clone()]), (waiting, vec![want(waiting, Lane::State, false)])].into());
        assert!(!book.answered(read) && !book.answered(removed) && !book.answered(waiting));
        book.caught_up(read_state.keys.id, 0);
        book.note_removed(removed_state.keys.id);
        assert!(book.answered(read), "the service answered and holds no owner copy");
        assert!(book.answered(removed), "a server its host removed never loads");
        assert!(!book.answered(waiting));
    }

    #[test]
    fn a_server_is_current_while_its_state_stream_is_caught_up_and_its_link_holds() {
        let server = ServerId::new();
        let channel = commy_core::ChannelId::new();
        let (state, text) = (want(server, Lane::State, false), want(server, Lane::Channel(channel), true));
        let mut book = Book::new(EntryList::default());
        assert_eq!(book.state_link(server), StateLink::NotUsed);
        book.replan([(server, vec![state.clone(), text.clone()])].into());
        assert_eq!(book.state_link(server), StateLink::Behind);
        book.caught_up(text.keys.id, 3);
        assert_eq!(book.state_link(server), StateLink::Behind, "a text channel alone is not the server's state");
        book.caught_up(state.keys.id, 4);
        assert_eq!(book.state_link(server), StateLink::Current);
        book.note_lost(&[state.keys.id]);
        assert_eq!(book.state_link(server), StateLink::Lost);
        book.caught_up(state.keys.id, 5);
        assert_eq!(book.state_link(server), StateLink::Current, "catching up again after a reconnect makes it current");
        book.note_refused(state.keys.id);
        assert_eq!(book.state_link(server), StateLink::NotUsed, "a refused stream does not hold voice back");
        book.replan(HashMap::new());
        assert_eq!(book.state_link(server), StateLink::NotUsed);
    }

    #[test]
    fn parking_keeps_the_newest_snapshot_and_a_bounded_queue() {
        let server = ServerId::new();
        let owner = UserProfile::new("owner");
        let state = commy_core::ServerState::new(Server::new("s", owner.id));
        let snapshot = |at| {
            let mut payload = commy_net::protocol::build_sync_response(&state, 0, owner.id);
            if let WirePayload::SyncResponse { at: slot, .. } = &mut payload {
                *slot = at;
            }
            payload
        };
        let mut book = Book::new(EntryList::default());
        book.park(server, snapshot(20));
        book.park(server, snapshot(10));
        assert!(matches!(book.take_snapshot(server), Some(WirePayload::SyncResponse { at: 20, .. })));
        for _ in 0..MAX_PARKED + 5 {
            book.park(server, WirePayload::Event(ServerEvent::ServerRename { server, name: "x".into() }));
        }
        assert_eq!(book.take_parked(server).len(), MAX_PARKED);
        assert!(book.take_parked(server).is_empty());
    }

    #[test]
    fn a_moved_server_is_read_again_from_its_new_host() {
        let (server, other) = (ServerId::new(), ServerId::new());
        let (state, theirs) = (want(server, Lane::State, true), want(other, Lane::State, true));
        let away = "wss://sync.example.org/sync".to_string();
        let mut book = Book::new(EntryList::default());
        let plan = book.replan_at([(server, vec![state.clone()]), (other, vec![theirs.clone()])].into(), &HashMap::new());
        assert!(plan.follow.iter().all(|f| f.3.is_none()), "servers start on the account server's sync");
        book.caught_up(state.keys.id, 30);
        book.caught_up(theirs.keys.id, 8);
        let sockets = HashMap::from([(server, away.clone())]);
        let plan = book.replan_at([(server, vec![state.clone()]), (other, vec![theirs.clone()])].into(), &sockets);
        assert_eq!(plan.unfollow, vec![state.keys.id]);
        assert_eq!(plan.follow.len(), 1);
        assert_eq!((plan.follow[0].1.id, plan.follow[0].2, plan.follow[0].3.clone()), (state.keys.id, 0, Some(away.clone())));
        assert!(!book.is_live(state.keys.id));
        assert!(book.is_live(theirs.keys.id), "other servers stay where they are");
        assert_eq!(book.host_of(server), Some(away.clone()));
        let again = book.replan_at([(server, vec![state.clone()]), (other, vec![theirs])].into(), &sockets);
        assert_eq!(again, Plan::default(), "nothing moves twice");
    }

    #[test]
    fn a_followed_server_keeps_its_place_until_it_is_moved() {
        let (server, homed, unseen) = (ServerId::new(), ServerId::new(), ServerId::new());
        let away = "wss://friends.org/sync".to_string();
        let (state, homed_state) = (want(server, Lane::State, false), want(homed, Lane::State, false));
        let mut book = Book::new(EntryList::default());
        assert_eq!(book.placed(server), None);
        book.replan_at([(server, vec![state.clone()]), (homed, vec![homed_state.clone()])].into(), &HashMap::from([(server, away.clone())]));
        assert_eq!(book.placed(server), Some(Some(away.clone())));
        assert_eq!(book.placed(homed), Some(None), "a server on the account's own sync is placed too");
        assert_eq!(book.placed(unseen), None);
        let again = book.replan_at([(server, vec![state]), (homed, vec![homed_state])].into(), &HashMap::from([(server, away.clone())]));
        assert_eq!(again, Plan::default(), "a server held where it was is not reopened");
    }

    #[test]
    fn the_newest_sync_host_record_wins() {
        let server = ServerId::new();
        let mut book = Book::new(EntryList::default());
        let record = |host: Option<&str>, at| Record::parse(&sync_host_record(server, host, at));
        assert_eq!(book.fold(record(None, 1)), Change::Nothing);
        assert_eq!(book.fold(record(Some("https://sync.example.org"), 5)), Change::Keys);
        assert_eq!(book.fold(record(None, 4)), Change::Nothing, "an older record does not move it back");
        assert_eq!(book.recorded_host(server).as_deref(), Some("https://sync.example.org"));
        assert_eq!(book.fold(record(Some("https://10.0.0.1"), 9)), Change::Keys, "a bad host counts as the default");
        assert_eq!(book.recorded_host(server), None);
        let desktop = format!(r#"{{"k":"sync_host","server":"{server}","host":"https://sync.example.org","at":12}}"#);
        assert_eq!(book.fold(Record::parse(desktop.as_bytes())), Change::Keys, "the desktop app's records read the same");
    }

    #[test]
    fn a_kept_copy_picks_each_stream_up_where_the_last_visit_left_it() {
        let server = ServerId::new();
        let channel = commy_core::ChannelId::new();
        let (state, text) = (want(server, Lane::State, true), want(server, Lane::Channel(channel), true));
        let mut book = Book::new(EntryList::default());
        book.restore(server, None, [(state.keys.id, 120), (text.keys.id, 33)].into());
        let plan = book.replan([(server, vec![state.clone(), text.clone()])].into());
        let after: HashMap<StreamId, u64> = plan.follow.iter().map(|f| (f.1.id, f.2)).collect();
        assert_eq!(after, [(state.keys.id, 120), (text.keys.id, 33)].into());
        assert_eq!(book.cursors_of(server), after);
    }

    #[test]
    fn a_kept_copy_from_another_sync_service_is_read_from_the_start() {
        let server = ServerId::new();
        let state = want(server, Lane::State, true);
        let mut book = Book::new(EntryList::default());
        book.restore(server, Some("wss://old.example.org/sync".into()), [(state.keys.id, 120)].into());
        let plan = book.replan_at([(server, vec![state.clone()])].into(), &HashMap::from([(server, "wss://new.example.org/sync".to_string())]));
        assert_eq!(plan.follow[0].2, 0);
    }

    #[test]
    fn a_kept_copy_waits_until_its_server_is_followed() {
        let (server, other) = (ServerId::new(), ServerId::new());
        let (state, theirs) = (want(server, Lane::State, true), want(other, Lane::State, true));
        let mut book = Book::new(EntryList::default());
        book.restore(server, None, [(state.keys.id, 7)].into());
        book.replan([(other, vec![theirs])].into());
        let plan = book.replan([(server, vec![state])].into());
        assert_eq!(plan.follow[0].2, 7);
    }

    #[test]
    fn a_stream_the_service_holds_less_of_than_we_read_starts_over() {
        let server = ServerId::new();
        let state = want(server, Lane::State, true);
        let mut book = Book::new(EntryList::default());
        book.restore(server, None, [(state.keys.id, 500)].into());
        book.replan([(server, vec![state.clone()])].into());
        book.caught_up(state.keys.id, 0);
        assert_eq!(book.after(state.keys.id), 0);
        assert_eq!(book.take_dirty(), [server].into());
    }

    #[test]
    fn moving_a_stream_forward_marks_its_server_to_be_kept() {
        let server = ServerId::new();
        let state = want(server, Lane::State, true);
        let mut book = Book::new(EntryList::default());
        book.replan([(server, vec![state.clone()])].into());
        assert!(book.take_dirty().is_empty());
        book.advance(state.keys.id, 4);
        assert_eq!(book.take_dirty(), [server].into());
        book.advance(state.keys.id, 4);
        assert!(book.take_dirty().is_empty(), "an entry seen again changes nothing");
        book.caught_up(state.keys.id, 5);
        assert_eq!(book.take_dirty(), [server].into());
        book.advance(StreamId([3; 32]), 9);
        assert!(book.take_dirty().is_empty(), "streams of no server are not kept");
    }
}
