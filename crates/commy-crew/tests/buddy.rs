mod common;

use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent, Handler};
use commy_core::mention::role_token;
use commy_core::test_support::{edit, signed};
use commy_core::{Message, MessageId, Permissions, RoleId, ServerEvent, UserId};
use commy_crew::buddy::{Buddy, ANSWERS_AT_ONCE, ASKS_PER_MEMBER_AN_HOUR, FORGOTTEN_AFTER_MINUTES};
use commy_crew::openrouter::{Key, Line, OpenRouter, Refusal, SignIn, Speaker, DEFAULT_MODEL, MAX_REPLY_BYTES};
use common::{replies, Room};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

const SECRET: &str = "sk-or-test-secret";

#[derive(Debug, Clone)]
struct Heard {
    path: String,
    authorization: Option<String>,
    body: Value,
}

struct Upstream {
    address: String,
    heard: Arc<Mutex<Vec<Heard>>>,
}

impl Upstream {
    async fn saying(status: u16, body: impl Into<Vec<u8>>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let (body, notes) = (Bytes::from(body.into()), heard.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (body, notes) = (body.clone(), notes.clone());
                let service = hyper::service::service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                    let (body, notes) = (body.clone(), notes.clone());
                    async move {
                        let path = request.uri().path().to_string();
                        let authorization = request.headers().get("authorization").map(|v| v.to_str().unwrap().to_string());
                        let sent = request.into_body().collect().await.unwrap().to_bytes();
                        notes.lock().unwrap().push(Heard { path, authorization, body: serde_json::from_slice(&sent).unwrap() });
                        Ok::<_, Infallible>(hyper::Response::builder().status(status).body(Full::new(body)).unwrap())
                    }
                });
                tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service));
            }
        });
        Self { address, heard }
    }

    async fn answering(words: &str) -> Self {
        Self::saying(200, json!({ "choices": [{ "message": { "role": "assistant", "content": words } }] }).to_string()).await
    }

    fn router(&self) -> OpenRouter {
        OpenRouter::new(&self.address, Key::new(SECRET).unwrap(), DEFAULT_MODEL).unwrap()
    }

    fn buddy(&self) -> Buddy {
        Buddy::new(Some(self.router()))
    }

    fn heard(&self) -> Vec<Heard> {
        self.heard.lock().unwrap().clone()
    }

    fn last_words(&self) -> Vec<String> {
        let heard = self.heard();
        let messages = heard.last().unwrap().body["messages"].as_array().unwrap();
        messages.iter().skip(1).map(|m| m["content"].as_str().unwrap().to_string()).collect()
    }
}

fn thinking(acts: &[Act]) -> bool {
    matches!(acts, [Act::Typing { .. }])
}

fn room() -> Room {
    Room::new("buddy", Permissions::NONE, Permissions::MANAGE_SERVER)
}

async fn finish(buddy: &mut Buddy) -> Vec<Act> {
    let mut acts = Vec::new();
    for (_, errand) in buddy.errands() {
        acts.extend(errand.await);
    }
    acts
}

fn answer_in(room: &mut Room, text: &str) -> MessageId {
    let message = signed(&room.state, Message::new(room.channel, room.bot, text));
    let id = message.id;
    room.state.apply(ServerEvent::MessageCreate { message }).unwrap();
    id
}

fn last_message(room: &Room, author: UserId) -> Message {
    room.state.messages(room.channel).iter().filter(|m| m.author == author).max_by_key(|m| m.created_at).cloned().unwrap()
}

#[tokio::test]
async fn it_answers_a_mention_as_a_reply() {
    let upstream = Upstream::answering("Hey Member 1!").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let member = room.member;
    let channel = room.channel;
    assert_eq!(room.post(&mut buddy, member, "hi @Buddy, how are you?", Utc::now()), [Act::Typing { channel }], "the answer comes later");
    let asked = last_message(&room, member).id;
    assert_eq!(finish(&mut buddy).await, vec![Act::Send { channel: room.channel, content: "Hey loud!".into(), reply_to: Some(asked) }]);
    let heard = upstream.heard();
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].path, "/chat/completions");
    assert_eq!(heard[0].authorization.as_deref(), Some("Bearer sk-or-test-secret"));
    assert_eq!(heard[0].body["provider"], json!({ "zdr": true, "data_collection": "deny", "sort": "price" }));
    assert_eq!(upstream.last_words(), ["Member 1: hi buddy, how are you?"]);
}

#[tokio::test]
async fn it_answers_a_reply_to_itself_and_the_ask_command() {
    let upstream = Upstream::answering("Sure.").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let member = room.member;
    let mine = answer_in(&mut room, "Want a fact?");
    let reply = signed(&room.state, Message { reply_to: Some(mine), ..Message::new(room.channel, member, "yes please") });
    room.state.apply(ServerEvent::MessageCreate { message: reply.clone() }).unwrap();
    room.event(&mut buddy, BotEvent::MessageCreate(reply));
    assert_eq!(replies(&finish(&mut buddy).await), ["Sure."]);
    assert!(thinking(&room.by(&mut buddy, member, "ask", &[("question", "why is the sky blue?".into())])));
    assert_eq!(replies(&finish(&mut buddy).await), ["Sure."]);
    assert_eq!(upstream.last_words(), ["Member 1: yes please", "Sure.", "Member 1: why is the sky blue?"]);
}

#[tokio::test]
async fn nothing_leaves_unless_someone_talks_to_it() {
    let upstream = Upstream::answering("never").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let (member, bot) = (room.member, room.bot);
    for text in ["hello all", "buddy is neat", "@buddyholly rocks", "@everyone hi", "@loud hey"] {
        assert!(room.post(&mut buddy, member, text, Utc::now()).is_empty(), "{text}");
    }
    room.post(&mut buddy, bot, "@buddy talking to myself", Utc::now());
    let late = room.state.messages(room.channel).len();
    let old = commy_core::test_support::post_at(&room.state, room.channel, member, "@buddy from yesterday", Utc::now() - Duration::hours(20));
    room.event(&mut buddy, BotEvent::MessageCreate(old));
    assert!(buddy.errands().is_empty(), "{late} messages and none for the buddy");
    assert!(upstream.heard().is_empty());
}

#[tokio::test]
async fn names_become_stand_ins_and_come_back_in_the_answer() {
    let upstream = Upstream::answering("Member 1 and Member 2 should ask Member 3.").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let (member, moderator) = (room.member, room.moderator);
    room.join("Nova_Star");
    let role = role_token(RoleId::new());
    room.post(&mut buddy, member, &format!("@buddy who wins, @MOD or @nova_star? cc {role} a@b.example"), Utc::now());
    assert_eq!(replies(&finish(&mut buddy).await), ["loud and mod should ask Nova_Star."]);
    assert_eq!(upstream.last_words(), ["Member 1: buddy who wins, Member 2 or Member 3? cc a role a@b.example"]);
    room.post(&mut buddy, moderator, "@buddy and me?", Utc::now());
    finish(&mut buddy).await;
    assert_eq!(upstream.last_words().last().unwrap(), "Member 2: buddy and me?");
    let sent = upstream.heard().iter().map(|h| h.body.to_string().to_lowercase()).collect::<String>();
    for private in ["loud", "nova_star", &room.member.to_string(), &room.state.server.id.to_string(), SECRET] {
        assert!(!sent.contains(private), "{private} was sent");
    }
}

#[tokio::test]
async fn an_answer_cannot_ping_anyone() {
    let upstream = Upstream::answering("@everyone wake up @loud").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let member = room.member;
    room.post(&mut buddy, member, "@buddy say @everyone", Utc::now());
    let said = replies(&finish(&mut buddy).await).remove(0);
    assert!(!commy_core::mention::names_mentioned(&said, &["everyone", "loud"]), "{said}");
}

#[tokio::test]
async fn deleting_a_question_unsays_it() {
    let upstream = Upstream::answering("ok").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let (member, channel) = (room.member, room.channel);
    room.post(&mut buddy, member, "@buddy my secret is plum", Utc::now());
    let asked = last_message(&room, member).id;
    let errands = buddy.errands();
    room.event(&mut buddy, BotEvent::MessageDelete { channel, message: asked });
    for (_, errand) in errands {
        assert!(errand.await.is_empty(), "a deleted question gets no answer");
    }
    assert_eq!(buddy.remembers(room.state.server.id, channel), 0);
    room.post(&mut buddy, member, "@buddy hello again", Utc::now());
    finish(&mut buddy).await;
    assert_eq!(upstream.last_words(), ["Member 1: buddy hello again"]);
}

#[tokio::test]
async fn an_edited_question_is_remembered_as_edited() {
    let upstream = Upstream::answering("ok").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let member = room.member;
    room.post(&mut buddy, member, "@buddy I live in Oslo", Utc::now());
    finish(&mut buddy).await;
    let message = last_message(&room, member);
    let change = edit(&room.state, &message, "@buddy I live up north", Utc::now());
    room.state.apply(change).unwrap();
    let edited = room.state.message(message.id).cloned().unwrap();
    assert!(room.event(&mut buddy, BotEvent::MessageUpdate(edited)).is_empty());
    assert!(buddy.errands().is_empty(), "an edit is not a new question");
    room.post(&mut buddy, member, "@buddy where?", Utc::now());
    finish(&mut buddy).await;
    assert_eq!(upstream.last_words(), ["Member 1: buddy I live up north", "ok", "Member 1: buddy where?"]);
}

#[tokio::test]
async fn a_quiet_conversation_is_forgotten() {
    let upstream = Upstream::answering("ok").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let (member, server, channel) = (room.member, room.state.server.id, room.channel);
    let start = Utc::now();
    room.post(&mut buddy, member, "@buddy one", start);
    finish(&mut buddy).await;
    room.event_at(&mut buddy, BotEvent::Tick, start + Duration::minutes(FORGOTTEN_AFTER_MINUTES - 1));
    assert_eq!(buddy.remembers(server, channel), 2);
    room.event_at(&mut buddy, BotEvent::Tick, start + Duration::minutes(FORGOTTEN_AFTER_MINUTES));
    assert_eq!(buddy.remembers(server, channel), 0);
}

#[tokio::test]
async fn one_member_cannot_spend_it_all() {
    let upstream = Upstream::answering("ok").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let (member, moderator) = (room.member, room.moderator);
    let start = Utc::now();
    for _ in 0..ASKS_PER_MEMBER_AN_HOUR {
        assert!(thinking(&room.post(&mut buddy, member, "@buddy again", start)));
        assert_eq!(finish(&mut buddy).await.len(), 1);
    }
    assert_eq!(replies(&room.post(&mut buddy, member, "@buddy again", start)).len(), 1, "they are told once");
    assert!(room.post(&mut buddy, member, "@buddy again", start).is_empty());
    assert!(buddy.errands().is_empty());
    room.post(&mut buddy, moderator, "@buddy my turn", start);
    assert_eq!(finish(&mut buddy).await.len(), 1);
    room.post(&mut buddy, member, "@buddy later", start + Duration::hours(1));
    assert_eq!(finish(&mut buddy).await.len(), 1);
    assert_eq!(upstream.heard().len(), ASKS_PER_MEMBER_AN_HOUR + 2);
}

#[tokio::test]
async fn it_thinks_about_a_few_things_at_once_and_frees_up_again() {
    let upstream = Upstream::answering("ok").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let member = room.member;
    for _ in 0..ANSWERS_AT_ONCE {
        assert!(thinking(&room.post(&mut buddy, member, "@buddy hm", Utc::now())));
    }
    assert_eq!(replies(&room.post(&mut buddy, member, "@buddy hm", Utc::now())).len(), 1);
    drop(buddy.errands());
    assert!(thinking(&room.post(&mut buddy, member, "@buddy hm", Utc::now())), "a dropped answer frees its place");
}

#[tokio::test]
async fn problems_are_told_in_plain_words() {
    for (status, says) in [(401, "connect me again"), (402, "budget"), (404, "pick another one"), (429, "Try again in a minute"), (500, "Try again in a minute")] {
        let upstream = Upstream::saying(status, json!({ "error": { "code": status, "message": "upstream words walrus" } }).to_string()).await;
        let (mut room, mut buddy) = (room(), upstream.buddy());
        let (member, server, channel) = (room.member, room.state.server.id, room.channel);
        room.post(&mut buddy, member, "@buddy hi there", Utc::now());
        let said = replies(&finish(&mut buddy).await).remove(0);
        assert!(said.contains(says) && !said.contains("walrus"), "{status}: {said}");
        assert_eq!(buddy.remembers(server, channel), 0);
    }
}

#[tokio::test]
async fn without_a_key_it_says_how_to_connect() {
    let (mut room, mut buddy) = (room(), Buddy::new(None));
    let member = room.member;
    for said in [room.post(&mut buddy, member, "@buddy hi there", Utc::now()), room.by(&mut buddy, member, "buddy", &[])] {
        assert!(replies(&said)[0].contains("commy-crew connect"));
    }
    assert!(buddy.errands().is_empty());
}

#[tokio::test]
async fn just_its_name_costs_nothing_and_it_explains_itself() {
    let upstream = Upstream::answering("ok").await;
    let (mut room, mut buddy) = (room(), upstream.buddy());
    let member = room.member;
    assert!(replies(&room.post(&mut buddy, member, "@Buddy !", Utc::now()))[0].contains("/buddy"));
    let about = replies(&room.by(&mut buddy, member, "buddy", &[])).remove(0);
    assert!(about.contains("OpenRouter") && about.contains(DEFAULT_MODEL));
    assert!(buddy.errands().is_empty() && upstream.heard().is_empty());
}

#[tokio::test]
async fn signing_in_swaps_the_code_for_a_key() {
    let upstream = Upstream::saying(200, json!({ "key": SECRET }).to_string()).await;
    let sign_in = SignIn::default();
    let challenge = sign_in.challenge();
    assert_eq!(sign_in.finish(&upstream.address, " code-123\n").await.unwrap(), Key::new(SECRET).unwrap());
    let heard = upstream.heard().remove(0);
    assert_eq!((heard.path.as_str(), heard.authorization), ("/auth/keys", None));
    assert_eq!(heard.body["code"], "code-123");
    assert_eq!(heard.body["code_challenge_method"], "S256");
    use sha2::Digest;
    let verifier = heard.body["code_verifier"].as_str().unwrap();
    assert_eq!(data_encoding::BASE64URL_NOPAD.encode(&sha2::Sha256::digest(verifier)), challenge);
    let refused = Upstream::saying(403, "{\"error\":\"walrus\"}").await;
    let problem = SignIn::default().finish(&refused.address, "old").await.unwrap_err().to_string();
    assert!(problem.contains("start again") && !problem.contains("walrus"));
    assert!(SignIn::default().finish(&refused.address, "  ").await.is_err());
}

#[tokio::test]
async fn a_huge_or_missing_upstream_is_only_a_refusal() {
    let line = [Line { speaker: Speaker::People, words: "hi".into() }];
    let huge = Upstream::saying(200, vec![b' '; MAX_REPLY_BYTES + 1]).await;
    assert_eq!(huge.router().answer("", &line).await, Err(Refusal::NoAnswer));
    let gone = OpenRouter::new("http://127.0.0.1:9", Key::new(SECRET).unwrap(), DEFAULT_MODEL).unwrap();
    assert_eq!(gone.answer("", &line).await, Err(Refusal::Busy));
}
