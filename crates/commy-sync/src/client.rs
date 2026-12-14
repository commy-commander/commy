use std::collections::{HashMap, VecDeque};

use n0_future::time::{self, Duration, Instant};
use tokio::sync::{mpsc, oneshot};

use crate::pass::{Pass, Wallet};
use crate::server_clock::{self, Reading};
use crate::stream::{SealError, StreamId, StreamKeys, APPEND_NONCE_BYTES};
use crate::wire::{
    ClientFrame, ErrorCode, Greeting, OpenRequest, ServerFrame, WatchRequest, KEEPALIVE_SECS, MAX_STREAMS_PER_CONNECTION, MAX_WATCHES_PER_FRAME, OPEN_MANY_SINCE, SIGNALS_SINCE,
    WATCH_SINCE, WILLS_SINCE,
};

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
#[path = "client/native.rs"]
pub(crate) mod socket;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
#[path = "client/browser.rs"]
pub(crate) mod socket;

use socket::{Incoming, Socket};

const RECONNECT_STEPS_MS: [u64; 6] = [500, 2_000, 5_000, 10_000, 30_000, 60_000];
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const SILENCE_LIMIT: Duration = Duration::from_secs(KEEPALIVE_SECS * 2 + 10);
const RETRY_AFTER_DEFAULT_MS: u64 = 2_000;
const HELLO_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    Connected,
    Disconnected { streams: Vec<StreamId> },
    Entry { stream: StreamId, seq: u64, at: i64, plain: Vec<u8> },
    Unreadable { stream: StreamId, seq: u64 },
    CaughtUp { stream: StreamId, seq: u64 },
    Refused { stream: StreamId, code: ErrorCode },
    Signal { stream: StreamId, plain: Vec<u8> },
    Head { stream: StreamId, head: u64 },
    CannotWatch { streams: Vec<StreamId> },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AppendError {
    #[error(transparent)]
    Seal(#[from] SealError),
    #[error("the stream is not followed")]
    NotFollowed,
    #[error("the sync service refused the entry: {0:?}")]
    Refused(ErrorCode),
    #[error("the sync client stopped")]
    Stopped,
}

type Reply = oneshot::Sender<Result<u64, AppendError>>;

enum Command {
    Follow { keys: Box<StreamKeys>, after: u64, tail: Option<u32> },
    Unfollow { stream: StreamId },
    Watch { keys: Vec<StreamKeys> },
    Unwatch { stream: StreamId },
    Append { stream: StreamId, plain: Vec<u8>, reply: Reply },
    Signal { stream: StreamId, plain: Vec<u8> },
    Will { stream: StreamId, plain: Vec<u8> },
    Nudge,
    Carry(Purse),
}

type Heard = std::sync::Arc<std::sync::Mutex<Option<Greeting>>>;

pub type Purse = std::sync::Arc<dyn Fn(&str) -> Option<Pass> + Send + Sync>;

static EVERYWHERE: std::sync::RwLock<Option<Purse>> = std::sync::RwLock::new(None);

pub fn carry_everywhere(purse: Option<Purse>) {
    *EVERYWHERE.write().unwrap() = purse;
}

fn purse_everywhere() -> Option<Purse> {
    EVERYWHERE.read().unwrap().clone()
}

#[derive(Clone)]
pub struct Keeper {
    wallet: std::sync::Arc<std::sync::Mutex<Wallet>>,
    low: std::sync::Arc<tokio::sync::Notify>,
    clock: fn() -> i64,
}

impl Keeper {
    pub fn new(wallet: Wallet, clock: fn() -> i64) -> Self {
        Self { wallet: std::sync::Arc::new(std::sync::Mutex::new(wallet)), low: std::sync::Arc::default(), clock }
    }

    pub fn purse(&self) -> Purse {
        let keeper = self.clone();
        std::sync::Arc::new(move |issuer: &str| {
            let now = (keeper.clock)();
            let mut wallet = keeper.wallet.lock().unwrap();
            let pass = wallet.take(issuer, now);
            if wallet.wanted(now) > 0 {
                keeper.low.notify_one();
            }
            pass
        })
    }

    pub fn wanted(&self) -> usize {
        self.wallet.lock().unwrap().wanted((self.clock)())
    }

    pub async fn until_low(&self) {
        if self.wanted() == 0 {
            self.low.notified().await;
        }
    }

    pub fn add(&self, passes: Vec<Pass>) {
        self.wallet.lock().unwrap().add(passes, (self.clock)());
    }

    pub fn wallet(&self) -> Wallet {
        self.wallet.lock().unwrap().clone()
    }
}

#[derive(Clone)]
pub struct SyncClient {
    commands: mpsc::UnboundedSender<Command>,
    heard: Heard,
}

impl SyncClient {
    pub fn spawn(url: impl Into<String>) -> (SyncClient, mpsc::UnboundedReceiver<SyncEvent>) {
        let (commands, inbox) = mpsc::unbounded_channel();
        let (events, received) = mpsc::unbounded_channel();
        let heard = Heard::default();
        n0_future::task::spawn(Link::new(url.into(), events, heard.clone()).run(inbox));
        (SyncClient { commands, heard }, received)
    }

    pub fn greeting(&self) -> Option<Greeting> {
        self.heard.lock().unwrap().clone()
    }

    pub fn follow(&self, keys: StreamKeys, after: u64) {
        self.follow_tail(keys, after, None);
    }

    pub fn follow_tail(&self, keys: StreamKeys, after: u64, tail: Option<u32>) {
        let _ = self.commands.send(Command::Follow { keys: Box::new(keys), after, tail });
    }

    pub fn unfollow(&self, stream: StreamId) {
        let _ = self.commands.send(Command::Unfollow { stream });
    }

    pub fn watch(&self, keys: Vec<StreamKeys>) {
        let _ = self.commands.send(Command::Watch { keys });
    }

    pub fn unwatch(&self, stream: StreamId) {
        let _ = self.commands.send(Command::Unwatch { stream });
    }

    pub async fn append(&self, stream: StreamId, plain: Vec<u8>) -> Result<u64, AppendError> {
        let (reply, answer) = oneshot::channel();
        self.commands.send(Command::Append { stream, plain, reply }).map_err(|_| AppendError::Stopped)?;
        answer.await.map_err(|_| AppendError::Stopped)?
    }

    pub fn signal(&self, stream: StreamId, plain: Vec<u8>) {
        let _ = self.commands.send(Command::Signal { stream, plain });
    }

    pub fn will(&self, stream: StreamId, plain: Vec<u8>) {
        let _ = self.commands.send(Command::Will { stream, plain });
    }

    pub fn nudge(&self) {
        let _ = self.commands.send(Command::Nudge);
    }

    pub fn carry(&self, purse: Purse) {
        let _ = self.commands.send(Command::Carry(purse));
    }

    pub fn is_running(&self) -> bool {
        !self.commands.is_closed()
    }
}

struct Followed {
    keys: StreamKeys,
    after: u64,
    tail: Option<u32>,
    will: Option<Vec<u8>>,
    written: bool,
    pass: Option<Pass>,
}

impl Followed {
    fn wants_pass(&self) -> bool {
        !self.written && self.after == 0
    }

    fn open(&self) -> ClientFrame {
        ClientFrame::open_tail(&self.keys, self.after, self.tail)
    }

    fn open_request(&self) -> OpenRequest {
        OpenRequest::of(&self.keys, self.after, self.tail)
    }

    fn last_word(&self) -> Option<ClientFrame> {
        let body = self.keys.seal(self.will.as_ref()?).ok()?;
        Some(ClientFrame::will(&self.keys, rand::random(), body))
    }
}

struct Pending {
    frame: ClientFrame,
    reply: Reply,
    not_before: Instant,
}

struct Link {
    url: String,
    events: mpsc::UnboundedSender<SyncEvent>,
    streams: HashMap<StreamId, Followed>,
    watched: HashMap<StreamId, StreamKeys>,
    pending: HashMap<[u8; APPEND_NONCE_BYTES], Pending>,
    reopen: HashMap<StreamId, Instant>,
    protocol: u32,
    wills_due: bool,
    heard: Heard,
    purse: Option<Purse>,
    passes_from: Option<String>,
    pings: VecDeque<Instant>,
}

enum Ended {
    Lost,
    Stopped,
}

impl Link {
    fn new(url: String, events: mpsc::UnboundedSender<SyncEvent>, heard: Heard) -> Self {
        Self { url, events, streams: HashMap::new(), watched: HashMap::new(), pending: HashMap::new(), reopen: HashMap::new(), protocol: 0, wills_due: false, heard, purse: None, passes_from: None, pings: VecDeque::new() }
    }

    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Command>) {
        let mut failures = 0usize;
        loop {
            if self.streams.is_empty() && self.watched.is_empty() && self.pending.is_empty() {
                match inbox.recv().await {
                    Some(command) => self.take(command, None).await,
                    None => return,
                }
                while let Ok(command) = inbox.try_recv() {
                    self.take(command, None).await;
                }
                continue;
            }
            match Socket::connect(&self.url).await {
                Ok(socket) => {
                    failures = 0;
                    let _ = self.events.send(SyncEvent::Connected);
                    let ended = self.serve(socket, &mut inbox).await;
                    let _ = self.events.send(SyncEvent::Disconnected { streams: self.streams.keys().copied().collect() });
                    if matches!(ended, Ended::Stopped) {
                        return;
                    }
                }
                Err(e) => {
                    tracing::debug!("sync service unreachable: {e}");
                    failures += 1;
                }
            }
            let wait = reconnect_delay(failures);
            let deadline = Instant::now() + wait;
            loop {
                tokio::select! {
                    _ = time::sleep_until(deadline) => break,
                    command = inbox.recv() => match command {
                        Some(Command::Nudge) => {
                            failures = 0;
                            break;
                        }
                        Some(command) => self.take(command, None).await,
                        None => return,
                    },
                }
            }
        }
    }

    async fn serve(&mut self, mut socket: Socket, inbox: &mut mpsc::UnboundedReceiver<Command>) -> Ended {
        self.protocol = 0;
        self.wills_due = false;
        self.pings.clear();
        if !self.await_hello(&mut socket).await {
            return Ended::Lost;
        }
        let every: Vec<StreamId> = self.streams.keys().copied().collect();
        self.reopen.clear();
        if self.send_opens(&mut socket, &every).await.is_err() || self.flush_pending(&mut socket).await.is_err() {
            return Ended::Lost;
        }
        let watched: Vec<StreamId> = self.watched.keys().copied().collect();
        if self.send_watches(&mut socket, &watched).await.is_err() {
            return Ended::Lost;
        }
        if self.wills_due && self.send_wills(&mut socket).await.is_err() {
            return Ended::Lost;
        }
        if self.ping(&mut socket).await.is_err() {
            return Ended::Lost;
        }
        let mut keepalive = time::interval(Duration::from_secs(KEEPALIVE_SECS));
        keepalive.tick().await;
        let mut heard = Instant::now();
        let mut retry = time::interval(Duration::from_millis(500));
        loop {
            tokio::select! {
                command = inbox.recv() => match command {
                    Some(Command::Nudge) => {
                        if gone_quiet(heard.elapsed()) || self.ping(&mut socket).await.is_err() {
                            return Ended::Lost;
                        }
                    }
                    Some(command) => {
                        self.take(command, Some(&mut socket)).await;
                    }
                    None => {
                        socket.close().await;
                        return Ended::Stopped;
                    }
                },
                message = socket.next() => {
                    heard = Instant::now();
                    match message {
                        Incoming::Text(text) => match serde_json::from_str::<ServerFrame>(&text) {
                            Ok(frame) => {
                                self.handle(frame);
                                if self.wills_due && self.send_wills(&mut socket).await.is_err() {
                                    return Ended::Lost;
                                }
                            }
                            Err(e) => tracing::debug!("sync service sent an unknown frame: {e}"),
                        },
                        Incoming::Other => {}
                        Incoming::Closed => return Ended::Lost,
                    }
                }
                _ = keepalive.tick() => {
                    if heard.elapsed() > SILENCE_LIMIT || self.ping(&mut socket).await.is_err() {
                        return Ended::Lost;
                    }
                }
                _ = retry.tick() => {
                    if self.flush_due(&mut socket).await.is_err() {
                        return Ended::Lost;
                    }
                }
            }
        }
    }

    async fn ping(&mut self, socket: &mut Socket) -> Result<(), ()> {
        self.pings.push_back(Instant::now());
        send(socket, &ClientFrame::Ping).await
    }

    fn ponged(&mut self, at: Option<i64>) {
        let Some(asked) = self.pings.pop_front() else { return };
        if let Some(at) = at {
            server_clock::note(Reading::new(at, asked, Instant::now()));
        }
    }

    async fn take(&mut self, command: Command, socket: Option<&mut Socket>) {
        match command {
            Command::Nudge => {}
            Command::Carry(purse) => self.purse = Some(purse),
            Command::Follow { keys, after, tail } => {
                let known = self.streams.get(&keys.id);
                let after = known.map_or(after, |f| f.after.max(after));
                let will = known.and_then(|f| f.will.clone());
                let written = known.is_some_and(|f| f.written);
                let pass = known.and_then(|f| f.pass.clone());
                let followed = Followed { keys: *keys, after, tail, will, written, pass };
                let open = followed.open();
                let stream = followed.keys.id;
                self.streams.insert(stream, followed);
                let unwatch = self.watched.remove(&stream).is_some() && self.protocol >= WATCH_SINCE;
                if let Some(socket) = socket {
                    if unwatch {
                        let _ = send(socket, &ClientFrame::Unwatch { streams: vec![stream] }).await;
                    }
                    let _ = send(socket, &open).await;
                }
            }
            Command::Unfollow { stream } => {
                if self.streams.remove(&stream).is_some() {
                    if let Some(socket) = socket {
                        let _ = send(socket, &ClientFrame::Close { stream }).await;
                    }
                }
            }
            Command::Watch { keys } => {
                let mut added = Vec::new();
                for keys in keys {
                    if !self.streams.contains_key(&keys.id) && !self.watched.contains_key(&keys.id) {
                        added.push(keys.id);
                        self.watched.insert(keys.id, keys);
                    }
                }
                if let (Some(socket), false) = (socket, added.is_empty()) {
                    let _ = self.send_watches(socket, &added).await;
                }
            }
            Command::Unwatch { stream } => {
                if self.watched.remove(&stream).is_some() && self.protocol >= WATCH_SINCE {
                    if let Some(socket) = socket {
                        let _ = send(socket, &ClientFrame::Unwatch { streams: vec![stream] }).await;
                    }
                }
            }
            Command::Signal { stream, plain } => {
                let (Some(followed), Some(socket)) = (self.streams.get(&stream), socket) else { return };
                if self.protocol < SIGNALS_SINCE {
                    return;
                }
                let Ok(body) = followed.keys.seal(&plain) else { return };
                let _ = send(socket, &ClientFrame::signal(&followed.keys, rand::random(), body)).await;
            }
            Command::Will { stream, plain } => {
                let Some(followed) = self.streams.get_mut(&stream) else { return };
                followed.will = Some(plain);
                let (Some(socket), true) = (socket, self.protocol >= WILLS_SINCE) else { return };
                if let Some(frame) = followed.last_word() {
                    let _ = send(socket, &frame).await;
                }
            }
            Command::Append { stream, plain, reply } => {
                let Some(followed) = self.streams.get(&stream) else {
                    let _ = reply.send(Err(AppendError::NotFollowed));
                    return;
                };
                let body = match followed.keys.seal(&plain) {
                    Ok(body) => body,
                    Err(e) => {
                        let _ = reply.send(Err(e.into()));
                        return;
                    }
                };
                let nonce: [u8; APPEND_NONCE_BYTES] = rand::random();
                let mut frame = ClientFrame::append(&followed.keys, nonce, body);
                if let Some(pass) = self.pass_for(&stream) {
                    frame = frame.with_pass(pass);
                }
                if let Some(socket) = socket {
                    let _ = send(socket, &frame).await;
                }
                self.pending.insert(nonce, Pending { frame, reply, not_before: Instant::now() + Duration::from_secs(30) });
            }
        }
    }

    async fn await_hello(&mut self, socket: &mut Socket) -> bool {
        let deadline = Instant::now() + HELLO_WAIT;
        while self.protocol == 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            match time::timeout(left, socket.next()).await {
                Err(_) => return true,
                Ok(Incoming::Text(text)) => match serde_json::from_str::<ServerFrame>(&text) {
                    Ok(frame) => self.handle(frame),
                    Err(e) => tracing::debug!("sync service sent an unknown frame: {e}"),
                },
                Ok(Incoming::Other) => {}
                Ok(Incoming::Closed) => return false,
            }
        }
        true
    }

    async fn send_opens(&self, socket: &mut Socket, streams: &[StreamId]) -> Result<(), ()> {
        for frame in open_frames(self.protocol, streams.iter().filter_map(|stream| self.streams.get(stream))) {
            send(socket, &frame).await?;
        }
        Ok(())
    }

    async fn send_watches(&mut self, socket: &mut Socket, streams: &[StreamId]) -> Result<(), ()> {
        let asked: Vec<StreamId> = streams.iter().filter(|stream| self.watched.contains_key(stream)).copied().collect();
        if asked.is_empty() {
            return Ok(());
        }
        if self.protocol < WATCH_SINCE {
            for stream in &asked {
                self.watched.remove(stream);
            }
            let _ = self.events.send(SyncEvent::CannotWatch { streams: asked });
            return Ok(());
        }
        for frame in watch_frames(asked.iter().filter_map(|stream| self.watched.get(stream))) {
            send(socket, &frame).await?;
        }
        Ok(())
    }

    fn pass_for(&mut self, stream: &StreamId) -> Option<Pass> {
        let issuer = self.passes_from.clone()?;
        let followed = self.streams.get_mut(stream)?;
        if !followed.wants_pass() {
            return None;
        }
        if followed.pass.is_none() {
            let purse = self.purse.clone().or_else(purse_everywhere)?;
            followed.pass = purse(&issuer);
        }
        followed.pass.clone()
    }

    fn pass_pending(&mut self) {
        let unpassed: Vec<([u8; APPEND_NONCE_BYTES], StreamId)> = self
            .pending
            .iter()
            .filter_map(|(nonce, p)| match &p.frame {
                ClientFrame::Append { stream, pass: None, .. } => Some((*nonce, *stream)),
                _ => None,
            })
            .collect();
        for (nonce, stream) in unpassed {
            let Some(pass) = self.pass_for(&stream) else { continue };
            if let Some(pending) = self.pending.get_mut(&nonce) {
                pending.frame = pending.frame.clone().with_pass(pass);
            }
        }
    }

    async fn send_wills(&mut self, socket: &mut Socket) -> Result<(), ()> {
        self.wills_due = false;
        for frame in self.streams.values().filter_map(Followed::last_word) {
            send(socket, &frame).await?;
        }
        Ok(())
    }

    async fn flush_pending(&mut self, socket: &mut Socket) -> Result<(), ()> {
        for pending in self.pending.values_mut() {
            send(socket, &pending.frame).await?;
            pending.not_before = Instant::now() + Duration::from_secs(30);
        }
        Ok(())
    }

    async fn flush_due(&mut self, socket: &mut Socket) -> Result<(), ()> {
        let now = Instant::now();
        let due: Vec<StreamId> = self.reopen.iter().filter(|(_, at)| **at <= now).map(|(id, _)| *id).collect();
        for stream in &due {
            self.reopen.remove(stream);
        }
        self.send_opens(socket, &due).await?;
        self.send_watches(socket, &due).await?;
        for pending in self.pending.values_mut().filter(|p| p.not_before <= now) {
            send(socket, &pending.frame).await?;
            pending.not_before = now + Duration::from_secs(30);
        }
        Ok(())
    }

    fn handle(&mut self, frame: ServerFrame) {
        if let Some(greeting) = frame.greeting() {
            *self.heard.lock().unwrap() = Some(greeting);
        }
        match frame {
            ServerFrame::Hello { protocol, passes, .. } => {
                self.protocol = protocol;
                self.wills_due = protocol >= WILLS_SINCE;
                self.passes_from = passes;
                self.pass_pending();
            }
            ServerFrame::Pong { at } => self.ponged(at),
            ServerFrame::Claimed { .. }
            | ServerFrame::Erased { .. }
            | ServerFrame::Released { .. }
            | ServerFrame::Reported { .. }
            | ServerFrame::KeysPublished { .. }
            | ServerFrame::Keys { .. } => {}
            ServerFrame::Opened { stream, head } => {
                if let Some(followed) = self.streams.get_mut(&stream) {
                    if head < followed.after {
                        followed.after = 0;
                    }
                    followed.written |= head > 0;
                }
            }
            ServerFrame::Entries { stream, entries, caught_up } => {
                let Some(followed) = self.streams.get_mut(&stream) else { return };
                followed.written |= !entries.is_empty();
                for entry in entries {
                    if entry.seq <= followed.after {
                        continue;
                    }
                    followed.after = entry.seq;
                    let event = match followed.keys.open(&entry.body.0) {
                        Ok(plain) => SyncEvent::Entry { stream, seq: entry.seq, at: entry.at, plain },
                        Err(_) => SyncEvent::Unreadable { stream, seq: entry.seq },
                    };
                    let _ = self.events.send(event);
                }
                if caught_up {
                    let _ = self.events.send(SyncEvent::CaughtUp { stream, seq: followed.after });
                }
            }
            ServerFrame::Heads { heads } => {
                for head in heads.into_iter().filter(|head| self.watched.contains_key(&head.stream)) {
                    let _ = self.events.send(SyncEvent::Head { stream: head.stream, head: head.head });
                }
            }
            ServerFrame::Signal { stream, body } => {
                let Some(followed) = self.streams.get(&stream) else { return };
                if let Ok(plain) = followed.keys.open(&body.0) {
                    let _ = self.events.send(SyncEvent::Signal { stream, plain });
                }
            }
            ServerFrame::Appended { stream, nonce, seq, .. } => {
                if let Some(followed) = self.streams.get_mut(&stream) {
                    followed.written = true;
                    followed.pass = None;
                }
                if let Some(pending) = self.pending.remove(&nonce.0) {
                    let _ = pending.reply.send(Ok(seq));
                }
            }
            ServerFrame::Error { code, stream, nonce, retry_after_ms } => {
                if let Some(nonce) = nonce {
                    if code.is_retryable() {
                        if let Some(pending) = self.pending.get_mut(&nonce.0) {
                            pending.not_before = Instant::now() + Duration::from_millis(retry_after_ms.unwrap_or(RETRY_AFTER_DEFAULT_MS));
                        }
                    } else if let Some(pending) = self.pending.remove(&nonce.0) {
                        let _ = pending.reply.send(Err(AppendError::Refused(code)));
                    }
                    return;
                }
                if let Some(stream) = stream {
                    if code.is_retryable() {
                        let wait = Duration::from_millis(retry_after_ms.unwrap_or(RETRY_AFTER_DEFAULT_MS));
                        self.reopen.insert(stream, Instant::now() + wait);
                    } else if self.watched.remove(&stream).is_some() {
                        let _ = self.events.send(SyncEvent::Refused { stream, code });
                    } else if self.streams.remove(&stream).is_some() {
                        let stranded: Vec<_> = self
                            .pending
                            .iter()
                            .filter(|(_, p)| matches!(&p.frame, ClientFrame::Append { stream: s, .. } if *s == stream))
                            .map(|(nonce, _)| *nonce)
                            .collect();
                        for nonce in stranded {
                            if let Some(pending) = self.pending.remove(&nonce) {
                                let _ = pending.reply.send(Err(AppendError::Refused(code)));
                            }
                        }
                        let _ = self.events.send(SyncEvent::Refused { stream, code });
                    }
                }
            }
        }
    }
}

fn open_frames<'a>(protocol: u32, followed: impl Iterator<Item = &'a Followed>) -> Vec<ClientFrame> {
    let followed: Vec<&Followed> = followed.collect();
    if protocol < OPEN_MANY_SINCE || followed.len() < 2 {
        return followed.iter().map(|f| f.open()).collect();
    }
    followed.chunks(MAX_STREAMS_PER_CONNECTION).map(|chunk| ClientFrame::open_many(chunk.iter().map(|f| f.open_request()).collect())).collect()
}

fn watch_frames<'a>(watched: impl Iterator<Item = &'a StreamKeys>) -> Vec<ClientFrame> {
    let requests: Vec<WatchRequest> = watched.map(WatchRequest::of).collect();
    requests.chunks(MAX_WATCHES_PER_FRAME).map(|chunk| ClientFrame::Watch { streams: chunk.to_vec() }).collect()
}

fn gone_quiet(silent: Duration) -> bool {
    silent > Duration::from_secs(KEEPALIVE_SECS)
}

fn reconnect_delay(failures: usize) -> Duration {
    let base = RECONNECT_STEPS_MS[failures.min(RECONNECT_STEPS_MS.len() - 1)];
    let spread = rand::random::<u64>() % (base / 2 + 1);
    Duration::from_millis(base + spread)
}

async fn send(socket: &mut Socket, frame: &ClientFrame) -> Result<(), ()> {
    let text = serde_json::to_string(frame).map_err(|_| ())?;
    socket.send(text).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn followed(count: usize) -> Vec<Followed> {
        (0..count).map(|n| Followed { keys: crate::StreamSecret::random().keys(), after: n as u64, tail: None, will: None, written: false, pass: None }).collect()
    }

    #[test]
    fn services_that_know_open_many_get_streams_in_batches() {
        let streams = followed(MAX_STREAMS_PER_CONNECTION + 3);
        let frames = open_frames(OPEN_MANY_SINCE, streams.iter());
        assert_eq!(frames.len(), 2);
        let ClientFrame::OpenMany { opens } = &frames[0] else { panic!("a batch") };
        assert_eq!(opens.len(), MAX_STREAMS_PER_CONNECTION);
        assert_eq!(opens[0], streams[0].open_request());
        let ClientFrame::OpenMany { opens } = &frames[1] else { panic!("a batch") };
        assert_eq!(opens.len(), 3);
    }

    #[test]
    fn watched_streams_go_out_in_bounded_frames() {
        let keys: Vec<StreamKeys> = (0..MAX_WATCHES_PER_FRAME + 3).map(|_| crate::stream::StreamSecret::random().keys()).collect();
        let frames = watch_frames(keys.iter());
        let sizes: Vec<usize> = frames
            .iter()
            .map(|frame| match frame {
                ClientFrame::Watch { streams } => streams.len(),
                _ => panic!("only watch frames"),
            })
            .collect();
        assert_eq!(sizes, vec![MAX_WATCHES_PER_FRAME, 3]);
        assert!(watch_frames(std::iter::empty()).is_empty());
    }

    #[test]
    fn older_services_and_single_streams_get_plain_opens() {
        let streams = followed(4);
        let frames = open_frames(OPEN_MANY_SINCE - 1, streams.iter());
        assert_eq!(frames, streams.iter().map(Followed::open).collect::<Vec<_>>());
        assert_eq!(open_frames(OPEN_MANY_SINCE, streams[..1].iter()), vec![streams[0].open()]);
        assert!(open_frames(OPEN_MANY_SINCE, std::iter::empty()).is_empty());
    }

    fn sample_pass(epoch: u32) -> Pass {
        use crate::wire::{Blob, Bytes};
        Pass { epoch, token: Bytes(rand::random()), randomizer: Bytes([2; 32]), sig: Blob(vec![3; 256]) }
    }

    fn purse_counting(taken: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> Purse {
        std::sync::Arc::new(move |issuer: &str| {
            assert_eq!(issuer, "https://commy.example");
            Some(sample_pass(taken.fetch_add(1, std::sync::atomic::Ordering::SeqCst) as u32))
        })
    }

    #[test]
    fn a_new_stream_spends_one_pass_however_many_appends_wait() {
        let (events, _heard) = mpsc::unbounded_channel();
        let mut link = Link::new("wss://sync.example/sync".into(), events, Heard::default());
        let taken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        link.purse = Some(purse_counting(taken.clone()));
        let mut fresh = followed(1).pop().unwrap();
        fresh.after = 0;
        let keys = fresh.keys.clone();
        link.streams.insert(keys.id, fresh);
        let mut waiting = Vec::new();
        for _ in 0..3 {
            let (reply, answer) = oneshot::channel();
            waiting.push(answer);
            let nonce: [u8; APPEND_NONCE_BYTES] = rand::random();
            let frame = ClientFrame::append(&keys, nonce, keys.seal(b"hi").unwrap());
            link.pending.insert(nonce, Pending { frame, reply, not_before: Instant::now() });
        }
        assert_eq!(link.pass_for(&keys.id), None, "no pass before the service says whose passes it takes");
        link.handle(ServerFrame::Hello { protocol: crate::wire::PROTOCOL, version: None, oldest: None, relay: None, public_fallback: false, operator: None, passes: Some("https://commy.example".into()), report_key: None });
        let passes: Vec<Pass> = link.pending.values().filter_map(|p| match &p.frame {
            ClientFrame::Append { pass, .. } => pass.as_deref().cloned(),
            _ => None,
        }).collect();
        assert_eq!(passes.len(), 3);
        assert!(passes.iter().all(|p| *p == passes[0]), "the waiting appends share one pass, and the service spends it once");
        assert_eq!(taken.load(std::sync::atomic::Ordering::SeqCst), 1);
        let nonce = *link.pending.keys().next().unwrap();
        link.handle(ServerFrame::Appended { stream: keys.id, nonce: crate::wire::Bytes(nonce), seq: 1, at: 1 });
        assert_eq!(link.pass_for(&keys.id), None, "a written stream needs no pass");
        assert_eq!(taken.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn streams_with_history_never_spend_a_pass() {
        let (events, _heard) = mpsc::unbounded_channel();
        let mut link = Link::new("wss://sync.example/sync".into(), events, Heard::default());
        let taken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        link.purse = Some(purse_counting(taken.clone()));
        link.passes_from = Some("https://commy.example".into());
        let streams = followed(3);
        let ids: Vec<StreamId> = streams.iter().map(|f| f.keys.id).collect();
        for f in streams {
            link.streams.insert(f.keys.id, f);
        }
        assert_eq!(link.pass_for(&ids[1]), None, "a cursor means the stream has entries");
        link.streams.get_mut(&ids[0]).unwrap().after = 0;
        link.handle(ServerFrame::Opened { stream: ids[0], head: 4 });
        assert_eq!(link.pass_for(&ids[0]), None, "the service said it has entries");
        assert_eq!(taken.load(std::sync::atomic::Ordering::SeqCst), 0);
        link.passes_from = None;
        link.streams.get_mut(&ids[2]).unwrap().after = 0;
        assert_eq!(link.pass_for(&ids[2]), None, "a service that takes no passes gets none");
    }

    fn week_forty() -> i64 {
        40 * crate::pass::EPOCH_DAYS * 24 * 60 * 60 * 1000
    }

    #[tokio::test]
    async fn a_keeper_says_when_it_runs_low() {
        let keeper = Keeper::new(crate::pass::Wallet::new("https://commy.example"), week_forty);
        keeper.add((0..crate::pass::WALLET_LOW + 1).map(|_| sample_pass(40)).collect());
        assert_eq!(keeper.wanted(), 0);
        let purse = keeper.purse();
        assert!(purse("https://commy.example").is_some());
        assert!(tokio::time::timeout(Duration::from_millis(50), keeper.until_low()).await.is_err(), "still enough in hand");
        assert!(purse("https://commy.example").is_some());
        tokio::time::timeout(Duration::from_secs(1), keeper.until_low()).await.expect("low now");
        assert_eq!(keeper.wanted(), crate::pass::WALLET_TARGET - (crate::pass::WALLET_LOW - 1));
        assert_eq!(keeper.wallet().passes.len(), crate::pass::WALLET_LOW - 1);
        assert_eq!(purse("https://elsewhere.example"), None);
    }

    #[test]
    fn reconnects_back_off_and_spread_out() {
        assert!(reconnect_delay(0) >= Duration::from_millis(500));
        assert!(reconnect_delay(0) <= Duration::from_millis(750));
        assert!(reconnect_delay(50) >= Duration::from_secs(60));
        assert!(reconnect_delay(50) <= Duration::from_secs(90));
    }

    #[test]
    fn a_nudge_drops_a_link_that_went_quiet_while_the_app_slept() {
        assert!(!gone_quiet(Duration::from_secs(5)));
        assert!(!gone_quiet(Duration::from_secs(KEEPALIVE_SECS)));
        assert!(gone_quiet(Duration::from_secs(KEEPALIVE_SECS + 1)));
        assert!(gone_quiet(Duration::from_secs(600)));
    }
}
