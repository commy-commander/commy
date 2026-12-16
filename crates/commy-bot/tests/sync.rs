use commy_bot::runner::{run_with, Setup};
use commy_bot::storage::{invite_in, Arrival, DataDir};
use commy_bot::sync::{Heard, Inbox, Saved, Syncer};
use commy_bot::{Act, Bot, BotEvent, Ctx, Moderator, Policy, Replica};
use commy_core::bot_install::letter_keys;
use commy_core::bot_keys::{bot_key_events, keys_for_arrival};
use commy_core::channel_key::{community_key_task, ChannelSecret, KeyId, KeyScope, Keyring};
use commy_core::command::{BotCommand, CommandUse};
use commy_core::day_keys::DayKeyring;
use commy_core::test_support::{fixture, identity_for, join, keyed_profile, post, signed_event};
use commy_core::{ChannelId, Message, ServerEvent, ServerId, ServerState, UserId};
use commy_net::community_streams::{decode_entry, encode_entry, owner_key_records, stream_for, CommunityLanes, Lane, SNAPSHOT_BYTES};
use commy_net::protocol::{build_sync_response_within, sign_sync_response};
use commy_net::{ServerTicket, WirePayload};
use commy_sync::{StreamKeys, SyncClient, SyncEvent};
use commy_sync_server::config::Config;
use commy_sync_server::limits::Rate;
use commy_sync_server::store::Store;
use commy_sync_server::{serve, Service};
use iroh::RelayMap;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

const WITHIN: Duration = Duration::from_secs(60);
const QUIET: Duration = Duration::from_secs(4);

async fn sync_service() -> String {
    let mut config = Config::from_env(|_| None).unwrap();
    config.limits.appends = Rate { burst: 1_000.0, per_second: 1_000.0 };
    config.limits.stream_appends = config.limits.appends;
    config.limits.connection_appends = config.limits.appends;
    let service = Service::new(Store::memory(), &config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, service));
    format!("ws://{address}/sync")
}

fn settle(state: &mut ServerState, me: UserId) -> (KeyId, ChannelSecret) {
    loop {
        let mut ring = Keyring::unlock_community(state, me, &identity_for(me));
        let Some(task) = community_key_task(state, me, &ring) else {
            let (key, secret) = ring.newest_in(state, KeyScope::Community).expect("a community key");
            return (key, secret.clone());
        };
        for event in ring.task_events(state, KeyScope::Community, task, chrono::Utc::now().timestamp_millis()) {
            let signed = signed_event(state, me, chrono::Utc::now(), event);
            state.apply_signed(&signed).unwrap();
        }
    }
}

struct Member {
    client: SyncClient,
    events: UnboundedReceiver<SyncEvent>,
    lasting: StreamKeys,
    channel: ChannelId,
    seen: Vec<ServerEvent>,
}

impl Member {
    async fn write(&self, keys: &StreamKeys, payload: &WirePayload) {
        self.client.append(keys.id, encode_entry(payload).unwrap()).await.unwrap();
    }

    async fn next(&mut self, within: Duration) -> Option<WirePayload> {
        tokio::time::timeout(within, async {
            loop {
                match self.events.recv().await.expect("the member's sync client stopped") {
                    SyncEvent::Entry { stream, plain, .. } => {
                        let lane = if stream == self.lasting.id { Lane::State } else { Lane::Channel(self.channel) };
                        if let Some(payload) = decode_entry(&plain, lane) {
                            return payload;
                        }
                    }
                    _ => continue,
                }
            }
        })
        .await
        .ok()
    }

    async fn answer_to(&mut self, state: &mut ServerState, texts: &StreamKeys, message: Message, bot: UserId) -> Message {
        state.apply_unsigned(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
        self.write(texts, &WirePayload::Event(ServerEvent::MessageCreate { message })).await;
        let mut reply = None;
        self.until(state, |_, event| match event {
            ServerEvent::MessageCreate { message } if message.author == bot => {
                reply = Some(message.clone());
                true
            }
            _ => false,
        })
        .await;
        reply.unwrap()
    }

    async fn until(&mut self, state: &mut ServerState, mut done: impl FnMut(&ServerState, &ServerEvent) -> bool) {
        loop {
            let payload = self.next(WITHIN).await.expect("the bot did not reach the sync service in time");
            let event = match payload {
                WirePayload::Signed(signed) => {
                    let applied = state.apply_signed(&signed);
                    assert!(applied.is_ok(), "{:?} arrived before what it builds on: {applied:?}", signed.event);
                    signed.event
                }
                WirePayload::Event(event) => {
                    let applied = state.apply_unsigned(event.clone());
                    assert!(applied.is_ok(), "{event:?} arrived before what it builds on: {applied:?}");
                    event
                }
                _ => continue,
            };
            self.seen.push(event.clone());
            if done(state, &event) {
                return;
            }
        }
    }
}

fn answers(_: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::MessageCreate(message) if message.content == "ping" => {
            vec![Act::Send { channel: message.channel, content: "pong".into(), reply_to: Some(message.id) }]
        }
        _ => Vec::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_joins_and_answers_through_the_sync_service_with_no_member_online() {
    let url = sync_service().await;
    let (mut state, channel, owner) = fixture();
    let member = join(&mut state, "member");
    let sid = state.server.id;
    let (key, secret) = settle(&mut state, owner);

    let lasting = stream_for(&secret, sid, KeyScope::Community, Lane::State);
    let texts = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(channel));
    let (client, events) = SyncClient::spawn(url.clone());
    let mut online = Member { client, events, lasting: lasting.clone(), channel, seen: Vec::new() };
    online.client.follow(lasting.clone(), 0);
    online.client.follow(texts.clone(), 0);
    let mut copy = build_sync_response_within(&state, 0, owner, SNAPSHOT_BYTES);
    let hours_ago = chrono::Utc::now().timestamp_millis() - 5 * 60 * 60 * 1000;
    sign_sync_response(&mut copy, hours_ago, &identity_for(owner));
    online.write(&lasting, &copy).await;
    let key_records = owner_key_records(&state);
    assert!(!key_records.is_empty(), "the owner republishes the key records beside each copy");
    for record in &key_records {
        online.write(&lasting, record).await;
    }
    let rename = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::ServerRename { server: sid, name: "renamed since the copy".into() });
    state.apply_signed(&rename).unwrap();
    online.write(&lasting, &WirePayload::Signed(rename)).await;

    let mut ticket = ServerTicket::new(sid, "test", [7; 32], vec![]);
    ticket.owner = Some((owner, identity_for(owner).public()));
    let invite = ticket.encode_with_key(Some((key, &secret)));

    let dir = std::env::temp_dir().join(format!("commy-bot-sync-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Echo").unwrap().id;
    let (ticket, arrival) = invite_in(&invite).unwrap();
    assert!(arrival.key.is_some(), "the invite's key is what opens the server on the sync service");
    data.save_arrival(&ticket, &arrival).unwrap();
    data.save_server(&ticket, None).unwrap();
    assert_eq!(data.arrival(sid), arrival);

    let start = |data: DataDir| {
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let setup = Setup { sync: Some(url.clone()), ..Setup::default() };
        let runner = tokio::spawn(async move {
            let quit = async {
                let _ = stopped.await;
            };
            let result = run_with(&data, setup, Some(RelayMap::empty()), quit, |bot| bot.with(answers)).await;
            (result, data)
        });
        (stop, runner)
    };
    let (stop, runner) = start(data);

    online.until(&mut state, |state, _| state.server.is_current_member(bot) && state.is_bot(bot)).await;
    assert_eq!(state.profiles[&bot].username, "Echo");
    assert_eq!(state.server.name, "renamed since the copy");

    let ping = post(&state, channel, member, "ping");
    let reply = online.answer_to(&mut state, &texts, ping.clone(), bot).await;
    assert_eq!((reply.content.as_str(), reply.reply_to), ("pong", Some(ping.id)));
    assert!(state.has_message(reply.id), "the stored reply carries a signature members accept");

    stop.send(()).unwrap();
    let (result, data) = runner.await.unwrap();
    result.unwrap();
    assert!(!data.sync_state().after.is_empty(), "the bot remembers how far it read");
    let missed = post(&state, channel, member, "ping");
    state.apply_unsigned(ServerEvent::MessageCreate { message: missed.clone() }).unwrap();
    online.write(&texts, &WirePayload::Event(ServerEvent::MessageCreate { message: missed.clone() })).await;
    let (stop, runner) = start(data);
    let mut caught_up = None;
    online
        .until(&mut state, |_, event| match event {
            ServerEvent::MessageCreate { message } if message.author == bot => {
                caught_up = Some(message.reply_to);
                true
            }
            _ => false,
        })
        .await;
    assert_eq!(caught_up, Some(Some(missed.id)), "a bot that was off answers what it missed, once");
    let joins = online.seen.iter().filter(|event| matches!(event, ServerEvent::MemberJoin { profile, .. } if profile.id == bot)).count();
    assert_eq!(joins, 1, "a restart does not join again");

    let kick = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::MemberLeave { server: sid, user: bot });
    state.apply_signed(&kick).unwrap();
    assert!(!state.server.is_current_member(bot));
    online.write(&lasting, &WirePayload::Signed(kick)).await;
    until_the_bot_forgets(&DataDir::new(&dir), sid).await;
    while online.next(Duration::from_millis(200)).await.is_some() {}
    let again = post(&state, channel, member, "ping");
    online.write(&texts, &WirePayload::Event(ServerEvent::MessageCreate { message: again.clone() })).await;
    let mut after = Vec::new();
    while let Some(payload) = online.next(QUIET).await {
        after.push(payload);
    }
    let from_bot = |payload: &WirePayload| matches!(payload, WirePayload::Event(ServerEvent::MessageCreate { message }) if message.author == bot);
    assert!(!after.iter().any(from_bot), "a removed bot stops reading and answering");
    let said = online.seen.iter().filter(|event| matches!(event, ServerEvent::MessageCreate { message } if message.author == bot)).count();
    assert_eq!(said, 2, "each question got one answer");

    let folder = DataDir::new(&dir);
    assert!(!folder.has_server(sid), "a removed bot keeps no copy of the server");
    let fresh = ticket.encode_with_key(Some((key, &secret)));
    let (ticket, arrival) = invite_in(&fresh).unwrap();
    folder.save_arrival(&ticket, &arrival).unwrap();
    folder.save_server(&ticket, None).unwrap();
    online.seen.clear();
    online.until(&mut state, |state, _| state.server.is_current_member(bot) && state.is_bot(bot)).await;
    let back = post(&state, channel, member, "ping");
    let reply = online.answer_to(&mut state, &texts, back.clone(), bot).await;
    assert_eq!(reply.reply_to, Some(back.id), "a bot that was removed can be added again and answers");

    stop.send(()).unwrap();
    let (result, data) = runner.await.unwrap();
    result.unwrap();
    assert!(data.has_server(sid) && !data.sync_state().after.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

async fn until_the_bot_forgets(folder: &DataDir, server: ServerId) {
    let forgotten = async {
        while folder.has_server(server) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), forgotten).await.expect("a removed bot forgets the server");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_joins_a_server_where_people_ask_to_join_once_someone_who_answers_adds_it() {
    let url = sync_service().await;
    let (mut state, channel, owner) = fixture();
    let member = join(&mut state, "member");
    let sid = state.server.id;
    let asking = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::JoinApprovalSet { server: sid, on: true, at: chrono::Utc::now().timestamp_millis() });
    state.apply_signed(&asking).unwrap();
    let (key, secret) = settle(&mut state, owner);

    let lasting = stream_for(&secret, sid, KeyScope::Community, Lane::State);
    let texts = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(channel));
    let (client, events) = SyncClient::spawn(url.clone());
    let mut online = Member { client, events, lasting: lasting.clone(), channel, seen: Vec::new() };
    online.client.follow(lasting.clone(), 0);
    online.client.follow(texts.clone(), 0);
    let mut copy = build_sync_response_within(&state, 0, owner, SNAPSHOT_BYTES);
    sign_sync_response(&mut copy, chrono::Utc::now().timestamp_millis() - 60 * 60 * 1000, &identity_for(owner));
    online.write(&lasting, &copy).await;
    for record in &owner_key_records(&state) {
        online.write(&lasting, record).await;
    }

    let dir = std::env::temp_dir().join(format!("commy-bot-sync-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Echo").unwrap().id;
    let let_in = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::JoinAnswer { server: sid, user: bot, admit: true });
    state.apply_signed(&let_in).unwrap();
    assert!(state.server.is_current_member(bot) && !state.profiles.contains_key(&bot), "let in, and not yet seen");
    online.write(&lasting, &WirePayload::Signed(let_in)).await;

    let mut ticket = ServerTicket::new(sid, "test", [7; 32], vec![]);
    ticket.owner = Some((owner, identity_for(owner).public()));
    let (ticket, arrival) = invite_in(&ticket.encode_with_key(Some((key, &secret)))).unwrap();
    data.save_arrival(&ticket, &arrival).unwrap();
    data.save_server(&ticket, None).unwrap();

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let setup = Setup { sync: Some(url.clone()), ..Setup::default() };
    let runner = tokio::spawn(async move {
        let quit = async {
            let _ = stopped.await;
        };
        run_with(&data, setup, Some(RelayMap::empty()), quit, |bot| bot.with(answers)).await
    });

    online.until(&mut state, |state, _| state.profiles.contains_key(&bot) && state.is_bot(bot)).await;
    assert_eq!(state.profiles[&bot].username, "Echo");
    let ping = post(&state, channel, member, "ping");
    let reply = online.answer_to(&mut state, &texts, ping.clone(), bot).await;
    assert_eq!((reply.content.as_str(), reply.reply_to), ("pong", Some(ping.id)));
    assert!(state.has_message(reply.id));

    stop.send(()).unwrap();
    runner.await.unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_added_after_ask_to_join_made_a_new_server_key_joins_once_the_owners_copy_is_under_that_key() {
    let url = sync_service().await;
    let (mut state, channel, owner) = fixture();
    let member = join(&mut state, "member");
    let sid = state.server.id;
    let (old_key, old_secret) = settle(&mut state, owner);
    let before = stream_for(&old_secret, sid, KeyScope::Community, Lane::State);
    let (earlier, _earlier_events) = SyncClient::spawn(url.clone());
    earlier.follow(before.clone(), 0);
    let mut old_copy = build_sync_response_within(&state, 0, owner, SNAPSHOT_BYTES);
    sign_sync_response(&mut old_copy, chrono::Utc::now().timestamp_millis() - 60 * 60 * 1000, &identity_for(owner));
    earlier.append(before.id, encode_entry(&old_copy).unwrap()).await.unwrap();

    let asking = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::JoinApprovalSet { server: sid, on: true, at: chrono::Utc::now().timestamp_millis() });
    state.apply_signed(&asking).unwrap();
    let (key, secret) = settle(&mut state, owner);
    assert_ne!(key, old_key, "turning Ask to join on makes a new server key");

    let lasting = stream_for(&secret, sid, KeyScope::Community, Lane::State);
    let texts = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(channel));
    assert_ne!(lasting.id, before.id, "and the settings move to a new stream");
    let (client, events) = SyncClient::spawn(url.clone());
    let mut online = Member { client, events, lasting: lasting.clone(), channel, seen: Vec::new() };
    online.client.follow(lasting.clone(), 0);
    online.client.follow(texts.clone(), 0);

    let dir = std::env::temp_dir().join(format!("commy-bot-sync-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Echo").unwrap().id;
    let let_in = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::JoinAnswer { server: sid, user: bot, admit: true });
    state.apply_signed(&let_in).unwrap();
    online.write(&lasting, &WirePayload::Signed(let_in)).await;

    let mut ticket = ServerTicket::new(sid, "test", [7; 32], vec![]);
    ticket.owner = Some((owner, identity_for(owner).public()));
    let (ticket, arrival) = invite_in(&ticket.encode_with_key(Some((key, &secret)))).unwrap();
    data.save_arrival(&ticket, &arrival).unwrap();
    data.save_server(&ticket, None).unwrap();

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let setup = Setup { sync: Some(url.clone()), ..Setup::default() };
    let runner = tokio::spawn(async move {
        let quit = async {
            let _ = stopped.await;
        };
        run_with(&data, setup, Some(RelayMap::empty()), quit, |bot| bot.with(answers)).await
    });

    let early = tokio::time::timeout(QUIET, online.until(&mut state, |state, _| state.profiles.contains_key(&bot))).await;
    assert!(early.is_err(), "with no copy under the new key the bot can only wait");

    let mut copy = build_sync_response_within(&state, 0, owner, SNAPSHOT_BYTES);
    sign_sync_response(&mut copy, chrono::Utc::now().timestamp_millis(), &identity_for(owner));
    online.write(&lasting, &copy).await;
    for record in &owner_key_records(&state) {
        online.write(&lasting, record).await;
    }

    online.until(&mut state, |state, _| state.profiles.contains_key(&bot) && state.is_bot(bot)).await;
    let ping = post(&state, channel, member, "ping");
    let reply = online.answer_to(&mut state, &texts, ping.clone(), bot).await;
    assert_eq!((reply.content.as_str(), reply.reply_to), ("pong", Some(ping.id)));

    stop.send(()).unwrap();
    runner.await.unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

async fn pump(syncer: &mut Syncer, inbox: &mut Inbox, mut done: impl FnMut(&Syncer, &[Heard]) -> bool) -> Vec<Heard> {
    let mut heard = Vec::new();
    tokio::time::timeout(WITHIN, async {
        loop {
            syncer.doze();
            if done(syncer, &heard) {
                return;
            }
            tokio::select! {
                Some(event) = inbox.events.recv() => heard.extend(syncer.on_event(event)),
                Some(held) = inbox.unsent.recv() => syncer.hold(held),
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    })
    .await
    .expect("the sync service did not answer in time");
    heard
}

fn stats() -> Vec<BotCommand> {
    vec![BotCommand { name: "stats".into(), description: "Show this server's numbers".into(), options: vec![] }]
}

fn counts(_: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands { commands: stats() }],
        BotEvent::CommandInvoked(used) if used.command == "stats" => vec![used.reply("Online now: 1")],
        _ => Vec::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_let_in_after_the_owners_copy_was_saved_still_lists_its_commands_and_answers_them() {
    let url = sync_service().await;
    let (mut state, channel, owner) = fixture();
    let member = join(&mut state, "member");
    let sid = state.server.id;
    let asking = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::JoinApprovalSet { server: sid, on: true, at: chrono::Utc::now().timestamp_millis() });
    state.apply_signed(&asking).unwrap();
    let (key, secret) = settle(&mut state, owner);

    let lasting = stream_for(&secret, sid, KeyScope::Community, Lane::State);
    let texts = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(channel));
    let (client, events) = SyncClient::spawn(url.clone());
    let mut online = Member { client, events, lasting: lasting.clone(), channel, seen: Vec::new() };
    online.client.follow(lasting.clone(), 0);
    online.client.follow(texts.clone(), 0);
    let mut copy = build_sync_response_within(&state, 0, owner, SNAPSHOT_BYTES);
    sign_sync_response(&mut copy, chrono::Utc::now().timestamp_millis(), &identity_for(owner));
    online.write(&lasting, &copy).await;
    for record in &owner_key_records(&state) {
        online.write(&lasting, record).await;
    }

    let dir = std::env::temp_dir().join(format!("commy-bot-sync-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Telemetry").unwrap().id;
    let let_in = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::JoinAnswer { server: sid, user: bot, admit: true });
    state.apply_signed(&let_in).unwrap();
    online.write(&lasting, &WirePayload::Signed(let_in)).await;

    let mut ticket = ServerTicket::new(sid, "test", [7; 32], vec![]);
    ticket.owner = Some((owner, identity_for(owner).public()));
    let (ticket, arrival) = invite_in(&ticket.encode_with_key(Some((key, &secret)))).unwrap();
    data.save_arrival(&ticket, &arrival).unwrap();
    data.save_server(&ticket, None).unwrap();

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let setup = Setup { sync: Some(url.clone()), ..Setup::default() };
    let runner = tokio::spawn(async move {
        let quit = async {
            let _ = stopped.await;
        };
        run_with(&data, setup, Some(RelayMap::empty()), quit, |bot| bot.with(counts)).await
    });

    online.until(&mut state, |state, _| !state.commands_of(bot).is_empty()).await;
    assert_eq!(state.commands_of(bot), stats().as_slice(), "members learn the commands of a bot let in after the copy was saved");
    let mut asked = post(&state, channel, member, "/stats");
    asked.attachments.push(CommandUse::new(bot, "stats").into_attachment());
    let asked = commy_core::test_support::signed(&state, asked);
    let reply = online.answer_to(&mut state, &texts, asked.clone(), bot).await;
    assert_eq!((reply.content.as_str(), reply.reply_to), ("Online now: 1", Some(asked.id)));

    stop.send(()).unwrap();
    runner.await.unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quiet_channel_is_only_watched_and_wakes_to_read_and_to_write() {
    let url = sync_service().await;
    let (mut state, channel, owner) = fixture();
    let member = join(&mut state, "member");
    let sid = state.server.id;
    let (key, secret) = settle(&mut state, owner);
    let profile = keyed_profile("Echo");
    let me = profile.id;
    state.apply(ServerEvent::MemberJoin { server: sid, profile: profile.clone() }).unwrap();

    let lasting = stream_for(&secret, sid, KeyScope::Community, Lane::State);
    let texts = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(channel));
    let (client, events) = SyncClient::spawn(url.clone());
    let mut online = Member { client, events, lasting: lasting.clone(), channel, seen: Vec::new() };
    online.client.follow(lasting.clone(), 0);
    online.client.follow(texts.clone(), 0);
    let first = post(&state, channel, member, "first");
    online.write(&texts, &WirePayload::Event(ServerEvent::MessageCreate { message: first })).await;

    let mut ticket = ServerTicket::new(sid, "test", [7; 32], vec![]);
    ticket.owner = Some((owner, identity_for(owner).public()));
    let mut bot = Bot::new(identity_for(me), profile, Moderator::new(Policy::default()));
    bot.add(Replica::new(ticket, Some(state.clone())).arriving(Arrival { key: Some((key, secret.clone())), sync_host: None, lanes: Vec::new() }));
    let (syncer, mut inbox) = Syncer::new(Some(url), me, [9; 32], Saved::default());
    let mut syncer = syncer.doze_after(Duration::from_millis(300));
    assert!(syncer.refresh(&bot, chrono::Utc::now().timestamp_millis()).is_empty());
    assert_eq!(syncer.follows(sid), 2);

    let heard = pump(&mut syncer, &mut inbox, |syncer, _| syncer.dormant(sid) == 1).await;
    assert!(heard.iter().any(|h| matches!(h, Heard::Entry { live: false, payload: WirePayload::Event(ServerEvent::MessageCreate { message }), .. } if message.content == "first")));
    assert!(heard.contains(&Heard::Linked { server: sid }), "the bot introduces itself once the server's lasting stream is read");
    assert!(syncer.linked(sid));

    let second = post(&state, channel, member, "second");
    online.write(&texts, &WirePayload::Event(ServerEvent::MessageCreate { message: second })).await;
    let woke = |heard: &[Heard]| heard.iter().any(|h| matches!(h, Heard::Entry { live: true, payload: WirePayload::Event(ServerEvent::MessageCreate { message }), .. } if message.content == "second"));
    pump(&mut syncer, &mut inbox, |_, heard| woke(heard)).await;
    pump(&mut syncer, &mut inbox, |syncer, _| syncer.dormant(sid) == 1).await;

    let answer = post(&state, channel, me, "answer");
    syncer.publish(sid, &WirePayload::Event(ServerEvent::MessageCreate { message: answer.clone() }));
    assert_eq!(syncer.waiting(), 1, "a change for a sleeping channel waits while it wakes");
    let own = |heard: &[Heard]| heard.iter().any(|h| matches!(h, Heard::Entry { payload: WirePayload::Event(ServerEvent::MessageCreate { message }), .. } if message.author == me));
    pump(&mut syncer, &mut inbox, |syncer, heard| syncer.waiting() == 0 && own(heard)).await;
    let mut stored = None;
    online
        .until(&mut state, |_, event| match event {
            ServerEvent::MessageCreate { message } if message.author == me => {
                stored = Some(message.id);
                true
            }
            _ => false,
        })
        .await;
    assert_eq!(stored, Some(answer.id));
    let saved = syncer.take_unsaved().expect("how far the bot read is saved");
    assert_eq!(saved.after.get(&texts.id.to_hex()).copied(), Some(3), "the bot keeps its place in a sleeping channel");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_limited_to_some_channels_does_not_read_the_others() {
    let url = sync_service().await;
    let (mut state, channel, owner) = fixture();
    let sid = state.server.id;
    let side = commy_core::Channel::new("side", commy_core::ChannelKind::Text, 5);
    state.apply(ServerEvent::ChannelCreate { server: sid, channel: side }).unwrap();
    let (key, secret) = settle(&mut state, owner);
    let profile = keyed_profile("Echo");
    let me = profile.id;
    state.apply(ServerEvent::MemberJoin { server: sid, profile: profile.clone() }).unwrap();
    state.apply(ServerEvent::BotSet { server: sid, user: me, bot: true }).unwrap();

    let mut ticket = ServerTicket::new(sid, "test", [7; 32], vec![]);
    ticket.owner = Some((owner, identity_for(owner).public()));
    let arrival = Arrival { key: Some((key, secret.clone())), sync_host: None, lanes: Vec::new() };
    let with = |state: &ServerState, arrival: &Arrival| {
        let mut bot = Bot::new(identity_for(me), profile.clone(), Moderator::new(Policy::default()));
        bot.add(Replica::new(ticket.clone(), Some(state.clone())).arriving(arrival.clone()));
        let (mut syncer, _inbox) = Syncer::new(Some(url.clone()), me, [9; 32], Saved::default());
        syncer.refresh(&bot, chrono::Utc::now().timestamp_millis());
        (syncer.follows(sid), bot)
    };
    let follows = |state: &ServerState| with(state, &arrival).0;
    assert_eq!(follows(&state), 3, "the lasting stream and both channels");
    let scope = commy_core::bot_scope::BotScope { channels: vec![channel], role: None };
    state.apply(ServerEvent::BotScopeSet { server: sid, bot: me, scope: Some(scope) }).unwrap();
    assert_eq!(follows(&state), 2, "a limited bot does not ask the sync service for a channel outside its limit");

    let ring = Keyring::unlock_community(&state, owner, &identity_for(owner));
    let now = chrono::Utc::now().timestamp_millis();
    let lanes = letter_keys(keys_for_arrival(&state, me, &ring, &DayKeyring::default(), &CommunityLanes(sid), now));
    let (followed, bot) = with(&state, &Arrival { key: None, sync_host: None, lanes });
    assert_eq!(followed, 2, "with only its channels' keys it follows the same two streams");
    let said = WirePayload::Event(ServerEvent::MessageCreate { message: post(&state, channel, me, "hello") });
    assert!(!bot.gossip_keys(sid).unwrap().may_send(&said), "and sends nothing device to device, where the server key would be needed");
    let (followed, _) = with(&state, &Arrival::default());
    assert_eq!(followed, 0, "with no key at all it reads nothing");
}

fn tend(state: &mut ServerState, me: UserId) -> Vec<WirePayload> {
    let mut out = Vec::new();
    for _ in 0..16 {
        let mut ring = Keyring::unlock_community(state, me, &identity_for(me));
        let now = chrono::Utc::now();
        let events = match community_key_task(state, me, &ring) {
            Some(task) => ring.task_events(state, KeyScope::Community, task, now.timestamp_millis()),
            None => bot_key_events(state, me, &ring, &DayKeyring::default(), &CommunityLanes(state.server.id), now.timestamp_millis()),
        };
        if events.is_empty() {
            return out;
        }
        for event in events {
            let signed = signed_event(state, me, now, event);
            state.apply_signed(&signed).unwrap();
            out.push(WirePayload::Signed(signed));
        }
    }
    panic!("the keys never settled");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limited_bot_arrives_with_only_its_channels_keys_and_follows_a_new_server_key() {
    let url = sync_service().await;
    let (mut state, channel, owner) = fixture();
    let member = join(&mut state, "member");
    let sid = state.server.id;
    let side = commy_core::Channel::new("side", commy_core::ChannelKind::Text, 5);
    let side_id = side.id;
    state.apply(ServerEvent::ChannelCreate { server: sid, channel: side }).unwrap();
    let (key, secret) = settle(&mut state, owner);

    let dir = std::env::temp_dir().join(format!("commy-bot-sync-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Echo").unwrap().id;
    let scope = commy_core::bot_scope::BotScope { channels: vec![channel], role: None };
    let limit = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::BotScopeSet { server: sid, bot, scope: Some(scope) });
    state.apply_signed(&limit).unwrap();

    let lasting = stream_for(&secret, sid, KeyScope::Community, Lane::State);
    let texts = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(channel));
    let aside = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(side_id));
    let (client, events) = SyncClient::spawn(url.clone());
    let mut online = Member { client, events, lasting: lasting.clone(), channel, seen: Vec::new() };
    online.client.follow(lasting.clone(), 0);
    online.client.follow(texts.clone(), 0);
    let mut copy = build_sync_response_within(&state, 0, owner, SNAPSHOT_BYTES);
    sign_sync_response(&mut copy, chrono::Utc::now().timestamp_millis() - 60 * 60 * 1000, &identity_for(owner));
    online.write(&lasting, &copy).await;
    for record in &owner_key_records(&state) {
        online.write(&lasting, record).await;
    }

    let ring = Keyring::unlock_community(&state, owner, &identity_for(owner));
    let now = chrono::Utc::now().timestamp_millis();
    let lanes = letter_keys(keys_for_arrival(&state, bot, &ring, &DayKeyring::default(), &CommunityLanes(sid), now));
    assert_eq!(lanes.len(), 2, "the settings and the one channel");
    let mut ticket = ServerTicket::new(sid, "test", [7; 32], vec![]);
    ticket.owner = Some((owner, identity_for(owner).public()));
    let (ticket, mut arrival) = invite_in(&ticket.encode_with_key(None)).unwrap();
    assert!(arrival.key.is_none(), "the invite carries no server key");
    arrival.lanes = lanes;
    data.save_arrival(&ticket, &arrival).unwrap();
    data.save_server(&ticket, None).unwrap();
    assert_eq!(data.arrival(sid), arrival, "the channel keys are kept beside the invite");

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let setup = Setup { sync: Some(url.clone()), ..Setup::default() };
    let runner = tokio::spawn(async move {
        let quit = async {
            let _ = stopped.await;
        };
        let result = run_with(&data, setup, Some(RelayMap::empty()), quit, |bot| bot.with(answers)).await;
        (result, data)
    });

    online.until(&mut state, |state, _| state.server.is_current_member(bot) && state.is_bot(bot)).await;
    assert!(commy_core::bot_scope::limited(&state.server, bot));
    let (other, _other_events) = SyncClient::spawn(url.clone());
    let elsewhere = |state: &ServerState, keys: &StreamKeys, author: UserId| {
        other.follow(keys.clone(), 0);
        let message = post(state, side_id, author, "ping");
        (keys.id, encode_entry(&WirePayload::Event(ServerEvent::MessageCreate { message })).unwrap())
    };
    let (stream, entry) = elsewhere(&state, &aside, member);
    other.append(stream, entry).await.unwrap();
    let ping = post(&state, channel, member, "ping");
    let reply = online.answer_to(&mut state, &texts, ping.clone(), bot).await;
    assert_eq!((reply.content.as_str(), reply.reply_to), ("pong", Some(ping.id)));

    let grants = tend(&mut state, owner);
    assert_eq!(grants.len(), 2, "a member writes down the two keys the bot holds, and makes no new server key");
    for grant in &grants {
        online.write(&lasting, grant).await;
    }
    assert!(state.community_keys().grant_for(bot).is_none(), "nobody hands the bot the server key");

    let kick = signed_event(&state, owner, chrono::Utc::now(), ServerEvent::MemberLeave { server: sid, user: member });
    state.apply_signed(&kick).unwrap();
    online.write(&lasting, &WirePayload::Signed(kick)).await;
    let changes = tend(&mut state, owner);
    let (after, fresh) = settle(&mut state, owner);
    assert_ne!(after, key, "removing a member makes a new server key");
    let lasting_next = stream_for(&fresh, sid, KeyScope::Community, Lane::State);
    let texts_next = stream_for(&fresh, sid, KeyScope::Community, Lane::Channel(channel));
    let aside_next = stream_for(&fresh, sid, KeyScope::Community, Lane::Channel(side_id));
    let (client, events) = SyncClient::spawn(url.clone());
    let mut moved = Member { client, events, lasting: lasting_next.clone(), channel, seen: Vec::new() };
    moved.client.follow(lasting_next.clone(), 0);
    moved.client.follow(texts_next.clone(), 0);
    for change in &changes {
        online.write(&lasting, change).await;
        moved.write(&lasting_next, change).await;
    }

    let (stream, entry) = elsewhere(&state, &aside_next, owner);
    other.append(stream, entry).await.unwrap();
    let ping = post(&state, channel, owner, "ping");
    let reply = moved.answer_to(&mut state, &texts_next, ping.clone(), bot).await;
    assert_eq!((reply.content.as_str(), reply.reply_to), ("pong", Some(ping.id)), "the bot found its new keys and answers under them");

    tokio::time::sleep(QUIET).await;
    stop.send(()).unwrap();
    let (result, data) = runner.await.unwrap();
    result.unwrap();
    let read = data.sync_state().after;
    assert!(read.contains_key(&texts_next.id.to_hex()), "the bot keeps its place in its channel");
    assert!(!read.contains_key(&aside.id.to_hex()) && !read.contains_key(&aside_next.id.to_hex()), "and never read the other channel");
    let said = online.seen.iter().chain(&moved.seen).filter(|event| matches!(event, ServerEvent::MessageCreate { message } if message.author == bot)).count();
    assert_eq!(said, 2, "one answer for each question in its channel, none for the other channel");
    let _ = std::fs::remove_dir_all(&dir);
}
