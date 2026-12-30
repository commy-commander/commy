use crate::openrouter::Key;
use anyhow::{Context, Result};
use commy_bot::line::LINE_RATE;
use commy_bot::{TalkOver, VoiceLine};
use data_encoding::BASE64;
use n0_future::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{HeaderValue, AUTHORIZATION, USER_AGENT};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

pub const LIVE_PATH: &str = "/alpha/realtime";
pub const QUIET_AFTER: Duration = Duration::from_secs(60);
const CONNECT_WAIT: Duration = Duration::from_secs(15);
const READY_WAIT: Duration = Duration::from_secs(10);
const TURN_ENDS_AFTER_MS: u32 = 900;
const PIECE: usize = LINE_RATE as usize / 25;
const MOST_HELD: usize = LINE_RATE as usize * 10;
const MAX_NOTE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub company: &'static str,
}

pub const VOICES: &[Voice] = &[
    Voice { id: "openai/gpt-realtime-2.1-mini", name: "GPT Realtime Mini", about: "Low cost", company: "azure" },
    Voice { id: "microsoft/realtime-flash-1", name: "Microsoft Realtime Flash", about: "Low cost", company: "azure" },
    Voice { id: "openai/gpt-realtime-2.1", name: "GPT Realtime", about: "Better at hard questions, costs more", company: "azure" },
    Voice { id: "elevenlabs/realtime-v1-mini", name: "ElevenLabs Mini", about: "Very expressive, costs more", company: "elevenlabs" },
];

pub fn voice(id: &str) -> Option<&'static Voice> {
    VOICES.iter().find(|voice| voice.id == id)
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Live {
    address: String,
    key: Key,
}

impl Live {
    pub fn new(api: &str, key: Key, voice: &Voice) -> Result<Self> {
        let root = api.trim_end_matches('/').trim_end_matches("/v1");
        let root = root.strip_prefix("http").map(|rest| format!("ws{rest}")).context("the address of OpenRouter is not a web address")?;
        let mut address = reqwest::Url::parse(&format!("{root}{LIVE_PATH}")).context("the address of OpenRouter is not valid")?;
        let only = json!({ "only": [voice.company], "allow_fallbacks": false }).to_string();
        address.query_pairs_mut().append_pair("model", voice.id).append_pair("provider", &only);
        Ok(Self { address: address.into(), key })
    }

    async fn dial(&self) -> Result<Socket, TalkOver> {
        let mut request = self.address.as_str().into_client_request().map_err(|_| TalkOver::Unavailable)?;
        let mut pass = HeaderValue::from_str(&format!("Bearer {}", self.key.secret())).map_err(|_| TalkOver::KeyRefused)?;
        pass.set_sensitive(true);
        request.headers_mut().insert(AUTHORIZATION, pass);
        request.headers_mut().insert(USER_AGENT, HeaderValue::from_static("Commy bot"));
        let limits = WebSocketConfig::default().max_message_size(Some(MAX_NOTE_BYTES)).max_frame_size(Some(MAX_NOTE_BYTES));
        let secure = self.address.starts_with("wss://").then(tls);
        let attempt = tokio_tungstenite::connect_async_tls_with_config(request, Some(limits), false, secure);
        match tokio::time::timeout(CONNECT_WAIT, attempt).await {
            Ok(Ok((socket, _))) => Ok(socket),
            Ok(Err(Error::Http(answer))) => Err(refused(answer.status().as_u16())),
            Ok(Err(_)) | Err(_) => Err(TalkOver::Unavailable),
        }
    }

    pub async fn talk(self, rules: String, mut line: VoiceLine, longest: Duration) -> Option<TalkOver> {
        let ends = Instant::now() + longest;
        let mut held = Vec::new();
        let dialing = self.dial();
        tokio::pin!(dialing);
        let mut socket = loop {
            tokio::select! {
                dialed = &mut dialing => match dialed {
                    Ok(socket) => break socket,
                    Err(why) => return Some(why),
                },
                heard = line.hear() => hold(&mut held, heard?),
            }
        };
        let over = converse(&mut socket, &rules, &mut line, held, ends).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), socket.close(None)).await;
        over
    }
}

fn hold(held: &mut Vec<i16>, heard: Vec<i16>) {
    held.extend(heard);
    let extra = held.len().saturating_sub(MOST_HELD);
    held.drain(..extra);
}

async fn converse(socket: &mut Socket, rules: &str, line: &mut VoiceLine, mut held: Vec<i16>, ends: Instant) -> Option<TalkOver> {
    if !send(socket, &setup(rules)).await {
        return Some(TalkOver::Unavailable);
    }
    let ready_by = Instant::now() + READY_WAIT;
    let mut session = Session { ready: false, hearing: false, cut_off: false, last_word: Instant::now() };
    loop {
        if session.hearing || line.is_speaking() {
            session.last_word = Instant::now();
        }
        let wake = if session.ready { ends.min(session.last_word + QUIET_AFTER) } else { ready_by };
        tokio::select! {
            heard = line.hear() => {
                hold(&mut held, heard?);
                while session.ready && held.len() >= PIECE {
                    let piece: Vec<i16> = held.drain(..PIECE).collect();
                    if !send(socket, &json!({ "type": "input_audio_buffer.append", "audio": packed(&piece) })).await {
                        return Some(TalkOver::Unavailable);
                    }
                }
            }
            news = socket.next() => match news {
                Some(Ok(Message::Text(text))) => {
                    let note = serde_json::from_str(&text).unwrap_or(Value::Null);
                    if let Some(why) = session.take(&note, line) {
                        return Some(why);
                    }
                }
                Some(Ok(Message::Close(frame))) => return Some(frame.map_or(TalkOver::Unavailable, |frame| ended(&frame.reason))),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return Some(TalkOver::Unavailable),
            },
            _ = tokio::time::sleep_until(wake) => {
                let now = Instant::now();
                if !session.ready {
                    return Some(TalkOver::Unavailable);
                }
                if now >= ends {
                    return Some(TalkOver::TimeUp);
                }
                if !session.hearing && !line.is_speaking() {
                    return Some(TalkOver::Quiet);
                }
            }
        }
    }
}

struct Session {
    ready: bool,
    hearing: bool,
    cut_off: bool,
    last_word: Instant,
}

impl Session {
    fn take(&mut self, note: &Value, line: &VoiceLine) -> Option<TalkOver> {
        match note["type"].as_str().unwrap_or_default() {
            "session.updated" => self.ready = true,
            "input_audio_buffer.speech_started" => {
                self.hearing = true;
                self.cut_off = true;
                line.hush();
            }
            "input_audio_buffer.speech_stopped" => self.hearing = false,
            "response.created" => self.cut_off = false,
            "response.output_audio.delta" | "response.audio.delta" if !self.cut_off => {
                self.last_word = Instant::now();
                line.say(&unpacked(note["delta"].as_str().unwrap_or_default()));
            }
            "error" => {
                let code = note.pointer("/error/code").and_then(Value::as_str).unwrap_or_default();
                tracing::warn!("OpenRouter's live voice said: {code}");
                let ends_it = !self.ready && code != "session_option_ignored";
                return ends_it.then_some(TalkOver::Unavailable);
            }
            _ => {}
        }
        None
    }
}

fn setup(rules: &str) -> Value {
    let format = json!({ "type": "audio/pcm", "rate": LINE_RATE });
    json!({
        "type": "session.update",
        "session": {
            "type": "realtime",
            "instructions": rules,
            "output_modalities": ["audio"],
            "audio": {
                "input": { "format": format, "turn_detection": { "type": "server_vad", "silence_duration_ms": TURN_ENDS_AFTER_MS } },
                "output": { "format": format },
            },
        },
    })
}

async fn send(socket: &mut Socket, note: &Value) -> bool {
    socket.send(Message::Text(note.to_string().into())).await.is_ok()
}

fn refused(status: u16) -> TalkOver {
    match status {
        401 | 403 => TalkOver::KeyRefused,
        402 => TalkOver::OutOfCredit,
        _ => TalkOver::Unavailable,
    }
}

fn ended(reason: &str) -> TalkOver {
    match reason {
        "budget_exhausted" => TalkOver::OutOfCredit,
        "access_revoked" => TalkOver::KeyRefused,
        "idle_timeout" => TalkOver::Quiet,
        "max_session_duration" => TalkOver::TimeUp,
        _ => TalkOver::Unavailable,
    }
}

fn packed(pcm: &[i16]) -> String {
    BASE64.encode(&pcm.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())
}

fn unpacked(text: &str) -> Vec<i16> {
    let bytes = BASE64.decode(text.as_bytes()).unwrap_or_default();
    bytes.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])).collect()
}

fn tls() -> Connector {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Connector::Rustls(Arc::new(config))
}
