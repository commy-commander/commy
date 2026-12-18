use crate::lock_or_recover::LockOrRecover;
use crate::state::App;
use commy_plex as plex;
use commy_plex::view::{self, BrowseView, Place, PlayChoice, PlayView, ServerView, SignInStart, NOT_SHARED, SIGNED_OUT, SLOW, UNREACHABLE};
use n0_future::{FuturesUnordered, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{Emitter, Manager};

const TOKEN_FILE: &str = "plex.json";
const DEVICE_FILE: &str = "plex-device.txt";
const PRODUCT: &str = "Commy";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const BROWSE_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_WAIT: Duration = Duration::from_secs(2);
const STOP_POLL: Duration = Duration::from_millis(50);
pub const SCHEME: &str = "commy-plex";
const MEDIA_TIMEOUT: Duration = Duration::from_secs(30);
const PART_CHUNK: u64 = 4 * 1024 * 1024;
const MAX_SERVER_ID_CHARS: usize = 64;
const SERVED_PATHS: [&str; 3] = ["/video/:/transcode/universal/", "/library/parts/", "/photo/:/transcode"];
const PASSED_HEADERS: [&str; 4] = ["content-type", "content-range", "accept-ranges", "cache-control"];

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
struct Saved {
    token: Option<String>,
    #[serde(default)]
    at: i64,
}

#[derive(Clone)]
struct Reached {
    base: String,
    token: String,
}

fn reached() -> &'static Mutex<HashMap<String, Reached>> {
    static REACHED: OnceLock<Mutex<HashMap<String, Reached>>> = OnceLock::new();
    REACHED.get_or_init(Default::default)
}

fn live() -> &'static Mutex<HashMap<String, String>> {
    static LIVE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    LIVE.get_or_init(Default::default)
}

fn stopping() -> &'static Mutex<HashMap<String, usize>> {
    static STOPPING: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    STOPPING.get_or_init(Default::default)
}

struct Stopping(String);

impl Stopping {
    fn begin(session: &str) -> Self {
        *stopping().lock_or_recover().entry(session.to_string()).or_default() += 1;
        Stopping(session.to_string())
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        let mut all = stopping().lock_or_recover();
        if let Some(count) = all.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                all.remove(&self.0);
            }
        }
    }
}

async fn stops_landed(session: &str) {
    let until = tokio::time::Instant::now() + REQUEST_TIMEOUT;
    while stopping().lock_or_recover().contains_key(session) && tokio::time::Instant::now() < until {
        tokio::time::sleep(STOP_POLL).await;
    }
}

fn data_dir(app: &App) -> Result<PathBuf, String> {
    app.data_dir().cloned().ok_or_else(|| "Sign in to Commy first".to_string())
}

fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "ios" => "iOS",
        "android" => "Android",
        _ => "Linux",
    }
}

fn plays_hevc() -> bool {
    matches!(std::env::consts::OS, "macos" | "ios")
}

fn client_id(dir: &Path) -> String {
    let path = dir.join(DEVICE_FILE);
    if let Some(id) = std::fs::read_to_string(&path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return id;
    }
    let id = data_encoding::HEXLOWER.encode(&rand::random::<[u8; 16]>());
    let _ = std::fs::write(&path, &id);
    id
}

fn device(handle: &tauri::AppHandle, dir: &Path) -> plex::Device {
    plex::Device {
        client_id: client_id(dir),
        product: PRODUCT.into(),
        version: handle.package_info().version.to_string(),
        platform: platform().into(),
        device_name: format!("{PRODUCT} on {}", platform()),
    }
}

fn saved(dir: &Path) -> Option<Saved> {
    let text = commy_core::at_rest::read_to_string(&dir.join(TOKEN_FILE)).ok()?;
    serde_json::from_str::<Saved>(&text).ok()
}

fn saved_token(dir: &Path) -> Option<String> {
    saved(dir)?.token.filter(|t| !t.is_empty())
}

fn save_token(dir: &Path, token: Option<String>, at: i64) -> Result<(), String> {
    let json = serde_json::to_vec(&Saved { token, at }).map_err(|e| e.to_string())?;
    commy_core::at_rest::write(&dir.join(TOKEN_FILE), &json).map_err(|e| e.to_string())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn link_to_share(local: Option<Saved>, seen: i64, now: i64) -> Option<Saved> {
    let local = local?;
    let token = local.token.filter(|t| !t.is_empty());
    match (token, local.at) {
        (Some(token), 0) if seen == 0 => Some(Saved { token: Some(token), at: now }),
        (token, at) if at > seen && at > 0 => Some(Saved { token, at }),
        _ => None,
    }
}

fn link_to_adopt(local: Option<&Saved>, at: i64) -> bool {
    local.is_none_or(|saved| at > saved.at)
}

pub fn adopt_link(handle: &tauri::AppHandle, token: Option<String>, at: i64) {
    let app = handle.state::<App>();
    let Ok(dir) = data_dir(&app) else { return };
    if !link_to_adopt(saved(&dir).as_ref(), at) {
        return;
    }
    reached().lock_or_recover().clear();
    let signed_in = token.is_some();
    if save_token(&dir, token, at).is_ok() {
        let _ = handle.emit("plex-link-changed", signed_in);
    }
}

pub fn share_link_if_newer(handle: &tauri::AppHandle) {
    let app = handle.state::<App>();
    let Ok(dir) = data_dir(&app) else { return };
    let Some(seen) = crate::account_log::plex_link_at(&app) else { return };
    let Some(link) = link_to_share(saved(&dir), seen, now_ms()) else { return };
    if save_token(&dir, link.token.clone(), link.at).is_ok() {
        crate::account_log::share_plex_link(&app, link.token, link.at);
    }
}

fn account_token(dir: &Path) -> Result<String, String> {
    saved_token(dir).ok_or_else(|| SIGNED_OUT.to_string())
}

async fn send(http: &reqwest::Client, request: plex::Request, timeout: Duration) -> Result<String, String> {
    let builder = match request.method {
        plex::Method::Get => http.get(&request.url),
        plex::Method::Post => http.post(&request.url),
        plex::Method::Put => http.put(&request.url),
    };
    let builder = request.headers.iter().fold(builder.timeout(timeout), |b, (name, value)| b.header(name, value));
    let response = builder.send().await.map_err(|e| sent_error(&e))?;
    if !response.status().is_success() {
        return Err(view::failure(response.status().as_u16()));
    }
    response.text().await.map_err(|e| sent_error(&e))
}

fn sent_error(error: &reqwest::Error) -> String {
    if error.is_timeout() { SLOW } else { UNREACHABLE }.to_string()
}

async fn first_answer(http: &reqwest::Client, device: &plex::Device, token: &str, round: Vec<&plex::Connection>) -> Option<String> {
    let mut probes: FuturesUnordered<_> = round
        .into_iter()
        .map(|connection| {
            let request = plex::identity(device, &connection.uri, token);
            let base = connection.uri.trim_end_matches('/').to_string();
            async move { (base, send(http, request, PROBE_TIMEOUT).await.is_ok()) }
        })
        .collect();
    while let Some((base, answered)) = probes.next().await {
        if answered {
            return Some(base);
        }
    }
    None
}

async fn servers(http: &reqwest::Client, device: &plex::Device, token: &str) -> Result<Vec<plex::Server>, String> {
    let body = send(http, plex::resources(device, token), REQUEST_TIMEOUT).await?;
    plex::parse_servers(&body).map_err(|e| e.to_string())
}

async fn reach(http: &reqwest::Client, device: &plex::Device, dir: &Path, server_id: &str) -> Result<Reached, String> {
    if let Some(known) = reached().lock_or_recover().get(server_id).cloned() {
        return Ok(known);
    }
    let account = account_token(dir)?;
    let all = servers(http, device, &account).await?;
    let server = all.iter().find(|s| s.id == server_id).ok_or_else(|| NOT_SHARED.to_string())?;
    let token = server.token(&account).to_string();
    for round in server.probe_rounds() {
        if let Some(base) = first_answer(http, device, &token, round).await {
            let found = Reached { base, token };
            reached().lock_or_recover().insert(server_id.to_string(), found.clone());
            return Ok(found);
        }
    }
    Err(UNREACHABLE.into())
}

fn forget_reached(server_id: &str) {
    reached().lock_or_recover().remove(server_id);
}

fn without_token(query: &str) -> Option<String> {
    let kept: Vec<&str> = query.split('&').filter(|pair| !pair.is_empty() && !pair.starts_with("X-Plex-Token=")).collect();
    (!kept.is_empty()).then(|| kept.join("&"))
}

fn proxied(server: &str, at: &Reached, url: &str) -> Option<String> {
    let rest = url.strip_prefix(&at.base)?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    if !SERVED_PATHS.iter().any(|served| path.starts_with(served)) {
        return None;
    }
    Some(match without_token(query) {
        Some(query) => format!("{server}{path}?{query}"),
        None => format!("{server}{path}"),
    })
}

struct Asked {
    server: String,
    path: String,
    query: Option<String>,
}

fn asked(uri: &str) -> Option<Asked> {
    let parsed = reqwest::Url::parse(uri).ok()?;
    let (server, rest) = parsed.path().strip_prefix('/')?.split_once('/')?;
    let path = format!("/{rest}");
    let plain = !server.is_empty() && server.len() <= MAX_SERVER_ID_CHARS && server.chars().all(|c| c.is_ascii_alphanumeric());
    if !plain || path.contains("..") || path.to_ascii_lowercase().contains("%2e") || !SERVED_PATHS.iter().any(|served| path.starts_with(served)) {
        return None;
    }
    Some(Asked { server: server.to_string(), path, query: parsed.query().and_then(without_token) })
}

fn bounded_range(path: &str, range: Option<&str>) -> Option<String> {
    if !path.starts_with("/library/parts/") {
        return range.map(str::to_string);
    }
    let wanted = match range {
        None => Some((0, None)),
        Some(range) => range.strip_prefix("bytes=").and_then(|r| r.split_once('-')).and_then(|(start, end)| {
            let start: u64 = start.trim().parse().ok()?;
            Some((start, end.trim().parse::<u64>().ok()))
        }),
    };
    let Some((start, end)) = wanted else { return range.map(str::to_string) };
    let last = start.saturating_add(PART_CHUNK - 1);
    Some(format!("bytes={start}-{}", end.map_or(last, |end| end.min(last))))
}

fn is_playlist(path: &str, content_type: &str) -> bool {
    path.ends_with(".m3u8") || content_type.to_ascii_lowercase().contains("mpegurl")
}

fn rewrite_playlist(body: &str, server: &str, base: &str) -> String {
    let mut out = String::with_capacity(body.len() + 64);
    for line in body.lines() {
        let line = line.strip_prefix(base).unwrap_or(line);
        if line.starts_with('/') {
            out.push('/');
            out.push_str(server);
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn media_reply(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> tauri::http::Response<Vec<u8>> {
    let builder = tauri::http::Response::builder().status(status).header("Access-Control-Allow-Origin", "*");
    let builder = headers.into_iter().fold(builder, |b, (name, value)| b.header(name, value));
    builder.body(body).unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

pub async fn serve(handle: tauri::AppHandle, request: tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let Some(wanted) = asked(&request.uri().to_string()) else { return media_reply(400, Vec::new(), Vec::new()) };
    let Some(at) = reached().lock_or_recover().get(&wanted.server).cloned() else { return media_reply(404, Vec::new(), Vec::new()) };
    let app = handle.state::<App>();
    let Ok(dir) = data_dir(&app) else { return media_reply(404, Vec::new(), Vec::new()) };
    let url = match &wanted.query {
        Some(query) => format!("{}{}?{query}", at.base, wanted.path),
        None => format!("{}{}", at.base, wanted.path),
    };
    let signed = device(&handle, &dir).get(url, Some(&at.token));
    let builder = signed.headers.iter().fold(app.http.get(&signed.url).timeout(MEDIA_TIMEOUT), |b, (name, value)| b.header(name, value));
    let range = request.headers().get("range").and_then(|v| v.to_str().ok());
    let builder = match bounded_range(&wanted.path, range) {
        Some(range) => builder.header("Range", range),
        None => builder,
    };
    let Ok(response) = builder.send().await else { return media_reply(502, Vec::new(), Vec::new()) };
    let status = response.status().as_u16();
    let headers: Vec<(String, String)> = PASSED_HEADERS
        .iter()
        .filter_map(|name| response.headers().get(*name).and_then(|v| v.to_str().ok()).map(|v| (name.to_string(), v.to_string())))
        .collect();
    let content_type = headers.iter().find(|(name, _)| name == "content-type").map(|(_, v)| v.clone()).unwrap_or_default();
    let Ok(body) = response.bytes().await else { return media_reply(502, Vec::new(), Vec::new()) };
    if is_playlist(&wanted.path, &content_type) {
        let text = rewrite_playlist(&String::from_utf8_lossy(&body), &wanted.server, &at.base);
        return media_reply(status, headers, text.into_bytes());
    }
    media_reply(status, headers, body.to_vec())
}

async fn fetch_item(http: &reqwest::Client, device: &plex::Device, at: &Reached, key: &str) -> Result<plex::Item, String> {
    let body = send(http, plex::item(device, &at.base, &at.token, key), REQUEST_TIMEOUT).await?;
    view::first_item(&body)
}

fn worth_retrying<T>(result: &Result<T, String>, server: &str) -> bool {
    let stale = matches!(result, Err(e) if e == UNREACHABLE);
    if stale {
        forget_reached(server);
    }
    stale
}

async fn browse_once(http: &reqwest::Client, device: &plex::Device, dir: &Path, server: &str, place: &Place) -> Result<BrowseView, String> {
    let at = reach(http, device, dir, server).await?;
    let body = match send(http, view::place_request(device, &at.base, &at.token, place), BROWSE_TIMEOUT).await {
        Err(e) if e == SLOW => return Err(still_there(http, device, &at).await.unwrap_or(e)),
        other => other?,
    };
    view::browse_view(&body, place, |thumb, art| {
        let (width, height) = art.size();
        proxied(server, &at, &plex::image_url(&at.base, &at.token, thumb, width, height))
    })
}

async fn still_there(http: &reqwest::Client, device: &plex::Device, at: &Reached) -> Option<String> {
    send(http, plex::identity(device, &at.base, &at.token), PROBE_TIMEOUT).await.err().map(|_| UNREACHABLE.to_string())
}

async fn stop_recorded(http: &reqwest::Client, device: &plex::Device, dir: &Path, keep: &str) {
    let recorded: Vec<(String, String)> = live().lock_or_recover().drain().filter(|(session, _)| session != keep).collect();
    for (session, server) in recorded {
        if let Ok(at) = reach(http, device, dir, &server).await {
            let _ = send(http, plex::stop_transcode(device, &at.base, &at.token, &session), PROBE_TIMEOUT).await;
        }
    }
}

async fn stop_strays(http: &reqwest::Client, device: &plex::Device, dir: &Path, at: &Reached, keep: &str) {
    stop_recorded(http, device, dir, keep).await;
    let Ok(body) = send(http, plex::now_playing(device, &at.base, &at.token), PROBE_TIMEOUT).await else { return };
    for session in plex::own_transcodes(&body, &device.client_id).into_iter().filter(|session| session != keep) {
        let _ = send(http, plex::stop_transcode(device, &at.base, &at.token, &session), PROBE_TIMEOUT).await;
    }
}

async fn check_decision(http: &reqwest::Client, device: &plex::Device, at: &Reached, rating_key: &str, session: &str, fit: plex::Fit) -> Result<(), String> {
    let Ok(body) = send(http, plex::decision(device, &at.base, &at.token, rating_key, session, fit), REQUEST_TIMEOUT).await else { return Ok(()) };
    plex::turned_down(&body).map_or(Ok(()), Err)
}

fn out_of_reach(answer: &Result<String, String>) -> bool {
    matches!(answer, Err(e) if e == SLOW || e == UNREACHABLE)
}

async fn answers(http: &reqwest::Client, device: &plex::Device, at: &Reached) -> Result<(), String> {
    let answer = send(http, plex::identity(device, &at.base, &at.token), PROBE_TIMEOUT).await;
    if out_of_reach(&answer) { Err(UNREACHABLE.to_string()) } else { Ok(()) }
}

async fn play_once(http: &reqwest::Client, device: &plex::Device, dir: &Path, server: &str, item: &str, choice: PlayChoice) -> Result<PlayView, String> {
    let at = reach(http, device, dir, server).await?;
    answers(http, device, &at).await?;
    let session = plex::device_session(device).unwrap_or_else(|| data_encoding::HEXLOWER.encode(&rand::random::<[u8; 12]>()));
    stop_strays(http, device, dir, &at, &session).await;
    let mut found = fetch_item(http, device, &at, item).await?;
    let tracks = found.first_part().and_then(|part| part.id).and_then(|part| plex::select_tracks(device, &at.base, &at.token, part, choice.audio_pick(), choice.subtitle_pick()));
    if let Some(tracks) = tracks {
        send(http, tracks, REQUEST_TIMEOUT).await?;
        found = fetch_item(http, device, &at, item).await?;
    }
    let fit = choice.fit(plays_hevc());
    let stream = if cfg!(mobile) {
        plex::Stream::Hls { url: plex::hls_url(device, &at.base, &at.token, &found.rating_key, &session, fit), session }
    } else {
        plex::choose_stream(device, &at.base, &at.token, &found, &session, fit)
    };
    let (url, session) = match stream {
        plex::Stream::Direct { url } => (url, None),
        plex::Stream::Hls { url, session } => (url, Some(session)),
    };
    if let Some(session) = &session {
        check_decision(http, device, &at, &found.rating_key, session, fit).await?;
    }
    let path = proxied(server, &at, &url).ok_or_else(|| view::CANT_PLAY.to_string())?;
    if let Some(session) = &session {
        stops_landed(session).await;
        live().lock_or_recover().insert(session.clone(), server.to_string());
    }
    Ok(view::play_view(path, session, &found))
}

#[tauri::command]
pub fn plex_status(app: tauri::State<'_, App>) -> bool {
    data_dir(&app).ok().and_then(|dir| saved_token(&dir)).is_some()
}

#[tauri::command]
pub async fn plex_sign_in(app: tauri::State<'_, App>, handle: tauri::AppHandle) -> Result<SignInStart, String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let body = send(&app.http, plex::create_pin(&device), REQUEST_TIMEOUT).await?;
    let pin = plex::parse_pin(&body).map_err(|e| e.to_string())?;
    let url = plex::auth_url(&device, &pin.code);
    crate::browser::open(&handle, &url)?;
    Ok(SignInStart { pin: pin.id, url, code: None, expires_in: pin.expires_in })
}

#[tauri::command]
pub async fn plex_sign_in_check(app: tauri::State<'_, App>, handle: tauri::AppHandle, pin: u64) -> Result<bool, String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let body = send(&app.http, plex::check_pin(&device, pin), REQUEST_TIMEOUT).await?;
    let Some(token) = plex::parse_pin(&body).map_err(|e| e.to_string())?.claimed_token().map(str::to_string) else { return Ok(false) };
    reached().lock_or_recover().clear();
    let at = now_ms();
    save_token(&dir, Some(token.clone()), at)?;
    crate::account_log::share_plex_link(&app, Some(token), at);
    Ok(true)
}

#[tauri::command]
pub fn plex_sign_out(app: tauri::State<'_, App>) -> Result<(), String> {
    reached().lock_or_recover().clear();
    let at = now_ms();
    save_token(&data_dir(&app)?, None, at)?;
    crate::account_log::share_plex_link(&app, None, at);
    Ok(())
}

#[tauri::command]
pub async fn plex_servers(app: tauri::State<'_, App>, handle: tauri::AppHandle) -> Result<Vec<ServerView>, String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let found = servers(&app.http, &device, &account_token(&dir)?).await?;
    Ok(view::server_views(found))
}

#[tauri::command]
pub async fn plex_browse(app: tauri::State<'_, App>, handle: tauri::AppHandle, server: String, place: Place) -> Result<BrowseView, String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let first = browse_once(&app.http, &device, &dir, &server, &place).await;
    if worth_retrying(&first, &server) {
        return browse_once(&app.http, &device, &dir, &server, &place).await;
    }
    first
}

#[tauri::command]
pub async fn plex_mark(app: tauri::State<'_, App>, handle: tauri::AppHandle, server: String, item: String, watched: bool) -> Result<(), String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let at = reach(&app.http, &device, &dir, &server).await?;
    send(&app.http, plex::mark_watched(&device, &at.base, &at.token, &item, watched), REQUEST_TIMEOUT).await.map(|_| ())
}

#[tauri::command]
pub async fn plex_play(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server: String,
    item: String,
    choice: Option<PlayChoice>,
) -> Result<PlayView, String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let choice = choice.unwrap_or_default();
    let first = play_once(&app.http, &device, &dir, &server, &item, choice).await.map_err(|e| if e == SLOW { UNREACHABLE.to_string() } else { e });
    if worth_retrying(&first, &server) {
        return play_once(&app.http, &device, &dir, &server, &item, choice).await;
    }
    first
}

async fn check_once(http: &reqwest::Client, device: &plex::Device, dir: &Path, server: &str, item: &str) -> Result<(), String> {
    let at = reach(http, device, dir, server).await?;
    answers(http, device, &at).await?;
    let found = fetch_item(http, device, &at, item).await?;
    let session = data_encoding::HEXLOWER.encode(&rand::random::<[u8; 12]>());
    let fit = PlayChoice::default().fit(plays_hevc());
    match plex::choose_stream(device, &at.base, &at.token, &found, &session, fit) {
        plex::Stream::Direct { .. } => Ok(()),
        plex::Stream::Hls { session, .. } => check_decision(http, device, &at, &found.rating_key, &session, fit).await,
    }
}

#[tauri::command]
pub async fn plex_check(app: tauri::State<'_, App>, handle: tauri::AppHandle, server: String, item: String) -> Result<(), String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let first = check_once(&app.http, &device, &dir, &server, &item).await.map_err(|e| if e == SLOW { UNREACHABLE.to_string() } else { e });
    if worth_retrying(&first, &server) {
        return check_once(&app.http, &device, &dir, &server, &item).await.map_err(|e| if e == SLOW { UNREACHABLE.to_string() } else { e });
    }
    first
}

#[tauri::command]
pub async fn plex_screen_stream(app: tauri::State<'_, App>, handle: tauri::AppHandle, server: String, item: String) -> Result<Option<PlayView>, String> {
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let at = reach(&app.http, &device, &dir, &server).await?;
    let found = fetch_item(&app.http, &device, &at, &item).await?;
    let Ok(body) = send(&app.http, plex::now_playing(&device, &at.base, &at.token), PROBE_TIMEOUT).await else { return Ok(None) };
    let Some(session) = plex::others_hls_session(&body, &found.rating_key, &device.client_id) else { return Ok(None) };
    let path = proxied(&server, &at, &plex::session_playlist_url(&at.base, &at.token, &session)).ok_or_else(|| view::CANT_PLAY.to_string())?;
    Ok(Some(view::shared_play_view(path, &found)))
}

#[tauri::command]
pub async fn plex_report(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server: String,
    item: String,
    state: String,
    position_ms: u64,
    session: Option<String>,
) -> Result<(), String> {
    let state = view::play_state(&state);
    let _stopping = session.as_deref().filter(|_| state == plex::PlayState::Stopped).map(Stopping::begin);
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let at = reach(&app.http, &device, &dir, &server).await?;
    let found = fetch_item(&app.http, &device, &at, &item).await?;
    send(&app.http, plex::timeline(&device, &at.base, &at.token, &found, state, position_ms, session.as_deref()), REQUEST_TIMEOUT).await.map(|_| ())
}

#[tauri::command]
pub async fn plex_stop(app: tauri::State<'_, App>, handle: tauri::AppHandle, server: String, session: String) -> Result<(), String> {
    let _stopping = Stopping::begin(&session);
    live().lock_or_recover().remove(&session);
    let dir = data_dir(&app)?;
    let device = device(&handle, &dir);
    let at = reach(&app.http, &device, &dir, &server).await?;
    send(&app.http, plex::stop_transcode(&device, &at.base, &at.token, &session), REQUEST_TIMEOUT).await.map(|_| ())
}

#[tauri::command]
pub async fn plex_stop_all(app: tauri::State<'_, App>, handle: tauri::AppHandle) -> Result<(), String> {
    if live().lock_or_recover().is_empty() {
        return Ok(());
    }
    let dir = data_dir(&app)?;
    stop_recorded(&app.http, &device(&handle, &dir), &dir, "").await;
    Ok(())
}

pub fn stop_on_exit(handle: &tauri::AppHandle) {
    if live().lock_or_recover().is_empty() {
        return;
    }
    let app = handle.state::<App>();
    let Ok(dir) = data_dir(&app) else { return };
    let device = device(handle, &dir);
    tauri::async_runtime::block_on(async {
        let _ = tokio::time::timeout(EXIT_WAIT, stop_recorded(&app.http, &device, &dir, "")).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_server_that_does_not_answer_counts_as_out_of_reach() {
        assert!(out_of_reach(&Err(UNREACHABLE.to_string())));
        assert!(out_of_reach(&Err(SLOW.to_string())));
        assert!(!out_of_reach(&Err(view::failure(401))));
        assert!(!out_of_reach(&Ok(String::new())));
    }

    #[test]
    fn a_restart_waits_until_the_stops_for_its_session_have_landed() {
        let session = "c0ffee00restart0000000001";
        let stop = Stopping::begin(session);
        let report = Stopping::begin(session);
        let waited = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            tauri::async_runtime::block_on(stops_landed(session));
            started.elapsed()
        });
        std::thread::sleep(Duration::from_millis(200));
        drop(stop);
        std::thread::sleep(Duration::from_millis(200));
        drop(report);
        let waited = waited.join().unwrap();
        assert!(waited >= Duration::from_millis(400) && waited < REQUEST_TIMEOUT, "waited {waited:?}");
        assert!(!stopping().lock_or_recover().contains_key(session));
        let other = std::time::Instant::now();
        tauri::async_runtime::block_on(stops_landed("c0ffee00nothingpending0001"));
        assert!(other.elapsed() < STOP_POLL, "nothing pending, nothing to wait for");
    }

    #[test]
    fn the_device_id_is_made_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("commy-plex-{}", data_encoding::HEXLOWER.encode(&rand::random::<[u8; 6]>())));
        std::fs::create_dir_all(&dir).unwrap();
        let first = client_id(&dir);
        assert_eq!(first.len(), 32);
        assert_eq!(client_id(&dir), first);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_token_is_kept_sealed_and_can_be_cleared() {
        let dir = std::env::temp_dir().join(format!("commy-plex-{}", data_encoding::HEXLOWER.encode(&rand::random::<[u8; 6]>())));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(saved_token(&dir), None);
        save_token(&dir, Some("tok".into()), 4).unwrap();
        assert_eq!(saved_token(&dir).as_deref(), Some("tok"));
        assert_eq!(saved(&dir).map(|s| s.at), Some(4));
        save_token(&dir, None, 5).unwrap();
        assert_eq!(account_token(&dir), Err(SIGNED_OUT.to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_plex_sign_in_is_shared_once_and_the_newest_one_wins() {
        let link = |token: Option<&str>, at| Saved { token: token.map(str::to_string), at };
        assert_eq!(link_to_share(None, 0, 99), None, "never signed in on this device");
        assert_eq!(link_to_share(Some(link(Some("tok"), 0)), 0, 99), Some(link(Some("tok"), 99)), "a sign-in from before sync goes out once");
        assert_eq!(link_to_share(Some(link(Some("tok"), 0)), 7, 99), None, "another device already shared one");
        assert_eq!(link_to_share(Some(link(Some("tok"), 8)), 7, 99), Some(link(Some("tok"), 8)), "a sign-in made offline goes out later");
        assert_eq!(link_to_share(Some(link(None, 8)), 7, 99), Some(link(None, 8)), "so does a sign-out");
        assert_eq!(link_to_share(Some(link(Some("tok"), 7)), 7, 99), None, "already in the log");
        assert_eq!(link_to_share(Some(link(None, 0)), 0, 99), None);
        assert!(link_to_adopt(None, 1));
        assert!(link_to_adopt(Some(&link(Some("a"), 4)), 5));
        assert!(!link_to_adopt(Some(&link(Some("a"), 5)), 5), "this device's own sign-in is not undone by its echo");
        assert!(!link_to_adopt(Some(&link(None, 9)), 5), "a newer sign-out here wins");
    }

    fn home() -> Reached {
        Reached { base: "https://a.plex.direct:32400".into(), token: "secret".into() }
    }

    #[test]
    fn media_paths_leave_the_token_behind() {
        let at = home();
        let art = plex::image_url(&at.base, &at.token, "/library/metadata/4/thumb/1", 240, 360);
        let path = proxied("abc123", &at, &art).unwrap();
        assert!(path.starts_with("abc123/photo/:/transcode?width=240"));
        assert!(!path.contains("secret"));
        assert_eq!(proxied("abc123", &at, "https://a.plex.direct:32400/library/parts/8/1/f.mp4?X-Plex-Token=secret").as_deref(), Some("abc123/library/parts/8/1/f.mp4"));
        assert_eq!(proxied("abc123", &at, "https://a.plex.direct:32400/accounts?X-Plex-Token=secret"), None);
        assert_eq!(proxied("abc123", &at, "https://elsewhere.example/library/parts/8"), None);
    }

    #[test]
    fn the_media_scheme_serves_only_plex_media_paths() {
        let wanted = asked("commy-plex://localhost/abc123/video/:/transcode/universal/start.m3u8?session=s&X-Plex-Token=x").unwrap();
        assert_eq!((wanted.server.as_str(), wanted.path.as_str(), wanted.query.as_deref()), ("abc123", "/video/:/transcode/universal/start.m3u8", Some("session=s")));
        assert_eq!(asked("http://commy-plex.localhost/abc123/library/parts/8/1/f.mp4").unwrap().query, None);
        assert!(asked("commy-plex://localhost/abc123/myplex/account").is_none());
        assert!(asked("commy-plex://localhost/abc123/library/parts/../../accounts").is_none());
        assert!(asked("commy-plex://localhost/a.b/library/parts/8").is_none());
        assert!(asked("commy-plex://localhost/abc123/library/parts/%2E%2E/%2e%2e/accounts").is_none());
    }

    #[test]
    fn file_reads_come_in_bounded_pieces() {
        let part = "/library/parts/8/1/f.mp4";
        assert_eq!(bounded_range(part, None).as_deref(), Some("bytes=0-4194303"));
        assert_eq!(bounded_range(part, Some("bytes=100-")).as_deref(), Some("bytes=100-4194403"));
        assert_eq!(bounded_range(part, Some("bytes=0-1")).as_deref(), Some("bytes=0-1"));
        assert_eq!(bounded_range(part, Some("bytes=-500")).as_deref(), Some("bytes=-500"));
        assert_eq!(bounded_range("/video/:/transcode/universal/session/s/0.ts", None), None);
    }

    #[test]
    fn playlists_point_back_through_commy() {
        let body = "#EXTM3U\nsession/s/base/index.m3u8\n/video/:/transcode/universal/session/s/0.ts\nhttps://a.plex.direct:32400/video/:/transcode/universal/session/s/1.ts\n";
        let out = rewrite_playlist(body, "abc123", "https://a.plex.direct:32400");
        assert_eq!(out, "#EXTM3U\nsession/s/base/index.m3u8\n/abc123/video/:/transcode/universal/session/s/0.ts\n/abc123/video/:/transcode/universal/session/s/1.ts\n");
        assert!(is_playlist("/x/start.m3u8", ""));
        assert!(is_playlist("/x/start", "application/vnd.apple.mpegURL"));
    }
}
