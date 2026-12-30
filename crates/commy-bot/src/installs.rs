use crate::storage::{invite_in, DataDir};
use crate::{Act, BotEvent, Ctx, Handler};
use anyhow::{Context, Result};
use commy_core::bot_install::{BotInstall, InstallLetter, InstallRefused, INSTALL_GOOD_FOR_MS, NOT_READY};
use commy_core::ServerId;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderValue, CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN, CONTENT_TYPE, ORIGIN, VARY};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::task::JoinSet;

pub const DEFAULT_PORT: u16 = 47622;
pub const PENDING_DIR: &str = "installs";
pub const MAX_PENDING: usize = 500;
pub const MAX_BODY_BYTES: usize = 32 * 1024;
pub const INSTALLS_PER_MINUTE: usize = 30;
pub const MAX_CONNECTIONS: usize = 64;
const MINUTE: Duration = Duration::from_secs(60);
const HEADER_WAIT: Duration = Duration::from_secs(10);

pub fn default_addr() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT))
}

pub fn slug(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().trim().replace(' ', "-").to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub folder: PathBuf,
}

impl Listed {
    pub fn new(name: impl Into<String>, folder: impl Into<PathBuf>) -> Self {
        Self { name: name.into(), folder: folder.into() }
    }
}

fn pending_path(folder: &Path, server: ServerId) -> PathBuf {
    folder.join(PENDING_DIR).join(format!("{server}.json"))
}

pub fn pending(folder: &Path, server: ServerId) -> Option<BotInstall> {
    serde_json::from_slice(&std::fs::read(pending_path(folder, server)).ok()?).ok()
}

pub fn pending_count(folder: &Path) -> usize {
    std::fs::read_dir(folder.join(PENDING_DIR)).map_or(0, |entries| entries.count())
}

fn write_pending(folder: &Path, request: &BotInstall) -> Result<()> {
    let dir = folder.join(PENDING_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("could not create {}", dir.display()))?;
    let path = pending_path(folder, request.server);
    std::fs::write(&path, serde_json::to_vec(request)?).with_context(|| format!("could not write {}", path.display()))
}

pub struct Doorman {
    bot: String,
    folder: PathBuf,
}

impl Doorman {
    pub fn new(bot: impl Into<String>, folder: impl Into<PathBuf>) -> Self {
        Self { bot: bot.into(), folder: folder.into() }
    }

    fn arrived(&self, ctx: &Ctx) -> Vec<Act> {
        let Some(request) = pending(&self.folder, ctx.server) else { return Vec::new() };
        let verdict = request.check(&self.bot, ctx.state, ctx.now.timestamp_millis());
        if matches!(verdict, Err(InstallRefused::NoKey | InstallRefused::NotMember)) {
            return Vec::new();
        }
        if let Err(e) = std::fs::remove_file(pending_path(&self.folder, ctx.server)) {
            tracing::warn!("could not clear the install request for {}: {e}", ctx.state.server.name);
        }
        match verdict {
            Ok(()) => {
                tracing::info!("{} added to {} by {}", self.bot, ctx.state.server.name, ctx.name_of(request.by));
                Vec::new()
            }
            Err(refused) => {
                tracing::warn!("leaving {}: {refused}", ctx.state.server.name);
                vec![Act::Leave]
            }
        }
    }
}

impl Handler for Doorman {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready | BotEvent::Tick => self.arrived(ctx),
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Asked {
    pub bot: String,
    #[serde(default)]
    pub sealed: Option<String>,
}

pub const NOT_SEALED: &str = "this request was not locked for the bot; update Commy and try again";
pub const CANNOT_OPEN: &str = "this bot can't open that request; try again";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    Joining { bot: String, server: ServerId },
    Already { bot: String, server: ServerId },
}

pub fn take(bots: &[Listed], body: &[u8], now_ms: i64) -> Result<Taken, String> {
    let asked: Asked = serde_json::from_slice(body).map_err(|_| "that isn't an install request".to_string())?;
    let wanted = asked.bot.trim();
    let listed = bots
        .iter()
        .find(|b| b.name.eq_ignore_ascii_case(wanted) || slug(&b.name) == wanted.to_lowercase())
        .ok_or("no bot by that name")?;
    let bot = listed.name.clone();
    let data = DataDir::new(&listed.folder);
    let sealed = asked.sealed.as_deref().ok_or(NOT_SEALED)?;
    let identity = data.identity().map_err(|e| format!("{e:#}"))?;
    let asked = InstallLetter::open(sealed, &identity).ok_or(CANNOT_OPEN)?;
    if !asked.request.bot.eq_ignore_ascii_case(&bot) {
        return Err("the request is for another bot".into());
    }
    if (now_ms - asked.request.at).abs() > INSTALL_GOOD_FOR_MS {
        return Err("the request is too old".into());
    }
    let (ticket, mut arrival) = invite_in(&asked.invite).map_err(|_| "that invite code doesn't work".to_string())?;
    arrival.sync_host = asked.sync.as_deref().and_then(commy_core::sync_host::clean_sync_host);
    arrival.lanes = asked.keys.clone();
    if ticket.server_id != asked.request.server {
        return Err("the invite is for another server".into());
    }
    if data.server(ticket.server_id).is_some_and(|(_, state)| state.is_some()) {
        return Ok(Taken::Already { bot, server: ticket.server_id });
    }
    if !arrival.opens() {
        return Err(NOT_READY.into());
    }
    if pending_count(&listed.folder) >= MAX_PENDING {
        return Err("too many bots are joining right now; try again in a few minutes".into());
    }
    write_pending(&listed.folder, &asked.request).map_err(|e| format!("{e:#}"))?;
    data.save_arrival(&ticket, &arrival).map_err(|e| format!("{e:#}"))?;
    data.save_server(&ticket, None).map_err(|e| format!("{e:#}"))?;
    Ok(Taken::Joining { bot, server: ticket.server_id })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub post: bool,
    pub path: String,
    pub query: String,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub page: bool,
    pub body: String,
}

pub type Replying = Pin<Box<dyn Future<Output = Reply> + Send>>;

pub trait Counter: Send + Sync {
    fn takes(&self, path: &str) -> bool;
    fn serve(&self, call: Call) -> Replying;
}

pub const PAGE_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

fn dressed(reply: Reply) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(reply.body)));
    *response.status_mut() = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let headers = response.headers_mut();
    let kind = if reply.page { "text/html; charset=utf-8" } else { "application/json" };
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    if reply.page {
        headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(PAGE_POLICY));
    }
    response
}

pub struct Desk {
    bots: Vec<Listed>,
    origins: Vec<String>,
    recent: Mutex<VecDeque<Instant>>,
    counter: Option<Arc<dyn Counter>>,
}

impl Desk {
    pub fn new(bots: Vec<Listed>, origins: Vec<String>) -> Self {
        Self { bots, origins, recent: Mutex::new(VecDeque::new()), counter: None }
    }

    pub fn with_counter(mut self, counter: Arc<dyn Counter>) -> Self {
        self.counter = Some(counter);
        self
    }

    async fn at_the_counter(counter: Arc<dyn Counter>, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let post = match *request.method() {
            Method::GET => false,
            Method::POST => true,
            _ => return dressed(Reply { status: 405, page: false, body: json!({ "error": "not allowed" }).to_string() }),
        };
        let path = request.uri().path().to_string();
        let query = request.uri().query().unwrap_or_default().to_string();
        let Ok(body) = Limited::new(request.into_body(), MAX_BODY_BYTES).collect().await else {
            return dressed(Reply { status: 413, page: false, body: json!({ "error": "that request is too large" }).to_string() });
        };
        dressed(counter.serve(Call { post, path, query, body: body.to_bytes().to_vec() }).await)
    }

    pub fn roster(&self) -> Value {
        let bots: Vec<Value> = self
            .bots
            .iter()
            .map(|bot| {
                let profile = DataDir::new(&bot.folder).profile().ok().flatten();
                let user = profile.as_ref().map(|p| p.id.to_string());
                let key = profile.and_then(|p| p.identity).map(|key| key.to_hex());
                json!({ "name": bot.name, "slug": slug(&bot.name), "user": user, "key": key })
            })
            .collect();
        json!({ "bots": bots })
    }

    pub fn nodes(&self) -> Value {
        let nodes: Vec<String> = self
            .bots
            .iter()
            .filter_map(|bot| DataDir::new(&bot.folder).node_secret().ok())
            .map(|secret| data_encoding::HEXLOWER.encode(&commy_net::CommyNode::id_of_secret(&secret)))
            .collect();
        json!({ "nodes": nodes })
    }

    fn allowed(&self) -> bool {
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        while recent.front().is_some_and(|at| now.duration_since(*at) > MINUTE) {
            recent.pop_front();
        }
        if recent.len() >= INSTALLS_PER_MINUTE {
            return false;
        }
        recent.push_back(now);
        true
    }

    pub fn install(&self, body: &[u8], now_ms: i64) -> (StatusCode, Value) {
        if !self.allowed() {
            return (StatusCode::TOO_MANY_REQUESTS, json!({ "error": "too many requests; try again in a minute" }));
        }
        match take(&self.bots, body, now_ms) {
            Ok(Taken::Joining { bot, .. }) => (StatusCode::ACCEPTED, json!({ "status": "joining", "bot": bot })),
            Ok(Taken::Already { bot, .. }) => (StatusCode::OK, json!({ "status": "already", "bot": bot })),
            Err(error) => (StatusCode::BAD_REQUEST, json!({ "error": error })),
        }
    }

    fn origin_for(&self, request: &Request<Incoming>) -> Option<HeaderValue> {
        let origin = request.headers().get(ORIGIN)?.to_str().ok()?;
        self.origins.iter().any(|o| o == origin || o == "*").then(|| HeaderValue::from_str(origin).ok()).flatten()
    }

    async fn answer(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        if let Some(counter) = self.counter.as_ref().filter(|c| c.takes(request.uri().path())) {
            return Self::at_the_counter(counter.clone(), request).await;
        }
        let origin = self.origin_for(&request);
        let (status, body) = match (request.method(), request.uri().path()) {
            (&Method::OPTIONS, _) => (StatusCode::NO_CONTENT, Value::Null),
            (&Method::GET, "/bots") => (StatusCode::OK, self.roster()),
            (&Method::GET, "/nodes") => (StatusCode::OK, self.nodes()),
            (&Method::GET, "/healthz") => (StatusCode::OK, json!({ "ok": true })),
            (&Method::POST, "/install") => match Limited::new(request.into_body(), MAX_BODY_BYTES).collect().await {
                Ok(collected) => self.install(&collected.to_bytes(), chrono::Utc::now().timestamp_millis()),
                Err(_) => (StatusCode::PAYLOAD_TOO_LARGE, json!({ "error": "that request is too large" })),
            },
            _ => (StatusCode::NOT_FOUND, json!({ "error": "not found" })),
        };
        let bytes = if body.is_null() { Bytes::new() } else { Bytes::from(body.to_string()) };
        let mut response = Response::new(Full::new(bytes));
        *response.status_mut() = status;
        let headers = response.headers_mut();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(VARY, HeaderValue::from_static("Origin"));
        if let Some(origin) = origin {
            headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
            headers.insert(ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, OPTIONS"));
            headers.insert(ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type"));
        }
        response
    }
}

pub async fn listen(listener: TcpListener, desk: Arc<Desk>) {
    let mut connections = JoinSet::new();
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(e) => {
                tracing::debug!("accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
        };
        while connections.try_join_next().is_some() {}
        if connections.len() >= MAX_CONNECTIONS {
            continue;
        }
        let desk = desk.clone();
        connections.spawn(async move {
            let service = service_fn(move |request| {
                let desk = desk.clone();
                async move { Ok::<_, Infallible>(desk.answer(request).await) }
            });
            let connection = http1::Builder::new()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(HEADER_WAIT)
                .keep_alive(false)
                .serve_connection(TokioIo::new(stream), service);
            if let Err(e) = connection.await {
                tracing::debug!("connection ended: {e}");
            }
        });
    }
}
