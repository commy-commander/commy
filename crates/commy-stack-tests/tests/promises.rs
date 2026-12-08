use commy_core::channel_key::{community_key_task, ChannelSecret, KeyId, KeyScope, Keyring};
use commy_core::test_support::{fixture, identity_for, join, post, signed_event};
use commy_core::{ChannelId, Message, ServerEvent, ServerState, UserId};
use commy_net::community_streams::{decode_entry, encode_entry, owner_key_records, stream_for, Lane, SNAPSHOT_BYTES};
use commy_net::protocol::{build_sync_response_within, sign_sync_response, verify_sync_response};
use commy_net::WirePayload;
use commy_sync::{StreamKeys, SyncClient, SyncEvent};
use commy_sync_server::config::Config;
use commy_sync_server::store::Store;
use commy_sync_server::{serve, Service};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

const WITHIN: Duration = Duration::from_secs(60);
const STACK_SYNC: &str = "COMMY_STACK_SYNC";

async fn sync_url() -> String {
    if let Ok(url) = std::env::var(STACK_SYNC) {
        if !url.is_empty() {
            return url;
        }
    }
    let config = Config::from_env(|_| None).unwrap();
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

struct Server {
    state: ServerState,
    channel: ChannelId,
    owner: UserId,
    lasting: StreamKeys,
    texts: StreamKeys,
}

fn new_server() -> Server {
    let (mut state, channel, owner) = fixture();
    let (_, secret) = settle(&mut state, owner);
    let sid = state.server.id;
    let lasting = stream_for(&secret, sid, KeyScope::Community, Lane::State);
    let texts = stream_for(&secret, sid, KeyScope::Community, Lane::Channel(channel));
    Server { state, channel, owner, lasting, texts }
}

struct Device {
    client: SyncClient,
    events: UnboundedReceiver<SyncEvent>,
    lasting: StreamKeys,
    channel: ChannelId,
}

impl Device {
    fn open(url: &str, server: &Server) -> Device {
        let (client, events) = SyncClient::spawn(url.to_string());
        client.follow(server.lasting.clone(), 0);
        client.follow(server.texts.clone(), 0);
        Device { client, events, lasting: server.lasting.clone(), channel: server.channel }
    }

    async fn write(&self, keys: &StreamKeys, payload: &WirePayload) {
        self.client.append(keys.id, encode_entry(payload).unwrap()).await.expect("the sync server took the entry");
    }

    async fn send(&self, server: &Server, message: &Message) {
        self.write(&server.texts, &WirePayload::Event(ServerEvent::MessageCreate { message: message.clone() })).await;
    }

    async fn next(&mut self) -> WirePayload {
        tokio::time::timeout(WITHIN, async {
            loop {
                if let SyncEvent::Entry { stream, plain, .. } = self.events.recv().await.expect("the device's sync client stopped") {
                    let lane = if stream == self.lasting.id { Lane::State } else { Lane::Channel(self.channel) };
                    if let Some(payload) = decode_entry(&plain, lane) {
                        return payload;
                    }
                }
            }
        })
        .await
        .expect("nothing arrived from the sync server in time")
    }

    async fn messages(&mut self, count: usize) -> Vec<String> {
        let mut texts = Vec::new();
        while texts.len() < count {
            if let WirePayload::Event(ServerEvent::MessageCreate { message }) = self.next().await {
                texts.push(message.content);
            }
        }
        texts
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_i_send_on_one_device_shows_on_my_other_device() {
    let url = sync_url().await;
    let server = new_server();
    let phone = Device::open(&url, &server);
    let mut desktop = Device::open(&url, &server);
    let hello = post(&server.state, server.channel, server.owner, "sent from my phone");
    phone.send(&server, &hello).await;
    assert_eq!(desktop.messages(1).await, ["sent from my phone"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_was_away_gets_what_it_missed_in_order() {
    let url = sync_url().await;
    let mut server = new_server();
    let member = join(&mut server.state, "member");
    let phone = Device::open(&url, &server);
    for text in ["first", "second", "third"] {
        let message = post(&server.state, server.channel, member, text);
        phone.send(&server, &message).await;
    }
    drop(phone);
    let mut desktop = Device::open(&url, &server);
    assert_eq!(desktop.messages(3).await, ["first", "second", "third"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn someone_who_joins_while_the_owner_is_away_still_gets_the_server() {
    let url = sync_url().await;
    let mut server = new_server();
    let owner = Device::open(&url, &server);
    let mut copy = build_sync_response_within(&server.state, 0, server.owner, SNAPSHOT_BYTES);
    sign_sync_response(&mut copy, chrono::Utc::now().timestamp_millis(), &identity_for(server.owner));
    owner.write(&server.lasting, &copy).await;
    for record in owner_key_records(&server.state) {
        owner.write(&server.lasting, &record).await;
    }
    let before_rename = server.state.clone();
    let name_in_copy = before_rename.server.name.clone();
    let rename = signed_event(&server.state, server.owner, chrono::Utc::now(), ServerEvent::ServerRename { server: server.state.server.id, name: "renamed while away".into() });
    server.state.apply_signed(&rename).unwrap();
    owner.write(&server.lasting, &WirePayload::Signed(rename)).await;
    drop(owner);

    let mut joiner = Device::open(&url, &server);
    let owner_key = identity_for(server.owner).public();
    let mut copied_name = None;
    let mut joined_state = before_rename;
    loop {
        match joiner.next().await {
            copy @ WirePayload::SyncResponse { .. } => {
                assert!(verify_sync_response(&copy, &owner_key), "the owner's copy is signed by the owner");
                if let WirePayload::SyncResponse { server, .. } = copy {
                    copied_name = Some(server.name);
                }
            }
            WirePayload::Signed(signed) => {
                joined_state.apply_signed(&signed).expect("the owner's rename carries a signature the joiner accepts");
                if joined_state.server.name == "renamed while away" {
                    break;
                }
            }
            _ => {}
        }
    }
    assert_eq!(copied_name, Some(name_in_copy), "the owner's copy of the server reached the joiner");
    assert_eq!(joined_state.server.name, "renamed while away");
}
