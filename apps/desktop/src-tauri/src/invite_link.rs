use crate::lock_or_recover::LockOrRecover;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use commy_net::invite::{BackgroundResponse, ClaimResponse, CreateRequest, CreateResponse, OpenResponse, ResolveResponse};
use commy_net::invite_key::InviteSecrets;
use commy_net::invite::clip;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::account::host_of;
use crate::state::App;

pub use commy_net::invite::{
    looks_like_link, normalize_origin, parse, CreatedInvite, Expiry, InviteLink, InviteView, ResolvedInvite,
    MAX_INVITE_BACKGROUND_BYTES, MAX_INVITE_PICTURE_BYTES, MAX_LINK_LEN,
};

pub const DEFAULT_ACCOUNT_SERVER: &str = match option_env!("COMMY_DEFAULT_ACCOUNT_SERVER") {
    Some(server) => server,
    None => "https://commy.chat",
};
pub const PORT_FILE: &str = "link.port";
const HANDOFF_PREFIX: &str = "commy-link-v1 ";
const HANDOFF_LIMIT: u64 = (MAX_LINK_LEN + HANDOFF_PREFIX.len() + 2) as u64;
const SHOW_REQUEST: &str = "commy-show-v1";
const HERE_REQUEST: &str = "commy-here-v1";
const QUIT_REQUEST: &str = "commy-quit-v1";

#[derive(Debug, PartialEq)]
enum Handoff {
    Link(String),
    Show,
    Here,
    Quit,
}

fn handoff(line: &str) -> Option<Handoff> {
    match line.trim() {
        SHOW_REQUEST => Some(Handoff::Show),
        HERE_REQUEST => Some(Handoff::Here),
        QUIT_REQUEST => Some(Handoff::Quit),
        other => other.strip_prefix(HANDOFF_PREFIX).filter(|link| app_link(link).is_some()).map(|link| Handoff::Link(link.to_string())),
    }
}

pub fn launch_request(link: Option<&str>, minimized: bool) -> String {
    match link {
        Some(link) => format!("{HANDOFF_PREFIX}{link}"),
        None if minimized => HERE_REQUEST.to_string(),
        None => SHOW_REQUEST.to_string(),
    }
}

const REUSE_MIN_LIFE_LEFT: f64 = 0.85;

static PENDING: Mutex<Option<String>> = Mutex::new(None);
static STEPPING_ASIDE: AtomicBool = AtomicBool::new(false);
static CREATED: Mutex<BTreeMap<String, (CreatedInvite, Instant)>> = Mutex::new(BTreeMap::new());
static CLAIM_IDS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
const MAX_CLAIM_IDS: usize = 64;

#[derive(Deserialize)]
struct ErrorResponse {
    message: Option<String>,
}

pub(crate) async fn error_message(res: reqwest::Response) -> String {
    let status = res.status();
    match res.json::<ErrorResponse>().await {
        Ok(ErrorResponse { message: Some(m) }) => clip(&m, 200),
        _ => format!("the invite server answered {status}"),
    }
}

pub(crate) async fn account_call<T: serde::de::DeserializeOwned>(
    request: reqwest::RequestBuilder,
    origin: &str,
) -> Result<T, String> {
    let res = request.send().await.map_err(|_| format!("Could not reach {}", host_of(origin)))?;
    if !res.status().is_success() {
        return Err(error_message(res).await);
    }
    res.json().await.map_err(|_| "The invite server sent an invalid reply".to_string())
}

#[tauri::command]
pub async fn resolve_invite_link(app: tauri::State<'_, App>, link: String, password: Option<String>) -> Result<commy_view::listed::InvitePreview<ResolvedInvite>, String> {
    let invite = resolve(&app, &link, password.as_deref()).await?;
    let community_host = crate::server_guard::join_host(invite.sync_host.as_deref(), &crate::account::effective_server());
    Ok(commy_view::listed::InvitePreview { invite, community_host })
}

pub(crate) async fn resolve(app: &App, link: &str, password: Option<&str>) -> Result<ResolvedInvite, String> {
    let parsed = parse(link).ok_or("That is not a Commy invite link")?;
    if parsed.typed_key().is_some() {
        let secrets = secrets_of(&parsed).await?;
        return resolve_keyed(app, parsed, secrets, password).await;
    }
    let resolve_url = parsed.endpoint_with(commy_net::invite::RESOLVE_PATH, &[commy_net::invite::RESOLVE_V2]);
    let body: ResolveResponse = account_call(app.http.get(resolve_url), &parsed.origin).await?;
    if body.name_only && parsed.key.is_none() {
        let password = commy_net::invite::password_choice(password)?;
        if body.needs_password && password.is_none() {
            return Err(commy_net::invite::NEEDS_PASSWORD.into());
        }
        let secrets = name_secrets_of(&parsed, password).await?;
        return resolve_keyed(app, parsed, secrets, None).await;
    }
    if body.keyed {
        return Err(commy_net::invite::INCOMPLETE_LINK.into());
    }
    let opened = commy_net::invite::open_reply(&parsed, &body, Utc::now())?;
    let background = match (body.has_background, parsed.key.as_deref()) {
        (true, Some(key)) => fetch_background(app, &parsed, key).await,
        _ => None,
    };
    Ok(show_resolved(&parsed, opened, background))
}

pub(crate) async fn secrets_of(link: &InviteLink) -> Result<InviteSecrets, String> {
    let link = link.clone();
    tauri::async_runtime::spawn_blocking(move || link.secrets())
        .await
        .ok()
        .flatten()
        .ok_or_else(|| "This invite link is damaged".to_string())
}

async fn name_secrets_of(link: &InviteLink, password: Option<String>) -> Result<InviteSecrets, String> {
    let link = link.clone();
    tauri::async_runtime::spawn_blocking(move || link.name_secrets(password.as_deref())).await.map_err(|_| "Could not open this invite".to_string())
}

fn claim_id_for(link: &InviteLink) -> String {
    let mut ids = CLAIM_IDS.lock_or_recover();
    if ids.len() >= MAX_CLAIM_IDS {
        ids.clear();
    }
    ids.entry(link.url()).or_insert_with(commy_net::invite::new_claim_id).clone()
}

async fn resolve_keyed(app: &App, parsed: InviteLink, secrets: InviteSecrets, password: Option<&str>) -> Result<ResolvedInvite, String> {
    let password = commy_net::invite::password_choice(password)?;
    let preview: OpenResponse = account_call(app.http.get(parsed.checked_open_endpoint(&secrets, password.as_deref())), &parsed.origin).await?;
    let card = commy_net::invite::open_preview(&secrets, &preview, Utc::now())?;
    if preview.needs_password && password.is_none() {
        return Err(commy_net::invite::NEEDS_PASSWORD.into());
    }
    if preview.uses_left == Some(0) {
        return Err(commy_net::invite::USED_UP.into());
    }
    let background = match preview.has_background {
        true => fetch_keyed_background(app, &parsed, &secrets).await,
        false => None,
    };
    let mut resolved = commy_net::invite::previewed(&parsed, &card, &preview, &crate::account::effective_server(), background, Utc::now())?;
    resolved.trusted |= from_official_server(&parsed.origin);
    resolved.picture = shown_picture(&secrets, &preview);
    hold_pending(PendingClaim { link: resolved.link.clone(), parsed, secrets, password, at: std::time::Instant::now() });
    Ok(resolved)
}

struct PendingClaim {
    link: String,
    parsed: InviteLink,
    secrets: InviteSecrets,
    password: Option<String>,
    at: std::time::Instant,
}

static PENDING_CLAIMS: Mutex<Vec<PendingClaim>> = Mutex::new(Vec::new());

fn hold_pending(entry: PendingClaim) {
    let mut held = PENDING_CLAIMS.lock_or_recover();
    held.retain(|p| p.link != entry.link && p.at.elapsed() < RESOLVED_KEPT);
    held.push(entry);
    let excess = held.len().saturating_sub(MAX_RESOLVED);
    held.drain(..excess);
}

fn pending_for(link: &str) -> Option<(InviteLink, InviteSecrets, Option<String>)> {
    let held = PENDING_CLAIMS.lock_or_recover();
    held.iter().find(|p| p.link == link && p.at.elapsed() < RESOLVED_KEPT).map(|p| (p.parsed.clone(), p.secrets.clone(), p.password.clone()))
}

pub(crate) async fn claim_pending(app: &App, link: &str) -> Result<String, String> {
    let (parsed, secrets, password) = pending_for(link).ok_or(commy_net::invite::OPEN_AGAIN)?;
    let claim = claim_id_for(&parsed);
    let claimed: ClaimResponse = account_call(app.http.get(parsed.claim_endpoint(&secrets, &claim, password.as_deref())), &parsed.origin).await?;
    let opened = commy_net::invite::open_claim(&secrets, &claimed, Utc::now())?;
    PENDING_CLAIMS.lock_or_recover().retain(|p| p.link != link);
    Ok(show_resolved(&parsed, opened, None).ticket)
}

fn show_resolved(parsed: &InviteLink, opened: commy_net::invite::Opened, background: Option<String>) -> ResolvedInvite {
    let mut resolved = commy_net::invite::resolved(parsed, &opened, &crate::account::effective_server(), background);
    resolved.trusted |= from_official_server(&parsed.origin);
    hold_resolved(ResolvedLink {
        link: resolved.link.clone(),
        ticket: resolved.ticket.clone(),
        server: opened.ticket.server_id,
        origin: parsed.origin.clone(),
        community: opened.community.clone(),
        sync_host: opened.sync_host.clone(),
        at: std::time::Instant::now(),
    });
    resolved
}

const RESOLVED_KEPT: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const MAX_RESOLVED: usize = 8;

struct ResolvedLink {
    link: String,
    ticket: String,
    server: commy_core::ServerId,
    origin: String,
    community: Option<(commy_core::channel_key::KeyId, commy_core::channel_key::ChannelSecret)>,
    sync_host: Option<String>,
    at: std::time::Instant,
}

static RESOLVED: std::sync::Mutex<Vec<ResolvedLink>> = std::sync::Mutex::new(Vec::new());

fn from_official_server(origin: &str) -> bool {
    normalize_origin(origin).is_some_and(|origin| origin == DEFAULT_ACCOUNT_SERVER)
}

fn hold_resolved(entry: ResolvedLink) {
    let mut held = RESOLVED.lock_or_recover();
    held.retain(|r| r.link != entry.link && r.at.elapsed() < RESOLVED_KEPT);
    held.push(entry);
    let excess = held.len().saturating_sub(MAX_RESOLVED);
    held.drain(..excess);
}

fn take_resolved(link: &str, ticket: &str) -> Option<ResolvedLink> {
    let mut held = RESOLVED.lock_or_recover();
    held.retain(|r| r.at.elapsed() < RESOLVED_KEPT);
    let at = held.iter().position(|r| r.link == link && r.ticket == ticket)?;
    Some(held.remove(at))
}

pub(crate) fn confirm_join_from_link(app: &App, link: &str, ticket: &str) {
    let Some(resolved) = take_resolved(link, ticket) else { return };
    app.doorbell.lock_or_recover().note_invite_origin(resolved.server, resolved.origin);
    if let Some((id, secret)) = resolved.community {
        crate::community_sync::remember_invite_key(resolved.server, id, secret);
    }
    crate::community_sync::remember_invite_host(resolved.server, resolved.sync_host);
}

async fn fetch_background(app: &App, link: &InviteLink, key: &str) -> Option<String> {
    let body: BackgroundResponse = account_call(app.http.get(link.endpoint(commy_net::invite::BACKGROUND_PATH)), &link.origin).await.ok()?;
    let bytes = commy_net::invite::open_background(&body.background, key).filter(|b| crate::is_jpeg_or_png(b))?;
    Some(crate::picture_data_url(&bytes))
}

async fn fetch_keyed_background(app: &App, link: &InviteLink, secrets: &InviteSecrets) -> Option<String> {
    let body: BackgroundResponse = account_call(app.http.get(link.background_endpoint(secrets)), &link.origin).await.ok()?;
    let bytes = commy_net::invite::open_background_with(&body.background, &secrets.seal).filter(|b| crate::is_jpeg_or_png(b))?;
    Some(crate::picture_data_url(&bytes))
}

fn shown_picture(secrets: &InviteSecrets, reply: &OpenResponse) -> Option<String> {
    let bytes = commy_net::invite::open_picture(secrets, reply).filter(|b| commy_view::pictures::is_server_picture(b))?;
    Some(crate::picture_data_url(&bytes))
}

#[tauri::command]
pub async fn create_invite_link(
    app: tauri::State<'_, App>,
    handle: AppHandle,
    server_id: String,
    expires: Option<String>,
    name: Option<String>,
    uses: Option<u32>,
    password: Option<String>,
) -> Result<CreatedInvite, String> {
    let expiry = commy_net::invite::expiry_choice(expires.as_deref())?;
    let name = commy_net::invite::name_choice(name.as_deref())?;
    let limits = Limits { max_uses: commy_net::invite::uses_choice(uses)?, password: commy_net::invite::password_choice(password.as_deref())? };
    create(&app, &handle, &server_id, expiry, name, limits).await
}

#[derive(Default)]
pub(crate) struct Limits {
    pub max_uses: Option<u32>,
    pub password: Option<String>,
}

impl Limits {
    fn none(&self) -> bool {
        self.max_uses.is_none() && self.password.is_none()
    }
}

pub(crate) fn signed_in_token(app: &App) -> Option<String> {
    let state = app.account.lock_or_recover();
    crate::account::is_signed_in(&state).then(|| state.token.clone()).flatten()
}

async fn background_bytes(app: &App, server: commy_core::ServerId) -> Option<Vec<u8>> {
    let image = app.servers.lock_or_recover().get(&server)?.invite_background()?.to_string();
    match crate::server_image_bytes(app, &image).await {
        Ok(bytes) if bytes.len() <= MAX_INVITE_BACKGROUND_BYTES => Some(bytes),
        Ok(_) => None,
        Err(e) => {
            tracing::debug!("invite made without its background: {e}");
            None
        }
    }
}

async fn picture_bytes(app: &App, server: commy_core::ServerId) -> Option<Vec<u8>> {
    let icon = app.servers.lock_or_recover().get(&server)?.server.icon.clone()?;
    match crate::server_image_bytes(app, &icon).await {
        Ok(bytes) if bytes.len() <= MAX_INVITE_PICTURE_BYTES => Some(bytes),
        Ok(_) => None,
        Err(e) => {
            tracing::debug!("invite made without the server picture: {e}");
            None
        }
    }
}

pub(crate) async fn create(
    app: &App,
    handle: &AppHandle,
    server_id: &str,
    expiry: Expiry,
    name: Option<String>,
    limits: Limits,
) -> Result<CreatedInvite, String> {
    let id: commy_core::ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    crate::require_invite_permission(app, id)?;
    if name.is_some() {
        crate::require_manage_server(app, id, "pick a custom invite name")?;
    }
    if expiry == Expiry::Never && !app.servers.lock_or_recover().get(&id).is_some_and(|s| s.server.public) {
        return Err("Only links to a public server can last forever".into());
    }
    let ticket = crate::owner_vouched_ticket(app, id)?;
    let origin = crate::account::effective_server();
    let chosen = app.servers.lock_or_recover().get(&id).and_then(|s| s.server.sync_host.clone());
    let sync_host = commy_view::away::invite_host(chosen.as_deref(), crate::community_sync::place_of(id).as_deref());
    let (background_ref, icon_ref) = app.servers.lock_or_recover().get(&id).map(|s| (s.invite_background().map(str::to_string), s.server.icon.clone())).unwrap_or_default();
    let cache_key = format!(
        "{origin} {} {} {} {} {}",
        expiry.as_str(),
        sync_host.as_deref().unwrap_or_default(),
        background_ref.unwrap_or_default(),
        icon_ref.unwrap_or_default(),
        ticket.encode()
    );
    let reusable = name.is_none() && limits.none();
    let cached = if reusable { CREATED.lock_or_recover().get(&cache_key).cloned() } else { None };
    let cached = cached.filter(|(created, _)| {
        let servers = app.servers.lock_or_recover();
        let tracked = |l: InviteLink| servers.get(&id).is_some_and(|s| s.tracked_invite(&l.origin, &l.code).is_some());
        parse(&created.url).is_some_and(tracked)
    });
    if let Some((created, at)) = cached {
        let fresh = match expiry.length() {
            Some(length) => at.elapsed().as_secs_f64() < length.num_seconds() as f64 * (1.0 - REUSE_MIN_LIFE_LEFT),
            None => created.expires_at.is_none(),
        };
        if fresh {
            return Ok(created);
        }
    }
    let raw = crate::reachable_ticket(app, ticket.clone()).await.encode();
    let revoke_key = commy_net::invite::new_revoke_key();
    let invite = {
        let (name, revoke_key, password) = (name.clone(), revoke_key.clone(), limits.password.clone());
        tauri::async_runtime::spawn_blocking(move || commy_net::invite::new_invite(name.as_deref(), &revoke_key, password.as_deref()))
            .await
            .map_err(|_| "Could not make an invite link. Try again.".to_string())?
    };
    let background = background_bytes(app, id).await;
    let picture = picture_bytes(app, id).await;
    if crate::community_sync::invite_key(app, id).is_none() {
        crate::channel_lock::tend_scope(app, handle, id, commy_core::channel_key::KeyScope::Community).await;
    }
    let asks_to_join = app.servers.lock_or_recover().get(&id).is_some_and(|s| s.server.join_approval);
    let community = crate::community_sync::invite_key(app, id).filter(|_| !asks_to_join);
    let needs_account = expiry == Expiry::Never || name.is_some() || background.is_some();
    let token = needs_account.then(|| signed_in_token(app)).flatten();
    if name.is_some() && token.is_none() {
        return Err("Sign in to pick a custom invite name".into());
    }
    let background = background.filter(|_| token.is_some());
    let request = CreateRequest {
        raw_ticket: &raw,
        server_name: &ticket.server_name,
        expiry,
        custom: name.as_deref(),
        community: community.as_ref().map(|(id, secret)| (*id, secret)),
        sync_host: sync_host.as_deref(),
        background: background.as_deref(),
        picture: picture.as_deref(),
        revoke_key: &revoke_key,
        max_uses: limits.max_uses,
        password: limits.password.as_deref(),
    };
    let (body, sealed_at) = commy_net::invite::create_body(&invite, &request, Utc::now());
    let mut request = app.http.post(format!("{origin}{}", commy_net::invite::CREATE_PATH)).json(&body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let reply: CreateResponse = account_call(request, &origin).await?;
    let made = commy_net::invite::created(&origin, &invite, reply, sealed_at)?;
    if reusable {
        CREATED.lock_or_recover().insert(cache_key, (made.invite.clone(), Instant::now()));
    }
    track(app, handle, id, origin, &made, revoke_key).await;
    Ok(made.invite)
}

async fn track(app: &App, handle: &AppHandle, server: commy_core::ServerId, origin: String, made: &commy_net::invite::Created, revoke_key: String) {
    let Some(creator) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return };
    let event = commy_net::invite::track_event(server, creator, origin, made, revoke_key, Utc::now().timestamp_millis());
    if let Err(e) = crate::apply_and_broadcast(app, handle, server, event).await {
        tracing::warn!("could not list the new invite for the server's admins: {e}");
    }
}

#[tauri::command]
pub fn list_invites(app: tauri::State<'_, App>, server_id: String) -> Result<Vec<InviteView>, String> {
    let id: commy_core::ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id).ok_or("no profile yet")?;
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&id).ok_or("unknown server")?;
    Ok(commy_net::invite::invite_views(state, me, Utc::now().timestamp_millis()))
}

#[tauri::command]
pub async fn invite_full_link(app: tauri::State<'_, App>, server_id: String, origin: String, code: String) -> Result<String, String> {
    let id: commy_core::ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id).ok_or("no profile yet")?;
    let invite = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&id).ok_or("unknown server")?;
        commy_net::invite::revocable(state, me, &origin, &code)?
    };
    let plain = commy_net::invite::name_only_link(&invite);
    let stub: ResolveResponse = account_call(app.http.get(plain.endpoint_with(commy_net::invite::RESOLVE_PATH, &[commy_net::invite::RESOLVE_V2])), &plain.origin).await?;
    if stub.name_only {
        return Ok(plain.url());
    }
    if stub.keyed {
        let typed = commy_net::invite::typed_tracked_link(&invite);
        let secrets = secrets_of(&typed).await?;
        let preview: OpenResponse = account_call(app.http.get(typed.open_endpoint(&secrets)), &typed.origin).await?;
        commy_net::invite::open_preview(&secrets, &preview, Utc::now()).map_err(|_| commy_net::invite::OLD_LINK.to_string())?;
        return Ok(typed.url());
    }
    let link = commy_net::invite::tracked_link(&invite);
    let body = stub;
    commy_net::invite::open_reply(&link, &body, Utc::now()).map_err(|_| commy_net::invite::OLD_LINK.to_string())?;
    Ok(link.url())
}

pub async fn send_revoke(app: &App, invite: &commy_core::TrackedInvite) -> Result<(), String> {
    let url = format!("{}{}", invite.origin, commy_net::invite::REVOKE_PATH);
    let unreachable = || format!("Could not reach {}", host_of(&invite.origin));
    let mut res = app.http.post(&url).json(&commy_net::invite::revoke_body(invite)).send().await.map_err(|_| unreachable())?;
    if res.status() == reqwest::StatusCode::FORBIDDEN {
        res = app.http.post(&url).json(&commy_net::invite::legacy_revoke_body(invite)).send().await.map_err(|_| unreachable())?;
    }
    if !res.status().is_success() && res.status() != reqwest::StatusCode::NOT_FOUND {
        return Err(error_message(res).await);
    }
    Ok(())
}

pub async fn revoke_all(app: &App, invites: Vec<commy_core::TrackedInvite>) {
    for invite in invites {
        if let Err(e) = send_revoke(app, &invite).await {
            tracing::warn!("invite of a deleted server not revoked: {e}");
        }
    }
}

#[tauri::command]
pub async fn revoke_invite(
    app: tauri::State<'_, App>,
    handle: AppHandle,
    server_id: String,
    origin: String,
    code: String,
) -> Result<(), String> {
    let id: commy_core::ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id).ok_or("no profile yet")?;
    let invite = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&id).ok_or("unknown server")?;
        commy_net::invite::revocable(state, me, &origin, &code)?
    };
    send_revoke(&app, &invite).await?;
    CREATED.lock_or_recover().retain(|_, (created, _)| parse(&created.url).is_none_or(|l| l.code != invite.code));
    crate::apply_and_broadcast(&app, &handle, id, commy_net::invite::revoke_event(id, invite)).await
}

#[derive(Serialize)]
pub struct AccountServerInfo {
    pub origin: String,
    pub host: String,
    pub is_default: bool,
}

#[tauri::command]
pub fn account_server_info() -> AccountServerInfo {
    let origin = crate::account::effective_server();
    AccountServerInfo { host: host_of(&origin), is_default: origin == DEFAULT_ACCOUNT_SERVER, origin }
}

#[tauri::command]
pub fn take_pending_invite_link() -> Option<String> {
    PENDING.lock_or_recover().take()
}

pub fn link_from_args() -> Option<String> {
    std::env::args().skip(1).find(|a| uses_scheme(a, LINK_SCHEME) && app_link(a).is_some())
}

const LINK_SCHEME: &str = crate::app_sign_in::APP_LINK_SCHEME;
const STABLE_LINK_SCHEME: &str = commy_net::invite::SCHEME;

fn uses_scheme(link: &str, scheme: &str) -> bool {
    link.strip_prefix(scheme).is_some_and(|rest| rest.starts_with("://"))
}

pub fn default_data_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("COMMY_DATA_DIR") {
        return Some(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        std::env::var("APPDATA").ok().map(|d| PathBuf::from(d).join(crate::toast::APP_ID))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join("Library/Application Support").join(crate::toast::APP_ID))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

pub fn hand_to_running_instance(data_dir: &Path, request: &str) -> bool {
    let Some(port) = std::fs::read_to_string(data_dir.join(PORT_FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
    else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(format!("{request}\n").as_bytes()).is_err() {
        return false;
    }
    let mut ack = String::new();
    BufReader::new(stream).read_line(&mut ack).is_ok() && ack.trim() == "ok"
}

pub fn step_aside() {
    STEPPING_ASIDE.store(true, Ordering::SeqCst);
}

fn answer(line: &str) -> Option<Handoff> {
    handoff(line).filter(|_| !STEPPING_ASIDE.load(Ordering::SeqCst))
}

#[derive(Debug, PartialEq)]
enum AppLink {
    Invite,
    EmailConfirmed,
    SignedIn,
}

fn app_link(link: &str) -> Option<AppLink> {
    if is_email_confirmed(link) {
        Some(AppLink::EmailConfirmed)
    } else if crate::app_sign_in::is_browser_return(link) {
        Some(AppLink::SignedIn)
    } else {
        looks_like_link(link).then_some(AppLink::Invite)
    }
}

fn deliver(handle: &AppHandle, link: String) {
    match app_link(&link) {
        Some(AppLink::Invite) => {
            *PENDING.lock_or_recover() = Some(link.clone());
            crate::tray::show_main_window(handle);
            let _ = handle.emit("invite-link", link);
        }
        Some(AppLink::EmailConfirmed) => {
            crate::tray::show_main_window(handle);
            let _ = handle.emit("email-confirmed", ());
        }
        Some(AppLink::SignedIn) => {
            crate::tray::show_main_window(handle);
            crate::app_sign_in::browser_came_back(&link);
        }
        None => {}
    }
}

const EMAIL_CONFIRMED_PATH: &str = "://email-confirmed";

fn is_email_confirmed(link: &str) -> bool {
    is_email_confirmed_for(link, LINK_SCHEME)
}

fn is_email_confirmed_for(link: &str, scheme: &str) -> bool {
    let rest = [STABLE_LINK_SCHEME, scheme]
        .iter()
        .find_map(|scheme| link.strip_prefix(scheme).and_then(|rest| rest.strip_prefix(EMAIL_CONFIRMED_PATH)));
    rest.is_some_and(|rest| rest.is_empty() || rest == "/" || rest.starts_with('?') || rest.starts_with("/?"))
}

pub fn on_run_event(handle: &AppHandle, event: &tauri::RunEvent) {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
    if let tauri::RunEvent::Opened { urls } = event {
        for url in urls {
            deliver(handle, url.to_string());
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
    let _ = (handle, event);
}

pub fn start(handle: &AppHandle, data_dir: &Path, launch_link: Option<String>) {
    if let Some(link) = launch_link.filter(|link| app_link(link) == Some(AppLink::Invite)) {
        *PENDING.lock_or_recover() = Some(link);
    }
    if cfg!(desktop) {
        listen_for_handoffs(handle, data_dir);
    }
}

const FIRST_ACCEPT_RETRY: Duration = Duration::from_millis(50);
const LONGEST_ACCEPT_RETRY: Duration = Duration::from_secs(5);

fn next_accept_retry(previous: Duration) -> Duration {
    (previous * 2).min(LONGEST_ACCEPT_RETRY)
}

fn listen_for_handoffs(handle: &AppHandle, data_dir: &Path) {
    let listener = match TcpListener::bind(("127.0.0.1", 0)) {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("invite link handoff unavailable: {e}");
            return;
        }
    };
    let Ok(addr) = listener.local_addr() else { return };
    let _ = std::fs::create_dir_all(data_dir);
    if let Err(e) = std::fs::write(data_dir.join(PORT_FILE), addr.port().to_string()) {
        tracing::warn!("could not record the invite link port: {e}");
        return;
    }
    let handle = handle.clone();
    std::thread::spawn(move || {
        let mut retry = FIRST_ACCEPT_RETRY;
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    retry = FIRST_ACCEPT_RETRY;
                    serve_handoff(&handle, stream);
                }
                Err(_) => {
                    std::thread::sleep(retry);
                    retry = next_accept_retry(retry);
                }
            }
        }
    });
}

fn serve_handoff(handle: &AppHandle, stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    let mut reader = BufReader::new(stream.take(HANDOFF_LIMIT));
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let request = answer(&line);
    let mut stream = reader.into_inner().into_inner();
    let _ = stream.write_all(if request.is_some() { b"ok\n" } else { b"no\n" });
    match request {
        Some(Handoff::Link(link)) => deliver(handle, link),
        Some(Handoff::Show) => crate::tray::show_main_window(handle),
        Some(Handoff::Quit) => handle.exit(0),
        Some(Handoff::Here) | None => {}
    }
}

#[cfg(windows)]
pub fn register_scheme() {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE,
        REG_SZ,
    };
    let Ok(exe) = std::env::current_exe() else { return };
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let write = |path: &str, values: &[(&str, &str)]| unsafe {
        let path = wide(path);
        let mut key: HKEY = std::ptr::null_mut();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        );
        if status != 0 {
            tracing::warn!("could not register the {LINK_SCHEME}:// link handler: {status}");
            return;
        }
        for (name, value) in values {
            let name = wide(name);
            let value = wide(value);
            RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32);
        }
        RegCloseKey(key);
    };
    let class = format!("Software\\Classes\\{LINK_SCHEME}");
    let label = format!("URL:{} invite", crate::instance::APP_NAME);
    write(&class, &[("", &label), ("URL Protocol", "")]);
    write(&format!("{class}\\shell\\open\\command"), &[("", &format!("\"{}\" \"%1\"", exe.display()))]);
}

#[cfg(any(target_os = "linux", test))]
fn linux_link_entry_name(app_id: &str) -> String {
    format!("{app_id}-links.desktop")
}

#[cfg(target_os = "linux")]
pub fn register_scheme() {
    if crate::flatpak::inside() {
        return;
    }
    let exe = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok());
    let (Some(exe), Some(dir)) = (exe, linux_applications_dir()) else { return };
    let entry = linux_link_entry(&exe.to_string_lossy(), crate::instance::APP_NAME, LINK_SCHEME);
    let entry_name = linux_link_entry_name(crate::instance::APP_ID);
    let path = dir.join(&entry_name);
    if std::fs::read_to_string(&path).is_ok_and(|current| current == entry) {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, entry)) {
        tracing::warn!("could not register the {LINK_SCHEME}:// link handler: {e}");
        return;
    }
    let handler = format!("x-scheme-handler/{LINK_SCHEME}");
    let _ = std::process::Command::new("xdg-mime").args(["default", entry_name.as_str(), handler.as_str()]).status();
    let _ = std::process::Command::new("update-desktop-database").arg(&dir).status();
}

#[cfg(target_os = "linux")]
fn linux_applications_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let data = data.or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))?;
    Some(data.join("applications"))
}

#[cfg(any(target_os = "linux", test))]
fn linux_link_entry(exe: &str, name: &str, scheme: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={} %u\nNoDisplay=true\nTerminal=false\nMimeType=x-scheme-handler/{scheme};\n",
        desktop_exec_path(exe)
    )
}

#[cfg(any(target_os = "linux", test))]
fn desktop_exec_path(exe: &str) -> String {
    let mut quoted = String::from("\"");
    for c in exe.chars() {
        match c {
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn register_scheme() {}

pub fn forget_created() {
    CREATED.lock_or_recover().clear();
    RESOLVED.lock_or_recover().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invites_from_the_official_server_are_trusted_from_any_home() {
        assert!(from_official_server(DEFAULT_ACCOUNT_SERVER));
        assert!(from_official_server(&format!("{DEFAULT_ACCOUNT_SERVER}/")));
        assert!(!from_official_server("https://chat.example.org"));
        assert!(!from_official_server("not an origin"));
    }

    #[test]
    fn a_resolved_link_counts_only_when_joined_from_that_link_and_ticket() {
        let server = commy_core::ServerId::new();
        let held = |link: &str| ResolvedLink {
            link: link.into(),
            ticket: "ticket-a".into(),
            server,
            origin: "https://invites.example".into(),
            community: None,
            sync_host: None,
            at: Instant::now(),
        };
        assert!(is_email_confirmed("commy://email-confirmed"));
        assert!(is_email_confirmed("commy://email-confirmed/"));
        assert!(is_email_confirmed("commy://email-confirmed?from=page"));
        assert!(!is_email_confirmed("commy://email-confirmed-elsewhere"));
        assert!(!is_email_confirmed("commy://i/commy.chat/AB23CD45"));
        assert_eq!(app_link("commy://email-confirmed"), Some(AppLink::EmailConfirmed));
        assert_eq!(app_link("commy://signed-in?handoff=h&code=c"), Some(AppLink::SignedIn));
        assert_eq!(app_link("commy://i/commy.chat/AB23CD45"), Some(AppLink::Invite));
        assert_eq!(app_link("commy-beta://i/staging.commy.chat/AB23CD45"), Some(AppLink::Invite), "the beta app hears its own invite links");
        assert_eq!(app_link("https://commy.chat/i/AB23CD45"), Some(AppLink::Invite), "a commy.chat invite link opened on the phone");
        assert_eq!(app_link("commy://elsewhere"), None);
        assert!(matches!(handoff(&launch_request(Some("commy://signed-in?handoff=h&code=c"), false)), Some(Handoff::Link(_))));
        hold_resolved(held("commy://i/one"));
        assert!(take_resolved("commy://i/one", "ticket-b").is_none(), "another ticket");
        assert!(take_resolved("commy://i/two", "ticket-a").is_none(), "another link");
        assert!(take_resolved("commy://i/one", "ticket-a").is_some());
        assert!(take_resolved("commy://i/one", "ticket-a").is_none(), "taken once");
    }

    #[test]
    fn the_linux_link_entry_runs_this_app_for_commy_links() {
        let entry = linux_link_entry("/home/me/Apps/Commy.AppImage", "Commy", "commy");
        assert!(entry.contains("Exec=\"/home/me/Apps/Commy.AppImage\" %u\n"));
        assert!(entry.contains("MimeType=x-scheme-handler/commy;\n"));
        assert_eq!(linux_link_entry_name("chat.commy.desktop"), "chat.commy.desktop-links.desktop");
        assert_eq!(desktop_exec_path("/opt/100% $odd"), "\"/opt/100%% \\\\$odd\"");
    }

    #[test]
    fn the_beta_app_registers_its_own_link_scheme_beside_the_stable_app() {
        let entry = linux_link_entry("/usr/bin/commy-beta", "Commy Beta", "commy-beta");
        assert!(entry.contains("Name=Commy Beta\n"));
        assert!(entry.contains("MimeType=x-scheme-handler/commy-beta;\n"));
        assert_ne!(linux_link_entry_name("chat.commy.desktop.beta"), linux_link_entry_name("chat.commy.desktop"));
        assert!(uses_scheme("commy-beta://i/staging.commy.chat/AB23CD45", "commy-beta"));
        assert!(!uses_scheme("commy://i/commy.chat/AB23CD45", "commy-beta"));
        assert!(!uses_scheme("commy-beta://i/staging.commy.chat/AB23CD45", "commy"));
        assert!(is_email_confirmed_for("commy-beta://email-confirmed", "commy-beta"));
        assert!(is_email_confirmed_for("commy://email-confirmed?from=page", "commy-beta"));
        assert!(!is_email_confirmed_for("commy-beta://email-confirmed", "commy"));
    }

    #[test]
    fn handoff_reaches_a_listener() {
        let dir = std::env::temp_dir().join(format!("commy-link-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let request = launch_request(Some("commy://i/commy.chat/AB23CD45"), false);
        assert!(!hand_to_running_instance(&dir, &request));

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        std::fs::write(dir.join(PORT_FILE), listener.local_addr().unwrap().port().to_string()).unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            let mut reader = BufReader::new(stream.take(HANDOFF_LIMIT));
            reader.read_line(&mut line).unwrap();
            reader.into_inner().into_inner().write_all(b"ok\n").unwrap();
            line
        });
        assert!(hand_to_running_instance(&dir, &request));
        assert_eq!(server.join().unwrap(), "commy-link-v1 commy://i/commy.chat/AB23CD45\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failing_handoff_listener_waits_longer_each_time_instead_of_spinning() {
        let mut retry = FIRST_ACCEPT_RETRY;
        let mut waits = vec![retry];
        for _ in 0..10 {
            retry = next_accept_retry(retry);
            waits.push(retry);
        }
        assert!(waits.windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!(waits[1], FIRST_ACCEPT_RETRY * 2);
        assert_eq!(*waits.last().unwrap(), LONGEST_ACCEPT_RETRY);
    }

    #[test]
    fn a_second_start_asks_the_running_app_to_show_itself_or_just_checks_it_is_there() {
        assert_eq!(handoff(&launch_request(None, false)), Some(Handoff::Show));
        assert_eq!(handoff(&launch_request(None, true)), Some(Handoff::Here));
        let link = "commy://i/commy.chat/AB23CD45";
        assert_eq!(handoff(&format!("{}\n", launch_request(Some(link), true))), Some(Handoff::Link(link.to_string())));
        assert_eq!(handoff("commy-link-v1 https://example.com"), None);
        assert_eq!(handoff("hello"), None);
    }

    #[test]
    fn commy_setup_can_ask_the_running_app_to_quit_before_it_updates_it() {
        assert_eq!(handoff("commy-quit-v1\n"), Some(Handoff::Quit));
    }

    #[test]
    fn a_copy_that_is_restarting_lets_its_replacement_take_over() {
        assert_eq!(answer(SHOW_REQUEST), Some(Handoff::Show));
        step_aside();
        assert_eq!(answer(SHOW_REQUEST), None);
        assert_eq!(answer(HERE_REQUEST), None);
        STEPPING_ASIDE.store(false, Ordering::SeqCst);
    }
}
