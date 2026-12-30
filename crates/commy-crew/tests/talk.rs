mod common;

use chrono::Utc;
use commy_bot::installs::{listen, Call, Counter, Reply};
use commy_bot::storage::DataDir;
use commy_bot::{Act, BotEvent, Handler, TalkOver};
use commy_core::pet::Pet;
use commy_core::pet_talk::{TalkAsk, TalkRequest, GOOD_FOR_MS, MAX_MANNER_CHARS};
use commy_core::test_support::identity_for;
use commy_core::{Channel, ChannelId, ChannelKind, Permissions, ServerEvent, ServerId, UserId};
use commy_crew::buddy::{self, Buddy, LEAVES_AFTER_SECONDS, TALK_COMMAND, TALK_SECONDS_PER_SERVER_A_DAY};
use commy_crew::doorman::bot_folder;
use commy_crew::openrouter::{Key, DEFAULT_MODEL};
use commy_crew::service::{desk, prepare, Talking};
use commy_crew::talk_book::{Page, TalkBook, CHOICES, MIN_SECRET_CHARS};
use commy_crew::talk_desk::{TalkDesk, ASKS_PER_SERVER_A_MINUTE, BACK_PATH, FINISH_PATH, SIGN_IN_GOOD_FOR_MS, TALK_PATH};
use commy_crew::live::VOICES;
use commy_crew::visits::{Visits, VISIT_GOOD_FOR_MS};
use commy_crew::{hire_for_pets, CREW};
use commy_net::ServerTicket;
use common::{replies, Room};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SECRET: &str = "sk-or-owner-secret";
const ADDRESS: &str = "https://chat.example/crew/";

async fn openrouter() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let notes = heard.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let notes = notes.clone();
            let service = hyper::service::service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                let notes = notes.clone();
                async move {
                    let path = request.uri().path().to_string();
                    let known = request.headers().get("authorization").is_some_and(|v| v == &format!("Bearer {SECRET}"));
                    let sent = request.into_body().collect().await.unwrap().to_bytes();
                    let sent: Value = serde_json::from_slice(&sent).unwrap_or(Value::Null);
                    notes.lock().unwrap().push(format!("{path} {sent}"));
                    let (status, body) = match path.as_str() {
                        "/auth/keys" if sent["code"] == "good" => (200, json!({ "key": SECRET })),
                        "/auth/keys" => (403, json!({ "error": { "code": 403 } })),
                        "/key" if known => (200, json!({ "data": { "usage": 9.0, "limit": 5.0, "limit_remaining": 4.5 } })),
                        "/endpoints/zdr" => (200, json!({ "data": [{ "model_id": CHOICES[0].id, "pricing": { "prompt": "0.000001", "completion": "0.000004" } }] })),
                        "/chat/completions" if known => (200, json!({ "choices": [{ "message": { "content": "Hi!" } }] })),
                        _ => (401, json!({ "error": { "code": 401 } })),
                    };
                    Ok::<_, Infallible>(hyper::Response::builder().status(status).body(Full::new(Bytes::from(body.to_string()))).unwrap())
                }
            });
            tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service));
        }
    });
    (address, heard)
}

struct Shop {
    root: PathBuf,
    room: Room,
    book: Arc<TalkBook>,
    desk: TalkDesk,
    visits: Arc<Visits>,
    heard: Arc<Mutex<Vec<String>>>,
    now: i64,
    asked: std::sync::atomic::AtomicI64,
}

impl Drop for Shop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Shop {
    async fn open() -> Self {
        let root = std::env::temp_dir().join(format!("commy-talk-{}", UserId::new()));
        prepare(&root, true).unwrap();
        let (api, heard) = openrouter().await;
        let folder = bot_folder(&root, buddy::NAME);
        let book = Arc::new(TalkBook::new(&folder, "k".repeat(MIN_SECRET_CHARS), api));
        let mut room = Room::new("Buddy", Permissions::CHANGE_NICKNAME, Permissions::MANAGE_SERVER);
        let server = room.state.server.id;
        room.state.apply(ServerEvent::PetSet { server, pet: Pet::new("Cosmo", "blue", 1) }).unwrap();
        let visits = Arc::<Visits>::default();
        let shop = Self { desk: TalkDesk::new(&folder, book.clone(), visits.clone(), ADDRESS), visits, root, room, book, heard, now: Utc::now().timestamp_millis(), asked: Default::default() };
        shop.save();
        shop
    }

    fn data(&self) -> DataDir {
        DataDir::new(bot_folder(&self.root, buddy::NAME))
    }

    fn save(&self) {
        self.data().save_server(&ServerTicket::new(self.server(), "test", [9; 32], vec![]), Some(&self.room.state)).unwrap();
    }

    fn server(&self) -> ServerId {
        self.room.state.server.id
    }

    fn sealed(&self, request: &TalkRequest) -> Vec<u8> {
        let key = self.data().identity().unwrap().public();
        json!({ "sealed": request.seal(&key).unwrap() }).to_string().into_bytes()
    }

    async fn send(&self, request: &TalkRequest, now: i64) -> (u16, Value) {
        let body = self.sealed(request);
        let reply = self.desk.answer(Call { post: true, path: TALK_PATH.into(), query: String::new(), body }, now).await;
        assert!(!reply.page && !reply.body.contains(SECRET));
        (reply.status, serde_json::from_str(&reply.body).unwrap())
    }

    async fn ask_as(&self, by: UserId, ask: TalkAsk) -> (u16, Value) {
        let at = self.now + self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.send(&TalkRequest::sign(self.server(), by, at, ask, &identity_for(by)), self.now).await
    }

    async fn ask(&self, ask: TalkAsk) -> Value {
        let (status, body) = self.ask_as(self.room.owner, ask).await;
        assert_eq!(status, 200, "{body}");
        body
    }

    async fn sign_in_state(&self) -> String {
        let page = self.ask(TalkAsk::Connect).await["page"].as_str().unwrap().to_string();
        assert!(page.starts_with("https://openrouter.ai/auth?callback_url=https%3A%2F%2Fchat.example%2Fcrew%2Ftalk%2Fback&state="), "{page}");
        page.split("&state=").nth(1).unwrap().split('&').next().unwrap().to_string()
    }

    async fn back(&self, query: String) -> Reply {
        self.desk.answer(Call { post: false, path: BACK_PATH.into(), query, body: Vec::new() }, self.now).await
    }

    async fn finish(&self, form: String) -> Reply {
        self.desk.answer(Call { post: true, path: FINISH_PATH.into(), query: String::new(), body: form.into_bytes() }, self.now).await
    }

    fn connected(&self) -> bool {
        self.book.page(self.server()).is_some()
    }

    fn pet(&self) -> Buddy {
        Buddy::for_pets(self.book.clone(), self.visits.clone())
    }

    fn keep_a_key(&self) {
        let page = Page { key: Key::new(SECRET).unwrap(), model: DEFAULT_MODEL.into(), on: true, by: self.room.owner, manner: String::new(), voice: String::new() };
        self.book.keep(self.server(), page).unwrap();
    }
}

#[tokio::test]
async fn an_owner_connects_and_the_pet_can_talk() {
    let shop = Shop::open().await;
    let before = shop.ask(TalkAsk::Look).await;
    assert_eq!((&before["connected"], &before["talking"]), (&json!(false), &json!(false)));
    assert_eq!(before["choices"].as_array().unwrap().len(), CHOICES.len());
    let state = shop.sign_in_state().await;
    let page = shop.back(format!("state={state}&code=good")).await;
    assert!(page.page && page.status == 200 && page.body.contains("Let Cosmo talk?"), "{}", page.body);
    assert!(!shop.connected(), "nothing is connected until they press the button");
    let done = shop.finish(format!("state={state}&code=good")).await;
    assert!(done.status == 200 && done.body.contains("Cosmo can talk now") && !done.body.contains(SECRET), "{}", done.body);
    let after = shop.ask(TalkAsk::Look).await;
    assert_eq!((&after["connected"], &after["talking"], &after["model"], &after["account"]), (&json!(true), &json!(true), &json!(DEFAULT_MODEL), &json!("ok")));
    assert_eq!((&after["used"], &after["limit"]), (&json!(0.5), &json!(5.0)));
    let again = shop.finish(format!("state={state}&code=good")).await;
    assert!(again.status == 409 && again.body.contains("already used"));
    assert_eq!(shop.heard.lock().unwrap().iter().filter(|h| h.starts_with("/auth/keys")).count(), 1);
}

#[tokio::test]
async fn a_refused_or_expired_sign_in_connects_nothing() {
    let mut shop = Shop::open().await;
    let state = shop.sign_in_state().await;
    assert!(shop.back("state=nope&code=good".into()).await.status == 410);
    assert!(shop.back(format!("state={state}&error=denied")).await.body.contains("Nothing was connected"));
    assert_eq!(shop.finish(format!("state={state}&code=bad")).await.status, 502);
    assert!(!shop.connected());
    let state = shop.sign_in_state().await;
    shop.now += SIGN_IN_GOOD_FOR_MS;
    assert_eq!(shop.finish(format!("state={state}&code=good")).await.status, 410);
    assert!(!shop.connected());
}

#[tokio::test]
async fn someone_who_lost_manage_server_cannot_finish() {
    let mut shop = Shop::open().await;
    let moderator = shop.room.moderator;
    let (status, body) = shop.ask_as(moderator, TalkAsk::Connect).await;
    assert_eq!(status, 200, "{body}");
    let state = body["page"].as_str().unwrap().split("&state=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let server = shop.server();
    shop.room.state.apply(ServerEvent::MemberLeave { server, user: moderator }).unwrap();
    shop.save();
    assert_eq!(shop.finish(format!("state={state}&code=good")).await.status, 410);
    assert!(!shop.connected());
}

#[tokio::test]
async fn names_on_the_page_are_only_ever_text() {
    let mut shop = Shop::open().await;
    let server = shop.server();
    shop.room.state.apply(ServerEvent::PetSet { server, pet: Pet::new("<b>{body}", "blue", 1) }).unwrap();
    shop.save();
    let state = shop.sign_in_state().await;
    let page = shop.back(format!("state={state}&code=%22%3E%3Cscript%3E")).await.body;
    assert!(page.contains("&lt;b&gt;&#123;body}") && !page.contains("<b>") && !page.contains("<script"), "{page}");
}

#[tokio::test]
async fn pausing_picking_and_disconnecting() {
    let shop = Shop::open().await;
    shop.keep_a_key();
    assert_eq!(shop.ask(TalkAsk::Pause).await["talking"], false);
    assert_eq!(shop.ask(TalkAsk::Resume).await["talking"], true);
    assert_eq!(shop.ask(TalkAsk::Model(CHOICES[1].id.into())).await["model"], CHOICES[1].id);
    assert_eq!(shop.ask_as(shop.room.owner, TalkAsk::Model("maker/costly".into())).await.0, 400);
    assert_eq!(shop.ask(TalkAsk::Disconnect).await["connected"], false);
    assert!(!shop.connected());
    let left: Vec<_> = std::fs::read_dir(shop.data().root().join("talk")).unwrap().collect();
    assert!(left.is_empty(), "the key's file is gone");
}

#[tokio::test]
async fn only_fresh_first_time_asks_from_managers_count() {
    let shop = Shop::open().await;
    shop.keep_a_key();
    let (owner, member) = (shop.room.owner, shop.room.member);
    assert_eq!(shop.ask_as(member, TalkAsk::Disconnect).await.0, 403);
    assert_eq!(shop.ask_as(member, TalkAsk::Look).await.0, 403);
    let forged = TalkRequest { by: owner, ..TalkRequest::sign(shop.server(), member, shop.now, TalkAsk::Disconnect, &identity_for(member)) };
    assert_eq!(shop.send(&forged, shop.now).await.0, 403);
    let pause = TalkRequest::sign(shop.server(), owner, shop.now, TalkAsk::Pause, &identity_for(owner));
    assert_eq!(shop.send(&pause, shop.now + GOOD_FOR_MS + 1).await.0, 400);
    assert_eq!(shop.send(&pause, shop.now).await.0, 200);
    assert_eq!(shop.send(&pause, shop.now).await.0, 400, "a copied ask does nothing");
    let elsewhere = TalkRequest::sign(ServerId::new(), owner, shop.now, TalkAsk::Look, &identity_for(owner));
    assert_eq!(shop.send(&elsewhere, shop.now).await, (409, json!({ "status": "joining" })));
    let junk = shop.desk.answer(Call { post: true, path: TALK_PATH.into(), query: String::new(), body: b"{}".to_vec() }, shop.now).await;
    assert_eq!(junk.status, 400);
    assert!(shop.connected());
}

#[tokio::test]
async fn one_server_cannot_keep_the_desk_busy() {
    let shop = Shop::open().await;
    for _ in 0..ASKS_PER_SERVER_A_MINUTE {
        shop.ask(TalkAsk::Look).await;
    }
    assert_eq!(shop.ask_as(shop.room.owner, TalkAsk::Look).await.0, 429);
}

#[tokio::test]
async fn the_pet_answers_with_its_servers_own_key_and_name() {
    let mut shop = Shop::open().await;
    let mut pet = shop.pet();
    let member = shop.room.member;
    let said = replies(&shop.room.post(&mut pet, member, "@Buddy hi there", Utc::now())).remove(0);
    assert!(said.contains("Someone who manages this server can connect me"), "{said}");
    shop.room.event(&mut pet, BotEvent::Ready);
    assert!(shop.room.event(&mut pet, BotEvent::Tick).is_empty(), "it takes the pet's name once it can talk");
    shop.keep_a_key();
    assert_eq!(shop.room.event(&mut pet, BotEvent::Tick), vec![Act::Rename { name: "Cosmo".into() }]);
    let (server, bot) = (shop.server(), shop.room.bot);
    shop.room.state.apply(ServerEvent::MemberNickname { server, user: bot, nickname: Some("Cosmo".into()) }).unwrap();
    assert!(shop.room.event(&mut pet, BotEvent::Tick).is_empty());
    let channel = shop.room.channel;
    assert_eq!(shop.room.post(&mut pet, member, "@Cosmo hi there", Utc::now()), [Act::Typing { channel }]);
    let mut acts = Vec::new();
    for (_, errand) in pet.errands() {
        acts.extend(errand.await);
    }
    assert_eq!(replies(&acts), ["Hi!"]);
    let heard = shop.heard.lock().unwrap().last().unwrap().clone();
    assert!(heard.contains("You are Cosmo") && heard.contains("kind, playful friend") && !heard.contains("how_to_act"), "{heard}");
}

#[tokio::test]
async fn the_pet_acts_the_way_its_server_asked() {
    let mut shop = Shop::open().await;
    shop.keep_a_key();
    assert_eq!(shop.ask(TalkAsk::Look).await["manner"], "");
    let said = shop.ask(TalkAsk::Manner("  You are a grumpy space pirate.\n".into())).await;
    assert_eq!(said["manner"], "You are a grumpy space pirate.");
    assert_eq!(shop.ask_as(shop.room.member, TalkAsk::Manner("Be rude".into())).await.0, 403);
    assert_eq!(shop.ask_as(shop.room.owner, TalkAsk::Manner("x".repeat(MAX_MANNER_CHARS + 1))).await.0, 400);
    let mut pet = shop.pet();
    let member = shop.room.member;
    let about = replies(&shop.room.by(&mut pet, member, "buddy", &[])).remove(0);
    assert!(about.contains("wrote how I should act"), "{about}");
    shop.room.post(&mut pet, member, "@Buddy hi there", Utc::now());
    for (_, errand) in pet.errands() {
        errand.await;
    }
    let heard = shop.heard.lock().unwrap().last().unwrap().clone();
    let (manner, firm) = (heard.find("grumpy space pirate").unwrap(), heard.find("Say you are an AI if anyone asks").unwrap());
    assert!(manner < firm && !heard.contains("playful friend"), "{heard}");
    let state = shop.sign_in_state().await;
    assert_eq!(shop.finish(format!("state={state}&code=good")).await.status, 200);
    assert_eq!(shop.ask(TalkAsk::Look).await["manner"], "You are a grumpy space pirate.", "connecting again keeps it");
    assert_eq!(shop.ask(TalkAsk::Manner(String::new())).await["manner"], "");
}

#[tokio::test]
async fn every_model_shows_what_it_costs() {
    let shop = Shop::open().await;
    for _ in 0..2 {
        let look = shop.ask(TalkAsk::Look).await;
        let choices = look["choices"].as_array().unwrap();
        assert!((choices[0]["price"].as_f64().unwrap() - 1.9).abs() < 1e-9, "{look}");
        assert_eq!(choices[1]["price"], Value::Null);
    }
    let asked = shop.heard.lock().unwrap().iter().filter(|h| h.starts_with("/endpoints/zdr")).count();
    assert_eq!(asked, 1, "the price list is kept for a while");
}

#[tokio::test]
async fn a_resting_pet_stays_quiet_and_a_released_one_too() {
    let mut shop = Shop::open().await;
    shop.keep_a_key();
    let mut pet = shop.pet();
    let (server, member) = (shop.server(), shop.room.member);
    shop.book.change(server, |page| page.on = false).unwrap();
    assert!(shop.room.post(&mut pet, member, "@Buddy hi there", Utc::now()).is_empty());
    assert!(pet.errands().is_empty());
    let said = replies(&shop.room.by(&mut pet, member, "ask", &[("question", "hi?".into())])).remove(0);
    assert!(said.contains("resting"), "{said}");
    shop.book.change(server, |page| page.on = true).unwrap();
    shop.room.state.apply(ServerEvent::PetSet { server, pet: None }).unwrap();
    shop.room.post(&mut pet, member, "@Buddy hi there", Utc::now());
    assert!(pet.errands().is_empty(), "no pet, no talking");
}

#[tokio::test]
async fn removing_the_bot_deletes_its_key_at_once() {
    let shop = Shop::open().await;
    shop.keep_a_key();
    let mut pet = hire_for_pets(shop.book.clone(), shop.visits.clone()).unwrap();
    pet.forget(shop.server());
    assert!(!shop.connected());
}

#[tokio::test]
async fn the_talker_is_only_listed_when_it_can_keep_keys() {
    let shop = Shop::open().await;
    let quiet = desk(&shop.root, Vec::new(), None).roster();
    assert_eq!(quiet["bots"].as_array().unwrap().len(), CREW.len());
    let talking = Talking { book: shop.book.clone(), address: ADDRESS.into(), visits: shop.visits.clone() };
    let desk = Arc::new(desk(&shop.root, Vec::new(), Some(talking)));
    assert_eq!(desk.roster()["bots"].as_array().unwrap().last().unwrap()["name"], buddy::NAME);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(listen(listener, desk));
    let page = reqwest::get(format!("{address}{BACK_PATH}?state=x")).await.unwrap();
    assert_eq!(page.status(), 410);
    let head = |name: &str| page.headers()[name].to_str().unwrap().to_string();
    assert!(head("content-type").starts_with("text/html") && head("content-security-policy").contains("frame-ancestors 'none'"));
    assert_eq!((head("referrer-policy"), head("cache-control")), ("no-referrer".into(), "no-store".into()));
    assert!(!shop.desk.takes("/install"));
}

fn shows_talk(acts: &[Act]) -> Option<bool> {
    acts.iter().find_map(|act| match act {
        Act::SetCommands { commands } => Some(commands.iter().any(|c| c.name == TALK_COMMAND)),
        _ => None,
    })
}

impl Shop {
    fn lounge(&mut self) -> ChannelId {
        let server = self.server();
        let channel = Channel::new("Lounge", ChannelKind::Voice, 1);
        let id = channel.id;
        self.room.state.apply(ServerEvent::ChannelCreate { server, channel }).unwrap();
        self.save();
        id
    }

    fn sit(&mut self, user: UserId, channel: Option<ChannelId>) {
        self.room.state.apply(ServerEvent::VoiceState { user, channel, muted: false, deafened: false, since: None }).unwrap();
    }
}

#[tokio::test]
async fn a_voice_is_the_owners_choice_and_off_until_then() {
    let mut shop = Shop::open().await;
    let lounge = shop.lounge();
    shop.keep_a_key();
    let look = shop.ask(TalkAsk::Look).await;
    assert_eq!((&look["voice"], look["voices"].as_array().unwrap().len()), (&json!(""), VOICES.len()));
    assert_eq!(shop.ask_as(shop.room.member, TalkAsk::Visit(lounge)).await.0, 403, "nobody can call a pet that has no voice");
    assert_eq!(shop.ask_as(shop.room.member, TalkAsk::Voice(VOICES[0].id.into())).await.0, 403);
    assert_eq!(shop.ask_as(shop.room.owner, TalkAsk::Voice("maker/loud".into())).await.0, 400);
    let mut pet = shop.pet();
    assert_eq!(shows_talk(&shop.room.event(&mut pet, BotEvent::Ready)), Some(false));
    assert_eq!(shop.ask(TalkAsk::Voice(VOICES[0].id.into())).await["voice"], VOICES[0].id);
    assert_eq!(shows_talk(&shop.room.event(&mut pet, BotEvent::Tick)), Some(true), "people see that they can talk to it");
    assert_eq!(shows_talk(&shop.room.event(&mut pet, BotEvent::Tick)), None);
    let about = replies(&shop.room.by(&mut pet, shop.room.member, "buddy", &[])).remove(0);
    assert!(about.contains("Only then I hear your microphone"), "{about}");
    assert_eq!(shop.ask(TalkAsk::Pause).await["voice"], VOICES[0].id);
    assert_eq!(shows_talk(&shop.room.event(&mut pet, BotEvent::Tick)), Some(false));
    shop.ask(TalkAsk::Resume).await;
    assert_eq!(shop.ask(TalkAsk::Voice(String::new())).await["voice"], "");
}

#[tokio::test]
async fn the_pet_comes_when_called_and_leaves_when_nobody_talks() {
    let mut shop = Shop::open().await;
    let lounge = shop.lounge();
    shop.keep_a_key();
    shop.ask(TalkAsk::Voice(VOICES[0].id.into())).await;
    let (member, other, bot) = (shop.room.member, shop.room.moderator, shop.room.bot);
    let mut pet = shop.pet();
    shop.room.event(&mut pet, BotEvent::Ready);
    let joins = |acts: Vec<Act>| acts.contains(&Act::JoinVoice { channel: lounge });

    assert_eq!(shop.ask_as(member, TalkAsk::Visit(lounge)).await.0, 200);
    assert_eq!(pet.rings(), [shop.server()]);
    assert!(!joins(shop.room.event(&mut pet, BotEvent::Rung)), "only someone in that channel can call it there");
    assert!(pet.rings().is_empty());
    shop.sit(member, Some(lounge));
    let now = Utc::now();
    shop.ask_as(member, TalkAsk::Visit(lounge)).await;
    assert!(!joins(shop.room.event_at(&mut pet, BotEvent::Rung, now + chrono::Duration::milliseconds(VISIT_GOOD_FOR_MS + 5000))), "an old call is ignored");
    shop.ask_as(member, TalkAsk::Visit(lounge)).await;
    assert!(joins(shop.room.event_at(&mut pet, BotEvent::Rung, now)));
    shop.sit(bot, Some(lounge));

    let later = |seconds: i64| now + chrono::Duration::seconds(seconds);
    assert!(pet.pick_up(&shop.room.ctx_at(now), member).unwrap().is_ok());
    assert_eq!(pet.pick_up(&shop.room.ctx_at(now), other).unwrap().err(), Some(TalkOver::Busy));
    assert!(!shop.room.event_at(&mut pet, BotEvent::Tick, later(LEAVES_AFTER_SECONDS + 1)).contains(&Act::LeaveVoice), "it stays while someone talks");
    let ended = later(120);
    shop.room.event_at(&mut pet, BotEvent::TalkEnded { user: member, seconds: 120 }, ended);
    assert!(!shop.room.event_at(&mut pet, BotEvent::Tick, ended).contains(&Act::LeaveVoice));
    assert!(shop.room.event_at(&mut pet, BotEvent::Tick, ended + chrono::Duration::seconds(LEAVES_AFTER_SECONDS)).contains(&Act::LeaveVoice));

    assert!(pet.pick_up(&shop.room.ctx_at(ended), member).unwrap().is_ok());
    shop.ask(TalkAsk::Voice(String::new())).await;
    assert!(shop.room.event_at(&mut pet, BotEvent::Tick, ended).contains(&Act::LeaveVoice), "turning the voice off ends the visit at once");
    assert_eq!(pet.pick_up(&shop.room.ctx_at(ended), other).unwrap().err(), Some(TalkOver::Unavailable));
}

#[tokio::test]
async fn a_server_talks_for_an_hour_a_day() {
    let shop = Shop::open().await;
    shop.keep_a_key();
    shop.ask(TalkAsk::Voice(VOICES[0].id.into())).await;
    let mut pet = shop.pet();
    let (member, now) = (shop.room.member, Utc::now());
    shop.room.event_at(&mut pet, BotEvent::TalkEnded { user: member, seconds: TALK_SECONDS_PER_SERVER_A_DAY as u32 }, now);
    assert_eq!(pet.pick_up(&shop.room.ctx_at(now), member).unwrap().err(), Some(TalkOver::TimeUp));
    assert!(pet.pick_up(&shop.room.ctx_at(now + chrono::Duration::days(1)), member).unwrap().is_ok());
}
