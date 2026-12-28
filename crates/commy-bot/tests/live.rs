use commy_bot::runner::run;
use commy_bot::storage::DataDir;
use commy_bot::Policy;
use commy_core::catchup::{digests, items, BucketItems};
use commy_core::test_support::{fixture, identity_for, join, post};
use commy_core::{
    AutoMod, BucketDigest, BucketKey, Identity, IdentityKey, Message, MessageId, Permissions, Role, RoleId, ServerEvent,
    ServerId, ServerState, SignedEvent, TombstoneProof, UserId, UserProfile,
};
use commy_net::catchup::{apply_items, check_peer, collect, profiles_of, ApplyReport, CatchupStore, PeerCheck};
use commy_net::protocol::{build_sync_response, sign_sync_response};
use commy_net::{CommyNode, NetEvent, WirePayload};
use iroh::RelayMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

const WITHIN: Duration = Duration::from_secs(60);

struct OwnerStore {
    state: Mutex<ServerState>,
    owner: UserId,
}

impl CatchupStore for OwnerStore {
    fn local_identity(&self, _: ServerId) -> Option<(UserId, Identity)> {
        Some((self.owner, identity_for(self.owner)))
    }

    fn verify_peer(&self, _: ServerId, user: UserId, key: &IdentityKey) -> PeerCheck {
        check_peer(&self.state.lock().unwrap(), user, key)
    }

    fn digests(&self, _: ServerId) -> Vec<BucketDigest> {
        digests(&self.state.lock().unwrap(), chrono::Utc::now())
    }

    fn items(&self, _: ServerId, keys: &[BucketKey]) -> Vec<BucketItems> {
        items(&self.state.lock().unwrap(), keys, chrono::Utc::now())
    }

    fn get(&self, _: ServerId, ids: &[MessageId]) -> (Vec<Message>, Vec<TombstoneProof>) {
        collect(&self.state.lock().unwrap(), ids)
    }

    fn may_read(&self, _: ServerId, peer: UserId, channel: commy_core::ChannelId) -> bool {
        commy_net::catchup::readable(&self.state.lock().unwrap(), peer, channel)
    }

    fn profiles(&self, _: ServerId, users: &[UserId]) -> Vec<UserProfile> {
        profiles_of(&self.state.lock().unwrap(), users)
    }

    fn apply_profiles(&self, _: ServerId, _: Vec<UserProfile>) {}

    fn apply(&self, _: ServerId, messages: Vec<Message>, tombstones: Vec<TombstoneProof>) -> ApplyReport {
        apply_items(&mut self.state.lock().unwrap(), messages, tombstones).0
    }
}

async fn until(
    state: &mut ServerState,
    node: &CommyNode,
    events: &mut UnboundedReceiver<NetEvent>,
    owner: UserId,
    mut done: impl FnMut(&ServerState, &ServerEvent) -> bool,
) {
    let sid = state.server.id;
    tokio::time::timeout(WITHIN, async {
        loop {
            match events.recv().await.expect("owner node stopped") {
                NetEvent::SyncRequested { .. } => {
                    let mut payload = build_sync_response(state, 50, owner);
                    sign_sync_response(&mut payload, chrono::Utc::now().timestamp_millis(), &identity_for(owner));
                    node.broadcast(sid, payload).await.unwrap();
                }
                NetEvent::Event { event, action, .. } => {
                    let _ = match action {
                        Some(action) => state.apply_signed(&SignedEvent { action, event: event.clone() }),
                        None => state.apply_unsigned(event.clone()),
                    };
                    if done(state, &event) {
                        return;
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .expect("the bot did not answer in time");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_bot_joins_wears_its_badge_and_removes_held_messages() {
    let (mut state, channel, owner) = fixture();
    let member = join(&mut state, "member");
    let sid = state.server.id;
    let (mut node, mut events, _, _) = CommyNode::spawn_with(None, Some(RelayMap::empty())).await.unwrap();
    let ticket = node.host_server(sid, &state.server.name, Some((owner, identity_for(owner).public()))).await.unwrap();

    let dir = std::env::temp_dir().join(format!("commy-bot-live-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Tidy").unwrap().id;
    data.save_server(&ticket, None).unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let policy = Policy { log_channel: Some("general".into()), ban_after: None };
    let runner = tokio::spawn(async move {
        let result = run(&data, policy.into(), Some(RelayMap::empty()), async {
            let _ = stopped.await;
        })
        .await;
        (result, data)
    });

    let mut badges = 0;
    until(&mut state, &node, &mut events, owner, |state, event| {
        badges += matches!(event, ServerEvent::BotSet { user, bot: true, .. } if *user == bot) as usize;
        badges >= 2 && state.is_bot(bot)
    })
    .await;
    assert!(state.server.is_member(bot));

    let role = Role {
        id: RoleId::new(),
        name: "bots".into(),
        color: None,
        permissions: Permissions::MANAGE_MESSAGES | Permissions::SEND_MESSAGES,
        position: 1,
        hoist: false,
        self_assignable: false,
        mentionable: false,
        tag: None,
        banner: None,
    };
    let role_id = role.id;
    let rules = AutoMod { blocked_terms: vec!["gold".into()], ..AutoMod::default() };
    let at = chrono::Utc::now().timestamp_millis();
    let setup = [
        ServerEvent::RoleCreate { server: sid, role },
        ServerEvent::RoleAssign { server: sid, user: bot, role: role_id },
        ServerEvent::AutoModSet { server: sid, rules },
    ];
    for (i, event) in setup.into_iter().enumerate() {
        let signed = SignedEvent::sign(sid, owner, at + i as i64, event, &identity_for(owner));
        state.apply_signed(&signed).unwrap();
        node.broadcast(sid, WirePayload::Signed(signed)).await.unwrap();
    }
    let spam = post(&state, channel, member, "cheap gold");
    state.apply_unsigned(ServerEvent::MessageCreate { message: spam.clone() }).unwrap();
    node.broadcast(sid, WirePayload::Event(ServerEvent::MessageCreate { message: spam.clone() })).await.unwrap();

    until(&mut state, &node, &mut events, owner, |state, _| {
        !state.has_message(spam.id) && state.messages(channel).iter().any(|m| m.author == bot)
    })
    .await;
    let note = state.messages(channel).iter().find(|m| m.author == bot).unwrap();
    assert_eq!(note.content, "Removed a message from member: blocked word");

    let missed = post(&state, channel, member, "gold it never saw live");
    state.apply_unsigned(ServerEvent::MessageCreate { message: missed.clone() }).unwrap();
    let store = Arc::new(OwnerStore { state: Mutex::new(state.clone()), owner });
    let peer = *node.neighbors(sid).first().expect("the bot is a neighbor");
    let report = tokio::time::timeout(WITHIN, node.catch_up(sid, peer, store)).await.unwrap().unwrap();
    assert!(report.delivered.contains(&missed.id), "the bot learns it only through catch-up");
    until(&mut state, &node, &mut events, owner, |state, _| !state.has_message(missed.id)).await;

    stop.send(()).unwrap();
    let (result, data) = tokio::time::timeout(WITHIN, runner).await.unwrap().unwrap();
    result.unwrap();
    let saved = data.servers().unwrap();
    let kept = saved[0].1.as_ref().expect("the server is saved for the next start");
    assert!(kept.is_bot(bot) && !kept.has_message(spam.id) && !kept.has_message(missed.id));
    node.shutdown().await.ok();
    std::fs::remove_dir_all(dir).ok();
}

struct Disc {
    voice: commy_core::ChannelId,
    track: commy_bot::Track,
    ended: Arc<Mutex<Option<Option<String>>>>,
}

impl commy_bot::Handler for Disc {
    fn handle(&mut self, _: &commy_bot::Ctx, event: &commy_bot::BotEvent) -> Vec<commy_bot::Act> {
        match event {
            commy_bot::BotEvent::Ready => vec![commy_bot::Act::JoinVoice { channel: self.voice }, commy_bot::Act::Play { track: self.track.clone() }],
            commy_bot::BotEvent::TrackEnded { id, error } if *id == self.track.id => {
                *self.ended.lock().unwrap() = Some(error.clone());
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_bot_plays_a_shared_file_to_the_voice_channel() {
    use commy_net::media::{MediaHello, MediaPacket};
    let (mut state, _, owner) = fixture();
    let sid = state.server.id;
    let voice = state.server.channels[1].id;
    let (mut node, mut events, mut media, _) = CommyNode::spawn_with(None, Some(RelayMap::empty())).await.unwrap();
    node.set_media_gate(Arc::new(|_, _| true));
    let ours = node.node_id_hex();
    state.profiles.get_mut(&owner).unwrap().node = Some(ours.clone());
    state.apply(ServerEvent::VoiceState { user: owner, channel: Some(voice), muted: false, deafened: false, since: Some(chrono::Utc::now().timestamp()) }).unwrap();
    let ticket = node.host_server(sid, &state.server.name, Some((owner, identity_for(owner).public()))).await.unwrap();

    let tone: Vec<i16> = (0..48_000).map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 8000.0) as i16).collect();
    let bytes = commy_bot::player::wav(&tone, 48_000, 1);
    let size = bytes.len() as u64;
    let blob = node.add_blob(bytes).await.unwrap();
    let track = commy_bot::Track {
        id: 7,
        title: "tone".into(),
        source: commy_bot::TrackSource::File { blob, provider: Some(ours.clone()), size, name: "tone.wav".into() },
    };

    let dir = std::env::temp_dir().join(format!("commy-bot-voice-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Disc").unwrap().id;
    data.save_server(&ticket, None).unwrap();
    let ended = Arc::new(Mutex::new(None));
    let disc = Disc { voice, track, ended: ended.clone() };
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let runner = tokio::spawn(async move {
        let result = commy_bot::runner::run_with(&data, Policy::default().into(), Some(RelayMap::empty()), async {
            let _ = stopped.await;
        }, move |b| b.with(disc))
        .await;
        (result, data)
    });

    let (heard_tx, mut heard) = tokio::sync::mpsc::unbounded_channel::<MediaPacket>();
    let mut dialed = false;
    let mut opus = 0;
    tokio::time::timeout(WITHIN, async {
        while opus < 60 {
            tokio::select! {
                event = events.recv() => match event.expect("owner node stopped") {
                    NetEvent::SyncRequested { .. } => {
                        let mut payload = build_sync_response(&state, 50, owner);
                        sign_sync_response(&mut payload, chrono::Utc::now().timestamp_millis(), &identity_for(owner));
                        node.broadcast(sid, payload).await.unwrap();
                    }
                    NetEvent::Event { event, action, .. } => {
                        let _ = match action {
                            Some(action) => state.apply_signed(&SignedEvent { action, event: event.clone() }),
                            None => state.apply_unsigned(event.clone()),
                        };
                        let theirs = state.voice_node(bot);
                        if !dialed && state.voice_states.get(&bot) == Some(&voice) && theirs.as_deref().is_some_and(|t| ours.as_str() < t) {
                            dialed = true;
                            let channel = node.media_dialer().connect(&theirs.unwrap(), MediaHello::Voice { user: owner, channel: voice }).await.expect("the bot takes the call");
                            let tx = heard_tx.clone();
                            tokio::spawn(async move {
                                let mut incoming = channel.incoming;
                                let _keep = (channel.outgoing, channel.connection);
                                while let Some(packet) = incoming.recv().await {
                                    let _ = tx.send(packet);
                                }
                            });
                        }
                    }
                    _ => {}
                },
                Some(channel) = media.recv() => {
                    assert_eq!(channel.hello, MediaHello::Voice { user: bot, channel: voice });
                    let tx = heard_tx.clone();
                    tokio::spawn(async move {
                        let mut incoming = channel.incoming;
                        let _keep = (channel.outgoing, channel.connection);
                        while let Some(packet) = incoming.recv().await {
                            let _ = tx.send(packet);
                        }
                    });
                }
                Some(packet) = heard.recv() => opus += matches!(packet, MediaPacket::Opus { .. }) as usize,
            }
        }
    })
    .await
    .expect("no music reached the voice channel");
    assert_eq!(state.voice_states.get(&bot), Some(&voice), "the bot sits in the channel");

    tokio::time::timeout(WITHIN, async {
        while ended.lock().unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the track never ended");
    assert_eq!(*ended.lock().unwrap(), Some(None), "the track played to its end");

    stop.send(()).unwrap();
    let (result, _) = tokio::time::timeout(WITHIN, runner).await.unwrap().unwrap();
    result.unwrap();
    node.shutdown().await.ok();
    std::fs::remove_dir_all(dir).ok();
}

#[derive(Default)]
struct Slow {
    waiting: Vec<(ServerId, commy_bot::Errand)>,
}

impl commy_bot::Handler for Slow {
    fn handle(&mut self, ctx: &commy_bot::Ctx, event: &commy_bot::BotEvent) -> Vec<commy_bot::Act> {
        if let commy_bot::BotEvent::MessageCreate(message) = event {
            if message.author != ctx.me {
                let answer = commy_bot::Act::Send { channel: message.channel, content: format!("thought about {}", message.content), reply_to: Some(message.id) };
                self.waiting.push((
                    ctx.server,
                    Box::pin(async move {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        vec![answer]
                    }),
                ));
            }
        }
        Vec::new()
    }

    fn errands(&mut self) -> Vec<(ServerId, commy_bot::Errand)> {
        std::mem::take(&mut self.waiting)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_bot_answers_when_its_errand_comes_back() {
    let (mut state, channel, owner) = fixture();
    let sid = state.server.id;
    let (mut node, mut events, _, _) = CommyNode::spawn_with(None, Some(RelayMap::empty())).await.unwrap();
    let ticket = node.host_server(sid, &state.server.name, Some((owner, identity_for(owner).public()))).await.unwrap();
    let dir = std::env::temp_dir().join(format!("commy-bot-errand-{}", UserId::new()));
    let data = DataDir::new(&dir);
    let bot = data.create_profile("Slow").unwrap().id;
    data.save_server(&ticket, None).unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let runner = tokio::spawn(async move {
        commy_bot::runner::run_with(&data, Policy::default().into(), Some(RelayMap::empty()), async {
            let _ = stopped.await;
        }, |b| b.with(Slow::default()))
        .await
    });
    let mut badges = 0;
    until(&mut state, &node, &mut events, owner, |state, event| {
        badges += matches!(event, ServerEvent::BotSet { user, bot: true, .. } if *user == bot) as usize;
        badges >= 2 && state.is_bot(bot)
    })
    .await;
    let asked = post(&state, channel, owner, "kites");
    state.apply_unsigned(ServerEvent::MessageCreate { message: asked.clone() }).unwrap();
    node.broadcast(sid, WirePayload::Event(ServerEvent::MessageCreate { message: asked.clone() })).await.unwrap();
    until(&mut state, &node, &mut events, owner, |state, _| state.messages(channel).iter().any(|m| m.author == bot)).await;
    let answer = state.messages(channel).iter().find(|m| m.author == bot).unwrap();
    assert_eq!((answer.content.as_str(), answer.reply_to), ("thought about kites", Some(asked.id)));
    stop.send(()).unwrap();
    tokio::time::timeout(WITHIN, runner).await.unwrap().unwrap().unwrap();
    node.shutdown().await.ok();
    std::fs::remove_dir_all(dir).ok();
}
