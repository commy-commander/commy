use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use chrono::Utc;
use commy_core::channel_key::{ChannelSecret, KeyId, KeyScope};
use commy_core::{ChannelId, IdentityKey, Message, ServerEvent, ServerId, UserId};
use commy_net::community_streams::{self as streams, Lane};
use commy_net::entry_list::{self, EntryList};
use commy_net::sync_streams::SharedKey;
use commy_view::sync_host::RoomRelay;
use commy_net::sealed::SealKey;
use commy_net::server_wake::AllRings;
use commy_net::{sync_streams, ServerTicket, WirePayload};
use commy_sync::errands::{self, owner_work, ClaimBook, Errand, Instant};
use commy_sync::wire::ErrorCode;
use commy_sync::{AppendError, Pool, StreamId, StreamKeys, SyncClient, SyncEvent};
use commy_view::liveness::{ServiceRota, SERVICE_BEAT, SERVICE_TURNS, SWEEP_EVERY};

const SERVICE_TURN: std::time::Duration = std::time::Duration::from_secs(SERVICE_BEAT.as_secs() / SERVICE_TURNS as u64);
use commy_view::reads::{PrefPiece, ReadMark, ReadView};
use commy_view::saved::{Entry, SavedOp, SavedStore};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use crate::rt::spawn_local;

use super::copy::Resume;
use super::checkpoints::{self, Checkpoints};
use super::Session;
use crate::browser_copy::{Keeping, Unsent};
use crate::client::Applied;
#[derive(Default)]
struct Places {
    sockets: HashMap<ServerId, String>,
    unplaced: HashSet<ServerId>,
    to_learn: Vec<String>,
}

use crate::sync_book::{community_key_record, joined_record, prefs_record, read_record, saved_record, sync_host_record, Book, Change, Record};

const REFRESH_EVERY: Duration = Duration::from_secs(30);
const STORE_WAIT: Duration = Duration::from_secs(5);
const MAX_MARKS_PER_RECORD: usize = 300;
const DEEPEN_POLL: Duration = Duration::from_millis(250);
const JOIN_SEND_WAIT: Duration = Duration::from_secs(120);
const JOIN_SEND_POLL: Duration = Duration::from_millis(500);
const UNSENT_CHECK: Duration = Duration::from_secs(1);
const UNSENT_NOTICE_MS: i64 = 8_000;
const MAX_SENT_BEHIND: usize = 200;

type Answered = (u64, Result<u64, AppendError>);

fn chunks(marks: BTreeMap<String, ReadMark>, size: usize) -> Vec<BTreeMap<String, ReadMark>> {
    let mut out = Vec::new();
    let mut current = BTreeMap::new();
    for (channel, mark) in marks {
        current.insert(channel, mark);
        if current.len() >= size {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn channel_of(change: &WirePayload) -> Option<ChannelId> {
    match streams::lane_of_payload(change)? {
        Lane::Channel(channel) => Some(channel),
        _ => None,
    }
}

fn still_held(kept: impl Iterator<Item = (ServerId, ChannelId)>, holds: impl Fn(ServerId, ChannelId) -> bool) -> usize {
    kept.filter(|(server, channel)| holds(*server, *channel)).count()
}

fn quiet_record(plain: &[u8]) -> bool {
    matches!(Record::parse(plain), Record::Read { .. })
}

pub(super) struct Live {
    pub(super) pool: Pool,
    url: String,
    claims: HashMap<String, ClaimBook<ServerId>>,
    written_hosts: HashMap<ServerId, Option<String>>,
    pub(super) account: StreamId,
    account_live: bool,
    pub(super) keeping: Keeping,
    pub(super) book: Book,
    pub(super) node: [u8; 32],
    greeted: HashSet<ServerId>,
    gone: bool,
    published: streams::CopyLog,
    key_work: HashSet<(ServerId, KeyScope)>,
    pub(super) pictures: Option<String>,
    pub(super) wake: Option<String>,
    pub(super) all_rings: AllRings,
    deepened: HashSet<(ServerId, Option<ChannelId>)>,
    looked_back: HashSet<StreamId>,
    pub(super) checkpoints: Checkpoints,
    unplaced: HashSet<ServerId>,
    answered: mpsc::UnboundedSender<Answered>,
}

impl Live {
    pub(super) fn home(&self) -> &str {
        &self.url
    }

    pub(super) fn socket_of(&self, server: ServerId) -> String {
        self.book.host_of(server).unwrap_or_else(|| self.url.clone())
    }

    pub(super) fn awaits_place(&self, server: ServerId) -> bool {
        self.unplaced.contains(&server)
    }
}

impl Session {
    pub(super) async fn start_sync(self: Rc<Self>, key: SealKey, list: EntryList, resume: Resume) {
        if self.sync.borrow().is_some() {
            return;
        }
        let Some(url) = self.sync_service_url().await else { return };
        if self.sync.borrow().is_some() {
            return;
        }
        let Ok(account) = self.account() else { return };
        let node = *iroh::SecretKey::from_bytes(&self.device_secret(&account)).public().as_bytes();
        let (mut pool, events) = Pool::new(&url);
        let service = url.clone();
        let stream = sync_streams::account_stream(&key);
        let account = stream.id;
        let Resume { home, mut log, unsent, cursors, opened, waiting } = resume;
        let unsent = Unsent::restored(unsent, Utc::now().timestamp_millis(), quiet_record);
        let (answered, answers) = mpsc::unbounded_channel();
        let same_home = home.as_deref() == Some(url.as_str());
        if !same_home {
            log.restart();
        }
        let replay: Vec<Vec<u8>> = log.entries().map(|(_, plain)| plain.to_vec()).collect();
        pool.follow(stream, log.after());
        let pictures = commy_view::pictures::pictures_url(&url);
        let wake = commy_net::server_wake::ring_url(&url);
        *self.sync.borrow_mut() = Some(Live {
            pool,
            url: service,
            claims: HashMap::new(),
            written_hosts: HashMap::new(),
            account,
            account_live: false,
            book: Book::new(list),
            node,
            greeted: HashSet::new(),
            gone: false,
            published: streams::CopyLog::default(),
            key_work: HashSet::new(),
            pictures,
            wake,
            all_rings: AllRings::default(),
            deepened: HashSet::new(),
            looked_back: HashSet::new(),
            keeping: Keeping { log, unsent, saved: opened, ..Default::default() },
            checkpoints: Checkpoints::default(),
            unplaced: HashSet::new(),
            answered,
        });
        if same_home {
            self.restore_cursors(cursors);
        }
        self.replay_account(replay);
        self.resend_unsent();
        self.adopt_shared_profile();
        self.open_waiting(waiting, same_home);
        spawn_local(self.clone().run_sync(events));
        spawn_local(self.clone().tend_copy());
        self.start_away();
        spawn_local(self.clone().tend_sync());
        spawn_local(self.clone().tend_presence());
        spawn_local(self.clone().tend_file_storage());
        spawn_local(self.clone().tend_passes());
        spawn_local(self.clone().tend_unsent(answers));
        self.refresh_sync();
    }

    pub(super) fn watch_for_stall(self: &Rc<Self>) {
        let this = self.clone();
        spawn_local(async move {
            n0_future::time::sleep(crate::sync_stall::STALL_AFTER).await;
            let state = match this.sync.borrow().as_ref() {
                None => crate::sync_stall::SyncState::NotStarted,
                Some(live) if !live.account_live => crate::sync_stall::SyncState::AccountWaiting,
                Some(_) => crate::sync_stall::SyncState::Live,
            };
            if let Some(reason) = crate::sync_stall::reason(state) {
                this.emit("web-sync-stalled", json!({ "reason": reason }));
            }
        });
    }

    pub(super) fn stop_sync(&self) {
        self.sync.borrow_mut().take();
        self.dms.borrow_mut().forget_streams();
        self.stop_away();
    }

    pub(super) fn nudge_sync(&self) {
        if let Some(live) = self.sync.borrow().as_ref() {
            live.pool.nudge();
        }
    }

    async fn run_sync(self: Rc<Self>, mut events: mpsc::UnboundedReceiver<SyncEvent>) {
        while let Some(event) = events.recv().await {
            match event {
                SyncEvent::Entry { stream, seq, plain, .. } if self.on_checkpoint_entry(stream, seq, &plain) => {}
                SyncEvent::CaughtUp { stream, .. } if self.on_checkpoint_caught_up(stream) => {}
                SyncEvent::Refused { stream, .. } if self.on_checkpoint_refused(stream) => {}
                SyncEvent::Entry { stream, seq, at, plain } => self.on_sync_entry(stream, seq, at, &plain),
                SyncEvent::Unreadable { stream, seq } => {
                    self.dms.borrow_mut().advance(stream, seq);
                    if let Some(live) = self.sync.borrow_mut().as_mut() {
                        if stream == live.account {
                            live.keeping.log.skip(seq);
                        }
                        live.book.advance(stream, seq);
                    }
                }
                SyncEvent::CaughtUp { stream, seq } => self.on_sync_caught_up(stream, seq),
                SyncEvent::Signal { stream, plain } => self.on_sync_signal(stream, &plain),
                SyncEvent::Refused { stream, code } => {
                    let removed = self.sync.borrow_mut().as_mut().and_then(|live| match code {
                        ErrorCode::Removed => live.book.note_removed(stream),
                        _ => {
                            live.book.note_refused(stream);
                            None
                        }
                    });
                    if let Some(server) = removed {
                        self.tell_host_removed(server);
                        self.announce_if_loaded();
                    }
                }
                SyncEvent::Disconnected { streams } => {
                    if let Some(live) = self.sync.borrow_mut().as_mut() {
                        live.book.note_lost(&streams);
                    }
                }
                SyncEvent::Connected | SyncEvent::Head { .. } | SyncEvent::CannotWatch { .. } => {}
            }
        }
    }

    fn tell_host_removed(&self, server: ServerId) {
        let name = self.client.borrow().summary(server).map(|s| s.name);
        self.emit("host-removed", json!({ "server": server.to_string(), "name": name }));
        self.emit("servers-changed", Value::Null);
    }

    pub(super) fn answered_by_sync(&self, server: ServerId) -> bool {
        self.sync.borrow().as_ref().is_some_and(|live| live.book.answered(server))
    }

    pub(super) fn host_removed(&self, server: ServerId) -> bool {
        self.sync.borrow().as_ref().is_some_and(|live| live.book.host_removed(server))
    }

    pub(super) fn room_relay_of(&self, server: ServerId) -> Option<RoomRelay> {
        let guard = self.sync.borrow();
        let Some(live) = guard.as_ref() else { return Some(RoomRelay::Ours) };
        if live.awaits_place(server) {
            return None;
        }
        let socket = live.socket_of(server);
        Some(commy_view::sync_host::room_relay(&socket, &live.url, live.pool.greeting_at(&socket).as_ref()))
    }

    pub(super) fn shown_greeting(&self, chosen: Option<&str>) -> (Option<String>, Option<commy_sync::wire::Greeting>) {
        let guard = self.sync.borrow();
        let Some(live) = guard.as_ref() else { return (None, None) };
        let Some(shown) = commy_core::sync_host::chosen_socket(chosen, Some(&live.url)) else { return (None, None) };
        let greeting = live.pool.greeting_at(&shown);
        (Some(shown), greeting)
    }

    async fn tend_sync(self: Rc<Self>) {
        loop {
            n0_future::time::sleep(REFRESH_EVERY).await;
            if self.sync.borrow().is_none() {
                return;
            }
            self.refresh_sync();
            self.end_slow_checkpoint_reads();
            self.tend_away();
            self.record_hosts();
            self.tend_owned();
            self.tend_days();
            self.tend_claims();
            self.follow_room_relay();
        }
    }

    fn tend_claims(self: &Rc<Self>) {
        let Some(root) = self.client.borrow().identity_secret() else { return };
        let owned: HashSet<ServerId> = self.client.borrow().claimable_servers();
        let handed_on: HashSet<ServerId> = self.client.borrow().handed_on_servers();
        let by_host: HashMap<String, (HashSet<ServerId>, HashMap<ServerId, Vec<StreamKeys>>)> = {
            let guard = self.sync.borrow();
            let Some(live) = guard.as_ref() else { return };
            let mut grouped: HashMap<String, (HashSet<ServerId>, HashMap<ServerId, Vec<StreamKeys>>)> = HashMap::new();
            grouped.entry(live.url.clone()).or_default();
            for (server, keys) in live.book.streams_by_server() {
                let checkpoints: Vec<StreamKeys> = keys
                    .iter()
                    .filter(|keys| live.book.route(keys.id).is_some_and(|(_, want)| want.lane == Lane::State))
                    .map(commy_net::checkpoint::keys_for)
                    .collect();
                grouped.entry(live.socket_of(server)).or_default().1.insert(server, keys.into_iter().chain(checkpoints).collect());
            }
            for server in &owned {
                grouped.entry(live.socket_of(*server)).or_default().0.insert(*server);
            }
            grouped
        };
        for (url, (owned, followed)) in by_host {
            self.tend_claims_on(url, root, owned, &handed_on, followed);
        }
    }

    fn tend_claims_on(
        self: &Rc<Self>,
        url: String,
        root: [u8; 32],
        owned: HashSet<ServerId>,
        handed_on: &HashSet<ServerId>,
        followed: HashMap<ServerId, Vec<StreamKeys>>,
    ) {
        let (given, round) = {
            let mut guard = self.sync.borrow_mut();
            let Some(live) = guard.as_mut() else { return };
            let round = live.claims.entry(url.clone()).or_default().round(&url, root, owned, |server| handed_on.contains(server), &followed, Instant::now());
            (live.book.given(), round)
        };
        let mut work = Vec::new();
        for server in round.given_up {
            let streams = self.client.borrow().every_stream(server, &given);
            work.extend(owner_work(&root, &streams, |_| Errand::Release));
        }
        work.extend(round.claims);
        if work.is_empty() {
            return;
        }
        {
            let mut guard = self.sync.borrow_mut();
            let Some(book) = guard.as_mut().and_then(|live| live.claims.get_mut(&url)) else { return };
            book.letting_go(work.iter().filter(|w| w.errand == Errand::Release).map(|w| w.keys.id));
            if !book.start() {
                return;
            }
        }
        let this = self.clone();
        spawn_local(async move {
            let asked: Vec<(StreamId, Errand)> = work.iter().map(|w| (w.keys.id, w.errand)).collect();
            let answered = errands::run(&url, work).await;
            if let Some(book) = this.sync.borrow_mut().as_mut().and_then(|live| live.claims.get_mut(&url)) {
                book.finish(&asked, answered.as_deref().unwrap_or_default(), Instant::now());
            }
        });
    }

    pub(super) fn erase_plan(&self, server: ServerId) -> Option<(String, [u8; 32], Vec<StreamKeys>)> {
        let root = self.client.borrow().identity_secret()?;
        let (url, given) = self.sync.borrow().as_ref().map(|live| (live.socket_of(server), live.book.given()))?;
        let streams = self.client.borrow().every_stream(server, &given);
        (!streams.is_empty()).then_some((url, root, streams))
    }

    pub(super) fn erase_deleted(&self, plan: (String, [u8; 32], Vec<StreamKeys>), notices: Vec<(StreamId, u64)>) {
        let (url, root, keys) = plan;
        let work = owner_work(&root, &keys, |stream| Errand::Erase { through: streams::erase_through(stream, &notices) });
        spawn_local(async move {
            errands::keep_at(&url, work, &errands::ERASE_WAITS).await;
        });
    }

    fn tend_days(self: &Rc<Self>) {
        let joined = self.client.borrow().joined_servers();
        for server in joined {
            let holds = self.sync.borrow().as_ref().is_some_and(|live| live.book.holds_state(server));
            let ready = holds.then(|| self.client.borrow().ready_for_days(server)).flatten();
            if let Some(payload) = ready {
                self.publish(server, &payload);
            }
        }
    }

    fn tend_owned(self: &Rc<Self>) {
        for server in self.client.borrow().owned_servers() {
            let due = {
                let mut guard = self.sync.borrow_mut();
                let Some(live) = guard.as_mut() else { return };
                if !live.book.holds_state(server) {
                    continue;
                }
                let handed = live.book.shared_key(server).is_some();
                let work: HashSet<(ServerId, KeyScope)> = self.client.borrow().key_work(server, handed).into_iter().map(|scope| (server, scope)).collect();
                let due: Vec<KeyScope> = work.iter().filter(|w| live.key_work.contains(w)).map(|(_, scope)| *scope).collect();
                live.key_work.retain(|(sid, _)| *sid != server);
                live.key_work.extend(work);
                due
            };
            for scope in due {
                for payload in self.client.borrow().tend_scope(server, scope) {
                    self.publish(server, &payload);
                }
            }
            self.copy_if_due(server);
        }
    }

    fn copy_if_due(self: &Rc<Self>, server: ServerId) {
        let now = Utc::now().timestamp_millis();
        let writes = {
            let guard = self.sync.borrow();
            let Some(live) = guard.as_ref() else { return };
            let writes = live.book.state_writers(server);
            if writes.is_empty() || !live.published.due(server, &writes, now) {
                return;
            }
            writes
        };
        let copy = self.client.borrow().owner_copy(server);
        if copy.is_empty() {
            return;
        }
        if let Some(live) = self.sync.borrow_mut().as_mut() {
            live.published.wrote(server, &writes, now);
        }
        for payload in &copy {
            self.publish(server, payload);
        }
        self.write_checkpoints(server);
    }

    pub(super) async fn start_group(self: &Rc<Self>) -> Result<ServerId, String> {
        self.start_server("", commy_core::Server::group)
    }

    pub(super) fn start_server(self: &Rc<Self>, name: &str, make: impl FnOnce(UserId) -> commy_core::Server) -> Result<ServerId, String> {
        let (me, identity) = self.client.borrow().me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        if self.sync.borrow().is_none() {
            return Err("Your servers are not unlocked yet".into());
        }
        let server = ServerId::new();
        let mut ticket = ServerTicket::new(server, name, commy_net::node::topic_for(server), Vec::new());
        ticket.owner = Some((me.id, identity.public()));
        let keys = self.client.borrow().start(server, make)?;
        let (id, secret) = self.client.borrow().newest_community_key(server).ok_or("Could not make a key for the server")?;
        let now = Utc::now();
        let entry = entry_list::Entry { name: name.to_string(), ticket: ticket.encode(), since: now };
        let shared = SharedKey::of(id, &secret);
        if let Some(live) = self.sync.borrow_mut().as_mut() {
            live.book.join(server, entry.clone(), shared.clone(), now.timestamp_millis());
            live.greeted.insert(server);
        }
        self.client.borrow_mut().tickets.insert(server, ticket.clone());
        self.append_account(joined_record(server, &entry));
        self.append_account(community_key_record(server, &shared, now.timestamp_millis(), ticket.owner));
        self.refresh_sync();
        if let Some(live) = self.sync.borrow_mut().as_mut() {
            let writes = live.book.writers(server, Lane::State);
            live.published.wrote(server, &writes, now.timestamp_millis());
        }
        let copy = self.client.borrow().owner_copy(server);
        for payload in keys.iter().chain(copy.iter()) {
            self.publish(server, payload);
        }
        self.emit("servers-changed", Value::Null);
        if self.client.borrow().is_group(server) {
            self.emit("dm-changed", json!(server.to_string()));
        }
        Ok(server)
    }

    async fn tend_presence(self: Rc<Self>) {
        let mut beat_due = web_time::Instant::now() + SERVICE_TURN;
        let mut rota = ServiceRota::fresh();
        loop {
            n0_future::time::sleep(SWEEP_EVERY).await;
            if self.sync.borrow().is_none() {
                return;
            }
            if web_time::Instant::now() >= beat_due {
                beat_due = web_time::Instant::now() + SERVICE_TURN;
                self.say_here_in_turn(&mut rota);
            }
            self.expire_status();
            for server in self.client.borrow().sweep_presence(Utc::now().timestamp_millis()) {
                self.emit("server-event", json!(server.to_string()));
            }
        }
    }

    pub(super) fn say_here(&self, server: ServerId) {
        let Some(node) = self.sync.borrow().as_ref().map(|live| live.node) else { return };
        let seat = self.seat_here(server);
        for payload in self.client.borrow().here(server, &node, seat) {
            self.publish(server, &payload);
        }
        self.leave_will(server, &node);
    }

    fn leave_will(&self, server: ServerId, node: &[u8; 32]) {
        let Some(will) = self.client.borrow().will(server) else { return };
        let Some(plain) = streams::encode_signal(*node, &will) else { return };
        for (stream, client) in self.writers(server, Lane::State) {
            client.will(stream, plain.clone());
        }
    }

    fn say_here_in_turn(&self, rota: &mut ServiceRota) {
        let greeted: Vec<ServerId> = match self.sync.borrow_mut().as_mut() {
            Some(live) => {
                live.gone = false;
                live.greeted.iter().copied().collect()
            }
            None => return,
        };
        for server in rota.next_due(greeted) {
            self.say_here(server);
        }
    }

    pub(super) fn say_here_everywhere(&self) {
        let servers: Vec<ServerId> = match self.sync.borrow_mut().as_mut() {
            Some(live) => {
                live.gone = false;
                live.greeted.iter().copied().collect()
            }
            None => return,
        };
        for server in servers {
            self.say_here(server);
        }
    }

    pub(super) fn say_goodbye(&self) {
        match self.sync.borrow_mut().as_mut() {
            Some(live) => live.gone = true,
            None => return,
        }
        for (server, payload) in self.client.borrow().farewell() {
            self.publish(server, &payload);
        }
    }

    pub(super) fn said_goodbye(&self) -> bool {
        self.sync.borrow().as_ref().is_some_and(|live| live.gone)
    }

    pub(super) async fn deepen_history(&self, server: ServerId, channel: Option<ChannelId>, wait: Duration, ready: impl Fn() -> bool) {
        let streams: Vec<StreamId> = {
            let mut guard = self.sync.borrow_mut();
            let Some(live) = guard.as_mut() else { return };
            if live.deepened.contains(&(server, None)) || !live.deepened.insert((server, channel)) {
                return;
            }
            let keys = live.book.deepen(server, channel);
            for k in &keys {
                live.pool.unfollow(k.id);
            }
            let streams = keys.iter().map(|k| k.id).collect();
            if !keys.is_empty() {
                let url = live.socket_of(server);
                live.pool.follow_together_tail_at(&url, keys.into_iter().map(|k| (k, 0)).collect(), None);
            }
            streams
        };
        if streams.is_empty() {
            return;
        }
        let started = Utc::now();
        loop {
            let caught_up = self.sync.borrow().as_ref().is_none_or(|live| streams.iter().all(|s| live.book.is_live(*s)));
            if caught_up || ready() {
                return;
            }
            if (Utc::now() - started).to_std().unwrap_or_default() >= wait {
                return;
            }
            n0_future::time::sleep(DEEPEN_POLL).await;
        }
    }

    fn community_places(&self, wanted: impl Iterator<Item = ServerId>) -> Places {
        let mut places = Places::default();
        let Some(home) = self.sync.borrow().as_ref().map(|live| live.url.clone()) else { return places };
        let loaded = self.client.borrow().sync_hosts();
        let (owners, unproven): (HashMap<ServerId, String>, HashSet<ServerId>) = {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            let owners = servers.iter().filter_map(|(sid, state)| Some((*sid, commy_view::away::owners_away_home(state, &self.origin)?))).collect();
            let unproven = servers.iter().filter(|(_, state)| commy_view::away::owners_home_unproven(state)).map(|(sid, _)| *sid).collect();
            (owners, unproven)
        };
        let invited = self.invited_hosts.borrow().clone();
        let guard = self.sync.borrow();
        let Some(live) = guard.as_ref() else { return places };
        let homes = self.known_homes();
        for server in wanted {
            let chosen = match loaded.get(&server) {
                Some(host) => host.clone(),
                None => invited.get(&server).cloned().or_else(|| live.book.recorded_host(server)),
            };
            let owners_home = owners.get(&server).map(String::as_str);
            let held = unproven.contains(&server).then(|| commy_view::away::held_place(live.book.placed(server), live.book.recorded_host(server).as_deref(), &home)).flatten();
            match commy_view::away::community_place(chosen.as_deref(), owners_home, held.as_deref(), &home, |h| homes.url(h).map(str::to_string)) {
                Some(commy_view::away::Place::At(socket)) if !self.blocks_sync_origin(&socket) => {
                    if socket != home {
                        places.sockets.insert(server, socket);
                    }
                }
                Some(commy_view::away::Place::Unknown(owner_home)) if !self.blocks_sync_origin(&owner_home) => {
                    match commy_view::away::held_place(live.book.placed(server), live.book.recorded_host(server).as_deref(), &home) {
                        Some(socket) if socket == home => {}
                        Some(socket) if !self.blocks_sync_origin(&socket) => {
                            places.sockets.insert(server, socket);
                        }
                        _ => {
                            places.unplaced.insert(server);
                        }
                    }
                    places.to_learn.push(owner_home);
                }
                _ => {
                    places.unplaced.insert(server);
                }
            }
        }
        places
    }

    pub(super) fn place_of(&self, server: ServerId) -> Option<String> {
        let places = self.community_places(std::iter::once(server));
        if places.unplaced.contains(&server) {
            return None;
        }
        places.sockets.get(&server).cloned().or_else(|| self.sync.borrow().as_ref().map(|live| live.url.clone()))
    }

    pub(super) fn refresh_sync(&self) {
        let Some(given) = self.sync.borrow().as_ref().map(|live| live.book.given()) else { return };
        let mut wanted = self.client.borrow().sync_wants(&given, Utc::now().timestamp_millis());
        let places = self.community_places(wanted.keys().copied());
        wanted.retain(|server, _| !places.unplaced.contains(server));
        if !places.to_learn.is_empty() {
            self.away.borrow_mut().wait_for_homes(places.to_learn);
        }
        let sockets = places.sockets;
        let mut guard = self.sync.borrow_mut();
        let Some(live) = guard.as_mut() else { return };
        live.unplaced = places.unplaced;
        let plan = live.book.replan_at(wanted, &sockets);
        for stream in plan.unfollow {
            live.pool.unfollow(stream);
        }
        let mut hosts: HashMap<String, Vec<(Lane, StreamKeys, u64)>> = HashMap::new();
        for (lane, keys, after, host) in plan.follow {
            let url = host.unwrap_or_else(|| live.url.clone());
            let server = live.book.route(keys.id).map(|(server, _)| server);
            match server.filter(|server| live.checkpoints.reads_first(lane, keys.id, !self.client.borrow().has(*server))) {
                Some(server) => checkpoints::start_reading(live, server, keys, &url),
                None => hosts.entry(url).or_default().push((lane, keys, after)),
            }
        }
        for (url, follow) in hosts {
            let (lasting, texts): (Vec<_>, Vec<_>) = follow.into_iter().partition(|(lane, _, _)| *lane == Lane::State);
            for (part, tail) in [(lasting, streams::STATE_TAIL), (texts, streams::FRESH_TAIL)] {
                let part: Vec<_> = part.into_iter().map(|(_, keys, after)| (keys, after)).collect();
                if !part.is_empty() {
                    live.pool.follow_together_tail_at(&url, part, Some(tail));
                }
            }
        }
        drop(guard);
        self.refresh_dms();
    }

    fn record_hosts(&self) {
        let Some(home) = self.sync.borrow().as_ref().map(|live| live.url.clone()) else { return };
        let loaded: Vec<(ServerId, Option<String>)> = self
            .client
            .borrow()
            .sync_hosts()
            .into_iter()
            .filter_map(|(server, chosen)| Some((server, commy_view::away::remembered_host(chosen.as_deref(), self.place_of(server).as_deref(), &home)?)))
            .collect();
        self.write_host_records(loaded);
    }

    fn record_invited_host(&self, server: ServerId) {
        let Some(home) = self.sync.borrow().as_ref().map(|live| live.url.clone()) else { return };
        let invited = self.invited_hosts.borrow().get(&server).cloned();
        if let Some(host) = commy_view::away::remembered_host(invited.as_deref(), None, &home) {
            self.write_host_records(vec![(server, host)]);
        }
    }

    fn write_host_records(&self, loaded: Vec<(ServerId, Option<String>)>) {
        let due: Vec<(ServerId, Option<String>)> = {
            let mut guard = self.sync.borrow_mut();
            let Some(live) = guard.as_mut() else { return };
            let due: Vec<(ServerId, Option<String>)> = loaded
                .into_iter()
                .filter(|(server, host)| crate::sync_book::host_to_record(live.book.recorded(*server), host.as_deref(), live.written_hosts.get(server)))
                .collect();
            for (server, host) in &due {
                live.written_hosts.insert(*server, host.clone());
            }
            due
        };
        let at = Utc::now().timestamp_millis();
        for (server, host) in due {
            let record = sync_host_record(server, host.as_deref(), at);
            if let Some(live) = self.sync.borrow_mut().as_mut() {
                live.book.fold(Record::parse(&record));
            }
            self.append_account(record);
        }
    }

    fn on_sync_entry(self: &Rc<Self>, stream: StreamId, seq: u64, at: i64, plain: &[u8]) {
        let dm = self.dms.borrow().source(stream);
        if let Some(source) = dm {
            self.on_dm_entry(stream, seq, at, source, plain);
            return;
        }
        let routed = {
            let mut guard = self.sync.borrow_mut();
            let Some(live) = guard.as_mut() else { return };
            if stream == live.account {
                live.keeping.log.note(seq, plain);
                let change = live.book.fold(Record::parse(plain));
                let settled = live.account_live;
                drop(guard);
                if settled || change.counts_while_catching_up() {
                    self.on_account_change(change);
                }
                return;
            }
            let Some((server, want)) = live.book.route(stream) else { return };
            live.book.advance(stream, seq);
            (server, want.lane, live.book.is_live(stream), want.days)
        };
        let (server, lane, now_live, days) = routed;
        let opened = match days {
            true => self.client.borrow().day_keys(server).and_then(|keys| streams::open_day_entry(&keys.ring, server, lane, plain)),
            false => Some(plain.to_vec()),
        };
        let Some(payload) = opened.and_then(|plain| streams::decode_entry(&plain, lane)) else { return };
        if !self.client.borrow().has(server) {
            let snapshot = matches!(payload, WirePayload::SyncResponse { .. });
            if snapshot && self.client.borrow().vouched(server, &payload, streams::RETENTION_MS).is_err() {
                return;
            }
            if let Some(live) = self.sync.borrow_mut().as_mut() {
                live.book.park(server, payload);
            }
            if now_live {
                self.adopt(server);
            }
            return;
        }
        self.release_parked(server);
        if matches!(payload, WirePayload::SyncResponse { .. }) {
            if self.client.borrow().learn_from_snapshot(server, &payload) && now_live {
                self.emit("server-event", json!(server.to_string()));
            }
            return;
        }
        let Some((event, action)) = streams::event_of(&payload).map(|(event, action)| (event.clone(), action)) else { return };
        let lanes_changed = streams::changes_lanes(&event);
        let rings = matches!(&event, ServerEvent::MessageCreate { message } if streams::rings(now_live, message.created_at, Utc::now()));
        let applied = self.apply_stored(server, event, action, rings, now_live);
        if lanes_changed && now_live && applied != Applied::Nothing {
            self.refresh_sync();
            self.resend_sent_behind();
        }
    }

    fn replay_account(self: &Rc<Self>, entries: Vec<Vec<u8>>) {
        for plain in entries {
            let change = match self.sync.borrow_mut().as_mut() {
                Some(live) => live.book.fold(Record::parse(&plain)),
                None => return,
            };
            if matches!(change, Change::Partner(..) | Change::Relations(_)) {
                self.on_account_change(change);
            }
        }
    }

    fn on_sync_signal(self: &Rc<Self>, stream: StreamId, plain: &[u8]) {
        let found = {
            let guard = self.sync.borrow();
            let Some(live) = guard.as_ref() else { return };
            let Some((server, want)) = live.book.route(stream) else { return };
            let Some((node, payload)) = streams::decode_signal(plain, want.lane) else { return };
            (node != live.node).then_some((server, node, payload))
        };
        let Some((server, node, payload)) = found else { return };
        let Some((event, action)) = streams::event_of(&payload).map(|(event, action)| (event.clone(), action)) else { return };
        if let ServerEvent::TypingStart { channel, user } = &event {
            if self.client.borrow().admits(server, &event, action) {
                self.emit("typing", json!({ "server": server.to_string(), "channel": channel.to_string(), "user": user.to_string() }));
            }
            return;
        }
        if self.hear_activity(server, &event, action) {
            return;
        }
        let returning = match &event {
            ServerEvent::PresenceUpdate { user, presence } => {
                presence.is_visible_online() && !self.client.borrow().is_shown_online(server, *user)
            }
            _ => false,
        };
        let moved = self.moved_me(server, &event);
        let sibling = self.node_hex().and_then(|ours| self.client.borrow().sibling_greeting(&event, &ours));
        let heard_voice = self.voice_before(server, &event);
        let seat_taken = self.seat_taken_from_another_server(server, &event);
        let changed = self.client.borrow().apply_signal(server, &node, event, action);
        self.hand_over_runs(server, heard_voice);
        if seat_taken {
            self.give_seat_to_sibling();
        }
        if !changed {
            return;
        }
        if let Some(sibling) = sibling {
            self.answer_sibling(server, sibling);
        }
        self.refresh_gates();
        self.follow_voice_move(server, moved);
        self.emit("server-event", json!(server.to_string()));
        if returning && !self.said_goodbye() {
            self.say_here(server);
        }
    }

    fn on_sync_caught_up(self: &Rc<Self>, stream: StreamId, seq: u64) {
        if self.dms.borrow_mut().caught_up(stream, seq) {
            return;
        }
        let (server, state_lane) = {
            let mut guard = self.sync.borrow_mut();
            let Some(live) = guard.as_mut() else { return };
            if stream == live.account {
                if seq < live.keeping.log.after() {
                    live.keeping.log.restart();
                }
                let settled = std::mem::replace(&mut live.account_live, true);
                drop(guard);
                if !settled {
                    self.on_account_change(Change::Servers);
                    self.share_plex_link_if_newer();
                }
                return;
            }
            if !live.book.caught_up(stream, seq) {
                return;
            }
            let Some((server, want)) = live.book.route(stream) else { return };
            (server, want.lane == Lane::State)
        };
        if self.client.borrow().has(server) {
            self.release_parked(server);
            self.resend_sent_behind();
            if self.writes_behind(server) {
                self.tell_if_invite_shut(server);
            }
            let greet = state_lane
                && self.sync.borrow_mut().as_mut().is_some_and(|live| !live.gone && live.greeted.insert(server));
            if greet {
                self.say_here(server);
            }
            self.emit("server-event", json!(server.to_string()));
            self.refresh_sync();
            if state_lane {
                self.copy_if_due(server);
            }
            self.follow_owner(server);
            self.retire_if_gone(server);
        } else {
            self.adopt(server);
            if state_lane && !self.client.borrow().has(server) {
                self.look_back_for_copy(server, stream, seq);
            }
        }
        if state_lane {
            self.announce_if_loaded();
        }
    }

    fn look_back_for_copy(&self, server: ServerId, stream: StreamId, seq: u64) {
        if !crate::sync_book::tail_may_hide_copy(seq, streams::STATE_TAIL) {
            return;
        }
        {
            let mut guard = self.sync.borrow_mut();
            let Some(live) = guard.as_mut() else { return };
            if !live.looked_back.insert(stream) {
                return;
            }
            let Some(keys) = live.book.rewind(stream) else { return };
            let url = live.socket_of(server);
            live.pool.unfollow(stream);
            live.pool.follow_together_tail_at(&url, vec![(keys, 0)], None);
        }
        self.emit("web-server-look-back", json!({ "server": server.to_string(), "seq": seq }));
    }

    pub(super) fn take_kept_list(self: &Rc<Self>, list: EntryList) {
        let change = self.sync.borrow_mut().as_mut().map(|live| live.book.fold(Record::Servers { list: Box::new(list) }));
        if let Some(change) = change {
            self.on_account_change(change);
        }
    }

    fn on_account_change(self: &Rc<Self>, change: Change) {
        match change {
            Change::Nothing => {}
            Change::Keys => {
                self.adopt_owners();
                self.refresh_sync();
            }
            Change::Servers => self.follow_server_list(),
            Change::Read(changed) => {
                let view = self.sync.borrow().as_ref().map(|live| self.client.borrow().read_view(live.book.reads(), Some(&changed)));
                if let Some(view) = view {
                    self.emit("read-state-changed", json!(view));
                }
            }
            Change::Prefs(set) => self.emit("sync-prefs-changed", json!(set)),
            Change::Saved => self.emit("saved-changed", json!(self.saved())),
            Change::Partner(profile, at, accepted) => self.adopt_partner(*profile, at, accepted),
            Change::Relations(set) => self.adopt_relations(set),
            Change::PlexLink(token, at) => self.adopt_plex_link(token, at),
        }
    }

    pub(super) fn read_view(&self, only: Option<&[String]>) -> ReadView {
        let guard = self.sync.borrow();
        let reads = guard.as_ref().map(|live| live.book.reads().clone()).unwrap_or_default();
        self.client.borrow().read_view(&reads, only)
    }

    pub(super) fn note_reads(&self, marks: BTreeMap<String, ReadMark>) {
        let changed = {
            let mut guard = self.sync.borrow_mut();
            let Some(live) = guard.as_mut() else { return };
            let changed = live.book.note_reads(marks);
            changed.iter().filter_map(|c| live.book.reads().channels.get(c).map(|m| (c.clone(), m.clone()))).collect::<BTreeMap<_, _>>()
        };
        for chunk in chunks(changed, MAX_MARKS_PER_RECORD) {
            self.append_account(read_record(&chunk));
        }
    }

    pub(super) fn prefs(&self) -> BTreeMap<String, PrefPiece> {
        self.sync.borrow().as_ref().map(|live| live.book.prefs().clone()).unwrap_or_default()
    }

    pub(super) fn note_prefs(&self, set: BTreeMap<String, PrefPiece>) {
        let taken = match self.sync.borrow_mut().as_mut() {
            Some(live) => live.book.note_prefs(set),
            None => return,
        };
        if !taken.is_empty() {
            self.append_account(prefs_record(&taken));
        }
    }

    pub(super) fn saved(&self) -> SavedStore {
        let saved = self.sync.borrow().as_ref().map(|live| live.book.saved().clone()).unwrap_or_default();
        SavedStore { reminders: self.reminders(), ..saved }
    }

    pub(super) fn set_saved(&self, entry: Entry, saved: bool) -> Result<SavedStore, String> {
        let at = Utc::now().timestamp_millis();
        let message = entry.message.clone();
        let mut draft = SavedStore::default();
        draft.set_saved(entry, saved, at);
        let kept = draft.saved.into_iter().next().filter(|_| saved);
        let op = SavedOp { message, at, saved: kept };
        let taken = match self.sync.borrow_mut().as_mut() {
            Some(live) => live.book.note_saved(vec![op]),
            None => return Err("Your servers are not unlocked yet".into()),
        };
        if !taken.is_empty() {
            self.append_account(saved_record(&taken));
        }
        Ok(self.saved())
    }

    pub(super) fn append_account(&self, plain: Vec<u8>) {
        let id = match self.sync.borrow_mut().as_mut() {
            Some(live) => live.keeping.unsent.add(plain.clone(), Utc::now().timestamp_millis(), quiet_record(&plain)),
            None => return,
        };
        self.send_unsent(id, plain);
    }

    fn send_unsent(&self, id: u64, plain: Vec<u8>) {
        let found = self.sync.borrow().as_ref().and_then(|live| Some((live.account, live.pool.client_for(live.account)?, live.answered.clone())));
        let Some((stream, client, answered)) = found else { return };
        spawn_local(async move {
            let result = client.append(stream, plain).await;
            let _ = answered.send((id, result));
        });
    }

    fn resend_unsent(self: &Rc<Self>) {
        let held: Vec<(u64, Vec<u8>)> = match self.sync.borrow().as_ref() {
            Some(live) => live.keeping.unsent.entries().map(|(id, plain)| (id, plain.to_vec())).collect(),
            None => return,
        };
        for (id, plain) in held {
            let change = match self.sync.borrow_mut().as_mut() {
                Some(live) => live.book.fold(Record::parse(&plain)),
                None => return,
            };
            if matches!(change, Change::Partner(..) | Change::Relations(_)) {
                self.on_account_change(change);
            }
            self.send_unsent(id, plain);
        }
    }

    async fn tend_unsent(self: Rc<Self>, mut answers: mpsc::UnboundedReceiver<Answered>) {
        loop {
            let answer = n0_future::time::timeout(UNSENT_CHECK, answers.recv()).await;
            if self.sync.borrow().is_none() {
                return;
            }
            match answer {
                Ok(Some((id, result))) => self.on_unsent_answer(id, result),
                Ok(None) => return,
                Err(_) => {}
            }
            self.tell_unsent();
            self.keep_unsent();
        }
    }

    fn on_unsent_answer(&self, id: u64, result: Result<u64, AppendError>) {
        let refused = match &result {
            Ok(_) => None,
            Err(AppendError::Refused(code)) => Some(format!("{code:?}")),
            Err(AppendError::Seal(_)) => Some("Seal".to_string()),
            Err(AppendError::NotFollowed | AppendError::Stopped) => return,
        };
        if let Some(live) = self.sync.borrow_mut().as_mut() {
            live.keeping.unsent.sent(id);
        }
        if let Some(code) = refused {
            self.emit("account-refused", json!({ "code": code }));
        }
    }

    fn tell_unsent(&self) {
        let news = self.sync.borrow_mut().as_mut().and_then(|live| live.keeping.unsent.news(Utc::now().timestamp_millis(), UNSENT_NOTICE_MS));
        if let Some(waiting) = news {
            self.emit("account-unsent", json!({ "waiting": waiting }));
        }
    }

    fn keep_unsent(self: &Rc<Self>) {
        let Some(key) = self.status.borrow().key.clone() else { return };
        let writes = match self.sync.borrow_mut().as_mut() {
            Some(live) => {
                let account = live.account;
                live.keeping.unsent.writes(&key, account)
            }
            None => return,
        };
        if writes.is_empty() {
            return;
        }
        let this = self.clone();
        spawn_local(async move {
            let kept = this.write_copy(writes).await;
            if let Some(live) = this.sync.borrow_mut().as_mut() {
                live.keeping.unsent.written(kept);
            }
        });
    }

    pub(super) fn bring_back_server(self: &Rc<Self>, server: ServerId, raw: &str) -> bool {
        let Ok(mut ticket) = ServerTicket::decode(raw) else { return false };
        let (key, owner) = match self.sync.borrow().as_ref() {
            Some(live) => (live.book.shared_key(server).and_then(|key| key.open()), live.book.owner(server)),
            None => return false,
        };
        let Some(key) = key else { return false };
        ticket.owner = owner.or(ticket.owner);
        if ticket.owner.is_none() {
            return false;
        }
        self.join_group(&ticket.encode(), Some(key), true);
        self.sync.borrow().as_ref().is_some_and(|live| live.book.listed().contains(&server))
    }

    pub(super) fn join_group(self: &Rc<Self>, raw: &str, key: Option<(KeyId, ChannelSecret)>, asked: bool) {
        let Ok(ticket) = ServerTicket::decode(raw) else { return };
        let Some((id, secret)) = key else { return };
        let server = ticket.server_id;
        if ticket.owner.is_none() || self.client.borrow().has(server) {
            return;
        }
        let now = Utc::now();
        let entry = entry_list::Entry { name: ticket.server_name.clone(), ticket: raw.to_string(), since: now };
        let shared = SharedKey::of(id, &secret);
        let listed = self.client.borrow().tickets.contains_key(&server);
        let (joined, keyed) = match self.sync.borrow_mut().as_mut() {
            Some(live) => {
                let joined = if asked {
                    live.book.rejoin(server, entry.clone(), shared.clone(), now.timestamp_millis())
                } else {
                    !listed && live.book.join(server, entry.clone(), shared.clone(), now.timestamp_millis())
                };
                let keyed = if asked {
                    live.book.take_key(server, shared.clone(), now.timestamp_millis())
                } else {
                    live.book.offer_key(server, shared.clone(), now.timestamp_millis())
                };
                (joined, keyed)
            }
            None => return,
        };
        if !joined && !keyed && !asked {
            return;
        }
        if joined {
            self.client.borrow_mut().tickets.insert(server, ticket.clone());
            self.append_account(joined_record(server, &entry));
            spawn_local(self.clone().load_servers(vec![ticket.clone()]));
        }
        self.append_account(community_key_record(server, &shared, now.timestamp_millis(), ticket.owner));
        self.record_invited_host(server);
        self.refresh_sync();
        let details = self.dms.borrow().safety.profile_policy.shows_details_to_servers();
        let state = streams::bootstrap(server, id, &secret).keys.id;
        let payload = self.client.borrow().join_payload(server, details);
        if let Some(plain) = payload.as_ref().and_then(streams::encode_entry) {
            spawn_local(self.clone().send_join(server, state, plain));
        }
    }

    async fn send_join(self: Rc<Self>, server: ServerId, state: StreamId, plain: Vec<u8>) {
        let deadline = web_time::Instant::now() + JOIN_SEND_WAIT;
        while web_time::Instant::now() < deadline {
            let client = self.sync.borrow().as_ref().and_then(|live| live.pool.client_for(state));
            if let Some(client) = client {
                if client.append(state, plain.clone()).await.is_ok() {
                    return;
                }
            }
            if self.sync.borrow().is_none() {
                return;
            }
            n0_future::time::sleep(JOIN_SEND_POLL).await;
        }
        self.emit("web-join-unsent", json!({ "server": server.to_string() }));
    }

    fn adopt_owners(&self) {
        let owners: Vec<(ServerId, (UserId, IdentityKey))> = {
            let sync = self.sync.borrow();
            let Some(live) = sync.as_ref() else { return };
            self.client.borrow().tickets.keys().filter_map(|server| Some((*server, live.book.owner(*server)?))).collect()
        };
        let mut client = self.client.borrow_mut();
        for (server, owner) in owners {
            client.adopt_owner(server, owner);
        }
    }

    pub(super) fn follow_owner(&self, server: ServerId) {
        let Some(owner) = self.client.borrow_mut().follow_owner(server) else { return };
        let shared = self.sync.borrow().as_ref().and_then(|live| live.book.shared_key(server));
        if let Some(shared) = shared {
            self.append_account(community_key_record(server, &shared, Utc::now().timestamp_millis(), Some(owner)));
        }
    }

    fn follow_server_list(self: &Rc<Self>) {
        self.adopt_shared_profile();
        let Some(tickets) = self.sync.borrow().as_ref().map(|live| live.book.tickets()) else { return };
        let (added, removed) = {
            let mut client = self.client.borrow_mut();
            let removed: Vec<ServerId> = client.tickets.keys().filter(|id| !tickets.contains_key(id)).copied().collect();
            for server in &removed {
                client.forget(*server);
            }
            let added: Vec<ServerTicket> = tickets.into_values().filter(|t| !client.tickets.contains_key(&t.server_id)).collect();
            for ticket in &added {
                client.tickets.insert(ticket.server_id, ticket.clone());
            }
            (added, removed)
        };
        if !removed.is_empty() {
            let this = self.clone();
            spawn_local(async move {
                if let Some(node) = this.node.lock().await.as_mut() {
                    for server in removed {
                        node.leave_server(server);
                    }
                }
                this.emit("servers-changed", Value::Null);
            });
        }
        if !added.is_empty() {
            spawn_local(self.clone().load_servers(added));
        }
        self.refresh_sync();
    }

    fn adopt(self: &Rc<Self>, server: ServerId) {
        let Some((snapshot, joined)) =
            self.sync.borrow_mut().as_mut().and_then(|live| Some((live.book.take_snapshot(server)?, live.book.joined_ms(server))))
        else {
            return;
        };
        if self.client.borrow().install_service_snapshot(server, snapshot, joined) != Ok(true) {
            return;
        }
        self.adopted(server);
    }

    pub(super) fn adopted(self: &Rc<Self>, server: ServerId) {
        if let Some(live) = self.sync.borrow_mut().as_mut() {
            live.book.touch(server);
        }
        self.release_parked(server);
        self.emit("servers-changed", Value::Null);
        self.emit("server-event", json!(server.to_string()));
        if self.client.borrow().is_group(server) {
            self.emit("dm-changed", json!(server.to_string()));
        }
        self.announce_if_loaded();
        self.refresh_sync();
        if self.sync.borrow_mut().as_mut().is_some_and(|live| !live.gone && live.greeted.insert(server)) {
            self.say_here(server);
        }
    }

    pub(super) fn release_parked(self: &Rc<Self>, server: ServerId) {
        let parked = self.sync.borrow_mut().as_mut().map(|live| {
            live.book.take_snapshot(server);
            live.book.take_parked(server)
        });
        for payload in parked.unwrap_or_default() {
            if let Some((event, action)) = streams::event_of(&payload) {
                self.apply_stored(server, event.clone(), action, false, false);
            }
        }
    }

    fn writers(&self, server: ServerId, lane: Lane) -> Vec<(StreamId, SyncClient)> {
        let guard = self.sync.borrow();
        let Some(live) = guard.as_ref() else { return Vec::new() };
        live.book.writers(server, lane).into_iter().filter_map(|stream| Some((stream, live.pool.client_for(stream)?))).collect()
    }

    fn state_streams(&self, server: ServerId) -> Vec<(StreamId, SyncClient)> {
        let guard = self.sync.borrow();
        let Some(live) = guard.as_ref() else { return Vec::new() };
        live.book.state_streams(server).into_iter().filter_map(|stream| Some((stream, live.pool.client_for(stream)?))).collect()
    }

    fn writes_behind(&self, server: ServerId) -> bool {
        let given = self.sync.borrow().as_ref().and_then(|live| live.book.given().remove(&server));
        self.client.borrow().writes_behind(server, given)
    }

    fn holds_messages_in(&self, server: ServerId, channel: ChannelId) -> bool {
        let given = self.sync.borrow().as_ref().and_then(|live| live.book.given().remove(&server));
        self.client.borrow().holds_messages_in(server, channel, given)
    }

    fn tell_if_invite_shut(&self, server: ServerId) {
        let given = self.sync.borrow().as_ref().and_then(|live| live.book.given().remove(&server)).map(|(key, _)| key);
        let Some(name) = given.and_then(|key| self.client.borrow().shut_invite_server_name(server, key)) else { return };
        if self.told_invite_shut.borrow_mut().insert(server) {
            self.emit("invite-shut", json!({ "server": server.to_string(), "name": name }));
        }
    }

    fn hold_sent_behind(&self, server: ServerId, message: Message) {
        self.tell_if_invite_shut(server);
        let mut held = self.sent_behind.borrow_mut();
        held.retain(|(_, kept)| kept.id != message.id);
        held.push((server, message));
        let excess = held.len().saturating_sub(MAX_SENT_BEHIND);
        held.drain(..excess);
    }

    pub(super) fn resend_sent_behind(self: &Rc<Self>) {
        let due: Vec<(ServerId, Message)> = {
            let mut held = self.sent_behind.borrow_mut();
            let (due, waiting) = std::mem::take(&mut *held).into_iter().partition(|(server, _)| !self.writes_behind(*server));
            *held = waiting;
            due
        };
        for (server, message) in due {
            self.send_to_service(server, &message);
        }
        let changes = std::mem::take(&mut *self.held_changes.borrow_mut());
        for (server, change) in changes {
            self.publish(server, &change);
        }
    }

    pub fn waiting_messages(&self) -> usize {
        if self.sync.borrow().is_none() {
            return 0;
        }
        let messages: Vec<_> = self.sent_behind.borrow().iter().map(|(server, message)| (*server, message.channel)).collect();
        let changes: Vec<_> = self.held_changes.borrow().iter().filter_map(|(server, change)| Some((*server, channel_of(change)?))).collect();
        let held = messages.into_iter().chain(changes);
        self.sending.borrow().len() + still_held(held, |server, channel| self.holds_messages_in(server, channel))
    }

    fn hold_change(&self, server: ServerId, change: &WirePayload) {
        let mut held = self.held_changes.borrow_mut();
        held.push((server, change.clone()));
        let excess = held.len().saturating_sub(MAX_SENT_BEHIND);
        held.drain(..excess);
    }

    fn sealed_for(&self, server: ServerId, lane: Lane, writers: Vec<(StreamId, SyncClient)>, plain: &[u8]) -> Vec<(StreamId, SyncClient, Vec<u8>)> {
        let days: Vec<bool> = {
            let guard = self.sync.borrow();
            let Some(live) = guard.as_ref() else { return Vec::new() };
            writers.iter().map(|(stream, _)| live.book.route(*stream).is_some_and(|(_, want)| want.days)).collect()
        };
        let sealer = days.contains(&true).then(|| self.client.borrow().day_keys(server).and_then(|keys| keys.sealer)).flatten();
        let now = Utc::now().timestamp_millis();
        writers
            .into_iter()
            .zip(days)
            .filter_map(|((stream, client), days)| {
                let body = match days {
                    true => streams::seal_day_entry(sealer.as_ref()?, server, lane, plain, now)?,
                    false => plain.to_vec(),
                };
                Some((stream, client, body))
            })
            .collect()
    }

    fn store_writers(&self, server: ServerId, lane: Lane) -> Vec<(StreamId, SyncClient)> {
        let found = self.writers(server, lane);
        if !found.is_empty() {
            return found;
        }
        self.refresh_sync();
        self.writers(server, lane)
    }

    pub(super) async fn publish_stored(&self, server: ServerId, payload: &WirePayload) -> Vec<(StreamId, u64)> {
        let Some(lane) = streams::lane_of_payload(payload) else {
            self.publish(server, payload);
            return Vec::new();
        };
        let Some(plain) = streams::encode_entry(payload) else { return Vec::new() };
        let mut stored = Vec::new();
        for (stream, client, body) in self.sealed_for(server, lane, self.store_writers(server, lane), &plain) {
            if let Ok(Ok(seq)) = n0_future::time::timeout(STORE_WAIT, client.append(stream, body)).await {
                stored.push((stream, seq));
            }
        }
        stored
    }

    pub(super) fn publish(&self, server: ServerId, payload: &WirePayload) {
        if let Some(lane) = streams::lane_of_payload(payload) {
            let Some(plain) = streams::encode_entry(payload) else { return };
            let key_event = streams::event_of(payload).is_some_and(|(event, _)| streams::is_key_event(event));
            if matches!(lane, Lane::Channel(channel) if self.holds_messages_in(server, channel)) {
                self.hold_change(server, payload);
                return;
            }
            let targets = match key_event {
                true => self.state_streams(server),
                false => self.store_writers(server, lane),
            };
            for (stream, client, body) in self.sealed_for(server, lane, targets, &plain) {
                spawn_local(async move {
                    let _ = client.append(stream, body).await;
                });
            }
            if streams::event_of(payload).is_some_and(|(event, _)| streams::changes_lanes(event)) {
                self.refresh_sync();
            }
            return;
        }
        let Some((event, _)) = streams::event_of(payload) else { return };
        let Some(node) = self.sync.borrow().as_ref().map(|live| live.node) else { return };
        let Some(plain) = streams::encode_signal(node, payload) else { return };
        for (stream, client) in self.writers(server, streams::signal_lane(event)) {
            client.signal(stream, plain.clone());
        }
    }

    pub(super) fn send_to_service(self: &Rc<Self>, server: ServerId, message: &Message) {
        if self.holds_messages_in(server, message.channel) {
            self.hold_sent_behind(server, message.clone());
            return;
        }
        let payload = WirePayload::Event(ServerEvent::MessageCreate { message: message.clone() });
        let Some(plain) = streams::encode_entry(&payload) else { return };
        let lane = Lane::Channel(message.channel);
        let writers = self.sealed_for(server, lane, self.store_writers(server, lane), &plain);
        if writers.is_empty() {
            return;
        }
        let (tags, preview) = self.server_wake_tags(server, message);
        let behind = self.writes_behind(server);
        let (this, kept) = (self.clone(), message.clone());
        self.sending.borrow_mut().insert(kept.id);
        spawn_local(async move {
            let mut stored = false;
            for (stream, client, body) in writers {
                stored |= client.append(stream, body).await.is_ok();
            }
            this.sending.borrow_mut().remove(&kept.id);
            if stored && behind {
                this.hold_sent_behind(server, kept);
            } else if stored {
                this.settle_delivered(server, &[kept.id]);
                this.ring_server_wake_everywhere(tags, preview);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_message_counts_as_waiting_only_while_its_channel_is_held() {
        let (home, other) = (ServerId::new(), ServerId::new());
        let (general, private) = (ChannelId::new(), ChannelId::new());
        let kept = [(home, general), (home, private), (other, general)];
        let held = |server, channel| server == home && channel == general;
        assert_eq!(still_held(kept.into_iter(), held), 1);
        assert_eq!(still_held(kept.into_iter(), |_, _| false), 0, "the newest key arrived");
    }

    #[test]
    fn a_kept_change_belongs_to_the_channel_it_was_made_in() {
        let channel = ChannelId::new();
        let edit = ServerEvent::MessageEdit {
            channel,
            message: commy_core::MessageId::new(),
            content: "hello".into(),
            edited_at: Utc::now(),
            sig: commy_core::Identity::generate().sign(b"hello"),
        };
        assert_eq!(channel_of(&WirePayload::Event(edit)), Some(channel));
    }
}
