use crate::lock_or_recover::LockOrRecover;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use commy_net::server_address::public_server_origin;
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::account_folder;
use crate::invite_link::{normalize_origin, DEFAULT_ACCOUNT_SERVER};
use crate::state::App;

const SIGN_OUT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
const SESSION_RECHECK_FIRST: Duration = Duration::from_secs(5);
const SESSION_RECHECK_MOST: Duration = Duration::from_secs(30);
static SESSION_RECHECK: LazyLock<tokio::sync::Notify> = LazyLock::new(tokio::sync::Notify::new);
static RECHECKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const SESSION_WATCH_EVERY: Duration = Duration::from_secs(45);
const SESSION_WATCH_SOONEST: Duration = Duration::from_secs(10);
static SESSION_WATCH: LazyLock<tokio::sync::Notify> = LazyLock::new(tokio::sync::Notify::new);
static SESSION_URL: Mutex<Option<(String, String)>> = Mutex::new(None);
const DISCOVER_TRIES: u32 = 3;
const DISCOVER_RETRY_WAIT: Duration = Duration::from_secs(1);
pub const FILE: &str = "account.json";
pub const PENDING_SIGN_IN_FILE: &str = "sign-in-pending.json";
pub const MAX_ACCOUNTS: usize = 5;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountState {
    #[serde(default)]
    pub server: Option<String>,
    #[serde(default)]
    pub signed_in_server: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub user: Option<AccountUser>,
    #[serde(default)]
    pub device_linked: bool,
    #[serde(default)]
    pub features: Option<ServerFeatures>,
    #[serde(default)]
    pub others: Vec<SavedAccount>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedAccount {
    pub server: String,
    pub token: String,
    pub user: AccountUser,
    #[serde(default)]
    pub features: Option<ServerFeatures>,
}

impl SavedAccount {
    fn is(&self, server: &str, id: &str) -> bool {
        self.server == server && self.user.id == id
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerFeatures {
    #[serde(default)]
    pub gifs: bool,
    #[serde(default)]
    pub games: bool,
    #[serde(default)]
    pub emojis: bool,
    #[serde(default)]
    pub media: bool,
    #[serde(default)]
    pub vault: bool,
    #[serde(default)]
    pub stickers: bool,
    #[serde(default, alias = "folderLock")]
    pub folder_lock: bool,
    #[serde(default, alias = "linkBlocklist")]
    pub link_blocklist: bool,
    #[serde(default, alias = "adultsOnly")]
    pub adults_only: bool,
    #[serde(default, alias = "relayTickets")]
    pub relay_tickets: bool,
}

impl AccountState {
    pub fn credentials(&self, kind: &str) -> Option<(String, String)> {
        if !self.server_offers(kind) {
            return None;
        }
        Some((self.signed_in_server.clone()?, self.token.clone()?))
    }

    pub fn clear_session(&mut self) {
        self.token = None;
        self.user = None;
        self.signed_in_server = None;
        self.features = None;
    }

    fn current(&self) -> Option<SavedAccount> {
        Some(SavedAccount {
            server: self.signed_in_server.clone()?,
            token: self.token.clone()?,
            user: self.user.clone()?,
            features: self.features,
        })
    }

    fn keep_previous(&mut self, next_server: &str, next_id: &str) {
        let previous = self.current();
        self.others.retain(|o| !o.is(next_server, next_id));
        if let Some(previous) = previous.filter(|p| !p.is(next_server, next_id)) {
            self.others.retain(|o| !o.is(&previous.server, &previous.user.id));
            self.others.insert(0, previous);
        }
        self.others.truncate(MAX_ACCOUNTS - 1);
    }

    fn open_session(&mut self, server: &str, token: &str, user: AccountUser, features: Option<ServerFeatures>) {
        self.keep_previous(server, &user.id);
        if !is_bench_server(server) {
            self.server = (server != DEFAULT_ACCOUNT_SERVER).then(|| server.to_string());
        }
        self.signed_in_server = Some(server.to_string());
        self.token = Some(token.to_string());
        self.user = Some(user);
        self.features = features;
    }

    fn become_account(&mut self, saved: SavedAccount) {
        self.server = (saved.server != DEFAULT_ACCOUNT_SERVER).then(|| saved.server.clone());
        self.signed_in_server = Some(saved.server);
        self.token = Some(saved.token);
        self.user = Some(saved.user);
        self.features = saved.features;
        self.device_linked = false;
    }

    fn switch_to(&mut self, server: &str, id: &str) -> bool {
        let Some(at) = self.others.iter().position(|o| o.is(server, id) && switchable(&o.server)) else { return false };
        let saved = self.others.remove(at);
        self.keep_previous(server, id);
        self.become_account(saved);
        true
    }

    fn sign_out_current(&mut self) -> bool {
        self.clear_session();
        self.device_linked = false;
        let Some(at) = self.others.iter().position(|o| switchable(&o.server)) else { return false };
        let next = self.others.remove(at);
        self.become_account(next);
        true
    }

    pub fn server_offers(&self, kind: &str) -> bool {
        is_signed_in(self)
            && match (self.features, kind) {
                (Some(f), "media") => f.media,
                (None, "media") => false,
                (None, _) => true,
                (Some(f), "gifs") => f.gifs,
                (Some(f), "games") => f.games,
                (Some(f), "emojis") => f.emojis,
                (Some(f), "stickers") => f.stickers,
                (Some(f), "link_blocklist") => f.link_blocklist,
                (Some(f), "relay_ticket") => f.relay_tickets,
                (Some(_), "home_card" | "home_key" | "bot_listing") => true,
                _ => false,
            }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountUser {
    pub id: String,
    pub name: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

static CHOSEN_SERVER: Mutex<Option<String>> = Mutex::new(None);

static NEXT_SIGN_IN_SERVER: Mutex<Option<String>> = Mutex::new(None);

static ENV_SERVER: LazyLock<Option<String>> =
    LazyLock::new(|| std::env::var("COMMY_AUTH_URL").ok().and_then(|s| normalize_origin(&s)));

pub fn is_bench_server(server: &str) -> bool {
    ENV_SERVER.as_deref() == Some(server)
}

fn switchable(server: &str) -> bool {
    ENV_SERVER.as_deref().is_none_or(|env| env == server)
}

pub fn effective_server() -> String {
    if let Some(env) = ENV_SERVER.clone() {
        return env;
    }
    CHOSEN_SERVER.lock_or_recover().clone().unwrap_or_else(|| DEFAULT_ACCOUNT_SERVER.to_string())
}

pub fn sign_in_server() -> String {
    if ENV_SERVER.is_some() {
        return effective_server();
    }
    NEXT_SIGN_IN_SERVER.lock_or_recover().clone().unwrap_or_else(effective_server)
}

fn use_account_server(server: Option<String>) {
    *CHOSEN_SERVER.lock_or_recover() = server;
    *NEXT_SIGN_IN_SERVER.lock_or_recover() = None;
}

fn next_sign_in_server(picked: Option<String>, current: &str) -> Option<String> {
    let picked = picked.unwrap_or_else(|| DEFAULT_ACCOUNT_SERVER.to_string());
    (picked != current).then_some(picked)
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

pub fn load(dir: &Path) -> AccountState {
    let state: AccountState = commy_core::at_rest::read_to_string(&path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    use_account_server(state.server.clone());
    state
}

fn store(app: &App, state: &AccountState) {
    let Some(dir) = app.base_dir() else { return };
    if let Err(e) = crate::persist::write_secret_json(&path(dir), state) {
        tracing::warn!("could not save the account: {e}");
    }
}

pub fn is_signed_in(state: &AccountState) -> bool {
    state.token.is_some() && state.user.is_some() && state.signed_in_server.as_deref() == Some(effective_server().as_str())
}

fn signed_in_folder(app: &App) -> Option<(PathBuf, String, String)> {
    let state = app.account.lock_or_recover();
    if !is_signed_in(&state) {
        return None;
    }
    Some((app.base_dir()?.clone(), state.signed_in_server.clone()?, state.user.as_ref()?.id.clone()))
}

pub fn ready_folder(app: &App) -> Option<PathBuf> {
    let (base, server, account) = signed_in_folder(app)?;
    let account_folder::Opening::Ready(dir) = account_folder::choose(&base, &server, &account) else { return None };
    match quick_unlock(app, &dir) {
        Unlock::Key(key) => {
            use_folder_key(&dir, &key);
            Some(dir)
        }
        Unlock::DeviceKeyOnly => Some(dir),
        Unlock::AskServer => None,
    }
}

#[derive(Debug, PartialEq)]
enum Unlock {
    Key([u8; 32]),
    DeviceKeyOnly,
    AskServer,
}

fn quick_unlock(app: &App, dir: &Path) -> Unlock {
    let server_locks = app.account.lock_or_recover().features.is_some_and(|f| f.folder_lock);
    unlock_step(account_folder::cached_key(dir), account_folder::is_locked(dir), server_locks)
}

fn unlock_step(cached: Option<[u8; 32]>, locked: bool, server_locks: bool) -> Unlock {
    match cached {
        Some(key) => Unlock::Key(key),
        None if locked || server_locks => Unlock::AskServer,
        None => Unlock::DeviceKeyOnly,
    }
}

fn use_folder_key(dir: &Path, key: &[u8; 32]) {
    commy_core::at_rest::install_folder(dir, *key);
    if let Err(e) = account_folder::finish_resealing(dir, key) {
        tracing::warn!("could not finish moving this account's files to its key: {e}");
    }
}

#[derive(Deserialize)]
struct FolderKeyResponse {
    key: String,
}

pub(crate) async fn server_folder_key(app: &App, server: &str, token: &str, lock_id: &str) -> Result<String, String> {
    let host = host_of(server);
    let res = app
        .http
        .post(format!("{server}/api/auth/commy/folder-key"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "lockId": lock_id }))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| format!("Could not reach {host} to unlock this account on this computer."))?;
    match res.status().as_u16() {
        200 => {}
        401 => return Err(format!("Sign in to {host} again to unlock this account.")),
        _ => return Err(format!("{host} could not unlock this account right now.")),
    }
    let body: FolderKeyResponse = res.json().await.map_err(|_| format!("{host} sent an unexpected reply"))?;
    Ok(body.key)
}

async fn unlock_folder(app: &App, dir: &Path, server: &str, token: &str) -> Result<Option<[u8; 32]>, String> {
    match quick_unlock(app, dir) {
        Unlock::Key(key) => return Ok(Some(key)),
        Unlock::DeviceKeyOnly => return Ok(None),
        Unlock::AskServer => {}
    }
    std::fs::create_dir_all(dir).map_err(|_| "Could not create this account's folder".to_string())?;
    let key = match account_folder::read_lock(dir) {
        Some(lock) => {
            let server_key = server_folder_key(app, server, token, &lock.lock_id).await?;
            account_folder::unwrap(&server_key, &lock)
                .ok_or("Your account server's key does not open this account's data on this computer.")?
        }
        None if account_folder::is_locked(dir) => {
            return Err("This account's lock on this computer cannot be read.".into());
        }
        None => {
            let lock_id = account_folder::new_lock_id();
            let server_key = server_folder_key(app, server, token, &lock_id).await?;
            let key = commy_net::CommyNode::generate_secret();
            let lock = account_folder::wrap(&server_key, &lock_id, &key).ok_or("Your account server sent an unusable key.")?;
            account_folder::lock(dir, &lock, &key).map_err(|e| format!("Could not lock this account's data: {e}"))?;
            key
        }
    };
    account_folder::remember_key(dir, &key);
    Ok(Some(key))
}

static MAY_CLAIM: Mutex<Option<String>> = Mutex::new(None);

fn may_claim(unclaimed_node: Option<&str>, linked_devices: &[String]) -> bool {
    unclaimed_node.is_some_and(|node| linked_devices.iter().any(|device| device.eq_ignore_ascii_case(node)))
}

fn claim_allowed(account: &str) -> bool {
    MAY_CLAIM.lock_or_recover().as_deref() == Some(account)
}

fn unclaimed_profile(app: &App) -> Option<account_folder::UnclaimedProfile> {
    if app.data_dir().is_some() {
        return None;
    }
    let (base, server, account) = signed_in_folder(app)?;
    if !claim_allowed(&account) {
        return None;
    }
    match account_folder::choose(&base, &server, &account) {
        account_folder::Opening::AskAboutUnclaimed => account_folder::unclaimed(&base),
        account_folder::Opening::Ready(_) => None,
    }
}

fn restart_signed_in_as_someone_else(handle: &AppHandle) -> ! {
    if let Some(base) = handle.state::<App>().base_dir() {
        account_folder::show_window_on_next_start(base);
    }
    crate::relaunch::restart(handle)
}

async fn open_someone_else(handle: &AppHandle) {
    if crate::account_session::switches_in_place() {
        crate::account_session::close(handle).await;
    } else {
        restart_signed_in_as_someone_else(handle)
    }
}

fn signed_out_in_place(switched: bool, folder_open: bool, can_relaunch: bool) -> bool {
    folder_open && !switched && !can_relaunch
}

async fn leave_account(app: &App, handle: &AppHandle, switched: bool) {
    let folder_open = app.data_dir().is_some();
    if signed_out_in_place(switched, folder_open, !crate::account_session::switches_in_place()) {
        return;
    }
    if switched || folder_open {
        open_someone_else(handle).await;
    }
}

pub fn require_account(app: &App) -> Result<(), String> {
    if is_signed_in(&app.account.lock_or_recover()) {
        Ok(())
    } else {
        Err(format!("Sign in to your Commy account on {} first", host_of(&effective_server())))
    }
}

pub fn host_of(origin: &str) -> String {
    origin.split("://").nth(1).unwrap_or(origin).to_string()
}

pub fn link_message_ok(message: &str, server: &str, node_id: &str, challenge: &str) -> bool {
    message == format!("commy-device-link:v1\n{server}\n{node_id}\n{challenge}")
}

pub fn sign_with_node_key(secret: &[u8; 32], message: &[u8]) -> (String, String) {
    let key = SigningKey::from_bytes(secret);
    let signature = data_encoding::HEXLOWER.encode(&key.sign(message).to_bytes());
    (node_id_of(&key), signature)
}

fn node_id_of(key: &SigningKey) -> String {
    data_encoding::HEXLOWER.encode(key.verifying_key().as_bytes())
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Discovery {
    issuer: String,
    #[serde(rename = "deviceAuthorization")]
    device: DeviceEndpoints,
    pub(crate) endpoints: Endpoints,
    #[serde(default)]
    features: Option<ServerFeatures>,
    #[serde(default)]
    pub(crate) providers: Providers,
    #[serde(default, rename = "turnstileSiteKey")]
    pub(crate) turnstile_site_key: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Providers {
    #[serde(default, rename = "emailPassword")]
    pub(crate) email_password: bool,
    #[serde(default, rename = "appleApp")]
    pub(crate) apple_app: bool,
    #[serde(default)]
    pub(crate) google: bool,
    #[serde(default)]
    pub(crate) twitch: bool,
    #[serde(default)]
    pub(crate) passkey: bool,
    #[serde(default, rename = "passwordReset")]
    pub(crate) password_reset: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct DeviceEndpoints {
    #[serde(rename = "clientId")]
    client_id: String,
    #[serde(rename = "deviceCodeEndpoint")]
    device_code: String,
    #[serde(rename = "tokenEndpoint")]
    token: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Endpoints {
    session: String,
    #[serde(rename = "signOut")]
    sign_out: String,
    #[serde(rename = "linkChallenge")]
    link_challenge: String,
    #[serde(rename = "registerDevice")]
    register_device: String,
    #[serde(default)]
    sync: Option<String>,
    #[serde(default)]
    pub(crate) crew: Option<String>,
    #[serde(default, rename = "botList")]
    pub(crate) bot_list: Option<String>,
    #[serde(default, rename = "botInstall")]
    pub(crate) bot_install: Option<String>,
    #[serde(default, rename = "botReport")]
    pub(crate) bot_report: Option<String>,
    #[serde(default, rename = "accountDeleteStart")]
    account_delete_start: Option<String>,
    #[serde(default, rename = "accountDeleteFinish")]
    account_delete_finish: Option<String>,
    #[serde(default, rename = "signInEmail")]
    pub(crate) sign_in_email: Option<String>,
    #[serde(default, rename = "signInSocial")]
    pub(crate) sign_in_social: Option<String>,
    #[serde(default, rename = "twoFactorVerify")]
    pub(crate) two_factor_verify: Option<String>,
    #[serde(default, rename = "twoFactorBackupCode")]
    pub(crate) two_factor_backup_code: Option<String>,
    #[serde(default)]
    pub(crate) captcha: Option<String>,
    #[serde(default, rename = "accessCode")]
    pub(crate) access_code: Option<String>,
    #[serde(default, rename = "appSignInStart")]
    pub(crate) app_sign_in_start: Option<String>,
    #[serde(default, rename = "appSignInFinish")]
    pub(crate) app_sign_in_finish: Option<String>,
    #[serde(default, rename = "passkeyOptions")]
    pub(crate) passkey_options: Option<String>,
    #[serde(default, rename = "passkeyVerify")]
    pub(crate) passkey_verify: Option<String>,
}

impl Endpoints {
    fn optional(&self) -> [&Option<String>; 16] {
        [
            &self.crew,
            &self.bot_list,
            &self.bot_install,
            &self.bot_report,
            &self.account_delete_start,
            &self.account_delete_finish,
            &self.sign_in_email,
            &self.sign_in_social,
            &self.two_factor_verify,
            &self.two_factor_backup_code,
            &self.captcha,
            &self.access_code,
            &self.app_sign_in_start,
            &self.app_sign_in_finish,
            &self.passkey_options,
            &self.passkey_verify,
        ]
    }
}

impl Discovery {
    pub(crate) fn sync_url(&self, server: &str) -> Option<String> {
        commy_sync::endpoint::accepted_url(server, self.endpoints.sync.as_deref())
    }

    pub(crate) fn keeps_server_lists(&self) -> bool {
        self.features.is_none_or(|f| f.vault)
    }

    fn same_origin(&self, server: &str) -> bool {
        let ok = |url: &str| url == server || url.starts_with(&format!("{server}/"));
        ok(&self.issuer)
            && [
                &self.device.device_code,
                &self.device.token,
                &self.endpoints.session,
                &self.endpoints.sign_out,
                &self.endpoints.link_challenge,
                &self.endpoints.register_device,
            ]
            .iter()
            .all(|u| ok(u))
            && self.endpoints.optional().into_iter().flatten().all(|u| ok(u))
    }
}

fn use_sync_service(handle: &AppHandle, server: &str, doc: &Discovery) {
    if crate::sync_link::set_url(server, doc.endpoints.sync.as_deref()) {
        crate::account_log::ensure(handle);
        crate::key_handoff::ensure(handle);
        crate::community_sync::refresh_soon(handle);
    }
}

fn worth_asking_again(status: Option<reqwest::StatusCode>) -> bool {
    match status {
        None => true,
        Some(status) => {
            status.is_server_error()
                || status == reqwest::StatusCode::TOO_MANY_REQUESTS
                || status == reqwest::StatusCode::REQUEST_TIMEOUT
        }
    }
}

fn discovery_refusal(host: &str, status: reqwest::StatusCode) -> String {
    if worth_asking_again(Some(status)) {
        format!("{host} is not answering right now. Try again in a minute.")
    } else {
        format!("{host} is not a Commy account server")
    }
}

async fn fetch_discovery(http: &reqwest::Client, server: &str) -> reqwest::Result<reqwest::Response> {
    let mut tries = 1;
    loop {
        let sent = http.get(format!("{server}/.well-known/commy-auth.json")).send().await;
        let status = sent.as_ref().ok().map(|res| res.status());
        if tries >= DISCOVER_TRIES || !worth_asking_again(status) {
            return sent;
        }
        tracing::warn!("{server} did not describe its sign-in ({status:?}); asking again");
        tokio::time::sleep(DISCOVER_RETRY_WAIT * tries).await;
        tries += 1;
    }
}

pub(crate) async fn discover(http: &reqwest::Client, server: &str) -> Result<Discovery, String> {
    let host = host_of(server);
    let res = fetch_discovery(http, server)
        .await
        .map_err(|_| format!("Could not reach {host}. Check your connection or the account server in Settings."))?;
    if !res.status().is_success() {
        tracing::warn!("{server} answered {} for its sign-in description", res.status());
        return Err(discovery_refusal(&host, res.status()));
    }
    let doc: Discovery = res.json().await.map_err(|_| format!("{host} sent an invalid sign-in description"))?;
    if !doc.same_origin(server) {
        return Err(format!("{host} points sign-in at a different address; refusing for safety"));
    }
    let adults_only = doc.features.is_some_and(|f| f.adults_only);
    crate::server_guard::load_blocklist_before_sign_in(server).await;
    if let Some(refusal) = crate::server_guard::sign_in_refusal(server, adults_only) {
        return Err(refusal);
    }
    Ok(doc)
}

#[derive(Deserialize)]
struct SearchResponse<T> {
    results: Vec<T>,
}

pub async fn server_search<T: serde::de::DeserializeOwned>(app: &App, kind: &str, query: &str) -> Result<Option<Vec<T>>, String> {
    let found: Option<SearchResponse<T>> = server_search_with(app, kind, &[("q", query)]).await?;
    Ok(found.map(|body| body.results))
}

pub async fn server_search_with<T: serde::de::DeserializeOwned>(
    app: &App,
    kind: &str,
    query: &[(&str, &str)],
) -> Result<Option<T>, String> {
    let credentials = app.account.lock_or_recover().credentials(kind);
    let Some((server, token)) = credentials else { return Ok(None) };
    let host = host_of(&server);
    let res = app
        .http
        .get(format!("{server}/api/auth/commy/{kind}/search"))
        .query(query)
        .bearer_auth(token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| format!("Could not reach {host}"))?;
    match res.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        401 => return Err(format!("Sign in to {host} again to search")),
        429 => return Err("Too many searches, try again in a minute".into()),
        503 => return Err("Search is busy right now, try again in a minute".into()),
        _ => return Err(format!("{host} could not search right now")),
    }
    let body: T = res.json().await.map_err(|_| format!("{host} sent an unexpected reply"))?;
    Ok(Some(body))
}

const MAX_MEDIA_BYTES: usize = 15 * 1024 * 1024;

fn media_response(status: u16, content_type: &str, body: Vec<u8>) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Cache-Control", "private, max-age=86400")
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .unwrap_or_default()
}

pub fn media_target(request_uri: &str) -> Option<String> {
    let uri = reqwest::Url::parse(request_uri).ok()?;
    let target = uri.query_pairs().find(|(k, _)| k == "u")?.1.into_owned();
    target.starts_with("https://").then_some(target)
}

pub async fn media_image(app: &App, request_uri: &str) -> tauri::http::Response<Vec<u8>> {
    let Some(target) = media_target(request_uri) else {
        return media_response(400, "text/plain", Vec::new());
    };
    match fetch_media(app, &target).await {
        Ok((content_type, body)) => media_response(200, &content_type, body),
        Err(status) => media_response(status, "text/plain", Vec::new()),
    }
}

pub async fn fetch_media(app: &App, target: &str) -> Result<(String, Vec<u8>), u16> {
    let credentials = app.account.lock_or_recover().credentials("media");
    let Some((server, token)) = credentials else { return Err(404) };
    let res = app
        .http
        .get(format!("{server}/api/auth/commy/media"))
        .query(&[("u", target)])
        .bearer_auth(token)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| 502u16)?;
    if !res.status().is_success() {
        return Err(res.status().as_u16());
    }
    let content_type = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    if !content_type.starts_with("image/") || res.content_length().unwrap_or(0) as usize > MAX_MEDIA_BYTES {
        return Err(502);
    }
    match res.bytes().await {
        Ok(body) if body.len() <= MAX_MEDIA_BYTES => Ok((content_type, body.to_vec())),
        _ => Err(502),
    }
}

#[derive(Serialize)]
pub struct AccountView {
    signed_in: bool,
    user: Option<AccountUser>,
    server: String,
    server_host: String,
    is_default_server: bool,
    default_server_host: String,
    server_from_env: bool,
    device_linked: bool,
    pending_code: Option<String>,
    pending_url: Option<String>,
    server_gifs: bool,
    server_games: bool,
    server_emojis: bool,
    server_stickers: bool,
    server_media: bool,
    unclaimed_profile: Option<account_folder::UnclaimedProfile>,
    needs_account_folder: bool,
    others: Vec<OtherAccount>,
    max_accounts: usize,
    listed_homes: Vec<commy_view::listed::ListedView>,
    server_listed: bool,
    server_verified: bool,
    server_impostor: bool,
    sign_in_server: SignInServerView,
}

#[derive(Serialize)]
struct SignInServerView {
    server: String,
    server_host: String,
    is_default_server: bool,
    server_listed: bool,
    server_verified: bool,
    server_impostor: bool,
}

#[derive(Serialize)]
struct OtherAccount {
    id: String,
    name: String,
    email: String,
    server: String,
    server_host: String,
}

fn view(app: &App) -> AccountView {
    let unclaimed_profile = unclaimed_profile(app);
    let (pending_code, pending_url) = match app.sign_in.lock_or_recover().as_ref() {
        Some(p) => (Some(p.user_code.clone()), Some(p.url.clone())),
        None => (None, None),
    };
    let state = app.account.lock_or_recover();
    let server = effective_server();
    let signed_in = is_signed_in(&state);
    AccountView {
        signed_in,
        user: if signed_in { state.user.clone() } else { None },
        server_host: host_of(&server),
        is_default_server: server == DEFAULT_ACCOUNT_SERVER,
        default_server_host: host_of(DEFAULT_ACCOUNT_SERVER),
        server_from_env: ENV_SERVER.is_some(),
        server,
        device_linked: state.device_linked,
        pending_code,
        pending_url,
        server_gifs: state.server_offers("gifs"),
        server_games: state.server_offers("games"),
        server_emojis: state.server_offers("emojis"),
        server_stickers: state.server_offers("stickers"),
        server_media: state.server_offers("media"),
        unclaimed_profile,
        needs_account_folder: signed_in && app.data_dir().is_none(),
        others: state
            .others
            .iter()
            .filter(|o| signed_in && switchable(&o.server))
            .map(|o| OtherAccount {
                id: o.user.id.clone(),
                name: o.user.name.clone(),
                email: o.user.email.clone(),
                server_host: host_of(&o.server),
                server: o.server.clone(),
            })
            .collect(),
        max_accounts: MAX_ACCOUNTS,
        listed_homes: crate::server_guard::listed_homes(),
        server_listed: crate::server_guard::is_listed_home(&effective_server()),
        server_verified: crate::official_check::is_verified(&effective_server()),
        server_impostor: crate::official_check::is_impostor(&effective_server()),
        sign_in_server: sign_in_choice(),
    }
}

fn sign_in_choice() -> SignInServerView {
    let server = sign_in_server();
    SignInServerView {
        server_host: host_of(&server),
        is_default_server: server == DEFAULT_ACCOUNT_SERVER,
        server_listed: crate::server_guard::is_listed_home(&server),
        server_verified: crate::official_check::is_verified(&server),
        server_impostor: crate::official_check::is_impostor(&server),
        server,
    }
}

#[tauri::command]
pub async fn verify_account_server(handle: AppHandle) -> AccountView {
    let current = effective_server();
    crate::official_check::check(&handle, &current).await;
    let next = sign_in_server();
    if next != current {
        crate::official_check::check(&handle, &next).await;
    }
    view(&handle.state::<App>())
}

#[tauri::command]
pub fn account_status(app: tauri::State<'_, App>) -> AccountView {
    view(&app)
}

#[tauri::command]
pub fn set_account_server(app: tauri::State<'_, App>, server: Option<String>) -> Result<AccountView, String> {
    let server = match server.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => Some(public_server_origin(&s).map_err(|e| e.message_key().to_string())?),
    }
    .filter(|s| s != DEFAULT_ACCOUNT_SERVER);
    if is_signed_in(&app.account.lock_or_recover()) {
        *NEXT_SIGN_IN_SERVER.lock_or_recover() = next_sign_in_server(server, &effective_server());
        return Ok(view(&app));
    }
    {
        let mut state = app.account.lock_or_recover();
        state.server = server.clone();
        store(&app, &state);
    }
    use_account_server(server);
    Ok(view(&app))
}

pub struct PendingSignIn {
    pub user_code: String,
    url: String,
    cancel: tokio::sync::watch::Sender<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedSignIn {
    server: String,
    device_code: String,
    user_code: String,
    verification_url: String,
    interval: u64,
    expires_at: i64,
}

impl SavedSignIn {
    fn remaining_secs(&self, now: i64) -> Option<u64> {
        let left = self.expires_at - now;
        (left > 0).then_some(left as u64)
    }
}

fn save_pending_sign_in(app: &App, saved: &SavedSignIn) {
    let Some(dir) = app.base_dir() else { return };
    if let Err(e) = crate::persist::write_secret_json(&dir.join(PENDING_SIGN_IN_FILE), saved) {
        tracing::warn!("could not remember the sign-in in progress: {e}");
    }
}

fn forget_pending_sign_in(app: &App) {
    if let Some(dir) = app.base_dir() {
        let _ = std::fs::remove_file(dir.join(PENDING_SIGN_IN_FILE));
    }
}

fn watch_sign_in(app: &App, user_code: &str, url: &str) -> tokio::sync::watch::Receiver<bool> {
    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let pending = PendingSignIn { user_code: user_code.to_string(), url: url.to_string(), cancel: cancel_tx };
    if let Some(old) = app.sign_in.lock_or_recover().replace(pending) {
        let _ = old.cancel.send(true);
    }
    cancel_rx
}

pub async fn resume_sign_in(handle: AppHandle) {
    let app = handle.state::<App>();
    let Some(dir) = app.base_dir().cloned() else { return };
    let Some(saved) = crate::persist::read_json::<SavedSignIn>(&dir.join(PENDING_SIGN_IN_FILE)) else { return };
    let left = saved.remaining_secs(chrono::Utc::now().timestamp());
    if is_signed_in(&app.account.lock_or_recover()) || saved.server != effective_server() || left.is_none() {
        forget_pending_sign_in(&app);
        return;
    }
    let Ok(doc) = discover(&app.http, &saved.server).await else { return };
    let cancel = watch_sign_in(&app, &saved.user_code, &saved.verification_url);
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
    let code = DeviceCodeResponse {
        device_code: saved.device_code,
        user_code: saved.user_code,
        verification_uri: saved.verification_url,
        verification_uri_complete: None,
        expires_in: left.unwrap_or_default(),
        interval: saved.interval,
    };
    poll_for_token(handle.clone(), saved.server, doc, code, cancel).await;
}

#[derive(Serialize)]
pub struct SignInStart {
    user_code: String,
    verification_url: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default = "default_expiry")]
    expires_in: u64,
    #[serde(default = "default_interval")]
    interval: u64,
}

fn default_expiry() -> u64 {
    600
}
fn default_interval() -> u64 {
    5
}

#[tauri::command]
pub async fn account_begin_sign_in(app: tauri::State<'_, App>, handle: AppHandle) -> Result<SignInStart, String> {
    room_for_another_account(&app)?;
    let server = sign_in_server();
    let doc = discover(&app.http, &server).await?;
    let res = app
        .http
        .post(&doc.device.device_code)
        .json(&serde_json::json!({ "client_id": doc.device.client_id }))
        .send()
        .await
        .map_err(|_| format!("Could not reach {}", host_of(&server)))?;
    if !res.status().is_success() {
        return Err("The account server would not start a sign-in. Try again in a minute.".into());
    }
    let code: DeviceCodeResponse = res.json().await.map_err(|_| "Unexpected reply from the account server".to_string())?;
    let verification_url = code.verification_uri_complete.clone().unwrap_or_else(|| code.verification_uri.clone());
    if !(verification_url.starts_with(&format!("{server}/"))) {
        return Err("The account server sent an unexpected approval address".into());
    }
    let cancel_rx = watch_sign_in(&app, &code.user_code, &verification_url);
    save_pending_sign_in(
        &app,
        &SavedSignIn {
            server: server.clone(),
            device_code: code.device_code.clone(),
            user_code: code.user_code.clone(),
            verification_url: verification_url.clone(),
            interval: code.interval,
            expires_at: chrono::Utc::now().timestamp() + code.expires_in.min(1800) as i64,
        },
    );
    let _ = crate::browser::open(&handle, &verification_url);
    let start = SignInStart { user_code: code.user_code.clone(), verification_url, expires_in: code.expires_in };
    tauri::async_runtime::spawn(poll_for_token(handle.clone(), server, doc, code, cancel_rx));
    Ok(start)
}

#[tauri::command]
pub fn account_cancel_sign_in(app: tauri::State<'_, App>) {
    crate::app_sign_in::forget();
    if let Some(pending) = app.sign_in.lock_or_recover().take() {
        let _ = pending.cancel.send(true);
    }
    forget_pending_sign_in(&app);
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
}

async fn poll_for_token(
    handle: AppHandle,
    server: String,
    doc: Discovery,
    code: DeviceCodeResponse,
    mut cancel: tokio::sync::watch::Receiver<bool>,
) {
    let app = handle.state::<App>();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(code.expires_in.min(1800));
    let mut interval = code.interval.clamp(1, 30);
    let fail = |message: &str| {
        let _ = handle.emit("sign-in-failed", message);
    };
    let token = loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
            _ = cancel.changed() => return,
        }
        if tokio::time::Instant::now() > deadline {
            fail("The sign-in code expired. Start again.");
            break None;
        }
        let res = app
            .http
            .post(&doc.device.token)
            .json(&serde_json::json!({
                "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
                "device_code": code.device_code,
                "client_id": doc.device.client_id,
            }))
            .send()
            .await;
        let Ok(res) = res else { continue };
        let body: TokenResponse = match res.json().await {
            Ok(b) => b,
            Err(_) => continue,
        };
        if let Some(token) = body.access_token {
            break Some(token);
        }
        match body.error.as_deref() {
            Some("authorization_pending") | None => {}
            Some("slow_down") => interval = (interval + 5).min(30),
            Some("access_denied") => {
                fail("Sign-in was declined in the browser.");
                break None;
            }
            Some("expired_token") => {
                fail("The sign-in code expired. Start again.");
                break None;
            }
            Some(_) => {
                fail("The account server refused the sign-in.");
                break None;
            }
        }
    };
    app.sign_in.lock_or_recover().take();
    forget_pending_sign_in(&app);
    let Some(token) = token else { return };
    if let Err(e) = complete_sign_in(&handle, &server, &doc, &token).await {
        fail(&e);
    }
}

pub(crate) async fn complete_sign_in(handle: &AppHandle, server: &str, doc: &Discovery, token: &str) -> Result<(), String> {
    finish_sign_in(handle, server, doc, token).await?;
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
    crate::entry_list::schedule(handle);
    Ok(())
}

pub(crate) fn room_for_another_account(app: &App) -> Result<(), String> {
    let state = app.account.lock_or_recover();
    if is_signed_in(&state) && state.others.len() + 1 >= MAX_ACCOUNTS {
        return Err(format!("This computer keeps up to {MAX_ACCOUNTS} accounts. Sign out of one first."));
    }
    Ok(())
}

#[derive(Deserialize)]
struct SessionResponse {
    user: SessionUser,
}

#[derive(Deserialize)]
struct SessionUser {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    email: String,
    #[serde(default, rename = "createdAt")]
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct ChallengeResponse {
    challenge: String,
    message: String,
}

async fn finish_sign_in(handle: &AppHandle, server: &str, doc: &Discovery, token: &str) -> Result<(), String> {
    let app = handle.state::<App>();
    let res = app
        .http
        .get(&doc.endpoints.session)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not load your account".to_string())?;
    let session: SessionResponse = res.json().await.map_err(|_| "The account server did not accept the sign-in".to_string())?;
    let user = AccountUser {
        id: session.user.id,
        name: crate::safety::truncate(&session.user.name, 64),
        email: crate::safety::truncate(&session.user.email, 120),
        created_at: session.user.created_at.map(|at| crate::safety::truncate(&at, 40)),
    };
    let base = app.base_dir().cloned().ok_or("This install has no data folder")?;
    let next = after_sign_in(account_folder::choose(&base, server, &user.id), app.data_dir().map(|d| d.as_path()));
    let next = if next == AfterSignIn::Restart && crate::account_session::switches_in_place() {
        crate::account_session::close(handle).await;
        AfterSignIn::OpenFolder
    } else {
        next
    };
    app.igdb.lock().await.resolved.clear();
    let device_linked = match (&next, app.data_dir()) {
        (AfterSignIn::KeepOpen, Some(dir)) => link_device(&app, dir, server, doc, token).await.map_err(|e| {
            tracing::warn!("device link failed: {e}");
            e
        }),
        _ => Ok(()),
    };
    {
        let mut state = app.account.lock_or_recover();
        state.open_session(server, token, user, doc.features);
        state.device_linked = device_linked.is_ok() && next == AfterSignIn::KeepOpen;
        store(&app, &state);
        use_account_server(state.server.clone());
    }
    use_sync_service(handle, server, doc);
    let renewing = handle.clone();
    tauri::async_runtime::spawn(async move { crate::server_guard::renew_home_card(&renewing).await });
    match (&next, app.data_dir()) {
        (AfterSignIn::Restart, _) => restart_signed_in_as_someone_else(handle),
        (AfterSignIn::KeepOpen, Some(dir)) if account_folder::is_locked(dir) => {
            if let Err(e) = unlock_folder(&app, dir, server, token).await {
                tracing::warn!("could not keep this account unlocked for the next start: {e}");
            }
        }
        _ => {}
    }
    device_linked.map(|_| ())
}

#[derive(Debug, PartialEq)]
enum AfterSignIn {
    KeepOpen,
    OpenFolder,
    Restart,
}

fn after_sign_in(opening: account_folder::Opening, open: Option<&Path>) -> AfterSignIn {
    match (opening, open) {
        (account_folder::Opening::Ready(dir), Some(open)) if dir == open => AfterSignIn::KeepOpen,
        (_, None) => AfterSignIn::OpenFolder,
        _ => AfterSignIn::Restart,
    }
}

fn device_kind() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else {
        "desktop"
    }
}

async fn link_device(app: &App, dir: &Path, server: &str, doc: &Discovery, token: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|_| "Could not create this account's folder".to_string())?;
    let secret = crate::persist::load_or_create_node_key(dir).ok_or("This install has no node key yet")?;
    let node_id = node_id_of(&SigningKey::from_bytes(&secret));
    let res = app
        .http
        .post(&doc.endpoints.link_challenge)
        .bearer_auth(token)
        .json(&serde_json::json!({ "nodeId": node_id }))
        .send()
        .await
        .map_err(|_| "Could not link this device".to_string())?;
    let challenge: ChallengeResponse = res.json().await.map_err(|_| "Could not link this device".to_string())?;
    if !link_message_ok(&challenge.message, server, &node_id, &challenge.challenge) {
        return Err("The account server asked to sign an unexpected message".into());
    }
    let (_, signature) = sign_with_node_key(&secret, challenge.message.as_bytes());
    let res = app
        .http
        .post(&doc.endpoints.register_device)
        .bearer_auth(token)
        .json(&serde_json::json!({ "nodeId": node_id, "kind": device_kind(), "challenge": challenge.challenge, "signature": signature }))
        .send()
        .await
        .map_err(|_| "Could not link this device".to_string())?;
    if res.status().is_success() {
        Ok(())
    } else {
        Err("The account server could not verify this device".into())
    }
}

pub async fn ensure_linked(app: &App) -> bool {
    let (token, server, linked) = {
        let state = app.account.lock_or_recover();
        (state.token.clone(), state.signed_in_server.clone(), state.device_linked)
    };
    if linked {
        return true;
    }
    let (Some(token), Some(server), Some(dir)) = (token, server, app.data_dir().cloned()) else { return false };
    let Ok(doc) = discover(&app.http, &server).await else { return false };
    if let Err(e) = link_device(app, &dir, &server, &doc, &token).await {
        tracing::warn!("could not link this device to the account yet: {e}");
        return false;
    }
    let mut state = app.account.lock_or_recover();
    if state.signed_in_server.as_deref() != Some(server.as_str()) || state.token.as_deref() != Some(token.as_str()) {
        return false;
    }
    state.device_linked = true;
    store(app, &state);
    true
}

pub async fn link_this_device(handle: AppHandle) {
    let app = handle.state::<App>();
    let already_linked = app.account.lock_or_recover().device_linked;
    if !already_linked && ensure_linked(&app).await {
        let _ = handle.emit("account-changed", ());
    }
}

#[tauri::command]
pub async fn account_sign_out(app: tauri::State<'_, App>, handle: AppHandle) -> Result<AccountView, String> {
    let (token, server) = {
        let state = app.account.lock_or_recover();
        (state.token.clone(), state.signed_in_server.clone())
    };
    if let (Some(token), Some(server)) = (token, server) {
        if let Ok(doc) = discover(&app.http, &server).await {
            let _ = app.http.post(&doc.endpoints.sign_out).bearer_auth(token).send().await;
        }
    }
    let switched = {
        let mut state = app.account.lock_or_recover();
        let switched = state.sign_out_current();
        store(&app, &state);
        use_account_server(state.server.clone());
        switched
    };
    if let Some(dir) = app.data_dir() {
        account_folder::forget_key(dir);
    }
    leave_account(&app, &handle, switched).await;
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
    Ok(view(&app))
}

pub(crate) async fn sign_out_to_move(app: &App, handle: &AppHandle, to: &str) -> Result<(), String> {
    if !switchable(to) {
        return Err("This copy of Commy is set to one account server".into());
    }
    let (token, server) = {
        let state = app.account.lock_or_recover();
        (state.token.clone(), state.signed_in_server.clone())
    };
    if let (Some(token), Some(server)) = (token, server) {
        if let Ok(doc) = discover(&app.http, &server).await {
            let _ = app.http.post(&doc.endpoints.sign_out).bearer_auth(token).timeout(SIGN_OUT_WAIT).send().await;
        }
    }
    {
        let mut state = app.account.lock_or_recover();
        state.clear_session();
        state.device_linked = false;
        state.server = (to != DEFAULT_ACCOUNT_SERVER).then(|| to.to_string());
        store(app, &state);
        use_account_server(state.server.clone());
    }
    if let Some(dir) = app.data_dir() {
        account_folder::forget_key(dir);
    }
    leave_account(app, handle, false).await;
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
    Ok(())
}

pub async fn sign_out_everyone_here(app: &App) {
    let sessions: Vec<SavedAccount> = {
        let state = app.account.lock_or_recover();
        state.current().into_iter().chain(state.others.iter().cloned()).collect()
    };
    for saved in sessions {
        if let Ok(doc) = discover(&app.http, &saved.server).await {
            let request = app.http.post(&doc.endpoints.sign_out).bearer_auth(saved.token).timeout(SIGN_OUT_WAIT);
            let _ = request.send().await;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeleteStart {
    pub confirm: String,
    #[serde(default)]
    pub password: bool,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ServerProblem {
    #[serde(default)]
    message: Option<String>,
}

const DELETION_NOT_OFFERED: &str = "This account server does not offer account deletion from the app yet. Delete the account on its website instead.";

fn deletion_problem(status: reqwest::StatusCode, body: &str) -> String {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return "You were signed out. Sign in again, then delete the account.".into();
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return "Too many tries. Wait a few minutes, then try again.".into();
    }
    serde_json::from_str::<ServerProblem>(body)
        .ok()
        .and_then(|p| p.message)
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| format!("The account server could not delete the account ({status}). Try again in a moment."))
}

async fn deletion_post(app: &App, pick: fn(&Endpoints) -> Option<String>, body: serde_json::Value) -> Result<String, String> {
    let (token, server) = {
        let state = app.account.lock_or_recover();
        if !is_signed_in(&state) {
            return Err("Sign in first".into());
        }
        (state.token.clone().unwrap_or_default(), state.signed_in_server.clone().unwrap_or_default())
    };
    let doc = discover(&app.http, &server).await?;
    let url = pick(&doc.endpoints).ok_or(DELETION_NOT_OFFERED)?;
    let res = app
        .http
        .post(url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Could not reach your account server. Check your connection and try again. ({e})"))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    if status.is_success() {
        Ok(text)
    } else {
        Err(deletion_problem(status, &text))
    }
}

fn deletion_proof(code: Option<String>, password: Option<String>) -> serde_json::Value {
    let mut body = serde_json::Map::new();
    if let Some(code) = code.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()) {
        body.insert("code".into(), code.into());
    }
    if let Some(password) = password.filter(|p| !p.is_empty()) {
        body.insert("password".into(), password.into());
    }
    serde_json::Value::Object(body)
}

#[tauri::command]
pub async fn account_delete_start(app: tauri::State<'_, App>) -> Result<DeleteStart, String> {
    let text = deletion_post(&app, |e| e.account_delete_start.clone(), serde_json::json!({})).await?;
    serde_json::from_str(&text).map_err(|_| "The account server sent an answer this app does not understand.".into())
}

#[tauri::command]
pub async fn account_delete_finish(
    app: tauri::State<'_, App>,
    handle: AppHandle,
    code: Option<String>,
    password: Option<String>,
) -> Result<AccountView, String> {
    deletion_post(&app, |e| e.account_delete_finish.clone(), deletion_proof(code, password)).await?;
    forget_deleted_account(&app, &handle).await
}

async fn forget_deleted_account(app: &App, handle: &AppHandle) -> Result<AccountView, String> {
    crate::push_wake::forget_everything(app).await;
    crate::account_log::stop();
    if let Some((base, server, account)) = signed_in_folder(app) {
        if let Err(e) = account_folder::remove_on_next_start(&base, &server, &account) {
            tracing::warn!("could not mark the deleted account's folder for removal: {e}");
        }
    }
    let switched = {
        let mut state = app.account.lock_or_recover();
        let switched = state.sign_out_current();
        store(app, &state);
        use_account_server(state.server.clone());
        switched
    };
    if let Some(dir) = app.data_dir() {
        account_folder::forget_key(dir);
    }
    leave_account(app, handle, switched).await;
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
    Ok(view(app))
}

#[tauri::command]
pub async fn account_switch(app: tauri::State<'_, App>, handle: AppHandle, server: String, id: String) -> Result<AccountView, String> {
    let saved = app.account.lock_or_recover().others.iter().find(|o| o.is(&server, &id)).cloned();
    let saved = saved.ok_or("That account is no longer on this computer.")?;
    if !switchable(&saved.server) {
        return Err(format!("This copy of Commy only uses {}.", host_of(&effective_server())));
    }
    if let Ok(doc) = discover(&app.http, &saved.server).await {
        if let Ok(res) = app.http.get(&doc.endpoints.session).bearer_auth(&saved.token).send().await {
            let valid = res.status().is_success() && res.json::<Option<SessionResponse>>().await.ok().flatten().is_some();
            if !valid {
                forget_other(&app, &saved);
                return Err(format!("{} was signed out. Add it again to switch to it.", saved.user.email));
            }
        }
    }
    {
        let mut state = app.account.lock_or_recover();
        if !state.switch_to(&server, &id) {
            return Err("That account is no longer on this computer.".into());
        }
        store(&app, &state);
        use_account_server(state.server.clone());
    }
    open_someone_else(&handle).await;
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
    Ok(view(&app))
}

#[tauri::command]
pub async fn account_sign_out_other(app: tauri::State<'_, App>, server: String, id: String) -> Result<AccountView, String> {
    let saved = app.account.lock_or_recover().others.iter().find(|o| o.is(&server, &id)).cloned();
    let Some(saved) = saved else { return Ok(view(&app)) };
    forget_other(&app, &saved);
    if let Ok(doc) = discover(&app.http, &saved.server).await {
        let _ = app.http.post(&doc.endpoints.sign_out).bearer_auth(&saved.token).send().await;
    }
    Ok(view(&app))
}

fn forget_other(app: &App, saved: &SavedAccount) {
    {
        let mut state = app.account.lock_or_recover();
        state.others.retain(|o| !o.is(&saved.server, &saved.user.id));
        store(app, &state);
    }
    if let Some(base) = app.base_dir() {
        account_folder::forget_key(&account_folder::folder(base, &saved.server, &saved.user.id));
    }
}

#[tauri::command]
pub async fn account_open_folder(app: tauri::State<'_, App>, handle: AppHandle) -> Result<AccountView, String> {
    if app.data_dir().is_some() {
        return Ok(view(&app));
    }
    let (base, server, account) = signed_in_folder(&app).ok_or("Sign in first")?;
    if account_folder::choose(&base, &server, &account) == account_folder::Opening::AskAboutUnclaimed {
        let unclaimed_node =
            account_folder::unclaimed_node_secret(&base).map(|secret| node_id_of(&SigningKey::from_bytes(&secret)));
        let session = crate::entry_list::session(&app).ok_or("Sign in first")?;
        let linked = match crate::entry_list::account_devices(&app, &session).await {
            Ok(linked) => linked,
            Err(e) => {
                let problem = format!("Could not check this computer with your account server. {e}");
                return sign_in_again_if_signed_out(&app, &handle, problem).await;
            }
        };
        if may_claim(unclaimed_node.as_deref(), &linked) {
            *MAY_CLAIM.lock_or_recover() = Some(account);
            return Ok(view(&app));
        }
    }
    match open_folder(&app, &handle, &base, &server, &account, false).await {
        Err(problem) => sign_in_again_if_signed_out(&app, &handle, problem).await,
        opened => opened,
    }
}

#[tauri::command]
pub async fn account_claim_profile(app: tauri::State<'_, App>, handle: AppHandle, keep: bool) -> Result<AccountView, String> {
    if app.data_dir().is_some() {
        return Ok(view(&app));
    }
    let (base, server, account) = signed_in_folder(&app).ok_or("Sign in first")?;
    if keep && !claim_allowed(&account) {
        return Err("That profile was never used with this account on this computer, so it stays put.".into());
    }
    match open_folder(&app, &handle, &base, &server, &account, keep).await {
        Err(problem) => sign_in_again_if_signed_out(&app, &handle, problem).await,
        opened => opened,
    }
}

async fn sign_in_again_if_signed_out(app: &App, handle: &AppHandle, problem: String) -> Result<AccountView, String> {
    let SessionCheck::Rejected(token) = check_saved_session(app).await else {
        return Err(problem);
    };
    if let Some((base, server, account)) = signed_in_folder(app) {
        account_folder::forget_key(&account_folder::folder(&base, &server, &account));
    }
    *MAY_CLAIM.lock_or_recover() = None;
    drop_rejected_session(app, handle, &token);
    Ok(view(app))
}

async fn open_folder(
    app: &App,
    handle: &AppHandle,
    base: &Path,
    server: &str,
    account: &str,
    keep: bool,
) -> Result<AccountView, String> {
    let dir = account_folder::claim(base, server, account, keep)
        .map_err(|e| format!("Could not set up this account's folder: {e}"))?;
    *MAY_CLAIM.lock_or_recover() = None;
    let token = app.account.lock_or_recover().token.clone().ok_or("Sign in first")?;
    if let Some(key) = unlock_folder(app, &dir, server, &token).await? {
        use_folder_key(&dir, &key);
    }
    let linked = match discover(&app.http, server).await {
        Ok(doc) => match link_device(app, &dir, server, &doc, &token).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("could not link this device to the account yet: {e}");
                false
            }
        },
        Err(_) => false,
    };
    {
        let mut state = app.account.lock_or_recover();
        state.device_linked = linked;
        store(app, &state);
    }
    crate::open_account(handle, dir);
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
    Ok(view(app))
}

enum SessionCheck {
    Valid(Discovery),
    Rejected(String),
    Unknown,
}

fn session_answer(status: reqwest::StatusCode, session: Option<SessionResponse>) -> Option<bool> {
    match status.as_u16() {
        200..=299 => Some(session.is_some()),
        401 | 403 => Some(false),
        _ => None,
    }
}

fn saved_session(app: &App) -> Option<(String, String)> {
    let state = app.account.lock_or_recover();
    if !is_signed_in(&state) {
        return None;
    }
    Some((state.signed_in_server.clone()?, state.token.clone()?))
}

async fn session_at(app: &App, url: &str, token: &str) -> Option<bool> {
    let res = app.http.get(url).bearer_auth(token).send().await.ok()?;
    let status = res.status();
    let session = if status.is_success() { res.json::<Option<SessionResponse>>().await.ok().flatten() } else { None };
    session_answer(status, session)
}

fn remember_session_url(server: &str, url: &str) {
    *SESSION_URL.lock_or_recover() = Some((server.to_string(), url.to_string()));
}

fn known_session_url(server: &str) -> Option<String> {
    SESSION_URL.lock_or_recover().as_ref().filter(|(known, _)| known == server).map(|(_, url)| url.clone())
}

async fn check_saved_session(app: &App) -> SessionCheck {
    let Some((server, token)) = saved_session(app) else { return SessionCheck::Unknown };
    let Ok(doc) = discover(&app.http, &server).await else { return SessionCheck::Unknown };
    remember_session_url(&server, &doc.endpoints.session);
    match session_at(app, &doc.endpoints.session, &token).await {
        Some(true) => SessionCheck::Valid(doc),
        Some(false) => SessionCheck::Rejected(token),
        None => SessionCheck::Unknown,
    }
}

fn drop_rejected_session(app: &App, handle: &AppHandle, token: &str) {
    {
        let mut state = app.account.lock_or_recover();
        if state.token.as_deref() != Some(token) {
            return;
        }
        state.clear_session();
        store(app, &state);
    }
    tracing::info!("the account server signed this device out");
    crate::sync_link::clear_url();
    crate::account_log::stop();
    crate::key_handoff::stop();
    crate::community_sync::stop();
    if let Some(dir) = app.data_dir() {
        account_folder::forget_key(dir);
    }
    let _ = handle.emit("account-changed", ());
    crate::account_session::reload_if_closed(&handle);
}

pub fn check_session_soon() {
    SESSION_WATCH.notify_one();
}

fn early_check_allowed(since_last: Duration) -> bool {
    since_last >= SESSION_WATCH_SOONEST
}

async fn wait_for_session_turn(last: tokio::time::Instant, every: Duration, nudged: &tokio::sync::Notify) {
    let due = last + every;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(due) => return,
            _ = nudged.notified() => {
                if early_check_allowed(last.elapsed()) {
                    return;
                }
            }
        }
    }
}

pub async fn watch_session(handle: AppHandle) {
    let mut last = tokio::time::Instant::now();
    loop {
        wait_for_session_turn(last, SESSION_WATCH_EVERY, &SESSION_WATCH).await;
        last = tokio::time::Instant::now();
        recheck_saved_session(&handle).await;
    }
}

async fn recheck_saved_session(handle: &AppHandle) {
    if RECHECKING.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let app = handle.state::<App>();
    let Some((server, token)) = saved_session(&app) else { return };
    let Some(url) = known_session_url(&server) else {
        verify_saved_session(handle.clone()).await;
        return;
    };
    if session_at(&app, &url, &token).await == Some(false) {
        drop_rejected_session(&app, handle, &token);
    }
}

pub fn session_recheck_delay(tries: u32) -> Duration {
    SESSION_RECHECK_FIRST.saturating_mul(1 << tries.min(8)).min(SESSION_RECHECK_MOST)
}

pub fn recheck_session_now() {
    SESSION_RECHECK.notify_one();
}

pub async fn keep_checking_session(handle: AppHandle) {
    use std::sync::atomic::Ordering;
    if RECHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut tries = 0;
    loop {
        let wait = session_recheck_delay(tries);
        tracing::info!("account server did not answer; checking the sign-in again in {}s", wait.as_secs());
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = SESSION_RECHECK.notified() => {}
        }
        tries += 1;
        if !is_signed_in(&handle.state::<App>().account.lock_or_recover()) {
            break;
        }
        if verify_saved_session(handle.clone()).await {
            tracing::info!("account server answered after {tries} more tries");
            crate::entry_list::schedule(&handle);
            break;
        }
    }
    RECHECKING.store(false, Ordering::SeqCst);
}

pub async fn verify_saved_session(handle: AppHandle) -> bool {
    let app = handle.state::<App>();
    let server = app.account.lock_or_recover().signed_in_server.clone();
    let check = check_saved_session(&app).await;
    let answered = !matches!(check, SessionCheck::Unknown);
    if let SessionCheck::Valid(doc) = &check {
        if let Some(server) = server.as_deref() {
            use_sync_service(&handle, server, doc);
        }
    }
    crate::startup::note_session(startup_service(&check));
    match check {
        SessionCheck::Valid(doc) => {
            let changed = {
                let mut state = app.account.lock_or_recover();
                let changed = state.features != doc.features;
                if changed {
                    state.features = doc.features;
                    store(&app, &state);
                }
                changed
            };
            if changed {
                let _ = handle.emit("account-changed", ());
                crate::account_session::reload_if_closed(&handle);
            }
        }
        SessionCheck::Rejected(token) => drop_rejected_session(&app, &handle, &token),
        SessionCheck::Unknown => {}
    }
    answered
}

fn startup_service(check: &SessionCheck) -> crate::startup::Service {
    use crate::startup::Service;
    match check {
        SessionCheck::Valid(_) if crate::sync_link::url().is_some() => Service::Used,
        SessionCheck::Valid(_) | SessionCheck::Rejected(_) => Service::NotUsed,
        SessionCheck::Unknown => Service::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};

    fn saved_sign_in(expires_at: i64) -> SavedSignIn {
        SavedSignIn {
            server: "https://commy.chat".into(),
            device_code: "device".into(),
            user_code: "WDJB-MJHT".into(),
            verification_url: "https://commy.chat/device?user_code=WDJBMJHT".into(),
            interval: 5,
            expires_at,
        }
    }

    #[test]
    fn an_unanswered_sign_in_check_is_tried_again_soon_and_then_every_half_minute() {
        assert_eq!(session_recheck_delay(0), Duration::from_secs(5));
        assert_eq!(session_recheck_delay(1), Duration::from_secs(10));
        assert_eq!(session_recheck_delay(2), Duration::from_secs(20));
        assert_eq!(session_recheck_delay(3), Duration::from_secs(30));
        assert_eq!(session_recheck_delay(400), Duration::from_secs(30));
    }

    #[tokio::test]
    async fn an_early_nudge_does_not_push_back_the_next_session_check() {
        let nudged = tokio::sync::Notify::new();
        let started = tokio::time::Instant::now();
        let waiting = wait_for_session_turn(started, Duration::from_millis(600), &nudged);
        let nudging = async {
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_millis(100)).await;
                nudged.notify_one();
            }
        };
        tokio::join!(waiting, nudging);
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(600), "{took:?}");
        assert!(took < Duration::from_millis(1000), "nudges too soon after a check kept moving it: {took:?}");
    }

    #[test]
    fn a_remote_sign_out_is_noticed_within_a_minute() {
        assert!(SESSION_WATCH_EVERY < Duration::from_secs(60));
    }

    #[test]
    fn coming_back_to_the_window_checks_the_sign_in_at_most_every_few_seconds() {
        assert!(!early_check_allowed(Duration::from_secs(2)));
        assert!(early_check_allowed(SESSION_WATCH_SOONEST));
        assert!(early_check_allowed(Duration::from_secs(40)));
    }

    #[test]
    fn a_busy_or_unreachable_account_server_is_asked_again() {
        assert!(worth_asking_again(None));
        assert!(worth_asking_again(Some(reqwest::StatusCode::BAD_GATEWAY)));
        assert!(worth_asking_again(Some(reqwest::StatusCode::SERVICE_UNAVAILABLE)));
        assert!(worth_asking_again(Some(reqwest::StatusCode::TOO_MANY_REQUESTS)));
        assert!(!worth_asking_again(Some(reqwest::StatusCode::NOT_FOUND)));
        assert!(!worth_asking_again(Some(reqwest::StatusCode::OK)));
    }

    #[test]
    fn only_a_server_with_no_sign_in_description_is_called_not_a_commy_server() {
        assert_eq!(discovery_refusal("example.com", reqwest::StatusCode::NOT_FOUND), "example.com is not a Commy account server");
        assert!(discovery_refusal("example.com", reqwest::StatusCode::BAD_GATEWAY).contains("not answering right now"));
    }

    #[test]
    fn only_a_clear_answer_from_the_account_server_signs_this_device_out() {
        let user = || Some(SessionResponse { user: SessionUser { id: "u".into(), name: String::new(), email: String::new(), created_at: None } });
        assert_eq!(session_answer(reqwest::StatusCode::OK, user()), Some(true));
        assert_eq!(session_answer(reqwest::StatusCode::OK, None), Some(false));
        assert_eq!(session_answer(reqwest::StatusCode::UNAUTHORIZED, None), Some(false));
        assert_eq!(session_answer(reqwest::StatusCode::BAD_GATEWAY, None), None);
        assert_eq!(session_answer(reqwest::StatusCode::TOO_MANY_REQUESTS, None), None);
    }

    #[test]
    fn a_saved_sign_in_resumes_only_before_it_expires() {
        assert_eq!(saved_sign_in(1_000).remaining_secs(400), Some(600));
        assert_eq!(saved_sign_in(1_000).remaining_secs(1_000), None);
        assert_eq!(saved_sign_in(1_000).remaining_secs(1_500), None);
    }

    #[test]
    fn a_saved_sign_in_round_trips_through_its_file() {
        let dir = std::env::temp_dir().join(format!("commy-sign-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(PENDING_SIGN_IN_FILE);
        crate::persist::write_secret_json(&path, &saved_sign_in(42)).unwrap();
        assert_eq!(crate::persist::read_json::<SavedSignIn>(&path), Some(saved_sign_in(42)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signatures_verify_against_the_node_id() {
        let secret = [7u8; 32];
        let (node_id, sig) = sign_with_node_key(&secret, b"hello");
        let key_bytes: [u8; 32] = data_encoding::HEXLOWER.decode(node_id.as_bytes()).unwrap().try_into().unwrap();
        let sig_bytes: [u8; 64] = data_encoding::HEXLOWER.decode(sig.as_bytes()).unwrap().try_into().unwrap();
        let key = VerifyingKey::from_bytes(&key_bytes).unwrap();
        assert!(key.verify(b"hello", &Signature::from_bytes(&sig_bytes)).is_ok());
        assert!(key.verify(b"other", &Signature::from_bytes(&sig_bytes)).is_err());
        assert_eq!(node_id.len(), 64);
        assert_eq!(sig.len(), 128);
    }

    #[test]
    fn link_message_must_name_this_server() {
        let ok = "commy-device-link:v1\nhttps://commy.chat\nab\n123.x";
        assert!(link_message_ok(ok, "https://commy.chat", "ab", "123.x"));
        assert!(!link_message_ok(ok, "https://evil.example", "ab", "123.x"));
        assert!(!link_message_ok("sign this bank transfer", "https://commy.chat", "ab", "123.x"));
    }

    fn doc(base: &str) -> Discovery {
        let api = format!("{base}/api/auth");
        Discovery {
            issuer: base.into(),
            device: DeviceEndpoints {
                client_id: "commy-desktop".into(),
                device_code: format!("{api}/device/code"),
                token: format!("{api}/device/token"),
            },
            endpoints: Endpoints {
                session: format!("{api}/get-session"),
                sign_out: format!("{api}/sign-out"),
                link_challenge: format!("{api}/commy/devices/challenge"),
                register_device: format!("{api}/commy/devices/register"),
                sync: None,
                account_delete_start: Some(format!("{api}/commy/account/delete/start")),
                account_delete_finish: Some(format!("{api}/commy/account/delete/finish")),
                sign_in_email: Some(format!("{api}/sign-in/email")),
                sign_in_social: Some(format!("{api}/sign-in/social")),
                two_factor_verify: Some(format!("{api}/two-factor/verify-totp")),
                two_factor_backup_code: Some(format!("{api}/two-factor/verify-backup-code")),
                captcha: None,
                access_code: None,
                app_sign_in_start: Some(format!("{api}/commy/app-sign-in/start")),
                app_sign_in_finish: Some(format!("{api}/commy/app-sign-in/finish")),
                passkey_options: Some(format!("{api}/passkey/generate-authenticate-options")),
                passkey_verify: Some(format!("{api}/passkey/verify-authentication")),
                crew: None,
                bot_list: None,
                bot_install: None,
                bot_report: None,
            },
            features: None,
            providers: Providers::default(),
            turnstile_site_key: None,
        }
    }

    #[test]
    fn discovery_must_stay_on_the_server() {
        assert!(doc("https://commy.chat").same_origin("https://commy.chat"));
        assert!(!doc("https://evil.example").same_origin("https://commy.chat"));
        let mut sneaky = doc("https://commy.chat");
        sneaky.device.token = "https://commy.chat.evil.example/token".into();
        assert!(!sneaky.same_origin("https://commy.chat"));
        let mut deleting_elsewhere = doc("https://commy.chat");
        deleting_elsewhere.endpoints.account_delete_finish = Some("https://evil.example/api/auth/commy/account/delete/finish".into());
        assert!(!deleting_elsewhere.same_origin("https://commy.chat"));
        let mut older_server = doc("https://commy.chat");
        older_server.endpoints.account_delete_start = None;
        older_server.endpoints.account_delete_finish = None;
        assert!(older_server.same_origin("https://commy.chat"), "a server without deletion still signs in");
        let mut password_elsewhere = doc("https://commy.chat");
        password_elsewhere.endpoints.sign_in_email = Some("https://evil.example/api/auth/sign-in/email".into());
        assert!(!password_elsewhere.same_origin("https://commy.chat"), "a password never goes to another site");
        let mut passkey_elsewhere = doc("https://commy.chat");
        passkey_elsewhere.endpoints.passkey_verify = Some("https://evil.example/api/auth/passkey/verify-authentication".into());
        assert!(!passkey_elsewhere.same_origin("https://commy.chat"));
        let mut installs_elsewhere = doc("https://commy.chat");
        installs_elsewhere.endpoints.bot_install = Some("https://evil.example/api/auth/commy/bots/install".into());
        assert!(!installs_elsewhere.same_origin("https://commy.chat"), "store installs go only to the account server");
        let mut bots_elsewhere = doc("https://commy.chat");
        bots_elsewhere.endpoints.crew = Some("https://evil.example/crew".into());
        assert!(!bots_elsewhere.same_origin("https://commy.chat"), "bot install requests only go to the account server's site");
        let mut sheet_elsewhere = doc("https://commy.chat");
        sheet_elsewhere.endpoints.app_sign_in_finish = Some("https://evil.example/api/auth/commy/app-sign-in/finish".into());
        assert!(!sheet_elsewhere.same_origin("https://commy.chat"));
    }

    #[test]
    fn deletion_sends_only_the_proof_that_was_given() {
        assert_eq!(deletion_proof(Some(" 123456 ".into()), None), serde_json::json!({ "code": "123456" }));
        assert_eq!(deletion_proof(None, Some("pw".into())), serde_json::json!({ "password": "pw" }));
        assert_eq!(deletion_proof(Some("".into()), Some("".into())), serde_json::json!({}));
    }

    #[test]
    fn deletion_problems_read_like_sentences() {
        let wrong = deletion_problem(reqwest::StatusCode::BAD_REQUEST, r#"{"code":"INVALID_CODE","message":"That code is not right or has expired. Ask for a new one."}"#);
        assert_eq!(wrong, "That code is not right or has expired. Ask for a new one.");
        assert!(deletion_problem(reqwest::StatusCode::UNAUTHORIZED, "").contains("Sign in again"));
        assert!(deletion_problem(reqwest::StatusCode::TOO_MANY_REQUESTS, "").contains("Wait a few minutes"));
        assert!(deletion_problem(reqwest::StatusCode::BAD_GATEWAY, "<html>").contains("502"));
    }

    #[test]
    fn the_deletion_start_answer_is_read() {
        let start: DeleteStart = serde_json::from_str(r#"{"confirm":"email","password":false,"email":"a@example.test"}"#).unwrap();
        assert_eq!(start, DeleteStart { confirm: "email".into(), password: false, email: Some("a@example.test".into()) });
    }

    #[test]
    fn a_token_for_another_server_does_not_count() {
        let mut state = AccountState {
            token: Some("t".into()),
            user: Some(AccountUser { id: "u".into(), name: "n".into(), email: "e".into(), created_at: None }),
            signed_in_server: Some(effective_server()),
            ..Default::default()
        };
        assert!(is_signed_in(&state));
        state.signed_in_server = Some("https://other.example".into());
        assert!(!is_signed_in(&state));
        state.signed_in_server = Some(effective_server());
        state.token = None;
        assert!(!is_signed_in(&state));
    }

    #[test]
    fn searches_follow_the_server_feature_list() {
        let mut state = AccountState {
            token: Some("t".into()),
            user: Some(AccountUser { id: "u".into(), name: "n".into(), email: "e".into(), created_at: None }),
            signed_in_server: Some(effective_server()),
            ..Default::default()
        };
        assert!(state.server_offers("gifs") && state.server_offers("games"));
        assert!(!state.server_offers("media"));
        state.features = Some(ServerFeatures { gifs: true, games: false, emojis: true, media: true, vault: false, stickers: true, folder_lock: false, link_blocklist: false, adults_only: false, relay_tickets: false });
        assert!(state.server_offers("gifs"));
        assert!(state.server_offers("stickers"));
        assert!(state.server_offers("emojis"));
        assert!(!state.server_offers("games"));
        assert!(state.server_offers("media"));
        assert!(!state.server_offers("link_blocklist"));
        assert!(!state.server_offers("relay_ticket"), "older account servers sign no relay tickets");
        state.features = serde_json::from_value(serde_json::json!({ "gifs": true, "linkBlocklist": true, "relayTickets": true })).ok();
        assert!(state.server_offers("link_blocklist"));
        assert!(state.server_offers("relay_ticket"));
        state.token = None;
        assert!(!state.server_offers("gifs"));
    }

    #[test]
    fn discovery_features_are_optional() {
        let base = serde_json::json!({
            "issuer": "https://chat.example.org",
            "deviceAuthorization": { "clientId": "c", "deviceCodeEndpoint": "x", "tokenEndpoint": "x" },
            "endpoints": { "session": "x", "signOut": "x", "linkChallenge": "x", "registerDevice": "x" },
        });
        let old: Discovery = serde_json::from_value(base.clone()).unwrap();
        assert_eq!(old.features, None);
        assert_eq!(old.endpoints.sync, None);
        let mut with = base;
        with["features"] = serde_json::json!({ "gifs": true, "games": false });
        with["endpoints"]["sync"] = serde_json::json!("wss://chat.example.org/sync");
        let new: Discovery = serde_json::from_value(with).unwrap();
        assert_eq!(new.features, Some(ServerFeatures { gifs: true, games: false, emojis: false, media: false, vault: false, stickers: false, folder_lock: false, link_blocklist: false, adults_only: false, relay_tickets: false }));
        assert_eq!(new.endpoints.sync.as_deref(), Some("wss://chat.example.org/sync"));
    }

    #[test]
    fn signing_in_as_someone_else_never_keeps_the_open_account() {
        use account_folder::Opening;
        let a = PathBuf::from("accounts").join("a");
        let b = PathBuf::from("accounts").join("b");
        assert_eq!(after_sign_in(Opening::Ready(a.clone()), Some(&a)), AfterSignIn::KeepOpen);
        assert_eq!(after_sign_in(Opening::Ready(b.clone()), Some(&a)), AfterSignIn::Restart);
        assert_eq!(after_sign_in(Opening::AskAboutUnclaimed, Some(&a)), AfterSignIn::Restart);
        assert_eq!(after_sign_in(Opening::Ready(b), None), AfterSignIn::OpenFolder);
        assert_eq!(after_sign_in(Opening::AskAboutUnclaimed, None), AfterSignIn::OpenFolder);
    }

    #[test]
    fn signing_out_stays_in_place_only_where_the_app_cannot_relaunch_itself() {
        assert!(signed_out_in_place(false, true, false));
        assert!(!signed_out_in_place(false, true, true));
        assert!(!signed_out_in_place(true, true, false));
        assert!(!signed_out_in_place(false, false, false));
    }

    fn signed_in_as(id: &str) -> AccountState {
        let mut state = AccountState::default();
        state.become_account(saved(id));
        state
    }

    fn saved(id: &str) -> SavedAccount {
        SavedAccount {
            server: effective_server(),
            token: format!("token-{id}"),
            user: AccountUser { id: id.into(), name: id.into(), email: format!("{id}@example.test"), created_at: None },
            features: None,
        }
    }

    fn others(state: &AccountState) -> Vec<&str> {
        state.others.iter().map(|o| o.user.id.as_str()).collect()
    }

    #[test]
    fn adding_an_account_keeps_the_one_you_were_using() {
        let mut state = signed_in_as("main");
        state.keep_previous(&effective_server(), "second");
        state.become_account(saved("second"));
        assert_eq!(state.user.as_ref().unwrap().id, "second");
        assert_eq!(others(&state), ["main"]);
        assert_eq!(state.others[0].token, "token-main");

        state.keep_previous(&effective_server(), "second");
        assert_eq!(others(&state), ["main"], "signing in again as the same account adds nothing");
        state.keep_previous(&effective_server(), "main");
        assert_eq!(others(&state), ["second"], "an account is never both open and in the list");
    }

    #[test]
    fn adding_an_account_on_another_server_moves_to_that_server() {
        let mut state = signed_in_as("main");
        let other = "https://chat.example.org";
        let user = AccountUser { id: "away".into(), name: "away".into(), email: "away@example.test".into(), created_at: None };
        state.open_session(other, "token-away", user, None);
        assert_eq!(state.server.as_deref(), Some(other));
        assert_eq!(state.signed_in_server.as_deref(), Some(other));
        assert_eq!(state.token.as_deref(), Some("token-away"));
        assert_eq!(others(&state), ["main"]);
        assert_eq!(state.others[0].server, effective_server());

        let back = AccountUser { id: "home".into(), name: "home".into(), email: "home@example.test".into(), created_at: None };
        state.open_session(DEFAULT_ACCOUNT_SERVER, "token-home", back, None);
        assert_eq!(state.server, None, "the official server is the default, so nothing is pinned");
        assert_eq!(others(&state), ["away", "main"]);
    }

    #[test]
    fn the_server_picked_for_a_new_sign_in_is_kept_only_when_it_differs() {
        let current = DEFAULT_ACCOUNT_SERVER;
        assert_eq!(next_sign_in_server(None, current), None);
        assert_eq!(next_sign_in_server(Some(current.into()), current), None);
        assert_eq!(next_sign_in_server(Some("https://chat.example.org".into()), current).as_deref(), Some("https://chat.example.org"));
        assert_eq!(next_sign_in_server(None, "https://chat.example.org").as_deref(), Some(DEFAULT_ACCOUNT_SERVER));
    }

    #[test]
    fn switching_swaps_the_open_account_with_the_chosen_one() {
        let mut state = signed_in_as("main");
        state.others = vec![saved("second"), saved("third")];
        assert!(state.switch_to(&effective_server(), "third"));
        assert_eq!(state.user.as_ref().unwrap().id, "third");
        assert_eq!(state.token.as_deref(), Some("token-third"));
        assert!(!state.device_linked);
        assert_eq!(others(&state), ["main", "second"]);
        assert!(!state.switch_to(&effective_server(), "nobody"));
        assert!(!state.switch_to("https://other.example", "main"), "an account is matched by server and id");
    }

    #[test]
    fn signing_out_opens_the_most_recent_other_account_or_the_sign_in_screen() {
        let mut state = signed_in_as("main");
        state.others = vec![saved("second")];
        assert!(state.sign_out_current());
        assert_eq!(state.user.as_ref().unwrap().id, "second");
        assert!(state.others.is_empty(), "the signed-out account is not kept");
        assert!(!state.sign_out_current());
        assert!(!is_signed_in(&state));
    }

    #[test]
    fn this_computer_keeps_a_limited_number_of_accounts() {
        let mut state = signed_in_as("a0");
        for n in 1..=MAX_ACCOUNTS + 2 {
            let id = format!("a{n}");
            state.keep_previous(&effective_server(), &id);
            state.become_account(saved(&id));
        }
        assert_eq!(state.others.len(), MAX_ACCOUNTS - 1);
        assert_eq!(state.others[0].user.id, format!("a{}", MAX_ACCOUNTS + 1));
    }

    #[test]
    fn saved_accounts_from_before_the_switcher_still_load() {
        let old = serde_json::json!({ "token": "t", "signed_in_server": "https://commy.chat", "user": { "id": "u", "name": "n", "email": "e" } });
        let state: AccountState = serde_json::from_value(old).unwrap();
        assert!(state.others.is_empty());
    }

    #[test]
    fn a_locked_folder_needs_the_server_unless_this_session_already_unlocked_it() {
        let key = [3u8; 32];
        assert_eq!(unlock_step(Some(key), true, true), Unlock::Key(key));
        assert_eq!(unlock_step(None, true, false), Unlock::AskServer, "a locked folder never falls back to the device key");
        assert_eq!(unlock_step(None, false, true), Unlock::AskServer);
        assert_eq!(unlock_step(None, false, false), Unlock::DeviceKeyOnly);
    }

    #[test]
    fn only_an_account_already_linked_to_the_old_profile_may_take_it() {
        let linked = vec!["AB12".to_string(), "cd34".to_string()];
        assert!(may_claim(Some("ab12"), &linked));
        assert!(may_claim(Some("CD34"), &linked));
        assert!(!may_claim(Some("ef56"), &linked));
        assert!(!may_claim(None, &linked));
        assert!(!may_claim(Some("ab12"), &[]));
    }

    #[test]
    fn media_requests_name_one_https_image() {
        let gif = "https://static.klipy.com/ii/a/b.gif";
        let encoded = "https%3A%2F%2Fstatic.klipy.com%2Fii%2Fa%2Fb.gif";
        assert_eq!(media_target(&format!("commy-media://localhost/?u={encoded}")).as_deref(), Some(gif));
        assert_eq!(media_target(&format!("http://commy-media.localhost/?u={encoded}")).as_deref(), Some(gif));
        assert_eq!(media_target("commy-media://localhost/?u=file%3A%2F%2F%2Fetc%2Fpasswd"), None);
        assert_eq!(media_target("commy-media://localhost/"), None);
    }

    #[test]
    fn relayed_pictures_can_be_read_back_to_copy_them() {
        let response = media_response(200, "image/gif", b"GIF89a".to_vec());
        assert_eq!(response.headers().get("Access-Control-Allow-Origin").and_then(|v| v.to_str().ok()), Some("*"));
        assert_eq!(response.headers().get("X-Content-Type-Options").and_then(|v| v.to_str().ok()), Some("nosniff"));
    }
}
