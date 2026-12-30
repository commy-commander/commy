use crate::openrouter::{random_text, Budget, Refusal, Return, SignIn, DEFAULT_MODEL};
use crate::prices::Prices;
use crate::live::{voice, VOICES};
use crate::talk_book::{is_choice, Page, TalkBook, CHOICES};
use crate::visits::{Visit, Visits};
use commy_bot::installs::{Call, Counter, Reply, Replying};
use commy_bot::storage::DataDir;
use commy_core::identity::Signature;
use commy_core::pet_talk::{tidy_manner, TalkAsk, TalkRequest, GOOD_FOR_MS, MAX_MANNER_CHARS};
use commy_core::{ChannelId, ServerId, ServerState, UserId};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const TALK_PATH: &str = "/talk";
pub const BACK_PATH: &str = "/talk/back";
pub const FINISH_PATH: &str = "/talk/finish";
pub const SIGN_IN_GOOD_FOR_MS: i64 = 15 * 60 * 1000;
pub const MAX_SIGN_INS: usize = 200;
pub const CALLS_PER_MINUTE: usize = 600;
pub const ASKS_PER_SERVER_A_MINUTE: usize = 60;
const MINUTE_MS: i64 = 60 * 1000;
const PAGE: &str = include_str!("talk_page.html");

struct Waiting {
    request: TalkRequest,
    sign_in: SignIn,
    at: i64,
}

#[derive(Default)]
struct Notes {
    waiting: HashMap<String, Waiting>,
    used: HashMap<String, i64>,
    heard: HashMap<Signature, i64>,
    calls: VecDeque<i64>,
    asks: HashMap<ServerId, VecDeque<i64>>,
}

fn take_turn(recent: &mut VecDeque<i64>, now: i64, most: usize) -> bool {
    while recent.front().is_some_and(|at| now - at >= MINUTE_MS) {
        recent.pop_front();
    }
    let room = recent.len() < most;
    if room {
        recent.push_back(now);
    }
    room
}

impl Notes {
    fn first_time(&mut self, sig: Signature, now: i64) -> bool {
        self.heard.retain(|_, at| now - *at <= 2 * GOOD_FOR_MS);
        self.heard.insert(sig, now).is_none()
    }

    fn wait_for(&mut self, state: String, waiting: Waiting) -> bool {
        let now = waiting.at;
        self.waiting.retain(|_, other| now - other.at < SIGN_IN_GOOD_FOR_MS && (other.request.server, other.request.by) != (waiting.request.server, waiting.request.by));
        let room = self.waiting.len() < MAX_SIGN_INS;
        if room {
            self.waiting.insert(state, waiting);
        }
        room
    }

    fn use_up(&mut self, state: &str, now: i64) -> Option<Waiting> {
        let waiting = self.waiting.remove(state).filter(|w| now - w.at < SIGN_IN_GOOD_FOR_MS)?;
        self.used.retain(|_, at| now - *at < SIGN_IN_GOOD_FOR_MS);
        self.used.insert(state.to_string(), now);
        Some(waiting)
    }

    fn server_may_ask(&mut self, server: ServerId, now: i64) -> bool {
        self.asks.retain(|_, recent| recent.back().is_some_and(|at| now - at < MINUTE_MS));
        take_turn(self.asks.entry(server).or_default(), now, ASKS_PER_SERVER_A_MINUTE)
    }
}

pub struct TalkDesk {
    inner: Arc<Inner>,
}

struct Inner {
    folder: PathBuf,
    book: Arc<TalkBook>,
    address: String,
    notes: Mutex<Notes>,
    prices: Prices,
    visits: Arc<Visits>,
}

struct Names {
    pet: String,
    server: String,
    asker: String,
}

impl TalkDesk {
    pub fn new(bot_folder: &Path, book: Arc<TalkBook>, visits: Arc<Visits>, public_address: &str) -> Self {
        let address = public_address.trim_end_matches('/').to_string();
        Self { inner: Arc::new(Inner { folder: bot_folder.to_path_buf(), book, address, notes: Mutex::default(), prices: Prices::default(), visits }) }
    }

    pub async fn answer(&self, call: Call, now: i64) -> Reply {
        self.inner.answer(call, now).await
    }
}

impl Counter for TalkDesk {
    fn takes(&self, path: &str) -> bool {
        matches!(path, TALK_PATH | BACK_PATH | FINISH_PATH)
    }

    fn serve(&self, call: Call) -> Replying {
        let inner = self.inner.clone();
        Box::pin(async move { inner.answer(call, chrono::Utc::now().timestamp_millis()).await })
    }
}

fn data(status: u16, body: Value) -> Reply {
    Reply { status, page: false, body: body.to_string() }
}

fn refused(status: u16, why: &str) -> Reply {
    data(status, json!({ "error": why }))
}

fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '{' => out.push_str("&#123;"),
            c => out.push(c),
        }
    }
    out
}

fn page(status: u16, title: &str, body: &str) -> Reply {
    Reply { status, page: true, body: PAGE.replace("{title}", &plain(title)).replace("{body}", body) }
}

fn start_again(status: u16, title: &str) -> Reply {
    page(status, title, "<p>Nothing was connected.</p><p class=\"soft\">Go back to Commy and choose Connect OpenRouter again.</p>")
}

fn already_used() -> Reply {
    page(409, "This page was already used", "<p>Go back to Commy to see if your pet can talk.</p><p class=\"soft\">You can close this page.</p>")
}

fn fields(text: &str) -> HashMap<String, String> {
    let url = reqwest::Url::parse(&format!("http://form/?{text}"));
    url.map(|url| url.query_pairs().into_owned().collect()).unwrap_or_default()
}

fn field<'a>(fields: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    fields.get(name).map(String::as_str).filter(|text| !text.is_empty() && text.len() <= 1000)
}

impl Inner {
    fn notes(&self) -> MutexGuard<'_, Notes> {
        self.notes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self, server: ServerId) -> Option<ServerState> {
        DataDir::new(&self.folder).server(server)?.1
    }

    async fn answer(&self, call: Call, now: i64) -> Reply {
        if !take_turn(&mut self.notes().calls, now, CALLS_PER_MINUTE) {
            return refused(429, "too many requests; try again in a minute");
        }
        match (call.post, call.path.as_str()) {
            (true, TALK_PATH) => self.talk(&call.body, now).await,
            (false, BACK_PATH) => self.back(&fields(&call.query), now),
            (true, FINISH_PATH) => self.finish(&fields(&String::from_utf8_lossy(&call.body)), now).await,
            _ => refused(405, "not allowed"),
        }
    }

    fn open(&self, body: &[u8]) -> Option<TalkRequest> {
        #[derive(Deserialize)]
        struct Sent {
            sealed: String,
        }
        let sent: Sent = serde_json::from_slice(body).ok()?;
        TalkRequest::open(&sent.sealed, &DataDir::new(&self.folder).identity().ok()?)
    }

    async fn talk(&self, body: &[u8], now: i64) -> Reply {
        let Some(request) = self.open(body) else { return refused(400, "that request can't be opened; try again") };
        if !request.is_fresh(now) {
            return refused(400, "the request is too old; check this device's clock");
        }
        if !self.notes().server_may_ask(request.server, now) {
            return refused(429, "too many requests; try again in a minute");
        }
        let Some(state) = self.state(request.server) else { return data(409, json!({ "status": "joining" })) };
        if let Err(why) = request.check(&state, now) {
            return refused(403, &why.to_string());
        }
        if request.ask.changes_something() && !self.notes().first_time(request.sig, now) {
            return refused(400, "that request was already used");
        }
        let server = request.server;
        let done = match &request.ask {
            TalkAsk::Look => Ok(()),
            TalkAsk::Connect => return self.connect(request, now),
            TalkAsk::Pause => self.book.change(server, |page| page.on = false).map(drop),
            TalkAsk::Resume => self.book.change(server, |page| page.on = true).map(drop),
            TalkAsk::Model(model) if is_choice(model) => self.book.change(server, |page| page.model = model.clone()).map(drop),
            TalkAsk::Model(_) => return refused(400, "that model isn't one of the choices"),
            TalkAsk::Manner(words) => match tidy_manner(words) {
                Some(manner) => self.book.change(server, |page| page.manner = manner).map(drop),
                None => return refused(400, &format!("that's longer than {MAX_MANNER_CHARS} characters")),
            },
            TalkAsk::Voice(id) if id.is_empty() || voice(id).is_some() => self.book.change(server, |page| page.voice = id.clone()).map(drop),
            TalkAsk::Voice(_) => return refused(400, "that voice isn't one of the choices"),
            TalkAsk::Visit(channel) => return self.visit(&state, request.by, *channel, now),
            TalkAsk::Disconnect => {
                self.notes().waiting.retain(|_, waiting| waiting.request.server != server);
                self.book.tear_out(server).map(drop)
            }
        };
        if let Err(e) = done {
            tracing::error!("a talking pet's settings were not saved: {e:#}");
            return refused(500, "that couldn't be saved; try again");
        }
        self.look(server).await
    }

    fn visit(&self, state: &ServerState, by: UserId, channel: ChannelId, now: i64) -> Reply {
        let server = state.server.id;
        let has_a_voice = self.book.page(server).is_some_and(|page| page.on && !page.voice.is_empty());
        if !has_a_voice || !state.server.can_view(channel, by) {
            return refused(403, "the pet can't come to that channel");
        }
        self.visits.ask(server, Visit { by, channel, at: now });
        data(200, json!({ "status": "ok" }))
    }

    async fn look(&self, server: ServerId) -> Reply {
        let page = self.book.page(server);
        let budget = async {
            match page.as_ref().map(|page| self.book.router(page)) {
                Some(Ok(router)) => router.budget().await,
                _ => Err(Refusal::KeyRefused),
            }
        };
        let (prices, budget) = tokio::join!(self.prices.ask(self.book.api()), budget);
        let choices: Vec<Value> = CHOICES.iter().map(|c| json!({ "id": c.id, "name": c.name, "about": c.about, "price": prices.a_thousand_answers.get(c.id) })).collect();
        let voices: Vec<Value> = VOICES.iter().map(|v| json!({ "id": v.id, "name": v.name, "about": v.about, "price": prices.a_minute_out_loud.get(v.id) })).collect();
        let Some(page) = page else {
            return data(200, json!({ "status": "ok", "connected": false, "talking": false, "choices": choices, "voices": voices }));
        };
        let account = match &budget {
            Ok(_) => "ok",
            Err(Refusal::KeyRefused) => "refused",
            Err(_) => "unknown",
        };
        let Budget { used, limit, left } = budget.unwrap_or_default();
        data(
            200,
            json!({
                "status": "ok", "connected": true, "talking": page.on, "model": page.model, "manner": page.manner, "by": page.by,
                "account": account, "used": used, "limit": limit, "left": left, "choices": choices, "voice": page.voice, "voices": voices,
            }),
        )
    }

    fn connect(&self, request: TalkRequest, now: i64) -> Reply {
        let state = random_text();
        let sign_in = SignIn::coming_back_to(Return { address: format!("{}{BACK_PATH}", self.address), state: state.clone() });
        let address = sign_in.page();
        if !self.notes().wait_for(state, Waiting { request, sign_in, at: now }) {
            return refused(429, "too many people are connecting right now; try again in a few minutes");
        }
        data(200, json!({ "status": "ok", "page": address }))
    }

    fn names(&self, request: &TalkRequest) -> Option<Names> {
        let state = self.state(request.server)?;
        request.check(&state, request.at).ok()?;
        let asker = state.profiles.get(&request.by).map_or("Someone", |p| p.visible_name()).to_string();
        let pet = state.server.pet.as_ref().map_or(crate::buddy::NAME, |pet| pet.name.as_str()).to_string();
        Some(Names { pet, server: state.server.name.clone(), asker })
    }

    fn back(&self, sent: &HashMap<String, String>, now: i64) -> Reply {
        let Some(state) = field(sent, "state") else { return start_again(400, "This page is missing something") };
        if self.notes().used.contains_key(state) {
            return already_used();
        }
        let request = self.notes().waiting.get(state).filter(|w| now - w.at < SIGN_IN_GOOD_FOR_MS).map(|w| w.request.clone());
        let Some(names) = request.and_then(|request| self.names(&request)) else {
            return start_again(410, "This page has expired");
        };
        let Some(code) = field(sent, "code") else { return start_again(400, "OpenRouter didn't connect") };
        let (pet, server, asker) = (plain(&names.pet), plain(&names.server), plain(&names.asker));
        page(
            200,
            &format!("Let {} talk?", names.pet),
            &format!(
                "<p><strong>{asker}</strong> asked for this in <strong>{server}</strong>.</p>\
                 <p>{pet} will answer people there with AI. Your OpenRouter account pays for every answer.</p>\
                 <form method=\"post\" action=\"finish\"><input type=\"hidden\" name=\"state\" value=\"{}\"><input type=\"hidden\" name=\"code\" value=\"{}\">\
                 <button type=\"submit\">Let {pet} talk</button></form>\
                 <p class=\"soft\">Didn't start this in Commy? Close this page and nothing is connected.</p>",
                plain(state),
                plain(code),
            ),
        )
    }

    async fn finish(&self, sent: &HashMap<String, String>, now: i64) -> Reply {
        let (Some(state), Some(code)) = (field(sent, "state"), field(sent, "code")) else {
            return start_again(400, "This page is missing something");
        };
        if self.notes().used.contains_key(state) {
            return already_used();
        }
        let waiting = self.notes().use_up(state, now);
        let Some((waiting, names)) = waiting.and_then(|w| self.names(&w.request).map(|names| (w, names))) else {
            return start_again(410, "This page has expired");
        };
        let key = match waiting.sign_in.finish(self.book.api(), code).await {
            Ok(key) => key,
            Err(e) => {
                tracing::warn!("a pet was not connected: {e:#}");
                return start_again(502, "OpenRouter didn't connect");
            }
        };
        let request = waiting.request;
        let (model, manner, voice) = self.book.page(request.server).map(|page| (page.model, page.manner, page.voice)).unwrap_or_default();
        let model = if is_choice(&model) { model } else { DEFAULT_MODEL.into() };
        if let Err(e) = self.book.keep(request.server, Page { key, model, on: true, by: request.by, manner, voice }) {
            tracing::error!("a pet's key was not saved: {e:#}");
            return start_again(500, "That couldn't be saved");
        }
        tracing::info!("{} can talk in {}", names.pet, names.server);
        page(200, &format!("{} can talk now", names.pet), &format!("<p>Go back to Commy and say hi to {} in {}.</p><p class=\"soft\">You can close this page.</p>", plain(&names.pet), plain(&names.server)))
    }
}
