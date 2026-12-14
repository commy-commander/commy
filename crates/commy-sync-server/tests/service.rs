use std::sync::Arc;
use std::time::Duration;

use commy_sync::stream::{StreamSecret, APPEND_NONCE_BYTES};
use commy_sync::wake::{seat_tag, wake_day, WakeForget, WakeQuiet, RingTags, WakeRegister, WakeRing, WakeSeat, WakeTag, MAX_RING_TAGS, MAX_URGENT_TAGS};
use commy_sync::errands::{self, Errand, Outcome, OwnerWork};
use commy_sync::wire::{Blob, Bytes, ClientFrame, ErrorCode, ServerFrame, ERASE_EVERYTHING, MAX_STREAMS_PER_CONNECTION};
use commy_sync::{Eraser, SyncClient, SyncEvent};
use commy_sync_server::config::Config;
use commy_sync_server::limits::Rate;
use commy_sync_server::store::Store;
use commy_sync_server::wake::Pusher;
use commy_sync_server::{serve, Service};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::Message;

const WAIT: Duration = Duration::from_secs(10);

async fn start() -> (String, Arc<Service>) {
    let mut config = Config::from_env(|_| None).unwrap();
    config.limits.appends = Rate { burst: 1_000.0, per_second: 1_000.0 };
    config.limits.stream_appends = config.limits.appends;
    config.limits.connection_appends = config.limits.appends;
    start_with(config).await
}

async fn start_with(config: Config) -> (String, Arc<Service>) {
    let service = Service::new(Store::memory(), &config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, service.clone()));
    (format!("ws://{address}/sync"), service)
}

async fn next_entry(events: &mut UnboundedReceiver<SyncEvent>) -> (u64, Vec<u8>) {
    loop {
        match tokio::time::timeout(WAIT, events.recv()).await.expect("an entry in time").expect("client running") {
            SyncEvent::Entry { seq, plain, .. } => return (seq, plain),
            _ => continue,
        }
    }
}

async fn refusal(events: &mut UnboundedReceiver<SyncEvent>) -> (commy_sync::StreamId, ErrorCode) {
    loop {
        match tokio::time::timeout(WAIT, events.recv()).await.expect("a refusal in time").expect("client running") {
            SyncEvent::Refused { stream, code } => return (stream, code),
            _ => continue,
        }
    }
}

async fn caught_up(events: &mut UnboundedReceiver<SyncEvent>) -> Vec<(u64, Vec<u8>)> {
    let mut seen = Vec::new();
    loop {
        match tokio::time::timeout(WAIT, events.recv()).await.expect("caught up in time").expect("client running") {
            SyncEvent::Entry { seq, plain, .. } => seen.push((seq, plain)),
            SyncEvent::CaughtUp { .. } => return seen,
            _ => continue,
        }
    }
}

#[tokio::test]
async fn entries_reach_every_follower_in_order() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let (alice, mut alice_events) = SyncClient::spawn(url.clone());
    let (bob, mut bob_events) = SyncClient::spawn(url.clone());
    alice.follow(keys.clone(), 0);
    bob.follow(keys.clone(), 0);
    assert!(caught_up(&mut alice_events).await.is_empty());
    assert!(caught_up(&mut bob_events).await.is_empty());

    assert_eq!(alice.append(keys.id, b"hello bob".to_vec()).await.unwrap(), 1);
    assert_eq!(bob.append(keys.id, b"hi alice".to_vec()).await.unwrap(), 2);
    assert_eq!(next_entry(&mut bob_events).await, (1, b"hello bob".to_vec()));
    assert_eq!(next_entry(&mut bob_events).await, (2, b"hi alice".to_vec()));
    assert_eq!(next_entry(&mut alice_events).await, (1, b"hello bob".to_vec()), "the author hears its own entry too");
    assert_eq!(next_entry(&mut alice_events).await, (2, b"hi alice".to_vec()));
}

#[tokio::test]
async fn a_newcomer_reads_history_and_a_returning_device_reads_only_what_it_missed() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let (writer, _events) = SyncClient::spawn(url.clone());
    writer.follow(keys.clone(), 0);
    for i in 0..250u32 {
        writer.append(keys.id, i.to_le_bytes().to_vec()).await.unwrap();
    }

    let (newcomer, mut events) = SyncClient::spawn(url.clone());
    newcomer.follow(keys.clone(), 0);
    let history = caught_up(&mut events).await;
    assert_eq!(history.len(), 250, "history spans more than one page");
    assert_eq!(history.first().unwrap(), &(1, 0u32.to_le_bytes().to_vec()));
    assert_eq!(history.last().unwrap(), &(250, 249u32.to_le_bytes().to_vec()));

    let (returning, mut events) = SyncClient::spawn(url.clone());
    returning.follow(keys.clone(), 248);
    let missed = caught_up(&mut events).await;
    assert_eq!(missed.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), vec![249, 250]);
}

#[tokio::test]
async fn a_device_ahead_of_a_reset_stream_reads_it_from_the_start() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let (writer, _events) = SyncClient::spawn(url.clone());
    writer.follow(keys.clone(), 0);
    writer.append(keys.id, b"after a reset".to_vec()).await.unwrap();
    let (stale, mut events) = SyncClient::spawn(url.clone());
    stale.follow(keys.clone(), 900);
    assert_eq!(caught_up(&mut events).await, vec![(1, b"after a reset".to_vec())]);
}

#[tokio::test]
async fn streams_do_not_leak_into_each_other() {
    let (url, _) = start().await;
    let ours = StreamSecret::random().keys();
    let theirs = StreamSecret::random().keys();
    let (us, mut our_events) = SyncClient::spawn(url.clone());
    us.follow(ours.clone(), 0);
    caught_up(&mut our_events).await;
    let (them, _their_events) = SyncClient::spawn(url.clone());
    them.follow(theirs.clone(), 0);
    them.append(theirs.id, b"private".to_vec()).await.unwrap();
    us.append(ours.id, b"ours".to_vec()).await.unwrap();
    assert_eq!(next_entry(&mut our_events).await, (1, b"ours".to_vec()));
}

#[tokio::test]
async fn a_writer_appends_right_after_opening_at_the_head_and_a_reader_can_look_further_back() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let (filler, _filler_events) = SyncClient::spawn(url.clone());
    filler.follow(keys.clone(), 0);
    for i in 0..20u32 {
        filler.append(keys.id, i.to_le_bytes().to_vec()).await.unwrap();
    }
    let (owner, mut owner_events) = SyncClient::spawn(url.clone());
    owner.follow_tail(keys.clone(), 0, Some(0));
    assert_eq!(owner.append(keys.id, b"newest".to_vec()).await.unwrap(), 21, "no wait between opening and writing");
    assert_eq!(next_entry(&mut owner_events).await.0, 21, "opening at the head reads no history");

    let (reader, mut events) = SyncClient::spawn(url.clone());
    reader.follow_tail(keys.clone(), 0, Some(8));
    let seqs = |seen: Vec<(u64, Vec<u8>)>| seen.into_iter().map(|(seq, _)| seq).collect::<Vec<_>>();
    assert_eq!(seqs(caught_up(&mut events).await), (14..=21).collect::<Vec<_>>());
    reader.unfollow(keys.id);
    reader.follow_tail(keys.clone(), 3, None);
    assert_eq!(seqs(caught_up(&mut events).await), (4..=21).collect::<Vec<_>>());
}

#[tokio::test]
async fn appending_to_an_unfollowed_stream_fails_locally() {
    let (url, _) = start().await;
    let (client, _events) = SyncClient::spawn(url);
    let stray = StreamSecret::random().keys();
    assert_eq!(client.append(stray.id, b"x".to_vec()).await, Err(commy_sync::AppendError::NotFollowed));
}

type Raw = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn raw(url: &str) -> Raw {
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    assert_eq!(receive(&mut socket).await.greeting(), Some(commy_sync::wire::Greeting::of(commy_sync::wire::PROTOCOL)));
    socket
}

async fn send(socket: &mut Raw, frame: &ClientFrame) {
    socket.send(Message::Text(serde_json::to_string(frame).unwrap().into())).await.unwrap();
}

async fn receive(socket: &mut Raw) -> ServerFrame {
    loop {
        let message = tokio::time::timeout(WAIT, socket.next()).await.expect("a frame in time").unwrap().unwrap();
        if let Message::Text(text) = message {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

async fn open_raw(socket: &mut Raw, keys: &commy_sync::StreamKeys) {
    send(socket, &ClientFrame::open(keys, 0)).await;
    assert_eq!(receive(socket).await, ServerFrame::Opened { stream: keys.id, head: 0 });
    assert_eq!(receive(socket).await, ServerFrame::Entries { stream: keys.id, entries: vec![], caught_up: true });
}

#[tokio::test]
async fn the_service_refuses_what_it_cannot_check() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let other = StreamSecret::random().keys();
    let mut socket = raw(&url).await;

    send(&mut socket, &ClientFrame::Open { stream: keys.id, write: Bytes(other.write_public()), read: Bytes(keys.read_token()), after: 0, tail: None }).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::stream_error(ErrorCode::BadStream, keys.id));

    let nonce = [1u8; APPEND_NONCE_BYTES];
    send(&mut socket, &ClientFrame::append(&keys, nonce, keys.seal(b"x").unwrap())).await;
    assert!(matches!(receive(&mut socket).await, ServerFrame::Error { code: ErrorCode::NotOpen, nonce: Some(_), .. }));

    open_raw(&mut socket, &keys).await;
    send(&mut socket, &ClientFrame::append(&other, nonce, keys.seal(b"x").unwrap())).await;
    let refused = receive(&mut socket).await;
    assert!(matches!(refused, ServerFrame::Error { code: ErrorCode::NotOpen, .. }), "{refused:?}");
    let forged = ClientFrame::Append { stream: keys.id, nonce: Bytes(nonce), body: Blob(keys.seal(b"x").unwrap()), sig: Bytes([7; 64]), pass: None };
    send(&mut socket, &forged).await;
    assert!(matches!(receive(&mut socket).await, ServerFrame::Error { code: ErrorCode::BadSignature, .. }));
    send(&mut socket, &ClientFrame::append(&keys, nonce, vec![0; 700])).await;
    assert!(matches!(receive(&mut socket).await, ServerFrame::Error { code: ErrorCode::TooLarge, .. }), "bodies must be padded");

    socket.send(Message::Text("{\"t\":\"what\"}".into())).await.unwrap();
    assert_eq!(receive(&mut socket).await, ServerFrame::error(ErrorCode::BadFrame));
    send(&mut socket, &ClientFrame::Ping).await;
    let ServerFrame::Pong { at: Some(at) } = receive(&mut socket).await else { panic!("a pong carries the service clock") };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    assert!((now - at).abs() < 5_000, "the pong's clock {at} is the service's own, not {now}");
}

#[tokio::test]
async fn a_retried_append_is_stored_once() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let mut socket = raw(&url).await;
    open_raw(&mut socket, &keys).await;
    let frame = ClientFrame::append(&keys, [4; APPEND_NONCE_BYTES], keys.seal(b"once").unwrap());
    send(&mut socket, &frame).await;
    let mut appended = Vec::new();
    let mut entries = Vec::new();
    for _ in 0..2 {
        match receive(&mut socket).await {
            ServerFrame::Appended { seq, .. } => appended.push(seq),
            ServerFrame::Entries { entries: e, .. } => entries.extend(e),
            other => panic!("{other:?}"),
        }
    }
    send(&mut socket, &frame).await;
    match receive(&mut socket).await {
        ServerFrame::Appended { seq, .. } => appended.push(seq),
        other => panic!("{other:?}"),
    }
    assert_eq!(appended, vec![1, 1]);
    assert_eq!(entries.len(), 1, "the retry is not broadcast again");
}

async fn frames_until_quiet(socket: &mut Raw) -> Vec<ServerFrame> {
    let mut frames = Vec::new();
    while let Ok(Some(Ok(message))) = tokio::time::timeout(Duration::from_millis(300), socket.next()).await {
        if let Message::Text(text) = message {
            frames.push(serde_json::from_str(&text).unwrap());
        }
    }
    frames
}

#[tokio::test]
async fn one_frame_opens_many_streams_and_refuses_only_the_bad_ones() {
    let (url, service) = start().await;
    let busy = StreamSecret::random().keys();
    let quiet = StreamSecret::random().keys();
    for n in 1..=3u8 {
        service.store.append(&busy.id, &[n; APPEND_NONCE_BYTES], &busy.seal(&[n]).unwrap(), 1).await.unwrap();
    }
    let mut forged = commy_sync::wire::OpenRequest::of(&StreamSecret::random().keys(), 0, None);
    forged.stream = StreamSecret::random().keys().id;
    let opens = vec![
        commy_sync::wire::OpenRequest::of(&busy, 1, None),
        commy_sync::wire::OpenRequest::of(&quiet, 0, None),
        forged.clone(),
        commy_sync::wire::OpenRequest::of(&busy, 1, None),
    ];
    let mut socket = raw(&url).await;
    send(&mut socket, &ClientFrame::open_many(opens)).await;
    let frames = frames_until_quiet(&mut socket).await;
    assert!(frames.contains(&ServerFrame::stream_error(ErrorCode::BadStream, forged.stream)));
    assert!(frames.contains(&ServerFrame::Opened { stream: busy.id, head: 3 }));
    assert!(frames.contains(&ServerFrame::Opened { stream: quiet.id, head: 0 }));
    assert_eq!(frames.iter().filter(|f| matches!(f, ServerFrame::Opened { .. })).count(), 2, "a stream named twice opens once");
    let busy_seqs: Vec<u64> = frames
        .iter()
        .filter_map(|f| match f {
            ServerFrame::Entries { stream, entries, .. } if *stream == busy.id => Some(entries.iter().map(|e| e.seq).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(busy_seqs, vec![2, 3], "each stream starts from its own cursor");
    assert!(frames.contains(&ServerFrame::Entries { stream: quiet.id, entries: vec![], caught_up: true }));

    let more: Vec<_> = (0..MAX_STREAMS_PER_CONNECTION).map(|_| commy_sync::wire::OpenRequest::of(&StreamSecret::random().keys(), 0, None)).collect();
    send(&mut socket, &ClientFrame::open_many(more.clone())).await;
    let frames = frames_until_quiet(&mut socket).await;
    let refused = frames.iter().filter(|f| matches!(f, ServerFrame::Error { code: ErrorCode::TooManyStreams, .. })).count();
    assert_eq!(refused, 2, "only the streams past the connection's room are refused");
    assert!(frames.contains(&ServerFrame::stream_error(ErrorCode::TooManyStreams, more[MAX_STREAMS_PER_CONNECTION - 1].stream)));
}

#[tokio::test]
async fn the_client_opens_all_its_streams_with_one_open_allowance() {
    let mut config = Config::from_env(|_| None).unwrap();
    config.limits.opens = Rate { burst: 1.0, per_second: 0.0001 };
    let (url, _) = start_with(config).await;
    let keys: Vec<_> = (0..5).map(|_| StreamSecret::random().keys()).collect();
    let (client, mut events) = SyncClient::spawn(url);
    for k in &keys {
        client.follow(k.clone(), 0);
    }
    let mut current = std::collections::HashSet::new();
    while current.len() < keys.len() {
        match tokio::time::timeout(WAIT, events.recv()).await.expect("every stream current in time").expect("client running") {
            SyncEvent::CaughtUp { stream, .. } => {
                current.insert(stream);
            }
            SyncEvent::Refused { code, .. } => panic!("refused {code:?}"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn one_connection_follows_a_bounded_number_of_streams() {
    let (url, _) = start().await;
    let mut socket = raw(&url).await;
    for _ in 0..MAX_STREAMS_PER_CONNECTION {
        open_raw(&mut socket, &StreamSecret::random().keys()).await;
    }
    let one_more = StreamSecret::random().keys();
    send(&mut socket, &ClientFrame::open(&one_more, 0)).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::stream_error(ErrorCode::TooManyStreams, one_more.id));
}

#[tokio::test]
async fn closing_a_connection_releases_its_streams() {
    let (url, service) = start().await;
    let mut socket = raw(&url).await;
    open_raw(&mut socket, &StreamSecret::random().keys()).await;
    assert_eq!(service.hub.live_streams(), 1);
    socket.close(None).await.unwrap();
    drop(socket);
    let deadline = tokio::time::Instant::now() + WAIT;
    while (service.hub.live_streams() > 0 || service.stats.connections() > 0) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(service.hub.live_streams(), 0);
    assert_eq!(service.stats.connections(), 0);
}

#[tokio::test]
async fn health_answers_without_a_websocket() {
    let (url, _) = start().await;
    let address = url.trim_start_matches("ws://").trim_end_matches("/sync").to_string();
    let mut tcp = tokio::net::TcpStream::connect(&address).await.unwrap();
    tcp.write_all(b"GET /sync/healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut reply = String::new();
    tcp.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(reply.contains(r#""ok":true"#));
}

#[tokio::test]
async fn a_rate_limited_append_is_retried_until_it_lands() {
    let mut config = Config::from_env(|_| None).unwrap();
    config.limits.appends = Rate { burst: 2.0, per_second: 4.0 };
    let (url, _) = start_with(config).await;
    let keys = StreamSecret::random().keys();
    let (client, _events) = SyncClient::spawn(url);
    client.follow(keys.clone(), 0);
    let started = tokio::time::Instant::now();
    let mut seqs = Vec::new();
    for i in 0..5u8 {
        seqs.push(client.append(keys.id, vec![i]).await.unwrap());
    }
    assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
    assert!(started.elapsed() >= Duration::from_millis(500), "the limit held the later appends back");
}

#[tokio::test]
async fn new_streams_from_one_address_are_limited_but_existing_ones_keep_working() {
    let mut config = Config::from_env(|_| None).unwrap();
    config.limits.new_streams = Rate { burst: 1.0, per_second: 0.0001 };
    let (url, _) = start_with(config).await;
    let mut socket = raw(&url).await;
    let first = StreamSecret::random().keys();
    let second = StreamSecret::random().keys();
    open_raw(&mut socket, &first).await;
    open_raw(&mut socket, &second).await;
    let append = |keys: &commy_sync::StreamKeys| ClientFrame::append(keys, rand::random(), keys.seal(b"hi").unwrap());
    send(&mut socket, &append(&first)).await;
    assert!(matches!(receive(&mut socket).await, ServerFrame::Entries { .. } | ServerFrame::Appended { .. }));
    send(&mut socket, &append(&second)).await;
    let refused = loop {
        match receive(&mut socket).await {
            ServerFrame::Error { code, stream, .. } => break (code, stream),
            _ => continue,
        }
    };
    assert_eq!(refused, (ErrorCode::RateLimited, Some(second.id)), "a second new stream waits for the bucket");
    send(&mut socket, &append(&first)).await;
    let landed = loop {
        match receive(&mut socket).await {
            ServerFrame::Appended { stream, seq, .. } => break (stream, seq),
            ServerFrame::Error { code, .. } => panic!("refused {code:?}"),
            _ => continue,
        }
    };
    assert_eq!(landed.0, first.id);
    assert!(landed.1 >= 1, "a stream that already has entries is not new");
}

#[tokio::test]
async fn a_nudge_reconnects_at_once_instead_of_waiting_out_the_back_off() {
    let parked = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = parked.local_addr().unwrap();
    drop(parked);
    let (client, mut events) = SyncClient::spawn(format!("ws://{address}/sync"));
    client.follow(StreamSecret::random().keys(), 0);
    tokio::time::sleep(Duration::from_secs(13)).await;

    let config = Config::from_env(|_| None).unwrap();
    let listener = tokio::net::TcpListener::bind(address).await.unwrap();
    tokio::spawn(serve(listener, Service::new(Store::memory(), &config)));
    client.nudge();
    let connected = async {
        while let Some(event) = events.recv().await {
            if event == SyncEvent::Connected {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(3), connected).await.expect("connected right after the nudge");
}

async fn post(address: &str, path: &str, body: &serde_json::Value) -> u16 {
    let body = body.to_string();
    let mut tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    let request =
        format!("POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    tcp.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    tcp.read_to_string(&mut reply).await.unwrap();
    reply[9..12].parse().unwrap()
}

async fn http_reply(address: &str, request: &str) -> String {
    let mut tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    tcp.read_to_string(&mut reply).await.unwrap();
    reply.to_ascii_lowercase()
}

#[tokio::test]
async fn apps_on_other_homes_may_ring_and_read_pictures_from_a_browser() {
    let (url, _) = start().await;
    let address = url.trim_start_matches("ws://").trim_end_matches("/sync").to_string();
    let asked = http_reply(
        &address,
        "OPTIONS /sync/wake/ring HTTP/1.1\r\nHost: x\r\nOrigin: https://friends.org\r\nAccess-Control-Request-Method: POST\r\nAccess-Control-Request-Headers: content-type\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(asked.starts_with("http/1.1 204"), "{asked}");
    assert!(asked.contains("access-control-allow-origin: *"));
    assert!(asked.contains("access-control-allow-methods: get, post"));
    assert!(asked.contains("access-control-allow-headers: content-type"));
    let body = serde_json::to_string(&WakeRing { tags: vec![Bytes([7u8; 32])], ..Default::default() }).unwrap();
    let rung = http_reply(
        &address,
        &format!("POST /sync/wake/ring HTTP/1.1\r\nHost: x\r\nOrigin: https://friends.org\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()),
    )
    .await;
    assert!(rung.contains("access-control-allow-origin: *"), "{rung}");
    let picture = http_reply(&address, &format!("GET /sync/pictures/{} HTTP/1.1\r\nHost: x\r\nOrigin: https://friends.org\r\nConnection: close\r\n\r\n", "ab".repeat(32))).await;
    assert!(picture.contains("access-control-allow-origin: *"), "{picture}");
    let register = http_reply(&address, "OPTIONS /sync/wake/register HTTP/1.1\r\nHost: x\r\nOrigin: https://friends.org\r\nConnection: close\r\n\r\n").await;
    assert!(!register.contains("access-control-allow-origin"), "only ringing and reading pictures open to other sites");
}

#[tokio::test]
async fn a_ring_wakes_the_rung_persons_phones_once_per_gap() {
    let config = Config::from_env(|_| None).unwrap();
    let (pushed, mut pushes) = tokio::sync::mpsc::unbounded_channel();
    let service = Service::with_pusher(Store::memory(), &config, Pusher::Recording(pushed));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, service));

    let keys = StreamSecret::random().keys();
    let today = wake_day(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64);
    let bob = Bytes(keys.wake_tag("bob", today));
    let alice = Bytes(keys.wake_tag("alice", today));
    let register = |tag: &WakeTag, push: &str, until: i64| serde_json::to_value(WakeRegister { tag: tag.clone(), push: push.into(), until }).unwrap();

    assert_eq!(post(&address, "/sync/wake/register", &register(&bob, "fcm:bob-phone", today + 1)).await, 204);
    assert_eq!(post(&address, "/sync/wake/register", &register(&bob, "fcm:bob-tablet", today)).await, 204);
    assert_eq!(post(&address, "/sync/wake/register", &register(&alice, "fcm:alice-phone", today)).await, 204);
    assert_eq!(post(&address, "/sync/wake/register", &register(&bob, "apns:x", today)).await, 400);
    assert_eq!(post(&address, "/sync/wake/register", &register(&bob, "fcm:late", today + 3)).await, 400);

    let ring = serde_json::to_value(WakeRing { tags: vec![bob.clone()], preview: None, urgent: false, ..Default::default() }).unwrap();
    assert_eq!(post(&address, "/sync/wake/ring", &ring).await, 204);
    let mut woken = vec![tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().unwrap(), tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().unwrap()];
    woken.sort();
    assert_eq!(woken, ["fcm:bob-phone", "fcm:bob-tablet"], "only the rung person's devices wake");

    assert_eq!(post(&address, "/sync/wake/ring", &ring).await, 204);
    assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err(), "a second ring within the gap waits for the gap to end");

    let forget = serde_json::to_value(WakeForget { tag: alice.clone(), push: "fcm:alice-phone".into() }).unwrap();
    assert_eq!(post(&address, "/sync/wake/forget", &forget).await, 204);
    let ring_alice = serde_json::to_value(WakeRing { tags: vec![alice.clone()], preview: None, urgent: false, ..Default::default() }).unwrap();
    assert_eq!(post(&address, "/sync/wake/ring", &ring_alice).await, 204);
    assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err(), "a forgotten tag wakes nobody");

    let too_many = serde_json::to_value(WakeRing { tags: vec![bob; MAX_RING_TAGS + 1], preview: None, urgent: false, ..Default::default() }).unwrap();
    assert_eq!(post(&address, "/sync/wake/ring", &too_many).await, 400);
}

async fn woken(pushes: &mut tokio::sync::mpsc::UnboundedReceiver<String>, count: usize) -> Vec<String> {
    let mut got = Vec::new();
    for _ in 0..count {
        got.push(tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().unwrap());
    }
    assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err());
    got.sort();
    got
}

#[tokio::test]
async fn a_channel_a_phone_hushed_or_quieted_leaves_that_phone_alone() {
    let config = Config::from_env(|_| None).unwrap();
    let (pushed, mut pushes) = tokio::sync::mpsc::unbounded_channel();
    let service = Service::with_pusher(Store::memory(), &config, Pusher::Recording(pushed));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, service));

    let keys = StreamSecret::random().keys();
    let today = wake_day(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64);
    let tag = |who: &str| Bytes(keys.wake_tag(who, today));
    let register = |tag: WakeTag, push: &str| serde_json::to_value(WakeRegister { tag, push: push.into(), until: today }).unwrap();
    for (who, push) in [("all#0", "fcm:ann"), ("mute@lobby", "fcm:ann"), ("all#0", "fcm:bea"), ("quiet@lobby", "fcm:bea"), ("bea", "fcm:bea"), ("all#0", "fcm:cy")] {
        assert_eq!(post(&address, "/sync/wake/register", &register(tag(who), push)).await, 204);
    }
    let ring = |tags: Vec<WakeTag>, direct: Vec<u8>| {
        serde_json::to_value(WakeRing { tags, hush: vec![tag("mute@lobby")], quiet: vec![tag("quiet@lobby")], direct, ..Default::default() }).unwrap()
    };
    assert_eq!(post(&address, "/sync/wake/ring", &ring(vec![tag("all#0")], vec![])).await, 204);
    assert_eq!(woken(&mut pushes, 1).await, ["fcm:cy"], "a muted and a mentions-only channel stay quiet for ordinary messages");
    tokio::time::sleep(Duration::from_secs(commy_sync::wake::PUSH_GAP_SECS)).await;
    assert_eq!(post(&address, "/sync/wake/ring", &ring(vec![tag("all#0"), tag("bea")], vec![1])).await, 204);
    assert_eq!(woken(&mut pushes, 2).await, ["fcm:bea", "fcm:cy"], "a mention still reaches the mentions-only phone, never the muted one");
}

#[tokio::test]
async fn a_phone_stays_quiet_while_its_person_is_at_their_desktop() {
    let config = Config::from_env(|_| None).unwrap();
    let (pushed, mut pushes) = tokio::sync::mpsc::unbounded_channel();
    let service = Service::with_pusher(Store::memory(), &config, Pusher::Recording(pushed));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, service));

    let keys = StreamSecret::random().keys();
    let today = wake_day(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64);
    let bob = Bytes(keys.wake_tag("bob", today));
    let bob_seat = Bytes(seat_tag(&[3; 32], "bob", today));
    let register = |tag: &WakeTag, push: &str| serde_json::to_value(WakeRegister { tag: tag.clone(), push: push.into(), until: today }).unwrap();
    for tag in [&bob, &bob_seat] {
        assert_eq!(post(&address, "/sync/wake/register", &register(tag, "fcm:bob-phone")).await, 204);
    }
    assert_eq!(post(&address, "/sync/wake/register", &register(&bob, "fcm:carol-phone")).await, 204);

    let seated = serde_json::to_value(WakeSeat { seat: bob_seat }).unwrap();
    assert_eq!(post(&address, "/sync/wake/seat", &seated).await, 204);
    let ring = serde_json::to_value(WakeRing { tags: vec![bob], preview: None, urgent: false, ..Default::default() }).unwrap();
    assert_eq!(post(&address, "/sync/wake/ring", &ring).await, 204);
    assert_eq!(tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().as_deref(), Some("fcm:carol-phone"), "a phone without that seat still rings");
    assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err(), "the seated person's phone stays quiet");

    let stranger = serde_json::to_value(WakeSeat { seat: Bytes(seat_tag(&[4; 32], "bob", today)) }).unwrap();
    assert_eq!(post(&address, "/sync/wake/seat", &stranger).await, 204, "a seat nobody registered quiets nobody");
}

#[tokio::test]
async fn a_message_never_wakes_the_phones_of_the_person_who_sent_it() {
    let config = Config::from_env(|_| None).unwrap();
    let (pushed, mut pushes) = tokio::sync::mpsc::unbounded_channel();
    let service = Service::with_pusher(Store::memory(), &config, Pusher::Recording(pushed));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, service));

    let keys = StreamSecret::random().keys();
    let today = wake_day(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64);
    let everyone = Bytes(keys.wake_tag("all#0", today));
    let muted = Bytes(keys.wake_tag("mute@lobby", today));
    let ann_seat = Bytes(seat_tag(&[5; 32], "ann", today));
    let register = |tag: &WakeTag, push: &str| serde_json::to_value(WakeRegister { tag: tag.clone(), push: push.into(), until: today }).unwrap();
    for (tag, push) in [(&everyone, "fcm:ann-phone"), (&ann_seat, "fcm:ann-phone"), (&everyone, "fcm:ann-tablet"), (&ann_seat, "fcm:ann-tablet"), (&everyone, "fcm:bea-phone")] {
        assert_eq!(post(&address, "/sync/wake/register", &register(tag, push)).await, 204);
    }
    let ring = RingTags { broad: vec![everyone.0], hush: vec![muted.0, ann_seat.0], ..Default::default() }.rings(None);
    assert_eq!(ring.len(), 1);
    assert_eq!(post(&address, "/sync/wake/ring", &serde_json::to_value(&ring[0]).unwrap()).await, 204);
    assert_eq!(tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().as_deref(), Some("fcm:bea-phone"), "everyone else still hears it");
    assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err(), "the sender's own phones stay quiet");
}

#[tokio::test]
async fn do_not_disturb_quiets_the_phone_until_someone_notifies_anyway() {
    let config = Config::from_env(|_| None).unwrap();
    let (pushed, mut pushes) = tokio::sync::mpsc::unbounded_channel();
    let service = Service::with_pusher(Store::memory(), &config, Pusher::Recording(pushed));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(serve(listener, service));

    let keys = StreamSecret::random().keys();
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let today = wake_day(now_ms);
    let bob = Bytes(keys.wake_tag("bob", today));
    let carol = Bytes(keys.wake_tag("carol", today));
    let bob_seat = Bytes(seat_tag(&[3; 32], "bob", today));
    let register = |tag: &WakeTag, push: &str| serde_json::to_value(WakeRegister { tag: tag.clone(), push: push.into(), until: today }).unwrap();
    for tag in [&bob, &bob_seat] {
        assert_eq!(post(&address, "/sync/wake/register", &register(tag, "fcm:bob-phone")).await, 204);
    }
    assert_eq!(post(&address, "/sync/wake/register", &register(&carol, "fcm:carol-phone")).await, 204);
    let ring = |tags: Vec<WakeTag>, urgent: bool| serde_json::to_value(WakeRing { tags, preview: None, urgent, ..Default::default() }).unwrap();
    let quiet = |until_ms: i64| serde_json::to_value(WakeQuiet { seat: bob_seat.clone(), until_ms }).unwrap();
    let silent = |pushes: &mut tokio::sync::mpsc::UnboundedReceiver<String>| pushes.try_recv().is_err();

    assert_eq!(post(&address, "/sync/wake/quiet", &quiet(now_ms + 3_600_000)).await, 204);
    assert_eq!(post(&address, "/sync/wake/ring", &ring(vec![bob.clone(), carol.clone()], false)).await, 204);
    assert_eq!(tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().as_deref(), Some("fcm:carol-phone"), "others still ring");
    assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err(), "do not disturb keeps the phone quiet");

    assert_eq!(post(&address, "/sync/wake/ring", &ring(vec![bob.clone(); MAX_URGENT_TAGS + 1], true)).await, 400, "notify anyway names one person");
    assert_eq!(post(&address, "/sync/wake/ring", &ring(vec![bob.clone()], true)).await, 204);
    assert_eq!(tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().as_deref(), Some("fcm:bob-phone"), "notify anyway gets through");
    assert_eq!(post(&address, "/sync/wake/ring", &ring(vec![bob.clone()], true)).await, 204);
    assert!(tokio::time::timeout(Duration::from_millis(500), pushes.recv()).await.is_err(), "but not twice in a row");

    assert_eq!(post(&address, "/sync/wake/quiet", &quiet(0)).await, 204);
    assert!(silent(&mut pushes));
    assert_eq!(post(&address, "/sync/wake/ring", &ring(vec![bob], false)).await, 204);
    assert_eq!(tokio::time::timeout(WAIT, pushes.recv()).await.unwrap().as_deref(), Some("fcm:bob-phone"), "turning it off lets rings through again");
}

#[tokio::test]
async fn wake_ups_are_off_without_a_push_service() {
    let (url, _) = start().await;
    let address = url.trim_start_matches("ws://").trim_end_matches("/sync").to_string();
    let tag = Bytes([1; 32]);
    let register = serde_json::to_value(WakeRegister { tag: tag.clone(), push: "fcm:x".into(), until: 0 }).unwrap();
    assert_eq!(post(&address, "/sync/wake/register", &register).await, 404);
    assert_eq!(post(&address, "/sync/wake/ring", &serde_json::to_value(WakeRing { tags: vec![tag.clone()], preview: None, urgent: false, ..Default::default() }).unwrap()).await, 204);
    assert_eq!(post(&address, "/sync/wake/seat", &serde_json::to_value(WakeSeat { seat: tag.clone() }).unwrap()).await, 404);
    assert_eq!(post(&address, "/sync/wake/quiet", &serde_json::to_value(WakeQuiet { seat: tag, until_ms: 1 }).unwrap()).await, 404);
}

async fn request(address: &str, method: &str, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut tcp = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = format!("{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    tcp.write_all(head.as_bytes()).await.unwrap();
    tcp.write_all(body).await.unwrap();
    let mut reply = Vec::new();
    tcp.read_to_end(&mut reply).await.unwrap();
    let status = std::str::from_utf8(&reply[9..12]).unwrap().parse().unwrap();
    let split = reply.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    (status, reply[split..].to_vec())
}

#[tokio::test]
async fn a_sealed_picture_is_kept_for_whoever_holds_its_reference() {
    let (url, _) = start().await;
    let address = url.trim_start_matches("ws://").trim_end_matches("/sync").to_string();
    let key = commy_sync::PictureKey::for_blob("a-picture-hash");
    let path = format!("/sync/pictures/{}", key.id_hex());
    assert_eq!(request(&address, "GET", &path, b"").await.0, 404);
    let sealed = key.seal(b"pixels").unwrap();
    assert_eq!(request(&address, "PUT", &path, &sealed).await.0, 204);
    let (status, body) = request(&address, "GET", &path, b"").await;
    assert_eq!(status, 200);
    assert_eq!(key.open(&body).unwrap(), b"pixels");
    assert_eq!(request(&address, "PUT", &path, b"not sealed").await.0, 400, "only whole sealed pictures are taken");
    assert_eq!(request(&address, "GET", "/sync/pictures/nothex", b"").await.0, 400);
    let too_big = vec![0u8; commy_sync::picture::MAX_PICTURE_SEALED + 16];
    assert_eq!(request(&address, "PUT", &path, &too_big).await.0, 413);
}

#[tokio::test]
async fn a_live_signal_reaches_the_other_followers_and_is_never_stored() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let mut sender = raw(&url).await;
    let mut listener = raw(&url).await;
    open_raw(&mut sender, &keys).await;
    open_raw(&mut listener, &keys).await;
    let body = keys.seal(b"typing").unwrap();
    send(&mut sender, &ClientFrame::signal(&keys, rand::random(), body.clone())).await;
    assert_eq!(receive(&mut listener).await, ServerFrame::Signal { stream: keys.id, body: Blob(body.clone()) });
    send(&mut sender, &ClientFrame::Ping).await;
    assert!(matches!(receive(&mut sender).await, ServerFrame::Pong { .. }), "the sender does not hear its own signal");

    let forged = ClientFrame::Signal { stream: keys.id, nonce: Bytes([3; APPEND_NONCE_BYTES]), body: Blob(body.clone()), sig: Bytes([7; 64]) };
    send(&mut sender, &forged).await;
    assert!(matches!(receive(&mut sender).await, ServerFrame::Error { code: ErrorCode::BadSignature, nonce: Some(_), .. }));
    let big = keys.seal(&[0u8; 10_000]).unwrap();
    send(&mut sender, &ClientFrame::signal(&keys, rand::random(), big)).await;
    assert!(
        matches!(receive(&mut sender).await, ServerFrame::Error { code: ErrorCode::TooLarge, nonce: Some(_), .. }),
        "signals stay small, and a refusal never closes the stream"
    );

    let mut newcomer = raw(&url).await;
    send(&mut newcomer, &ClientFrame::open(&keys, 0)).await;
    assert_eq!(receive(&mut newcomer).await, ServerFrame::Opened { stream: keys.id, head: 0 });
    assert_eq!(receive(&mut newcomer).await, ServerFrame::Entries { stream: keys.id, entries: Vec::new(), caught_up: true });

    let (client, mut events) = SyncClient::spawn(url.clone());
    client.follow(keys.clone(), 0);
    loop {
        if let SyncEvent::CaughtUp { .. } = tokio::time::timeout(WAIT, events.recv()).await.unwrap().unwrap() {
            break;
        }
    }
    send(&mut sender, &ClientFrame::signal(&keys, rand::random(), keys.seal(b"online").unwrap())).await;
    loop {
        if let SyncEvent::Signal { stream, plain } = tokio::time::timeout(WAIT, events.recv()).await.unwrap().unwrap() {
            assert_eq!((stream, plain), (keys.id, b"online".to_vec()));
            break;
        }
    }
}

async fn next_signal(events: &mut UnboundedReceiver<SyncEvent>) -> Vec<u8> {
    loop {
        if let SyncEvent::Signal { plain, .. } = tokio::time::timeout(WAIT, events.recv()).await.expect("a signal in time").expect("client running") {
            return plain;
        }
    }
}

#[tokio::test]
async fn a_last_word_is_heard_when_a_connection_drops_but_not_after_a_close() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let (listener, mut heard) = SyncClient::spawn(url.clone());
    listener.follow(keys.clone(), 0);
    assert!(caught_up(&mut heard).await.is_empty());

    let mut leaving = raw(&url).await;
    open_raw(&mut leaving, &keys).await;
    send(&mut leaving, &ClientFrame::will(&keys, rand::random(), keys.seal(b"gone").unwrap())).await;
    let forged = ClientFrame::Will { stream: keys.id, nonce: Bytes([2; APPEND_NONCE_BYTES]), body: Blob(keys.seal(b"x").unwrap()), sig: Bytes([7; 64]) };
    send(&mut leaving, &forged).await;
    assert!(matches!(receive(&mut leaving).await, ServerFrame::Error { code: ErrorCode::BadSignature, .. }));
    drop(leaving);
    assert_eq!(next_signal(&mut heard).await, b"gone".to_vec(), "a dropped connection speaks its last word");

    let mut closing = raw(&url).await;
    open_raw(&mut closing, &keys).await;
    send(&mut closing, &ClientFrame::will(&keys, rand::random(), keys.seal(b"closed").unwrap())).await;
    send(&mut closing, &ClientFrame::Close { stream: keys.id }).await;
    send(&mut closing, &ClientFrame::Ping).await;
    assert!(matches!(receive(&mut closing).await, ServerFrame::Pong { .. }));
    drop(closing);

    let (speaker, mut said) = SyncClient::spawn(url.clone());
    speaker.follow(keys.clone(), 0);
    speaker.will(keys.id, b"later".to_vec());
    assert!(caught_up(&mut said).await.is_empty());
    speaker.signal(keys.id, b"here".to_vec());
    assert_eq!(next_signal(&mut heard).await, b"here".to_vec(), "a closed stream left no last word behind");
    drop(speaker);
    assert_eq!(next_signal(&mut heard).await, b"later".to_vec(), "the client hands its last word over after the greeting");
}

async fn filled(url: &str, keys: &commy_sync::StreamKeys, count: u32) -> SyncClient {
    let (writer, _events) = SyncClient::spawn(url.to_string());
    writer.follow(keys.clone(), 0);
    for i in 0..count {
        writer.append(keys.id, i.to_le_bytes().to_vec()).await.unwrap();
    }
    writer
}

async fn history(url: &str, keys: &commy_sync::StreamKeys) -> Vec<u64> {
    let (reader, mut events) = SyncClient::spawn(url.to_string());
    reader.follow(keys.clone(), 0);
    caught_up(&mut events).await.into_iter().map(|(seq, _)| seq).collect()
}

fn work(keys: &commy_sync::StreamKeys, owner: [u8; 32], errand: Errand) -> OwnerWork {
    OwnerWork { keys: keys.clone(), eraser: Eraser::derive(&owner, &keys.id), errand }
}

#[tokio::test]
async fn the_owner_erases_a_stream_and_nobody_else_can() {
    let (url, _) = start().await;
    let (owner, member) = ([1u8; 32], [2u8; 32]);
    let channel = StreamSecret::random().keys();
    let state = StreamSecret::random().keys();
    let _writers = (filled(&url, &channel, 5).await, filled(&url, &state, 4).await);

    let claimed = errands::run(&url, vec![work(&channel, owner, Errand::Claim), work(&state, owner, Errand::Claim)]).await.unwrap();
    assert_eq!(claimed, vec![(channel.id, Outcome::Done), (state.id, Outcome::Done)]);

    let tried = errands::run(&url, vec![work(&channel, member, Errand::Erase { through: ERASE_EVERYTHING })]).await.unwrap();
    assert_eq!(tried, vec![(channel.id, Outcome::Theirs)], "a member holds the stream keys but not the owner's eraser");
    assert_eq!(history(&url, &channel).await, vec![1, 2, 3, 4, 5]);

    let erased = errands::run(&url, vec![
        work(&channel, owner, Errand::Erase { through: ERASE_EVERYTHING }),
        work(&state, owner, Errand::Erase { through: 3 }),
    ])
    .await
    .unwrap();
    assert_eq!(erased, vec![(channel.id, Outcome::Done), (state.id, Outcome::Done)]);
    assert!(history(&url, &channel).await.is_empty(), "every message is gone from the service");
    assert_eq!(history(&url, &state).await, vec![4], "the deletion notice stays for members who were away");
}

#[tokio::test]
async fn an_unclaimed_stream_is_claimed_when_its_owner_erases_it() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let _writer = filled(&url, &keys, 3).await;
    let erased = errands::run(&url, vec![work(&keys, [1; 32], Errand::Erase { through: ERASE_EVERYTHING })]).await.unwrap();
    assert_eq!(erased, vec![(keys.id, Outcome::Done)]);
    assert!(history(&url, &keys).await.is_empty());
}

#[tokio::test]
async fn a_released_stream_passes_to_the_next_owner() {
    let (url, _) = start().await;
    let (old, new) = ([1u8; 32], [2u8; 32]);
    let keys = StreamSecret::random().keys();
    assert_eq!(errands::run(&url, vec![work(&keys, old, Errand::Claim)]).await.unwrap(), vec![(keys.id, Outcome::Done)]);
    assert_eq!(errands::run(&url, vec![work(&keys, new, Errand::Claim)]).await.unwrap(), vec![(keys.id, Outcome::Theirs)]);
    assert_eq!(errands::run(&url, vec![work(&keys, new, Errand::Release)]).await.unwrap(), vec![(keys.id, Outcome::Theirs)], "only the holder can let go");
    assert_eq!(errands::run(&url, vec![work(&keys, old, Errand::Release)]).await.unwrap(), vec![(keys.id, Outcome::Done)]);
    assert_eq!(errands::run(&url, vec![work(&keys, new, Errand::Claim)]).await.unwrap(), vec![(keys.id, Outcome::Done)]);
}

#[tokio::test]
async fn owner_requests_must_be_fresh_and_prove_the_stream() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let other = StreamSecret::random().keys();
    let eraser = Eraser::derive(&[1; 32], &keys.id);
    let mut socket = raw(&url).await;

    let ClientFrame::Claim { eraser: public, sig, .. } = ClientFrame::claim(&keys, &eraser) else { unreachable!() };
    let wrong = ClientFrame::Claim { stream: keys.id, write: Bytes(other.write_public()), read: Bytes(keys.read_token()), eraser: public.clone(), sig: sig.clone() };
    send(&mut socket, &wrong).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::stream_error(ErrorCode::BadStream, keys.id), "claiming needs the stream's own keys");
    let forged = ClientFrame::Claim { stream: keys.id, write: Bytes(keys.write_public()), read: Bytes(keys.read_token()), eraser: public, sig: Bytes([3; 64]) };
    send(&mut socket, &forged).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::stream_error(ErrorCode::BadSignature, keys.id));

    send(&mut socket, &ClientFrame::claim(&keys, &eraser)).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::Claimed { stream: keys.id, mine: true });
    let long_ago = 1_000_000;
    send(&mut socket, &ClientFrame::erase(keys.id, &eraser, ERASE_EVERYTHING, long_ago)).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::stream_error(ErrorCode::Expired, keys.id), "an old erase cannot be replayed");
    send(&mut socket, &ClientFrame::release(keys.id, &eraser, long_ago)).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::stream_error(ErrorCode::Expired, keys.id));
}

#[tokio::test]
async fn apps_learn_the_hosts_release_and_relay_from_its_greeting() {
    let config = Config::from_env(|key| match key {
        "COMMY_VERSION" => Some("0.2.5".into()),
        "SYNC_RELAY_URL" => Some("https://sync.example.org".into()),
        _ => None,
    })
    .unwrap();
    let (url, _) = start_with(config).await;
    let (client, mut events) = SyncClient::spawn(url);
    assert_eq!(client.greeting(), None);
    client.follow(StreamSecret::random().keys(), 0);
    caught_up(&mut events).await;
    let greeting = client.greeting().expect("greeted once connected");
    assert_eq!(greeting.version.as_deref(), Some("0.2.5"));
    assert_eq!(greeting.relay.as_deref(), Some("https://sync.example.org"));
    assert_eq!(greeting.fit(commy_sync::wire::PROTOCOL), commy_sync::wire::Fit::Current);
}

fn host_report(streams: Vec<commy_sync::StreamId>) -> commy_sync::report::HostReport {
    use commy_sync::report::{HostReport, Person, PickedMessage};
    let person = |id: &str, name: &str| Person { id: id.into(), name: name.into() };
    HostReport {
        community: "c1".into(),
        community_name: "Night Owls".into(),
        owner: person("u-owner", "Owl"),
        reporter: person("u-me", "Ferris"),
        reported: person("u-owner", "Owl"),
        reason: "inappropriate".into(),
        note: "the owner posts this everywhere".into(),
        messages: vec![PickedMessage { id: "m1".into(), channel: "general".into(), author: person("u-owner", "Owl"), at: "2026-11-15T04:00:00Z".into(), text: "look".into() }],
        streams,
        sent_at: "2026-11-15T04:01:00Z".into(),
    }
}

#[tokio::test]
async fn a_report_reaches_the_operator_with_its_contact() {
    let mut config = Config::from_env(|key| match key {
        "SYNC_ABUSE_CONTACT" => Some("abuse@example.org".into()),
        "SYNC_OPERATOR_NAME" => Some("Example Chat".into()),
        _ => None,
    })
    .unwrap();
    config.limits.reports = Rate { burst: 2.0, per_second: 0.0001 };
    let (url, service) = start_with(config).await;
    let stream = StreamSecret::random().keys().id;
    let receipt = commy_sync::reporting::send(&url, host_report(vec![stream])).await.unwrap();
    assert_eq!(receipt.operator, "Example Chat");
    assert_eq!(receipt.contact.as_deref(), Some("abuse@example.org"));
    let kept = service.store.reports(true).await.unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, receipt.id);
    assert_eq!(kept[0].report.streams(), &[stream]);
    assert!(!kept[0].report.is_sealed(), "a service without a report key keeps reports as it always did");

    let mut bad = host_report(vec![]);
    bad.reason = "boring".into();
    assert_eq!(commy_sync::reporting::send(&url, bad).await, Err(commy_sync::reporting::ReportError::Refused(ErrorCode::BadFrame)));
    commy_sync::reporting::send(&url, host_report(vec![])).await.unwrap();
    assert_eq!(
        commy_sync::reporting::send(&url, host_report(vec![])).await,
        Err(commy_sync::reporting::ReportError::Refused(ErrorCode::RateLimited)),
        "one address cannot flood the operator"
    );
}

#[tokio::test]
async fn a_service_with_a_report_key_only_ever_holds_reports_sealed_to_it() {
    let secret = commy_sync::report_seal::ReportSecret::generate();
    let key = secret.public().to_text();
    let config = Config::from_env(|name| (name == "SYNC_REPORT_KEY").then(|| key.clone())).unwrap();
    let (url, service) = start_with(config).await;
    let stream = StreamSecret::random().keys().id;
    let sent = host_report(vec![stream]);
    let receipt = commy_sync::reporting::send(&url, sent.clone()).await.unwrap();
    let kept = service.store.report(&receipt.id).await.unwrap().unwrap();
    assert!(kept.report.is_sealed());
    assert_eq!(kept.report.streams(), &[stream], "the operator can remove the community without opening the report");
    let stored = serde_json::to_string(&kept.report).unwrap();
    assert!(!stored.contains("Night Owls") && !stored.contains("the owner posts this everywhere"));
    assert_eq!(kept.report.open(&secret), Ok(sent));
}

#[tokio::test]
async fn a_report_key_that_is_not_one_stops_the_service_from_starting() {
    let problem = Config::from_env(|name| (name == "SYNC_REPORT_KEY").then(|| "commy-report-secret1.AAAA".to_string())).unwrap_err();
    assert_eq!(problem, commy_sync_server::config::REPORT_KEY_PROBLEM);
}

#[tokio::test]
async fn the_about_page_names_the_operator_and_the_abuse_contact() {
    let config = Config::from_env(|key| (key == "SYNC_ABUSE_CONTACT").then(|| "https://example.org/abuse".to_string())).unwrap();
    let (url, _) = start_with(config).await;
    let address = url.trim_start_matches("ws://").trim_end_matches("/sync");
    let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
    socket.write_all(format!("GET /sync/about HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut reply = String::new();
    socket.read_to_string(&mut reply).await.unwrap();
    let body: serde_json::Value = serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["abuse_contact"], "https://example.org/abuse");
    assert_eq!(body["operator"], "this sync server");
    assert_eq!(body["takes_reports"], true);
    assert_eq!(body["seals_reports"], false);
    assert_eq!(body["protocol"], commy_sync::wire::PROTOCOL);
    assert_eq!(body["oldest_protocol"], commy_sync::wire::OLDEST_CLIENT_PROTOCOL);
    assert_eq!(body["version"], serde_json::Value::Null);
    assert_eq!(body["relay"], serde_json::Value::Null);
}

#[tokio::test]
async fn a_dropped_community_is_refused_and_others_carry_on() {
    let (url, service) = start().await;
    let dropped = StreamSecret::random().keys();
    let kept = StreamSecret::random().keys();
    let (writer, mut events) = SyncClient::spawn(url.clone());
    writer.follow(dropped.clone(), 0);
    writer.follow(kept.clone(), 0);
    assert_eq!(writer.append(dropped.id, b"before".to_vec()).await.unwrap(), 1);
    let (reader, mut reader_events) = SyncClient::spawn(url.clone());
    reader.follow(dropped.clone(), 0);
    caught_up(&mut reader_events).await;
    let receipt = commy_sync::reporting::send(&url, host_report(vec![dropped.id])).await.unwrap();
    let said = commy_sync_server::operator::run(&service.store, commy_sync_server::operator::Command::Drop(receipt.id)).await.unwrap();
    assert!(said.contains("1 streams refused"), "{said}");
    commy_sync_server::learn_dropped(&service).await;
    assert!(service.desk.is_dropped(&dropped.id));
    assert_eq!(refusal(&mut reader_events).await, (dropped.id, ErrorCode::Removed), "an app already following is told at once");

    let (late, mut late_events) = SyncClient::spawn(url.clone());
    late.follow(dropped.clone(), 0);
    assert_eq!(refusal(&mut late_events).await, (dropped.id, ErrorCode::Removed));
    assert!(writer.append(dropped.id, b"after".to_vec()).await.is_err(), "nothing new is stored for it");
    assert_eq!(service.store.head(&dropped.id).await.unwrap(), 0);
    assert_eq!(writer.append(kept.id, b"still here".to_vec()).await.unwrap(), 1);
    drop(events.try_recv());
}

fn heads_in(frames: &[ServerFrame]) -> Vec<commy_sync::wire::Head> {
    frames
        .iter()
        .filter_map(|f| match f {
            ServerFrame::Heads { heads } => Some(heads.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

#[tokio::test]
async fn a_watch_names_where_streams_stand_and_sends_no_entries() {
    use commy_sync::wire::{Head, WatchRequest};
    let (url, service) = start().await;
    let busy = StreamSecret::random().keys();
    let quiet = StreamSecret::random().keys();
    for n in 1..=3u8 {
        service.store.append(&busy.id, &[n; APPEND_NONCE_BYTES], &busy.seal(&[n]).unwrap(), 1).await.unwrap();
    }
    let mut forged = WatchRequest::of(&StreamSecret::random().keys());
    forged.stream = StreamSecret::random().keys().id;
    let mut socket = raw(&url).await;
    send(&mut socket, &ClientFrame::Watch { streams: vec![WatchRequest::of(&busy), WatchRequest::of(&quiet), forged.clone(), WatchRequest::of(&busy)] }).await;
    let frames = frames_until_quiet(&mut socket).await;
    assert!(frames.contains(&ServerFrame::stream_error(ErrorCode::BadStream, forged.stream)));
    assert_eq!(heads_in(&frames), vec![Head { stream: busy.id, head: 3 }, Head { stream: quiet.id, head: 0 }], "a stream named twice is watched once");
    assert!(!frames.iter().any(|f| matches!(f, ServerFrame::Entries { .. } | ServerFrame::Opened { .. })));
    assert_eq!(service.hub.live_streams(), 2);

    {
        let (writer, _writer_events) = SyncClient::spawn(url.clone());
        writer.follow_tail(busy.clone(), 0, Some(0));
        writer.append(busy.id, b"four".to_vec()).await.unwrap();
        writer.append(busy.id, b"five".to_vec()).await.unwrap();
        let mut heard = Vec::new();
        while !heard.contains(&Head { stream: busy.id, head: 5 }) {
            let frame = receive(&mut socket).await;
            assert!(!matches!(frame, ServerFrame::Entries { .. }), "a watcher gets positions, never bodies");
            heard.extend(heads_in(&[frame]));
        }
        assert!(heard.len() <= 2, "quick appends share a heads frame: {heard:?}");
    }

    send(&mut socket, &ClientFrame::Unwatch { streams: vec![busy.id, quiet.id] }).await;
    let (writer, _writer_events) = SyncClient::spawn(url.clone());
    writer.follow_tail(busy.clone(), 0, Some(0));
    writer.append(busy.id, b"six".to_vec()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(heads_in(&frames_until_quiet(&mut socket).await).is_empty(), "an unwatched stream stays silent");
    drop(writer);
    let deadline = tokio::time::Instant::now() + WAIT;
    while service.hub.live_streams() > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(service.hub.live_streams(), 0, "unwatching releases the streams");
}

#[tokio::test]
async fn one_connection_watches_a_bounded_number_of_streams() {
    use commy_sync::wire::{WatchRequest, MAX_WATCHED_PER_CONNECTION, MAX_WATCHES_PER_FRAME};
    let mut config = Config::from_env(|_| None).unwrap();
    config.limits.opens = Rate { burst: 1_000.0, per_second: 1_000.0 };
    let (url, service) = start_with(config).await;
    let mut socket = raw(&url).await;
    let too_many: Vec<WatchRequest> = (0..MAX_WATCHES_PER_FRAME + 1).map(|_| WatchRequest::of(&StreamSecret::random().keys())).collect();
    send(&mut socket, &ClientFrame::Watch { streams: too_many }).await;
    assert_eq!(heads_in(&frames_until_quiet(&mut socket).await).len(), MAX_WATCHES_PER_FRAME, "one frame watches a bounded number");
    while service.hub.live_streams() < MAX_WATCHED_PER_CONNECTION {
        let left = MAX_WATCHED_PER_CONNECTION - service.hub.live_streams();
        let batch: Vec<WatchRequest> = (0..left.min(MAX_WATCHES_PER_FRAME)).map(|_| WatchRequest::of(&StreamSecret::random().keys())).collect();
        send(&mut socket, &ClientFrame::Watch { streams: batch }).await;
        frames_until_quiet(&mut socket).await;
    }
    let one_more = StreamSecret::random().keys();
    send(&mut socket, &ClientFrame::Watch { streams: vec![WatchRequest::of(&one_more)] }).await;
    assert_eq!(receive(&mut socket).await, ServerFrame::stream_error(ErrorCode::TooManyStreams, one_more.id));
    open_raw(&mut socket, &StreamSecret::random().keys()).await;
    socket.close(None).await.unwrap();
    drop(socket);
    let deadline = tokio::time::Instant::now() + WAIT;
    while service.hub.live_streams() > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(service.hub.live_streams(), 0, "a closed connection releases what it watched");
}

async fn head(events: &mut UnboundedReceiver<SyncEvent>) -> (commy_sync::StreamId, u64) {
    loop {
        match tokio::time::timeout(WAIT, events.recv()).await.expect("a head in time").expect("client running") {
            SyncEvent::Head { stream, head } => return (stream, head),
            SyncEvent::Entry { .. } => panic!("a watched stream sends no entries"),
            _ => continue,
        }
    }
}

#[tokio::test]
async fn a_client_hears_heads_of_watched_streams_and_reads_them_once_followed() {
    let (url, _) = start().await;
    let keys = StreamSecret::random().keys();
    let (watcher, mut events) = SyncClient::spawn(url.clone());
    watcher.watch(vec![keys.clone()]);
    assert_eq!(head(&mut events).await, (keys.id, 0));
    let (writer, _writer_events) = SyncClient::spawn(url.clone());
    writer.follow_tail(keys.clone(), 0, Some(0));
    writer.append(keys.id, b"hello".to_vec()).await.unwrap();
    assert_eq!(head(&mut events).await, (keys.id, 1));
    watcher.follow(keys.clone(), 0);
    assert_eq!(caught_up(&mut events).await, vec![(1, b"hello".to_vec())]);
}

mod passes {
    use super::*;
    use commy_sync::pass::{epoch_of, Pass, PassKey, PASS_KEY_BITS};
    use commy_sync_server::config::PassSettings;
    use rsa::pkcs8::EncodePublicKey;
    use rsa::traits::{PrivateKeyParts, PublicKeyParts};
    use rsa::{BigUint, RsaPrivateKey};
    use std::sync::{Mutex, OnceLock};

    const ISSUER: &str = "https://accounts.example.org";

    fn issuer() -> &'static RsaPrivateKey {
        static KEY: OnceLock<RsaPrivateKey> = OnceLock::new();
        KEY.get_or_init(|| RsaPrivateKey::new(&mut rand::thread_rng(), PASS_KEY_BITS).unwrap())
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
    }

    fn der() -> Vec<u8> {
        issuer().to_public_key().to_public_key_der().unwrap().as_bytes().to_vec()
    }

    fn pass() -> Pass {
        let key = PassKey::from_der(epoch_of(now_ms()), &der()).unwrap();
        let (blinded, pending) = key.blind(&mut rand::thread_rng()).unwrap();
        let private = issuer();
        let signed = BigUint::from_bytes_be(&blinded).modpow(private.d(), private.n()).to_bytes_be();
        let mut blind_sig = vec![0u8; private.size() - signed.len()];
        blind_sig.extend_from_slice(&signed);
        key.finish(pending, &blind_sig).unwrap()
    }

    async fn start_taking_passes(required: bool) -> (String, Arc<Service>) {
        let mut config = Config::from_env(|_| None).unwrap();
        config.limits.new_streams = Rate { burst: 1.0, per_second: 0.0001 };
        config.passes = Some(PassSettings { issuer: ISSUER.into(), keys_url: "http://127.0.0.1:9/keys".into(), required });
        let (url, service) = start_with(config).await;
        let key = data_encoding::BASE64URL_NOPAD.encode(&der());
        let published = serde_json::json!({ "keys": [{ "epoch": epoch_of(now_ms()), "der": key }] }).to_string();
        assert_eq!(service.passes.learn(&published), Ok(1));
        (url, service)
    }

    async fn greeted(url: &str) -> Raw {
        let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let greeting = receive(&mut socket).await.greeting().unwrap();
        assert_eq!(greeting.passes.as_deref(), Some(ISSUER));
        socket
    }

    async fn answer(socket: &mut Raw) -> Result<u64, ErrorCode> {
        loop {
            match receive(socket).await {
                ServerFrame::Appended { seq, .. } => return Ok(seq),
                ServerFrame::Error { code, .. } => return Err(code),
                _ => continue,
            }
        }
    }

    fn append(keys: &commy_sync::StreamKeys) -> ClientFrame {
        ClientFrame::append(keys, rand::random(), keys.seal(b"hi").unwrap())
    }

    #[tokio::test]
    async fn an_app_carrying_passes_starts_more_new_streams_than_its_address_could() {
        let (url, _) = start_taking_passes(false).await;
        let purse_holds = Arc::new(Mutex::new(vec![pass(), pass(), pass()]));
        let held = purse_holds.clone();
        let (client, mut events) = SyncClient::spawn(url);
        client.carry(Arc::new(move |issuer: &str| if issuer == ISSUER { held.lock().unwrap().pop() } else { None }));
        let streams: Vec<_> = (0..4).map(|_| StreamSecret::random().keys()).collect();
        for keys in &streams {
            client.follow(keys.clone(), 0);
        }
        for _ in &streams {
            caught_up(&mut events).await;
        }
        for keys in &streams {
            let seq = tokio::time::timeout(WAIT, client.append(keys.id, b"first".to_vec())).await.expect("in time").unwrap();
            assert_eq!(seq, 1);
        }
        assert!(purse_holds.lock().unwrap().is_empty(), "three streams took a pass each, the fourth used the address allowance");
        assert_eq!(tokio::time::timeout(WAIT, client.append(streams[0].id, b"second".to_vec())).await.expect("in time").unwrap(), 2);
    }

    #[tokio::test]
    async fn a_pass_counts_once_and_a_forged_one_not_at_all() {
        let (url, _) = start_taking_passes(false).await;
        let mut socket = greeted(&url).await;
        let streams: Vec<_> = (0..4).map(|_| StreamSecret::random().keys()).collect();
        for keys in &streams {
            open_raw(&mut socket, keys).await;
        }
        let once = pass();
        send(&mut socket, &append(&streams[0]).with_pass(once.clone())).await;
        assert_eq!(answer(&mut socket).await, Ok(1));
        send(&mut socket, &append(&streams[1]).with_pass(once.clone())).await;
        assert_eq!(answer(&mut socket).await, Ok(1), "a spent pass falls back to the address allowance");
        send(&mut socket, &append(&streams[2]).with_pass(once)).await;
        assert_eq!(answer(&mut socket).await, Err(ErrorCode::RateLimited), "and that allowance is used up");
        let mut forged = pass();
        forged.token.0[0] ^= 1;
        send(&mut socket, &append(&streams[3]).with_pass(forged)).await;
        assert_eq!(answer(&mut socket).await, Err(ErrorCode::RateLimited));
        send(&mut socket, &append(&streams[3]).with_pass(pass())).await;
        assert_eq!(answer(&mut socket).await, Ok(1));
    }

    #[tokio::test]
    async fn a_service_that_requires_passes_refuses_new_streams_without_one() {
        let (url, _) = start_taking_passes(true).await;
        let mut socket = greeted(&url).await;
        let fresh = StreamSecret::random().keys();
        open_raw(&mut socket, &fresh).await;
        send(&mut socket, &append(&fresh)).await;
        assert_eq!(answer(&mut socket).await, Err(ErrorCode::PassNeeded));
        send(&mut socket, &append(&fresh).with_pass(pass())).await;
        assert_eq!(answer(&mut socket).await, Ok(1));
        send(&mut socket, &append(&fresh)).await;
        assert_eq!(answer(&mut socket).await, Ok(2), "only a stream's first entry needs a pass");
    }
}
