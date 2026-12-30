use crate::bridge::{self, Bridge, Tap};
use crate::installs;
use crate::moderator::{can_ban, can_remove};
use crate::storage::{DataDir, MAX_AVATAR_BYTES};
use crate::sync::{Heard, Syncer};
use crate::voice::{self, Rooms, TalkNews, REDIAL_EVERY};
use crate::webhook::{self, Webhooks};
use crate::{Bot, BotStore, Moderator, Outgoing, PictureJob, Policy, Replica};
use anyhow::{bail, Context, Result};
use chrono::Utc;
use commy_core::{Permissions, Presence, ServerEvent, ServerId, ServerState, UserId, UserProfile};
use commy_net::catchup::CatchupStore;
use commy_net::community_streams as streams;
use commy_net::node::{blob_sources, is_blob_of};
use commy_net::{CommyNode, NetEvent, WirePayload};
use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

pub const BEAT: Duration = Duration::from_secs(45);
pub const ASK_AGAIN: Duration = Duration::from_secs(30);
pub const SAVE_EVERY: Duration = Duration::from_secs(30);
pub const HIGHER_NODE_WAIT: Duration = Duration::from_secs(15);
pub const RECENT_SESSION: Duration = Duration::from_secs(60);
const FAREWELL_LINGER: Duration = Duration::from_millis(300);
const TEND_SYNC: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setup {
    pub policy: Policy,
    pub bridge: Option<u16>,
    pub webhooks: Option<SocketAddr>,
    pub installs: Option<SocketAddr>,
    pub wait_for_servers: bool,
    pub sync: Option<String>,
}

impl From<Policy> for Setup {
    fn from(policy: Policy) -> Self {
        Self { policy, ..Self::default() }
    }
}

pub fn require_profile(data: &DataDir) -> Result<UserProfile> {
    data.profile()?.context("no bot in this folder yet; start with: commy-bot init NAME")
}

pub fn status_line(state: &ServerState, me: Option<UserId>) -> String {
    let Some(me) = me.filter(|me| state.server.is_current_member(*me)) else {
        return "not a member (removed or banned)".into();
    };
    match (can_remove(state, me), state.server.permissions_for(me).allows(Permissions::BAN_MEMBERS)) {
        (false, _) => "joined; give it a role with Manage Messages so it can remove held messages".into(),
        (true, false) => "removes held messages".into(),
        (true, true) => "removes held messages and can ban".into(),
    }
}

pub const DATA_ENV: &str = "COMMY_BOT_DATA";
pub const DEFAULT_DATA: &str = "commy-bot-data";

pub fn data_folder() -> DataDir {
    DataDir::new(std::env::var(DATA_ENV).unwrap_or_else(|_| DEFAULT_DATA.into()))
}

pub async fn start(handler: impl crate::Handler + 'static) -> Result<()> {
    let setup = Setup { sync: crate::sync::socket_from_env(), ..Setup::default() };
    run_with(&data_folder(), setup, None, stop_requested(), |bot| bot.with(handler)).await
}

pub async fn stop_requested() {
    #[cfg(unix)]
    if let Ok(mut terminate) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

pub async fn run(data: &DataDir, setup: Setup, relays: Option<iroh::RelayMap>, stop: impl Future<Output = ()>) -> Result<()> {
    run_with(data, setup, relays, stop, |bot| bot).await
}

pub async fn run_with(
    data: &DataDir,
    setup: Setup,
    relays: Option<iroh::RelayMap>,
    stop: impl Future<Output = ()>,
    build: impl FnOnce(Bot) -> Bot,
) -> Result<()> {
    let mut profile = require_profile(data)?;
    let identity = data.identity()?;
    if profile.identity != Some(identity.public()) {
        bail!("identity.key in {} does not match this bot's profile; restore it from a backup", data.root().display());
    }
    let secret = data.node_secret()?;
    let servers = data.servers()?;
    if servers.is_empty() && !setup.wait_for_servers && setup.installs.is_none() {
        bail!("no servers yet; add one with: commy-bot join INVITE");
    }
    let spawned = match relays {
        Some(map) => CommyNode::spawn_with(Some(secret), Some(map)).await,
        None => CommyNode::spawn(Some(secret)).await,
    };
    let (mut node, mut events, mut media, mut dms) = spawned?;
    profile.node = Some(node.node_id_hex());
    if let Some(picture) = data.avatar()? {
        let blob = node.add_blob(picture).await.context("could not share the bot's picture")?;
        wear_avatar(&mut profile, blob, node.node_id_hex());
    }
    for (blob, bytes) in data.kept_pictures() {
        match node.add_blob(bytes).await {
            Ok(added) if added == blob => {}
            Ok(_) => tracing::warn!("a kept picture does not match its name; it is skipped"),
            Err(e) => tracing::warn!("could not share a kept picture: {e:#}"),
        }
    }
    let name = profile.username.clone();
    let (mut sync, mut inbox) = Syncer::new(setup.sync.clone(), profile.id, node.node_id_bytes(), data.sync_state());
    match &setup.sync {
        Some(url) => tracing::info!("saving to and reading from the sync service at {url}"),
        None => tracing::info!("no sync service set, so this bot only reaches members who are online; see --sync"),
    }
    let mut bot = build(Bot::new(identity, profile, Moderator::new(setup.policy)));
    if setup.installs.is_some() {
        bot = bot.with(installs::Doorman::new(name.clone(), data.root()));
    }
    let (taps, _) = tokio::sync::broadcast::channel(bridge::EVENT_BACKLOG);
    if setup.bridge.is_some() {
        bot = bot.with(Tap::new(taps.clone()));
    }
    for (ticket, state) in servers {
        let arrival = data.arrival(ticket.server_id);
        bot.add(Replica::new(ticket, state).arriving(arrival));
    }
    for server in bot.take_left() {
        forget(data, server);
    }

    tokio::spawn(async move { while dms.recv().await.is_some() {} });
    let tickets: Vec<_> = bot.replicas().map(|r| r.ticket.clone()).collect();
    let (out, mut outgoing) = tokio::sync::mpsc::unbounded_channel();
    let store = Arc::new(BotStore::new(Arc::new(Mutex::new(bot)), out));
    node.set_catchup_store(store.clone());
    let keys_from = store.clone();
    node.set_gossip_keys(Arc::new(move |server| keys_from.bot().gossip_keys(server)));
    let gate_store = store.clone();
    node.set_media_gate(Arc::new(move |peer, hello| voice::admits(&gate_store, peer, hello)));
    let (mut rooms, mut finished, mut talks) = Rooms::new();
    if let Some(port) = setup.bridge {
        let token = data.bridge_token(false)?;
        let listener = tokio::net::TcpListener::bind(bridge::loopback(port))
            .await
            .with_context(|| format!("could not open the bridge on 127.0.0.1:{port}"))?;
        tracing::info!("bridge listening on 127.0.0.1:{port}; the token is in {}", data.root().join(crate::storage::TOKEN_FILE).display());
        tokio::spawn(bridge::listen(listener, Arc::new(Bridge::new(store.clone(), token, taps.clone()))));
    }
    if let Some(addr) = setup.webhooks {
        let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("could not open webhooks on {addr}"))?;
        if !addr.ip().is_loopback() {
            tracing::warn!("webhooks listen on {addr}, reachable beyond this machine; anyone with a webhook URL can post");
        }
        tracing::info!("webhooks listening on http://{addr}");
        tokio::spawn(webhook::listen(listener, Arc::new(Webhooks::new(store.clone(), DataDir::new(data.root())))));
    }
    if let Some(addr) = setup.installs {
        let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("could not take store installs on {addr}"))?;
        tracing::info!("taking store installs for {name} on http://{addr}; put it behind https for the store");
        let desk = installs::Desk::new(vec![installs::Listed::new(name, data.root())], Vec::new());
        tokio::spawn(installs::listen(listener, Arc::new(desk)));
    }
    for ticket in &tickets {
        node.rejoin_server(ticket).await.with_context(|| format!("could not join {}", ticket.server_name))?;
        tracing::info!("connecting to {}", ticket.server_name);
    }

    let mut beat = tokio::time::interval(BEAT);
    let mut ask = tokio::time::interval(ASK_AGAIN);
    let mut saving = tokio::time::interval(SAVE_EVERY);
    let mut redial = tokio::time::interval(REDIAL_EVERY);
    let mut tending = tokio::time::interval(TEND_SYNC);
    let mut dirty = BTreeSet::new();
    let mut arriving = BTreeSet::new();
    let mut errands = JoinSet::new();
    tokio::pin!(stop);
    loop {
        tokio::select! {
            event = events.recv() => {
                let Some(event) = event else { break };
                if let Some(server) = handle(&store, &node, &mut sync, event).await {
                    dirty.insert(server);
                }
            }
            Some(event) = inbox.events.recv() => {
                let heard = sync.on_event(event);
                dirty.extend(hear(&store, &node, &mut sync, heard).await);
            }
            Some(held) = inbox.unsent.recv() => sync.hold(held),
            _ = tending.tick() => {
                let left = store.bot().take_left();
                for server in left {
                    dirty.remove(&server);
                    sync.mark_stale();
                    node.leave_server(server);
                    forget(data, server);
                }
                let added = pick_up_new_servers(data, &store);
                for ticket in added {
                    sync.mark_stale();
                    arriving.insert(ticket.server_id);
                    match node.rejoin_server(&ticket).await {
                        Ok(_) => tracing::info!("connecting to {}", ticket.server_name),
                        Err(e) => tracing::warn!("could not join {}: {e:#}", ticket.server_name),
                    }
                }
                if sync.due() {
                    let heard = sync.refresh(&store.bot(), now_ms());
                    dirty.extend(hear(&store, &node, &mut sync, heard).await);
                }
                sync.doze();
                let answers = store.bot().answer_rings(Utc::now());
                for (server, payload) in answers {
                    send(&node, &mut sync, server, payload).await;
                }
            }
            Some(item) = outgoing.recv() => match item {
                Outgoing::Send(server, payload) => send(&node, &mut sync, server, *payload).await,
                Outgoing::Changed(server) => {
                    dirty.insert(server);
                }
            },
            _ = beat.tick() => {
                let beats: Vec<_> = {
                    let mut bot = store.bot();
                    let wall = Utc::now();
                    bot.tidy(wall);
                    let servers = joined(&bot, &node, &sync);
                    let mut beats: Vec<_> = servers.iter().filter_map(|&s| Some((s, bot.presence(s, Presence::Online, now_ms())?))).collect();
                    beats.extend(bot.tick(&servers, wall));
                    beats
                };
                for (server, payload) in beats {
                    send(&node, &mut sync, server, payload).await;
                }
            }
            _ = ask.tick() => {
                let waiting: Vec<ServerId> = store.bot().replicas().filter(|r| r.state.is_none()).map(|r| r.server()).collect();
                for server in waiting.into_iter().filter(|s| node.neighbor_count(*s) > 0) {
                    send(&node, &mut sync, server, WirePayload::SyncRequest).await;
                }
            }
            _ = saving.tick() => {
                for server in std::mem::take(&mut dirty) {
                    save(data, &store.bot(), server);
                }
                save_sync(data, &mut sync);
            }
            Some(channel) = media.recv() => rooms.attach(channel),
            Some(done) = finished.recv() => {
                if rooms.finished(&done) {
                    let out = store.bot().on_track_ended(done.server, done.id, done.error, Utc::now());
                    for payload in out {
                        send(&node, &mut sync, done.server, payload).await;
                    }
                }
            }
            Some(news) = talks.recv() => match news {
                TalkNews::Asked(asked) => {
                    if rooms.wants_to_talk(&asked) {
                        let chat = store.bot().pick_up(asked.server, asked.user, Utc::now());
                        rooms.talk(&asked, chat);
                    }
                }
                TalkNews::Over(over) => {
                    rooms.talk_over(&over);
                    let out = store.bot().on_talk_ended(over.server, over.user, over.seconds, Utc::now());
                    for payload in out {
                        send(&node, &mut sync, over.server, payload).await;
                    }
                }
            },
            Some(Ok((server, acts))) = errands.join_next() => {
                let out = store.bot().carry_out(server, acts, Utc::now());
                if !out.is_empty() {
                    dirty.insert(server);
                }
                for payload in out {
                    send(&node, &mut sync, server, payload).await;
                }
            }
            _ = redial.tick() => rooms.tend(&node, &store),
            _ = &mut stop => break,
        }
        for (server, errand) in store.bot().take_errands() {
            errands.spawn(async move { (server, errand.await) });
        }
        arriving.retain(|server| {
            let bot = store.bot();
            let here = bot.replica(*server).is_none_or(|r| r.state.is_some());
            if here {
                save(data, &bot, *server);
            }
            !here
        });
        let voice_jobs = store.bot().take_voice_jobs();
        if !voice_jobs.is_empty() {
            rooms.run(&node, &store, voice_jobs);
        }
        let jobs = store.bot().take_picture_jobs();
        if !jobs.is_empty() {
            let neighbors = store.bot().replicas().flat_map(|r| node.neighbors(r.server())).collect();
            run_picture_jobs(data, &node, jobs, neighbors);
        }
    }
    let leaving = rooms.servers().into_iter().map(|s| (s, crate::VoiceJob::Leave)).collect();
    rooms.run(&node, &store, leaving);
    let farewells: Vec<_> = {
        let mut bot = store.bot();
        let mut farewells = bot.stand_up(Utc::now());
        farewells.extend(joined(&bot, &node, &sync).into_iter().filter_map(|s| Some((s, bot.presence(s, Presence::Offline, now_ms())?))));
        farewells
    };
    for (server, payload) in farewells {
        send(&node, &mut sync, server, payload).await;
    }
    tokio::time::sleep(FAREWELL_LINGER).await;
    save_sync(data, &mut sync);
    {
        let bot = store.bot();
        for server in bot.replicas().map(|r| r.server()).collect::<Vec<_>>() {
            save(data, &bot, server);
        }
    }
    node.shutdown().await
}

async fn handle(store: &Arc<BotStore>, node: &CommyNode, sync: &mut Syncer, event: NetEvent) -> Option<ServerId> {
    match event {
        NetEvent::Event { server, event, action, .. } => {
            let fleeting = matches!(event, ServerEvent::PresenceUpdate { .. } | ServerEvent::TypingStart { .. });
            let moves = matches!(
                event,
                ServerEvent::SyncHostSet { .. } | ServerEvent::MemberLeave { .. } | ServerEvent::MemberBan { .. } | ServerEvent::BotScopeSet { .. } | ServerEvent::JoinAnswer { .. }
            );
            if moves || streams::changes_lanes(&event) {
                sync.mark_stale();
            }
            let out = store.bot().on_event(server, event, action, Instant::now(), Utc::now());
            for payload in out {
                send(node, sync, server, payload).await;
            }
            (!fleeting).then_some(server)
        }
        NetEvent::SyncReceived { server, payload } => {
            let out = {
                let mut bot = store.bot();
                let out = bot.on_snapshot(server, payload, Instant::now(), Utc::now())?;
                welcome(&bot, server);
                out
            };
            sync.mark_stale();
            for payload in out {
                send(node, sync, server, payload).await;
            }
            for peer in node.neighbors(server) {
                catch_up(store, node, server, peer);
            }
            Some(server)
        }
        NetEvent::NeighborUp { server, peer } => {
            let out = store.bot().announcements(server, now_ms());
            for payload in out {
                send(node, sync, server, payload).await;
            }
            catch_up(store, node, server, peer);
            None
        }
        NetEvent::CaughtUp { server, peer, report } => {
            store.finish(server, peer);
            log_session(server, &report);
            None
        }
        _ => None,
    }
}

fn welcome(bot: &Bot, server: ServerId) {
    if let Some(state) = bot.replica(server).and_then(|r| r.state.as_ref()) {
        tracing::info!("joined {}: {}", state.server.name, status_line(state, Some(bot.profile().id)));
        warn_missing_permissions(bot, state);
    }
}

async fn hear(store: &Arc<BotStore>, node: &CommyNode, sync: &mut Syncer, heard: Vec<Heard>) -> Vec<ServerId> {
    let mut changed = Vec::new();
    let mut queue: VecDeque<Heard> = heard.into();
    while let Some(item) = queue.pop_front() {
        match item {
            Heard::Entry { server, payload: payload @ WirePayload::SyncResponse { .. }, .. } => {
                let out = store.bot().on_service_snapshot(server, payload, Instant::now(), Utc::now());
                for payload in out.into_iter().flatten() {
                    send(node, sync, server, payload).await;
                }
            }
            Heard::Entry { server, payload, live } => {
                let Some((event, action)) = streams::event_of(&payload).map(|(event, action)| (event.clone(), action)) else { continue };
                match event {
                    ServerEvent::MessageCreate { message } if !streams::rings(live, message.created_at, Utc::now()) => {
                        if !store.apply(server, vec![message], Vec::new()).applied.is_empty() {
                            changed.push(server);
                        }
                    }
                    event => changed.extend(handle(store, node, sync, NetEvent::Event { server, sender: streams::SERVICE_SENDER, event, action }).await),
                }
            }
            Heard::Signal { server, node: sender, payload } => {
                let Some((event, action)) = streams::event_of(&payload).map(|(event, action)| (event.clone(), action)) else { continue };
                handle(store, node, sync, NetEvent::Event { server, sender, event, action }).await;
            }
            Heard::Copy { server, snapshot } => {
                let out = {
                    let mut bot = store.bot();
                    let out = bot.on_service_snapshot(server, snapshot, Instant::now(), Utc::now());
                    if out.is_some() {
                        welcome(&bot, server);
                    }
                    out
                };
                let Some(out) = out else {
                    tracing::warn!("dropping a copy of {server} that its owner did not sign");
                    continue;
                };
                let parked = sync.settled(server);
                queue.extend(sync.refresh(&store.bot(), now_ms()));
                for payload in out {
                    send(node, sync, server, payload).await;
                }
                queue.extend(parked.into_iter().map(|payload| Heard::Entry { server, payload, live: false }));
                changed.push(server);
            }
            Heard::Linked { server } => {
                let out = store.bot().introductions(server, now_ms());
                for payload in out {
                    sync.publish(server, &payload);
                }
            }
        }
    }
    changed
}

fn forget(data: &DataDir, server: ServerId) {
    match data.remove_server(server) {
        Ok(()) => tracing::info!("left {server}"),
        Err(e) => tracing::warn!("left {server} but {e:#}"),
    }
}

fn save_sync(data: &DataDir, sync: &mut Syncer) {
    if let Some(saved) = sync.take_unsaved() {
        if let Err(e) = data.save_sync_state(&saved) {
            tracing::warn!("{e:#}");
        }
    }
}

fn run_picture_jobs(data: &DataDir, node: &CommyNode, jobs: Vec<PictureJob>, neighbors: Vec<[u8; 32]>) {
    for job in jobs {
        match job {
            PictureJob::Forget { blob } => {
                if let Err(e) = data.forget_picture(&blob) {
                    tracing::warn!("{e:#}");
                }
            }
            PictureJob::Keep { blob, provider, size } => {
                if data.keeps_picture(&blob) || size > MAX_AVATAR_BYTES as u64 {
                    continue;
                }
                let fetcher = node.blob_fetcher();
                let sources = blob_sources(provider.as_deref().unwrap_or_default(), neighbors.clone());
                let data = DataDir::new(data.root());
                tokio::spawn(async move {
                    match fetcher.fetch_from(&blob, sources.iter().map(String::as_str), MAX_AVATAR_BYTES as u64).await {
                        Ok(bytes) if is_blob_of(&blob, &bytes) => {
                            if let Err(e) = data.keep_picture(&blob, &bytes) {
                                tracing::warn!("picture not kept: {e:#}");
                            }
                        }
                        Ok(_) => tracing::warn!("a fetched picture did not match its id"),
                        Err(e) => tracing::info!("picture not fetched yet: {e:#}"),
                    }
                });
            }
        }
    }
}

fn catch_up(store: &Arc<BotStore>, node: &CommyNode, server: ServerId, peer: [u8; 32]) {
    if store.bot().replica(server).and_then(|r| r.state.as_ref()).is_none() {
        return;
    }
    let wait = (node.node_id_bytes() > peer).then_some(HIGHER_NODE_WAIT);
    let session = node.catch_up(server, peer, store.clone());
    let store = store.clone();
    tokio::spawn(async move {
        if let Some(wait) = wait {
            tokio::time::sleep(wait).await;
        }
        if !store.begin(server, peer, wait.map(|_| RECENT_SESSION)) {
            return;
        }
        let result = session.await;
        store.finish(server, peer);
        match result {
            Ok(report) => log_session(server, &report),
            Err(e) => tracing::debug!("catch-up with a peer ended: {e:#}"),
        }
    });
}

fn log_session(server: ServerId, report: &commy_net::catchup::SessionReport) {
    if !report.received.is_empty() || report.held > 0 {
        tracing::info!("caught up on {server}: received {}, held {}", report.received.len(), report.held);
    }
}

fn warn_missing_permissions(bot: &Bot, state: &ServerState) {
    let me = bot.profile().id;
    let policy = bot.moderator().policy();
    if policy.ban_after.is_some() && !can_ban(state, me, UserId::new()) {
        tracing::warn!("{}: --ban-after needs a role with Ban Members", state.server.name);
    }
    if let Some(name) = policy.log_channel.as_deref().filter(|_| bot.moderator().log_channel(state, me).is_none()) {
        tracing::warn!("{}: no text channel named {name} that the bot can post in", state.server.name);
    }
}

pub fn pick_up_new_servers(data: &DataDir, store: &BotStore) -> Vec<commy_net::ServerTicket> {
    let settled: BTreeSet<ServerId> = store.bot().replicas().filter(|r| r.state.is_some() || r.arrival.opens()).map(|r| r.server()).collect();
    let mut added = Vec::new();
    for server in data.server_ids().into_iter().filter(|s| !settled.contains(s)) {
        let arrival = data.arrival(server);
        let locked_out = store.bot().replica(server).is_some() && !arrival.opens();
        if locked_out {
            continue;
        }
        if let Some((ticket, state)) = data.server(server) {
            store.bot().add(Replica::new(ticket.clone(), state).arriving(arrival));
            added.push(ticket);
        }
    }
    added
}

fn joined(bot: &Bot, node: &CommyNode, sync: &Syncer) -> Vec<ServerId> {
    bot.replicas().map(|r| r.server()).filter(|s| node.neighbor_count(*s) > 0 || sync.linked(*s)).collect()
}

async fn send(node: &CommyNode, sync: &mut Syncer, server: ServerId, payload: WirePayload) {
    sync.publish(server, &payload);
    if let Err(e) = node.broadcast(server, payload).await {
        tracing::debug!("broadcast failed: {e:#}");
    }
}

fn save(data: &DataDir, bot: &Bot, server: ServerId) {
    let Some(replica) = bot.replica(server) else { return };
    if let Err(e) = data.save_copy(&replica.ticket, replica.copy_to_keep(bot.profile().id)) {
        tracing::warn!("{e:#}");
    }
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn wear_avatar(profile: &mut UserProfile, blob: String, node: String) {
    profile.avatar = Some(commy_core::Avatar::Image { blob }.encode());
    profile.node = Some(node);
}
