use commy_bot::line::LINE_RATE;
use commy_bot::{TalkOver, VoiceLine};
use commy_crew::live::{Live, QUIET_AFTER, VOICES};
use commy_crew::openrouter::Key;
use n0_future::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const SECRET: &str = "sk-or-owner-secret";

async fn studio() -> (Live, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = format!("http://{}/api/v1", listener.local_addr().unwrap());
    (Live::new(&api, Key::new(SECRET).unwrap(), &VOICES[0]).unwrap(), listener)
}

async fn answer(listener: &TcpListener) -> (WebSocketStream<TcpStream>, String) {
    let (stream, _) = listener.accept().await.unwrap();
    let asked: Arc<Mutex<String>> = Arc::default();
    let note = asked.clone();
    #[allow(clippy::result_large_err)]
    let check = move |request: &Request, response: Response| {
        assert_eq!(request.headers()["authorization"], format!("Bearer {SECRET}"));
        *note.lock().unwrap() = request.uri().to_string();
        Ok::<_, ErrorResponse>(response)
    };
    let socket = tokio_tungstenite::accept_hdr_async(stream, check).await.unwrap();
    let asked = asked.lock().unwrap().clone();
    (socket, asked)
}

async fn next(socket: &mut WebSocketStream<TcpStream>) -> Value {
    loop {
        if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

async fn tell(socket: &mut WebSocketStream<TcpStream>, note: Value) {
    socket.send(Message::Text(note.to_string().into())).await.unwrap();
}

async fn hang_up(socket: &mut WebSocketStream<TcpStream>, reason: &str) {
    socket.close(Some(CloseFrame { code: CloseCode::Policy, reason: reason.to_string().into() })).await.unwrap();
}

fn words() -> Vec<Vec<u8>> {
    let mut encoder = commy_audio::codec::VoiceEncoder::new();
    let tone: Vec<i16> = (0..commy_audio::FRAME_SIZE * 20).map(|i| ((i as f32 * 0.06).sin() * 9000.0) as i16).collect();
    tone.chunks(commy_audio::FRAME_SIZE).map(|frame| encoder.encode(frame).unwrap()).collect()
}

#[tokio::test]
async fn a_talk_goes_both_ways_and_ends_when_the_line_is_let_go() {
    let (live, listener) = studio().await;
    let said = Arc::new(Mutex::new(0usize));
    let count = said.clone();
    let (hear, line) = VoiceLine::open(move |_| *count.lock().unwrap() += 1);
    let talk = tokio::spawn(live.talk("Be Cosmo.".into(), line, Duration::from_secs(30)));
    for (seq, packet) in words().into_iter().enumerate() {
        hear.try_send((seq as u32, packet)).unwrap();
    }
    let (mut socket, asked) = answer(&listener).await;
    assert!(asked.starts_with("/api/alpha/realtime?model=openai%2Fgpt-realtime-2.1-mini&provider="), "{asked}");
    assert!(asked.contains("azure") && asked.contains("allow_fallbacks%22%3Afalse"), "only the private company may run it: {asked}");
    let setup = next(&mut socket).await;
    assert_eq!((&setup["type"], &setup["session"]["instructions"]), (&json!("session.update"), &json!("Be Cosmo.")));
    assert!(setup["session"]["audio"]["input"]["turn_detection"]["silence_duration_ms"].as_u64().is_some_and(|quiet| (700..1400).contains(&quiet)), "a short pause is not the end of a turn, and the line plays more quiet than this");
    tell(&mut socket, json!({ "type": "session.updated" })).await;
    let mut heard = 0;
    while heard < LINE_RATE as usize / 5 * 2 {
        let note = next(&mut socket).await;
        assert_eq!(note["type"], "input_audio_buffer.append");
        heard += data_encoding::BASE64.decode(note["audio"].as_str().unwrap().as_bytes()).unwrap().len();
    }
    let quarter = data_encoding::BASE64.encode(&vec![1u8; LINE_RATE as usize / 2]);
    tell(&mut socket, json!({ "type": "response.created" })).await;
    tell(&mut socket, json!({ "type": "response.output_audio.delta", "delta": quarter })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let spoken = *said.lock().unwrap();
    assert!((20..=30).contains(&spoken), "a quarter of a second: {spoken}");
    tell(&mut socket, json!({ "type": "response.output_audio.delta", "delta": quarter })).await;
    tell(&mut socket, json!({ "type": "input_audio_buffer.speech_started" })).await;
    tell(&mut socket, json!({ "type": "response.output_audio.delta", "delta": quarter })).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(*said.lock().unwrap() < spoken + 10, "it stops talking when the person speaks");
    drop(hear);
    let end = tokio::time::timeout(Duration::from_secs(3), async { while !matches!(socket.next().await, None | Some(Ok(Message::Close(_))) | Some(Err(_))) {} });
    end.await.expect("the session closes");
    assert_eq!(talk.await.unwrap(), None);
}

#[tokio::test]
async fn every_ending_has_a_reason_people_can_act_on() {
    for (reason, over) in [("budget_exhausted", TalkOver::OutOfCredit), ("access_revoked", TalkOver::KeyRefused), ("max_session_duration", TalkOver::TimeUp), ("provider_closed", TalkOver::Unavailable)] {
        let (live, listener) = studio().await;
        let (_hear, line) = VoiceLine::open(|_| {});
        let talk = tokio::spawn(live.talk(String::new(), line, Duration::from_secs(30)));
        let (mut socket, _) = answer(&listener).await;
        hang_up(&mut socket, reason).await;
        assert_eq!(talk.await.unwrap(), Some(over), "{reason}");
    }
}

#[tokio::test]
async fn a_refused_key_or_an_empty_account_is_told_apart() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for (status, over) in [("401 Unauthorized", TalkOver::KeyRefused), ("402 Payment Required", TalkOver::OutOfCredit), ("503 Service Unavailable", TalkOver::Unavailable)] {
        let (live, listener) = studio().await;
        let (_hear, line) = VoiceLine::open(|_| {});
        let talk = tokio::spawn(live.talk(String::new(), line, Duration::from_secs(30)));
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.read(&mut [0u8; 4096]).await.unwrap();
        stream.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\n\r\n").as_bytes()).await.unwrap();
        assert_eq!(talk.await.unwrap(), Some(over), "{status}");
    }
}

#[tokio::test]
async fn a_talk_stops_at_its_limit_or_after_a_quiet_spell() {
    for (longest, over) in [(Duration::from_secs(5), TalkOver::TimeUp), (QUIET_AFTER * 5, TalkOver::Quiet)] {
        let (live, listener) = studio().await;
        let (_hear, line) = VoiceLine::open(|_| {});
        let talk = tokio::spawn(live.talk(String::new(), line, longest));
        let (mut socket, _) = answer(&listener).await;
        next(&mut socket).await;
        tell(&mut socket, json!({ "type": "session.updated" })).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let started = Instant::now();
        tokio::time::pause();
        assert_eq!(talk.await.unwrap(), Some(over));
        assert!(started.elapsed() <= longest.min(QUIET_AFTER + Duration::from_secs(1)));
        tokio::time::resume();
    }
}
