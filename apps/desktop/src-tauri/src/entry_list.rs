use crate::lock_or_recover::LockOrRecover;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use commy_core::identity::IDENTITY_FILE;
use commy_core::{IdentityKey, ServerId, UserProfile};
use commy_net::entry_list::{decode_identity, is_mass_leave, EarlierCopies, EarlierView};
use commy_net::sealed::SealKey;
use commy_net::{EntryKeyAsk, EntryKeyReply, EntryKeyRequest, ServerTicket};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::App;

const KEY_FILE: &str = "entry-key.json";
const LOCAL_FILE: &str = "entry-list.json";
pub(crate) const VAULT_ITEM: &str = "servers";
const NO_VAULT: &str = "Your account server cannot keep a server list yet.";
pub(crate) const SIGNED_OUT: &str = "Your account server signed this device out.";

pub use commy_net::entry_list::{Entry, EntryList};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredKey {
    server: String,
    account: String,
    key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LocalRecord {
    #[serde(default)]
    joined: BTreeMap<ServerId, DateTime<Utc>>,
    #[serde(default)]
    left: BTreeMap<ServerId, DateTime<Utc>>,
    #[serde(default)]
    profile_edited: Option<DateTime<Utc>>,
}

pub(crate) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&commy_core::at_rest::read_to_string(path).ok()?).ok()
}

pub(crate) fn write<T: Serialize>(path: &Path, value: &T) {
    let Ok(json) = serde_json::to_string_pretty(value) else { return };
    let tmp = path.with_extension("json.tmp");
    if commy_core::at_rest::write(&tmp, json.as_bytes()).is_ok() {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::rename(&tmp, path);
    }
}

pub(crate) fn load_key(dir: &Path, server: &str, account: &str) -> Option<SealKey> {
    let stored: StoredKey = read(&dir.join(KEY_FILE))?;
    if stored.server != server || stored.account != account {
        return None;
    }
    SealKey::from_text(&stored.key).ok()
}

fn stray_key_path(base: &Path, server: &str, account: &str) -> PathBuf {
    base.join(format!("entry-key-{}.json", crate::account_folder::folder_name(server, account)))
}

fn set_aside_foreign_key(base: &Path, dir: &Path, server: &str, account: &str) {
    let Some(stored) = read::<StoredKey>(&dir.join(KEY_FILE)) else { return };
    if stored.server == server && stored.account == account {
        return;
    }
    let to = stray_key_path(base, &stored.server, &stored.account);
    if !to.exists() {
        if let Err(e) = crate::persist::write_secret_json(&to, &stored) {
            tracing::warn!("could not set aside another account's entry key: {e}");
            return;
        }
    }
    let _ = std::fs::remove_file(dir.join(KEY_FILE));
}

fn salvaged_key(base: &Path, server: &str, account: &str, shared: Option<&str>) -> Option<SealKey> {
    let mut places = vec![stray_key_path(base, server, account)];
    places.extend(crate::account_folder::folders(base).into_iter().map(|folder| folder.join(KEY_FILE)));
    places
        .iter()
        .filter_map(|path| read::<StoredKey>(path))
        .filter(|stored| stored.server == server && stored.account == account)
        .filter_map(|stored| SealKey::from_text(&stored.key).ok())
        .find(|key| shared.is_none_or(|data| EntryList::open(key, data).is_ok()))
}

fn own_key(base: Option<&Path>, dir: &Path, s: &Session, shared: Option<&str>) -> Option<SealKey> {
    if let Some(base) = base {
        set_aside_foreign_key(base, dir, &s.server, &s.account);
    }
    if let Some(key) = load_key(dir, &s.server, &s.account) {
        return Some(key);
    }
    let key = salvaged_key(base?, &s.server, &s.account, shared)?;
    tracing::info!("found this account's entry key from before accounts had their own folders");
    save_key(dir, &s.server, &s.account, &key);
    Some(key)
}

pub(crate) fn save_key(dir: &Path, server: &str, account: &str, key: &SealKey) {
    let stored = StoredKey { server: server.into(), account: account.into(), key: key.to_text() };
    if let Err(e) = crate::persist::write_secret_json(&dir.join(KEY_FILE), &stored) {
        tracing::warn!("could not save the entry key: {e}");
    }
}

fn update_record(app: &App, edit: impl FnOnce(&mut LocalRecord)) {
    let Some(dir) = app.data_dir() else { return };
    let path = dir.join(LOCAL_FILE);
    let mut record: LocalRecord = read(&path).unwrap_or_default();
    edit(&mut record);
    write(&path, &record);
}

pub fn record_join(app: &App, id: ServerId) {
    update_record(app, |record| {
        record.joined.insert(id, Utc::now());
        record.left.remove(&id);
    });
}

pub fn record_profile_edit(app: &App) {
    set_profile_edited(app, Utc::now());
}

fn set_profile_edited(app: &App, at: DateTime<Utc>) {
    update_record(app, |record| record.profile_edited = Some(at));
}

pub fn record_leave(app: &App, id: ServerId) {
    record_leave_at(app, id, Utc::now());
}

pub fn record_removal(app: &App, id: ServerId, at_ms: Option<i64>) {
    record_leave_at(app, id, removed_at(at_ms, Utc::now()));
}

fn removed_at(at_ms: Option<i64>, now: DateTime<Utc>) -> DateTime<Utc> {
    at_ms.and_then(DateTime::from_timestamp_millis).filter(|at| *at <= now).unwrap_or(now)
}

fn record_leave_at(app: &App, id: ServerId, at: DateTime<Utc>) {
    update_record(app, |record| {
        record.joined.remove(&id);
        record.left.insert(id, at);
    });
}

fn local_record(app: &App) -> LocalRecord {
    app.data_dir().and_then(|dir| read(&dir.join(LOCAL_FILE))).unwrap_or_default()
}

fn joined_before(record: &LocalRecord, id: &ServerId, left_at_ms: i64) -> bool {
    record.joined.get(id).is_none_or(|since| since.timestamp_millis() < left_at_ms)
}

pub(crate) fn joined_here_before(app: &App, id: ServerId, left_at_ms: i64) -> bool {
    joined_before(&local_record(app), &id, left_at_ms)
}

fn left_on_other_devices(app: &App) -> Vec<(ServerId, i64)> {
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return Vec::new() };
    let record = local_record(app);
    let servers = app.servers.lock_or_recover();
    servers
        .iter()
        .filter_map(|(id, state)| state.own_leave_at(me).map(|at| (*id, at)))
        .filter(|(id, at)| joined_before(&record, id, *at))
        .collect()
}

async fn follow_leaves_from_other_devices(handle: &AppHandle, app: &App) {
    let left = left_on_other_devices(app);
    if left.is_empty() {
        return;
    }
    tracing::info!("leaving {} servers here that you left on another device", left.len());
    for (id, at) in left {
        crate::leave_from_another_device(app, handle, id).await;
        record_removal(app, id, Some(at));
    }
    crate::community_sync::refresh_soon(handle);
    let _ = handle.emit("servers-changed", ());
}

fn read_identity(dir: &Path) -> Option<String> {
    use base64::Engine;
    let bytes = commy_core::at_rest::read(&dir.join(IDENTITY_FILE)).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn write_identity(dir: &Path, encoded: &str) -> bool {
    use base64::Engine;
    let bytes = match base64::engine::general_purpose::STANDARD.decode(encoded) {
        Ok(bytes) if decode_identity(encoded).is_some() => bytes,
        _ => {
            tracing::warn!("the shared identity is not a valid key; keeping ours");
            return false;
        }
    };
    let tmp = dir.join(format!("{IDENTITY_FILE}.tmp"));
    let _ = std::fs::remove_file(&tmp);
    let written =
        commy_core::identity::write_private(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, dir.join(IDENTITY_FILE)));
    if let Err(e) = written {
        tracing::warn!("could not write the shared identity: {e}");
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

#[derive(Debug, PartialEq)]
enum IdentityStep {
    Keep,
    UseShared(String),
    Adopt,
    WaitForKey,
    OwnIdentity,
    TakeOver,
}

fn identity_step(local: &EntryList, shared: &EntryList) -> IdentityStep {
    let mine = local.profile.as_ref().map(|p| p.id);
    let theirs = shared.profile.as_ref().map(|p| p.id);
    let (Some(mine), Some(theirs)) = (mine, theirs) else { return IdentityStep::Keep };
    if mine != theirs {
        return if shared.is_empty_list() && !local.is_empty_list() {
            IdentityStep::TakeOver
        } else if !local.is_empty_list() {
            IdentityStep::OwnIdentity
        } else if shared.identity.as_deref().and_then(decode_identity).is_none() {
            IdentityStep::WaitForKey
        } else {
            IdentityStep::Adopt
        };
    }
    let Some(encoded) = &shared.identity else { return IdentityStep::Keep };
    let Some(account) = decode_identity(encoded) else { return IdentityStep::Keep };
    let ours = local.identity.as_deref().and_then(decode_identity);
    if ours.is_some_and(|ours| ours.public() == account.public()) {
        IdentityStep::Keep
    } else {
        IdentityStep::UseShared(encoded.clone())
    }
}

fn local_list(app: &App, dir: &Path) -> EntryList {
    let path = dir.join(LOCAL_FILE);
    let mut record: LocalRecord = read(&path).unwrap_or_default();
    let invites = app.invites.lock_or_recover().clone();
    let mut servers = BTreeMap::new();
    let mut recorded = false;
    for state in app.servers.lock_or_recover().values() {
        let id = state.server.id;
        let Some(ticket) = invites.get(&id) else { continue };
        let since = *record.joined.entry(id).or_insert_with(|| {
            recorded = true;
            Utc::now()
        });
        servers.insert(id, Entry { name: state.server.name.clone(), ticket: ticket.clone(), since });
    }
    if recorded {
        write(&path, &record);
    }
    let profile = app.profile.lock_or_recover().as_ref().map(commy_view::profile::for_list);
    EntryList { profile, profile_at: record.profile_edited, identity: read_identity(dir), servers, left: record.left }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct EntryStatus {
    pub state: String,
    pub detail: String,
    pub servers: usize,
    pub has_key: bool,
    pub held: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct HeldLeave {
    id: ServerId,
    name: String,
    at: DateTime<Utc>,
}

static STATUS: Mutex<Option<EntryStatus>> = Mutex::new(None);
static HELD: Mutex<Vec<HeldLeave>> = Mutex::new(Vec::new());
static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static ASKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ASK_ROUND: AtomicU64 = AtomicU64::new(0);
static ASK_AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn set_status(handle: &AppHandle, state: &str, detail: impl Into<String>, servers: usize, has_key: bool) {
    let held = HELD.lock_or_recover().iter().map(|leave| leave.name.clone()).collect();
    let status = EntryStatus { state: state.into(), detail: detail.into(), servers, has_key, held };
    *STATUS.lock_or_recover() = Some(status.clone());
    let _ = handle.emit("entry-list-changed", status);
}

#[tauri::command]
pub fn entry_list_status() -> EntryStatus {
    STATUS.lock_or_recover().clone().unwrap_or_else(|| EntryStatus { state: "off".into(), ..Default::default() })
}

fn worth_retrying_on_resume(status: &EntryStatus) -> bool {
    matches!(status.state.as_str(), "error" | "waiting")
}

pub fn on_resumed(handle: &AppHandle) {
    if worth_retrying_on_resume(&entry_list_status()) {
        schedule(handle);
    }
}

pub(crate) struct Session {
    pub(crate) server: String,
    pub(crate) token: String,
    pub(crate) account: String,
}

fn signed_in(app: &App) -> Result<(PathBuf, Session), String> {
    let dir = app.data_dir().cloned().ok_or("No data folder")?;
    let s = session(app).ok_or("Sign in first")?;
    if open_folder_is_another_accounts(app, &dir, &s) {
        return Err("This account's data folder isn't open yet".into());
    }
    Ok((dir, s))
}

fn open_folder_is_another_accounts(app: &App, dir: &Path, s: &Session) -> bool {
    let Some(base) = app.base_dir() else { return false };
    let others: Vec<(String, String)> =
        app.account.lock_or_recover().others.iter().map(|o| (o.server.clone(), o.user.id.clone())).collect();
    crate::account_folder::belongs_to_another(base, dir, (&s.server, &s.account), &others)
}

pub(crate) fn session(app: &App) -> Option<Session> {
    let state = app.account.lock_or_recover();
    if !crate::account::is_signed_in(&state) {
        return None;
    }
    Some(Session {
        server: state.signed_in_server.clone()?,
        token: state.token.clone()?,
        account: state.user.as_ref()?.id.clone(),
    })
}

#[derive(Debug, Deserialize)]
pub(crate) struct VaultItem {
    pub(crate) data: Option<String>,
    pub(crate) version: u64,
    #[serde(default)]
    pub(crate) conflict: bool,
}

pub(crate) enum Fetched {
    Item(VaultItem),
    Unsupported,
}

pub(crate) fn account_api(app: &App, s: &Session, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
    app.http.request(method, format!("{}/api/auth/commy/{path}", s.server)).bearer_auth(&s.token)
}

async fn reach(request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
    request.send().await.map_err(|_| "Could not reach your account server".to_string())
}

fn answered(res: &reqwest::Response) -> Result<(), String> {
    if res.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(SIGNED_OUT.to_string());
    }
    if !res.status().is_success() {
        return Err(format!("Your account server answered {}", res.status()));
    }
    Ok(())
}

async fn vault_item(res: reqwest::Response) -> Result<VaultItem, String> {
    res.json().await.map_err(|_| "Your account server sent an invalid reply".to_string())
}

pub(crate) async fn fetch(app: &App, s: &Session, name: &str) -> Result<Fetched, String> {
    let res = reach(account_api(app, s, reqwest::Method::GET, "vault").query(&[("name", name)])).await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Fetched::Unsupported);
    }
    answered(&res)?;
    vault_item(res).await.map(Fetched::Item)
}

pub(crate) enum Put {
    Done,
    Conflict,
}

pub(crate) fn writer() -> String {
    format!("Commy {} ({})", crate::updater::current_version(), std::env::consts::OS)
}

pub(crate) async fn put(app: &App, s: &Session, name: &str, data: String, version: u64) -> Result<Put, String> {
    let body = serde_json::json!({ "name": name, "data": data, "version": version, "writer": writer() });
    let res = reach(account_api(app, s, reqwest::Method::POST, "vault/put").json(&body)).await?;
    if res.status() == reqwest::StatusCode::CONFLICT {
        let item = vault_item(res).await?;
        return Ok(if item.conflict { Put::Conflict } else { Put::Done });
    }
    answered(&res)?;
    Ok(Put::Done)
}

#[derive(Deserialize)]
struct DeviceList {
    devices: Vec<DeviceRow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceRow {
    node_id: String,
}

pub(crate) async fn account_devices(app: &App, s: &Session) -> Result<Vec<String>, String> {
    let res = reach(account_api(app, s, reqwest::Method::GET, "devices")).await?;
    answered(&res)?;
    let list: DeviceList = res.json().await.map_err(|_| "Could not list your devices".to_string())?;
    Ok(list.devices.into_iter().map(|d| d.node_id).collect())
}

pub fn schedule(handle: &AppHandle) {
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        if let Err(e) = sync(&handle).await {
            tracing::warn!("server list sync: {e}");
        }
    });
}

#[tauri::command]
pub async fn entry_list_sync(handle: AppHandle) -> Result<EntryStatus, String> {
    ASK_AGAIN.store(true, Ordering::SeqCst);
    sync(&handle).await?;
    ASK_AGAIN.store(false, Ordering::SeqCst);
    Ok(entry_list_status())
}

async fn sync(handle: &AppHandle) -> Result<(), String> {
    let _guard = SYNC.lock().await;
    let app = handle.state::<App>();
    let Some(dir) = app.data_dir().cloned() else { return Ok(()) };
    let Some(s) = session(&app) else {
        return finish(handle, "off", "Sign in to your Commy account to sync your servers.", 0, false).await;
    };
    if open_folder_is_another_accounts(&app, &dir, &s) {
        tracing::warn!("skipped a server list sync while another account's folder was open");
        return Ok(());
    }
    crate::account_move::move_in_if_due(&app, &dir, &s).await;
    if app.account.lock_or_recover().features.is_some_and(|f| !f.vault) {
        return finish(handle, "unsupported", NO_VAULT, 0, false).await;
    }
    if app.profile.lock_or_recover().is_none() {
        return Ok(());
    }

    let mut generated = false;
    for _ in 0..4 {
        let item = match fetch(&app, &s, VAULT_ITEM).await {
            Ok(Fetched::Item(item)) => item,
            Ok(Fetched::Unsupported) => return finish(handle, "unsupported", NO_VAULT, 0, false).await,
            Err(e) if e == SIGNED_OUT => {
                crate::account::verify_saved_session(handle.clone()).await;
                return Err(e);
            }
            Err(e) => {
                set_status(handle, "error", e.clone(), 0, load_key(&dir, &s.server, &s.account).is_some());
                retry_after_failure(handle);
                return Err(e);
            }
        };
        let key = own_key(app.base_dir().map(|b| b.as_path()), &dir, &s, item.data.as_deref());
        let local = local_list(&app, &dir);

        let (key, shared) = match (key, item.data.as_deref()) {
            (None, None) => {
                let key = SealKey::generate();
                save_key(&dir, &s.server, &s.account, &key);
                generated = true;
                (key, EntryList::default())
            }
            (None, Some(data)) => {
                if let Some(key) = account_copy(&app, &s, data).await {
                    save_key(&dir, &s.server, &s.account, &key);
                    continue;
                }
                if local.servers.is_empty() {
                    set_status(handle, "waiting", approve_hint(&app), 0, false);
                    ask_other_devices(handle);
                } else {
                    set_status(handle, "waiting", REBUILDING, 0, false);
                    rebuild_unless_a_device_answers(handle);
                }
                return Ok(());
            }
            (Some(key), None) => (key, EntryList::default()),
            (Some(key), Some(data)) => match EntryList::open(&key, data) {
                Ok(list) => {
                    escrow(&app, &s, &key).await;
                    (key, list)
                }
                Err(_) => {
                    if let Some(newer) = account_copy(&app, &s, data).await {
                        save_key(&dir, &s.server, &s.account, &newer);
                        continue;
                    }
                    set_status(handle, "waiting", approve_hint(&app), 0, true);
                    ask_other_devices(handle);
                    return Ok(());
                }
            },
        };

        let (after, retry) = identity_part(&app, &dir, &local, &shared, &KEY_WAIT).await;
        let shared = if after == AfterStep::TakeOver { EntryList::default() } else { shared };
        match after {
            AfterStep::Merge | AfterStep::TakeOver => {}
            AfterStep::Announce => crate::settle::use_settled_key(handle).await,
            AfterStep::Wait => {
                set_status(
                    handle,
                    "waiting",
                    "Your other device has not shared your identity yet. Open Commy there and this device follows.",
                    shared.servers.len(),
                    true,
                );
                if retry {
                    schedule_later(handle, KEY_WAIT_RETRY);
                }
                return Ok(());
            }
            AfterStep::StayOut => {
                return finish(
                    handle,
                    "own_identity",
                    "This device already had servers under its own identity, so it keeps them and does not share your list.",
                    shared.servers.len(),
                    true,
                )
                .await;
            }
        }

        follow_leaves_from_other_devices(handle, &app).await;
        let local = local_list(&app, &dir);
        let log = crate::account_log::servers(&app);
        let merged = match &log {
            Some(log) => EntryList::merge(&EntryList::merge(&shared, log), &local),
            None => EntryList::merge(&shared, &local),
        };
        if merged.profile_at != local.profile_at && !same_shared_fields(merged.profile.as_ref(), local.profile.as_ref()) {
            if take_profile_edits(handle, &app, merged.profile.as_ref()) {
                if let Some(at) = merged.profile_at {
                    set_profile_edited(&app, at);
                }
            }
        }
        join_missing(handle, &app, &merged, &local).await;
        leave_departed(handle, &app, &merged, &local).await;
        if let Some(log) = &log {
            crate::account_log::publish_servers(&app, log, &merged);
        }

        if merged == shared && item.data.is_some() {
            return finish(handle, "synced", "", merged.servers.len(), true).await;
        }
        match put(&app, &s, VAULT_ITEM, merged.seal(&key), item.version).await? {
            Put::Done => {
                escrow(&app, &s, &key).await;
                return finish(handle, "synced", "", merged.servers.len(), true).await;
            }
            Put::Conflict => {
                if generated {
                    let _ = std::fs::remove_file(dir.join(KEY_FILE));
                    generated = false;
                }
                continue;
            }
        }
    }
    Err("Your devices kept changing the server list at the same time; it will sync again soon".into())
}

async fn finish(handle: &AppHandle, state: &str, detail: &str, servers: usize, has_key: bool) -> Result<(), String> {
    FAILED_TRIES.store(0, Ordering::SeqCst);
    set_status(handle, state, detail, servers, has_key);
    if state == "synced" {
        crate::read_state::schedule(handle);
        crate::account_log::ensure(handle);
        crate::key_handoff::ensure(handle);
    }
    crate::settle::settle_key(handle).await;
    Ok(())
}

async fn wrapping_key(app: &App, s: &Session) -> Option<SealKey> {
    let hex = crate::account::server_folder_key(app, &s.server, &s.token, commy_net::entry_escrow::LOCK_ID).await.ok()?;
    commy_net::entry_escrow::wrapping_key(&hex)
}

async fn account_copy(app: &App, s: &Session, list: &str) -> Option<SealKey> {
    let Ok(Fetched::Item(VaultItem { data: Some(sealed), .. })) = fetch(app, s, commy_net::entry_escrow::VAULT_ITEM).await else {
        return None;
    };
    let key = commy_net::entry_escrow::unwrap(&wrapping_key(app, s).await?, &sealed)?;
    EntryList::open(&key, list).is_ok().then_some(key)
}

async fn escrow(app: &App, s: &Session, key: &SealKey) {
    let Ok(Fetched::Item(item)) = fetch(app, s, commy_net::entry_escrow::VAULT_ITEM).await else { return };
    let Some(wrapping) = wrapping_key(app, s).await else { return };
    let Some(sealed) = commy_net::entry_escrow::copy_to_keep(&wrapping, item.data.as_deref(), key) else { return };
    if let Err(e) = put(app, s, commy_net::entry_escrow::VAULT_ITEM, sealed, item.version).await {
        tracing::warn!("could not keep the server list key with the account: {e}");
    }
}

const NO_KEY_COPY_HERE: &str = "Your account server cannot keep this choice yet.";
const NO_LIST_KEY_HERE: &str = "This device has no server list key yet";

async fn held_key_copy(app: &App, s: &Session) -> Result<(VaultItem, SealKey), String> {
    let Fetched::Item(item) = fetch(app, s, commy_net::entry_escrow::VAULT_ITEM).await? else { return Err(NO_KEY_COPY_HERE.into()) };
    let wrapping = wrapping_key(app, s).await.ok_or(NO_KEY_COPY_HERE)?;
    Ok((item, wrapping))
}

async fn forget_earlier_key_copies(app: &App, s: &Session) -> Result<(), String> {
    let body = serde_json::json!({ "name": commy_net::entry_escrow::VAULT_ITEM });
    let res = reach(account_api(app, s, reqwest::Method::POST, commy_net::entry_escrow::FORGET_EARLIER_PATH).json(&body)).await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("Your account server cannot clear its older copies of the key yet. Update it, then turn this on again.".into());
    }
    answered(&res)
}

#[tauri::command]
pub async fn entry_list_key_copy(handle: AppHandle) -> Result<bool, String> {
    let app = handle.state::<App>();
    let (_, s) = signed_in(&app)?;
    let (item, wrapping) = held_key_copy(&app, &s).await?;
    Ok(!item.data.is_some_and(|sealed| commy_net::entry_escrow::says_devices_only(&wrapping, &sealed)))
}

#[tauri::command]
pub async fn entry_list_set_key_copy(handle: AppHandle, kept: bool) -> Result<bool, String> {
    let app = handle.state::<App>();
    let (dir, s) = signed_in(&app)?;
    let key = load_key(&dir, &s.server, &s.account).ok_or(NO_LIST_KEY_HERE)?;
    let (item, wrapping) = held_key_copy(&app, &s).await?;
    let sealed = if kept { commy_net::entry_escrow::wrap(&wrapping, &key) } else { commy_net::entry_escrow::devices_only(&wrapping) };
    if let Put::Conflict = put(&app, &s, commy_net::entry_escrow::VAULT_ITEM, sealed, item.version).await? {
        return Err("Another device changed this at the same moment. Try again.".into());
    }
    if !kept {
        forget_earlier_key_copies(&app, &s).await?;
    }
    Ok(kept)
}

const KEY_WAIT_RETRY: std::time::Duration = std::time::Duration::from_secs(120);
const FAILURE_RETRY_SECS: [u64; 3] = [15, 60, 300];

static FAILED_TRIES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static FAILURE_RETRY_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn failure_retry_delay(tries: usize) -> std::time::Duration {
    std::time::Duration::from_secs(FAILURE_RETRY_SECS[tries.min(FAILURE_RETRY_SECS.len() - 1)])
}

fn retry_after_failure(handle: &AppHandle) {
    if FAILURE_RETRY_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let delay = failure_retry_delay(FAILED_TRIES.fetch_add(1, Ordering::SeqCst));
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        tokio::time::sleep(delay).await;
        FAILURE_RETRY_PENDING.store(false, Ordering::SeqCst);
        schedule(&handle);
    });
}

struct KeyWait(std::sync::atomic::AtomicBool);

impl KeyWait {
    fn start(&self) -> bool {
        !self.0.swap(true, Ordering::SeqCst)
    }

    fn done(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

static KEY_WAIT: KeyWait = KeyWait(std::sync::atomic::AtomicBool::new(false));

fn schedule_later(handle: &AppHandle, delay: std::time::Duration) {
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        tokio::time::sleep(delay).await;
        KEY_WAIT.done();
        schedule(&handle);
    });
}

fn keep_held_servers(step: IdentityStep, shared: &EntryList) -> IdentityStep {
    match step {
        IdentityStep::Adopt | IdentityStep::WaitForKey if shared.is_empty_list() => IdentityStep::TakeOver,
        IdentityStep::Adopt | IdentityStep::WaitForKey => IdentityStep::OwnIdentity,
        step => step,
    }
}

async fn identity_part(app: &App, dir: &Path, local: &EntryList, shared: &EntryList, wait: &KeyWait) -> (AfterStep, bool) {
    let step = identity_step(local, shared);
    let holds = !app.servers.lock_or_recover().is_empty();
    let step = if holds { keep_held_servers(step, shared) } else { step };
    let after = take_identity_step(app, dir, step, shared).await;
    let retry = after == AfterStep::Wait && wait.start();
    (after, retry)
}

#[derive(Debug, PartialEq)]
enum AfterStep {
    Merge,
    TakeOver,
    Announce,
    Wait,
    StayOut,
}

async fn take_identity_step(app: &App, dir: &Path, step: IdentityStep, shared: &EntryList) -> AfterStep {
    let swap = match step {
        IdentityStep::Keep => return AfterStep::Merge,
        IdentityStep::WaitForKey => return AfterStep::Wait,
        IdentityStep::OwnIdentity => return AfterStep::StayOut,
        IdentityStep::TakeOver => return AfterStep::TakeOver,
        IdentityStep::UseShared(encoded) => {
            let swap = app.signing.write().await;
            if !write_identity(dir, &encoded) {
                return AfterStep::Merge;
            }
            swap
        }
        IdentityStep::Adopt => {
            let swap = app.signing.write().await;
            if !adopt_identity(app, dir, shared) {
                return AfterStep::Wait;
            }
            swap
        }
    };
    if let Err(e) = crate::settle::settle_loaded_key(app, &swap) {
        tracing::warn!("could not load the account's identity: {e}");
        return AfterStep::Wait;
    }
    AfterStep::Announce
}

fn adopt_identity(app: &App, dir: &Path, shared: &EntryList) -> bool {
    let (Some(profile), Some(identity)) = (shared.profile.clone(), shared.identity.as_deref()) else { return false };
    if !write_identity(dir, identity) {
        return false;
    }
    let node = app.node_hex.lock_or_recover().clone();
    *app.profile.lock_or_recover() = Some(UserProfile { node, ..profile });
    app.persist_profile();
    true
}

async fn opened_account_list(app: &App, dir: &Path, s: &Session) -> Result<Option<EntryList>, String> {
    let Fetched::Item(item) = fetch(app, s, VAULT_ITEM).await? else { return Ok(None) };
    let Some(data) = item.data.as_deref() else { return Ok(None) };
    let own = own_key(app.base_dir().map(|b| b.as_path()), dir, s, Some(data));
    if let Some(list) = own.and_then(|key| EntryList::open(&key, data).ok()) {
        return Ok(Some(list));
    }
    let Some(key) = account_copy(app, s, data).await else { return Ok(None) };
    save_key(dir, &s.server, &s.account, &key);
    Ok(EntryList::open(&key, data).ok())
}

#[tauri::command]
pub async fn adopt_account_profile(handle: AppHandle) -> Result<Option<UserProfile>, String> {
    let app = handle.state::<App>();
    if let Some(profile) = app.profile.lock_or_recover().clone() {
        return Ok(Some(profile));
    }
    let adopted = {
        let _guard = SYNC.lock().await;
        let (dir, s) = signed_in(&app)?;
        crate::account_move::move_in_if_due(&app, &dir, &s).await;
        let Some(shared) = opened_account_list(&app, &dir, &s).await? else { return Ok(None) };
        let swap = app.signing.write().await;
        if !adopt_identity(&app, &dir, &shared) {
            return Ok(None);
        }
        crate::settle::settle_loaded_key(&app, &swap).map_err(|e| format!("could not load the account's identity: {e}"))?;
        app.profile.lock_or_recover().clone()
    };
    crate::settle::use_settled_key(&handle).await;
    schedule(&handle);
    Ok(adopted)
}

fn same_shared_fields(a: Option<&UserProfile>, b: Option<&UserProfile>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => commy_view::profile::shared_fields_match(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn take_profile_edits(handle: &AppHandle, app: &App, shared: Option<&UserProfile>) -> bool {
    let Some(shared) = shared else { return false };
    let updated = {
        let mut current = app.profile.lock_or_recover();
        let Some(profile) = current.as_mut() else { return false };
        if profile.id != shared.id {
            return false;
        }
        commy_view::profile::take_shared_fields(profile, shared);
        profile.clone()
    };
    app.persist_profile();
    let _ = handle.emit("profile-changed", &updated);
    true
}

fn left_here_after(local: &EntryList, id: &ServerId, entry: &Entry) -> bool {
    local.left.get(id).is_some_and(|at| *at >= entry.since)
}

async fn join_from_list(handle: &AppHandle, app: &App, id: ServerId, entry: &Entry) -> bool {
    let Ok(mut ticket) = ServerTicket::decode(&entry.ticket) else { return false };
    if let Some(owner) = crate::account_log::shared_owner(app, id) {
        ticket.owner = Some(owner);
    }
    match crate::join_ticket(app, handle, ticket).await {
        Ok(_) => {
            record_join(app, id);
            true
        }
        Err(e) => {
            tracing::warn!("could not join {} from your server list: {e}", entry.name);
            false
        }
    }
}

async fn join_missing(handle: &AppHandle, app: &App, merged: &EntryList, local: &EntryList) {
    let present: Vec<ServerId> = app.servers.lock_or_recover().keys().copied().collect();
    for (id, entry) in &merged.servers {
        if present.contains(id) || left_here_after(local, id, entry) {
            continue;
        }
        join_from_list(handle, app, *id, entry).await;
    }
}

pub fn departed(merged: &EntryList, local: &EntryList) -> Vec<(ServerId, DateTime<Utc>)> {
    local
        .servers
        .iter()
        .filter_map(|(id, entry)| merged.left.get(id).filter(|at| **at > entry.since).map(|at| (*id, *at)))
        .collect()
}

fn held_leaves(gone: &[(ServerId, DateTime<Utc>)], local: &EntryList) -> Vec<HeldLeave> {
    if !is_mass_leave(gone.len()) {
        return Vec::new();
    }
    gone.iter()
        .map(|(id, at)| HeldLeave { id: *id, name: local.servers.get(id).map(|e| e.name.clone()).unwrap_or_default(), at: *at })
        .collect()
}

async fn leave_departed(handle: &AppHandle, app: &App, merged: &EntryList, local: &EntryList) {
    let gone = departed(merged, local);
    let held = held_leaves(&gone, local);
    let holding = !held.is_empty();
    if holding {
        tracing::warn!("your server list asks this device to leave {} servers at once; waiting for you to confirm", held.len());
    }
    *HELD.lock_or_recover() = held;
    if gone.is_empty() || holding {
        return;
    }
    for (id, at) in gone {
        crate::leave_from_another_device(app, handle, id).await;
        record_leave_at(app, id, at);
    }
    let _ = handle.emit("servers-changed", ());
}

#[tauri::command]
pub async fn entry_list_answer_held(handle: AppHandle, leave: bool) -> Result<EntryStatus, String> {
    let app = handle.state::<App>();
    let held = std::mem::take(&mut *HELD.lock_or_recover());
    for HeldLeave { id, at, .. } in held {
        if leave {
            crate::leave_from_another_device(&app, &handle, id).await;
            record_leave_at(&app, id, at);
        } else {
            record_join(&app, id);
        }
    }
    let _ = handle.emit("servers-changed", ());
    sync(&handle).await?;
    Ok(entry_list_status())
}

async fn earlier_copies(app: &App, s: &Session, name: &str) -> Result<EarlierCopies, String> {
    let path = commy_net::entry_list::EARLIER_PATH;
    let res = reach(account_api(app, s, reqwest::Method::GET, path).query(&[("name", name)])).await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("Your account server does not keep earlier server lists yet.".into());
    }
    answered(&res)?;
    res.json().await.map_err(|_| "Your account server sent an invalid reply".to_string())
}

async fn keys_that_may_open(app: &App, dir: &Path, s: &Session) -> Vec<SealKey> {
    let mut keys: Vec<SealKey> = load_key(dir, &s.server, &s.account).into_iter().collect();
    let Some(wrapping) = wrapping_key(app, s).await else { return keys };
    let current = match fetch(app, s, commy_net::entry_escrow::VAULT_ITEM).await {
        Ok(Fetched::Item(VaultItem { data: Some(sealed), .. })) => vec![sealed],
        _ => Vec::new(),
    };
    let earlier = earlier_copies(app, s, commy_net::entry_escrow::VAULT_ITEM).await.unwrap_or_default();
    for sealed in current.into_iter().chain(earlier.items.into_iter().map(|copy| copy.data)) {
        if let Some(key) = commy_net::entry_escrow::unwrap(&wrapping, &sealed) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

fn present_servers(app: &App) -> BTreeSet<ServerId> {
    app.servers.lock_or_recover().keys().copied().collect()
}

#[tauri::command]
pub async fn entry_list_earlier(handle: AppHandle) -> Result<Vec<EarlierView>, String> {
    let app = handle.state::<App>();
    let (dir, s) = signed_in(&app)?;
    let copies = earlier_copies(&app, &s, VAULT_ITEM).await?;
    let keys = keys_that_may_open(&app, &dir, &s).await;
    Ok(commy_net::entry_list::earlier_views(&copies.items, &keys, &present_servers(&app)))
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct BroughtBack {
    pub joined: Vec<String>,
    pub failed: Vec<String>,
}

#[tauri::command]
pub async fn entry_list_bring_back(handle: AppHandle, version: u64) -> Result<BroughtBack, String> {
    let app = handle.state::<App>();
    let (dir, s) = signed_in(&app)?;
    let copies = earlier_copies(&app, &s, VAULT_ITEM).await?;
    let copy = copies.items.iter().find(|copy| copy.version == version).ok_or("That earlier list is gone. Open the list again.")?;
    let keys = keys_that_may_open(&app, &dir, &s).await;
    let list = commy_net::entry_list::open_with_any(&keys, &copy.data).ok_or("None of your keys open that earlier list.")?;
    let mut result = BroughtBack::default();
    for (id, entry) in list.missing_from(&present_servers(&app)) {
        if join_from_list(&handle, &app, id, entry).await {
            result.joined.push(entry.name.clone());
        } else {
            result.failed.push(entry.name.clone());
        }
    }
    let _ = handle.emit("servers-changed", ());
    schedule(&handle);
    Ok(result)
}

#[cfg(desktop)]
fn device_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "Commy desktop".into())
}

#[cfg(target_os = "android")]
fn device_name() -> String {
    ["ro.product.marketname", "ro.product.model"]
        .iter()
        .filter_map(|prop| std::process::Command::new("getprop").arg(prop).output().ok())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| "Android phone or tablet".into())
}

#[cfg(target_os = "ios")]
fn device_name() -> String {
    "iPhone or iPad".into()
}

const REBUILD_AFTER: std::time::Duration = std::time::Duration::from_secs(20);
const REBUILDING: &str = "Opening your servers from your account.";
const OPEN_ANOTHER_DEVICE: &str =
    "Open Commy on one of your other devices signed in to this account and choose Allow there, or enter your recovery code.";

fn approve_hint(app: &App) -> String {
    match crate::key_handoff::own_node(app) {
        Some(node) => format!(
            "Open Commy on one of your other devices and choose Allow when it shows the code {}, or enter your recovery code.",
            commy_net::key_handoff::code(&node.public())
        ),
        None => OPEN_ANOTHER_DEVICE.into(),
    }
}

fn ask_round() -> Option<u64> {
    let busy = ASKING.swap(true, Ordering::SeqCst);
    let fresh = ASK_AGAIN.swap(false, Ordering::SeqCst);
    (!busy || fresh).then(|| ASK_ROUND.fetch_add(1, Ordering::SeqCst) + 1)
}

fn still_current(round: u64) -> bool {
    ASK_ROUND.load(Ordering::SeqCst) == round
}

fn ask_other_devices(handle: &AppHandle) {
    let Some(round) = ask_round() else { return };
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        let result = ask(&handle).await;
        if !still_current(round) {
            if matches!(result, Ok(Asked::Got)) {
                schedule(&handle);
            }
            return;
        }
        ASKING.store(false, Ordering::SeqCst);
        let detail = match result {
            Ok(Asked::Got) => return schedule(&handle),
            Ok(Asked::NobodyHasKey) => "None of your devices has the key to your server list. Enter your recovery code, or start a new list from this device.".to_string(),
            Ok(Asked::Alone) => {
                crate::settle::settle_key(&handle).await;
                ALONE.to_string()
            }
            Ok(Asked::NoAnswer) => {
                let app = handle.state::<App>();
                format!("None of your other devices allowed this one yet. {}", approve_hint(&app))
            }
            Err(e) => e,
        };
        set_status(&handle, "waiting", detail, 0, false);
        if KEY_WAIT.start() {
            schedule_later(&handle, KEY_WAIT_RETRY);
        }
    });
}

fn rebuild_unless_a_device_answers(handle: &AppHandle) {
    let Some(round) = ask_round() else { return };
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        let answered = tokio::time::timeout(REBUILD_AFTER, ask(&handle)).await;
        if !still_current(round) {
            if matches!(answered, Ok(Ok(Asked::Got))) {
                schedule(&handle);
            }
            return;
        }
        ASKING.store(false, Ordering::SeqCst);
        if matches!(answered, Ok(Ok(Asked::Got))) {
            return schedule(&handle);
        }
        if let Err(e) = start_new_list(&handle).await {
            tracing::warn!("could not rebuild the server list from this device: {e}");
            let app = handle.state::<App>();
            set_status(&handle, "waiting", approve_hint(&app), 0, false);
        }
    });
}

enum Asked {
    Got,
    NoAnswer,
    NobodyHasKey,
    Alone,
}

const ALONE: &str = "No other device is linked to your account. Enter your recovery code instead.";

async fn ask(handle: &AppHandle) -> Result<Asked, String> {
    let app = handle.state::<App>();
    if app.data_dir().is_none() {
        return Ok(Asked::NoAnswer);
    }
    let (dir, s) = signed_in(&app)?;
    let node = crate::key_handoff::own_node(&app).ok_or("This install has no device key yet")?;
    let me = node.public().to_hex();
    if !crate::account::ensure_linked(&app).await {
        return Err("This device isn't linked to your account yet. Check your connection, then press Sync now.".into());
    }
    let others: Vec<String> = account_devices(&app, &s).await?.into_iter().filter(|d| *d != me).collect();
    if others.is_empty() {
        return Ok(Asked::Alone);
    }
    let url = crate::sync_link::url();
    let endpoint = app.net.lock().await.as_ref().map(|n| n.endpoint());
    if url.is_none() && endpoint.is_none() {
        return Err("Still connecting".into());
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel(others.len() + 1);
    if let Some(url) = url {
        let (tx, account, name) = (tx.clone(), s.account.clone(), device_name());
        crate::account_session::spawn(async move {
            let got = crate::key_handoff::ask(&url, &account, &node, &name).await;
            let _ = tx.send(Ok(got.map_or(EntryKeyReply::Denied, |key| EntryKeyReply::Key(key.to_text())))).await;
        });
    }
    if let Some(endpoint) = endpoint {
        let request = EntryKeyRequest { server: s.server.clone(), account: s.account.clone(), device_name: device_name() };
        for other in others {
            let (endpoint, request, tx) = (endpoint.clone(), request.clone(), tx.clone());
            crate::account_session::spawn(async move {
                let reply = commy_net::entry_key::request(endpoint, &other, &request).await;
                let _ = tx.send(reply).await;
            });
        }
    }
    drop(tx);
    let list = match fetch(&app, &s, VAULT_ITEM).await {
        Ok(Fetched::Item(item)) => item.data,
        _ => None,
    };
    let mut keyless = true;
    while let Some(reply) = rx.recv().await {
        match reply {
            Ok(EntryKeyReply::Key(text)) => {
                let opens = |key: &SealKey| list.as_deref().is_none_or(|data| EntryList::open(key, data).is_ok());
                if let Some(key) = SealKey::from_text(&text).ok().filter(opens) {
                    save_key(&dir, &s.server, &s.account, &key);
                    return Ok(Asked::Got);
                }
                tracing::info!("ignored a server list key that does not open this account's list");
            }
            Ok(EntryKeyReply::Unknown) => {}
            _ => keyless = false,
        }
    }
    Ok(if keyless { Asked::NobodyHasKey } else { Asked::NoAnswer })
}

static NEXT_ASK: AtomicU64 = AtomicU64::new(1);

struct OpenPrompt {
    device: IdentityKey,
    reply: tokio::sync::oneshot::Sender<EntryKeyReply>,
}

static PENDING: Mutex<BTreeMap<u64, OpenPrompt>> = Mutex::new(BTreeMap::new());

#[derive(Debug, Clone, Serialize)]
struct KeyAskView {
    id: u64,
    device_name: String,
    code: String,
}

pub async fn run_entry_key_requests(handle: AppHandle, mut asks: tokio::sync::mpsc::UnboundedReceiver<EntryKeyAsk>) {
    while let Some(ask) = asks.recv().await {
        let handle = handle.clone();
        crate::account_session::spawn(async move {
            let reply = match answer(&handle, ask.peer, &ask.request).await {
                Some((id, asked)) => {
                    let answered = tokio::time::timeout(commy_net::entry_key::ANSWER_TIMEOUT, asked).await;
                    close_prompt(&handle, id);
                    answered.ok().and_then(Result::ok).unwrap_or(EntryKeyReply::Denied)
                }
                None => EntryKeyReply::Unknown,
            };
            let _ = ask.reply.send(reply);
        });
    }
}

async fn answer(handle: &AppHandle, peer: [u8; 32], request: &EntryKeyRequest) -> Option<(u64, tokio::sync::oneshot::Receiver<EntryKeyReply>)> {
    let same_account = session(&handle.state::<App>()).is_some_and(|s| request.server == s.server && request.account == s.account);
    if !same_account {
        return None;
    }
    prompt_own_device(handle, &request.device_name, IdentityKey(peer)).await
}

pub(crate) async fn prompt_own_device(handle: &AppHandle, device_name: &str, device: IdentityKey) -> Option<(u64, tokio::sync::oneshot::Receiver<EntryKeyReply>)> {
    let app = handle.state::<App>();
    let (dir, s) = signed_in(&app).ok()?;
    if !account_devices(&app, &s).await.ok()?.contains(&device.to_hex()) {
        tracing::warn!("a device outside this account asked for the server list key");
        return None;
    }
    load_key(&dir, &s.server, &s.account)?;
    let id = NEXT_ASK.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = tokio::sync::oneshot::channel();
    PENDING.lock_or_recover().insert(id, OpenPrompt { device, reply: tx });
    let view = KeyAskView { id, device_name: commy_net::key_handoff::clean_name(device_name), code: commy_net::key_handoff::code(&device) };
    crate::tray::show_main_window(handle);
    let _ = handle.emit("entry-key-request", view);
    Some((id, rx))
}

pub(crate) fn prompt_is_open(id: u64) -> bool {
    PENDING.lock_or_recover().contains_key(&id)
}

pub(crate) fn close_prompt(handle: &AppHandle, id: u64) {
    if PENDING.lock_or_recover().remove(&id).is_some() {
        let _ = handle.emit("entry-key-request-closed", id);
    }
}

pub(crate) fn close_prompts_for(handle: &AppHandle, device: &IdentityKey) {
    let ids: Vec<u64> = PENDING.lock_or_recover().iter().filter(|(_, open)| open.device == *device).map(|(id, _)| *id).collect();
    for id in ids {
        close_prompt(handle, id);
    }
}

#[tauri::command]
pub fn answer_entry_key_request(app: tauri::State<'_, App>, id: u64, allow: bool) -> Result<(), String> {
    let sender = PENDING.lock_or_recover().remove(&id).ok_or("That request has expired")?.reply;
    let reply = if allow {
        let (dir, s) = signed_in(&app)?;
        EntryKeyReply::Key(load_key(&dir, &s.server, &s.account).ok_or("This device has no server list key")?.to_text())
    } else {
        EntryKeyReply::Denied
    };
    let _ = sender.send(reply);
    Ok(())
}

#[tauri::command]
pub fn entry_list_recovery_code(app: tauri::State<'_, App>) -> Result<String, String> {
    let (dir, s) = signed_in(&app)?;
    let key = load_key(&dir, &s.server, &s.account).ok_or(NO_LIST_KEY_HERE)?;
    Ok(key.to_text())
}

#[tauri::command]
pub async fn entry_list_use_recovery_code(handle: AppHandle, code: String) -> Result<EntryStatus, String> {
    let app = handle.state::<App>();
    let (dir, s) = signed_in(&app)?;
    let key = SealKey::from_text(code.trim()).map_err(|_| "That is not a recovery code".to_string())?;
    if let Fetched::Item(VaultItem { data: Some(data), .. }) = fetch(&app, &s, VAULT_ITEM).await? {
        EntryList::open(&key, &data)?;
    }
    save_key(&dir, &s.server, &s.account, &key);
    sync(&handle).await?;
    Ok(entry_list_status())
}

#[tauri::command]
pub async fn entry_list_start_over(handle: AppHandle) -> Result<EntryStatus, String> {
    start_new_list(&handle).await?;
    Ok(entry_list_status())
}

async fn start_new_list(handle: &AppHandle) -> Result<(), String> {
    {
        let _guard = SYNC.lock().await;
        let app = handle.state::<App>();
        let (dir, s) = signed_in(&app)?;
        if load_key(&dir, &s.server, &s.account).is_some() {
            return Err("This device already has the key to your server list".into());
        }
        let Fetched::Item(item) = fetch(&app, &s, VAULT_ITEM).await? else {
            return Err(NO_VAULT.into());
        };
        let key = SealKey::generate();
        match put(&app, &s, VAULT_ITEM, local_list(&app, &dir).seal(&key), item.version).await? {
            Put::Done => save_key(&dir, &s.server, &s.account, &key),
            Put::Conflict => return Err("Another device changed your server list just now. Try again.".into()),
        }
    }
    sync(handle).await
}

pub fn forget() {
    *STATUS.lock_or_recover() = None;
    HELD.lock_or_recover().clear();
    ASKING.store(false, Ordering::SeqCst);
    FAILED_TRIES.store(0, Ordering::SeqCst);
    FAILURE_RETRY_PENDING.store(false, Ordering::SeqCst);
    KEY_WAIT.done();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_now_starts_a_fresh_ask_even_while_one_is_waiting() {
        ASKING.store(false, Ordering::SeqCst);
        let first = ask_round().expect("the first ask starts");
        assert!(ask_round().is_none(), "a second ask waits for the first");
        ASK_AGAIN.store(true, Ordering::SeqCst);
        let fresh = ask_round().expect("Sync now starts a fresh ask");
        assert!(fresh > first);
        assert!(!still_current(first), "the earlier ask no longer speaks for this device");
        assert!(still_current(fresh));
        ASKING.store(false, Ordering::SeqCst);
    }

    #[test]
    fn a_removal_counts_from_when_it_happened_not_when_a_late_device_heard_it() {
        let now = Utc::now();
        let kicked = now - chrono::Duration::minutes(2);
        assert_eq!(removed_at(Some(kicked.timestamp_millis()), now).timestamp_millis(), kicked.timestamp_millis());
        assert_eq!(removed_at(None, now), now);
        let future = now + chrono::Duration::minutes(5);
        assert_eq!(removed_at(Some(future.timestamp_millis()), now), now, "a clock ahead of ours never wins");
    }
    use chrono::Duration;
    use commy_core::Identity;

    fn entry(name: &str, since: DateTime<Utc>) -> Entry {
        Entry { name: name.into(), ticket: format!("commy{name}"), since }
    }

    #[test]
    fn a_leave_on_another_device_leaves_here_unless_this_device_joined_since() {
        let t0 = Utc::now();
        let (gone, rejoined, kept) = (ServerId::new(), ServerId::new(), ServerId::new());
        let local = EntryList {
            servers: BTreeMap::from([
                (gone, entry("gone", t0)),
                (rejoined, entry("rejoined", t0 + Duration::seconds(10))),
                (kept, entry("kept", t0)),
            ]),
            ..Default::default()
        };
        let elsewhere = EntryList {
            left: BTreeMap::from([(gone, t0 + Duration::seconds(5)), (rejoined, t0 + Duration::seconds(5))]),
            ..Default::default()
        };
        let merged = EntryList::merge(&elsewhere, &local);
        assert_eq!(departed(&merged, &local), vec![(gone, t0 + Duration::seconds(5))]);
        assert!(departed(&local, &local).is_empty());
    }

    #[test]
    fn one_or_two_leaves_go_ahead_but_three_at_once_wait_for_the_person() {
        let t0 = Utc::now();
        let ids: Vec<ServerId> = (0..4).map(|_| ServerId::new()).collect();
        let local = EntryList {
            servers: ids.iter().enumerate().map(|(i, id)| (*id, entry(&format!("s{i}"), t0))).collect(),
            ..Default::default()
        };
        let leaves = |n: usize| -> Vec<(ServerId, DateTime<Utc>)> { ids[..n].iter().map(|id| (*id, t0 + Duration::seconds(5))).collect() };
        assert!(held_leaves(&leaves(2), &local).is_empty());
        let held = held_leaves(&leaves(3), &local);
        assert_eq!(held.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["s0", "s1", "s2"]);
        assert!(held.iter().all(|h| h.at == t0 + Duration::seconds(5)));
    }

    #[test]
    fn a_server_left_here_rejoins_when_another_device_joined_it_later() {
        let t0 = Utc::now();
        let id = ServerId::new();
        let local = EntryList { left: BTreeMap::from([(id, t0)]), ..Default::default() };
        assert!(left_here_after(&local, &id, &entry("old", t0 - Duration::seconds(1))));
        assert!(left_here_after(&local, &id, &entry("same", t0)));
        assert!(!left_here_after(&local, &id, &entry("rejoined", t0 + Duration::seconds(1))));
        assert!(!left_here_after(&EntryList::default(), &id, &entry("never left", t0)));
    }

    #[test]
    fn writes_name_the_build_that_made_them() {
        let label = writer();
        assert!(label.starts_with("Commy "));
        assert!(label.ends_with(&format!("({})", std::env::consts::OS)));
    }

    #[test]
    fn merge_keeps_both_sides_and_honours_later_leaves() {
        let t0 = Utc::now();
        let (a, b, c) = (ServerId::new(), ServerId::new(), ServerId::new());
        let shared = EntryList {
            servers: BTreeMap::from([(a, entry("a", t0)), (b, entry("b", t0))]),
            ..Default::default()
        };
        let local = EntryList {
            servers: BTreeMap::from([(c, entry("c", t0))]),
            left: BTreeMap::from([(b, t0 + Duration::seconds(5))]),
            ..Default::default()
        };
        let merged = EntryList::merge(&shared, &local);
        assert!(merged.servers.contains_key(&a));
        assert!(!merged.servers.contains_key(&b), "left after joining");
        assert!(merged.servers.contains_key(&c));

        let rejoined = EntryList { servers: BTreeMap::from([(b, entry("b", t0 + Duration::seconds(9)))]), ..Default::default() };
        assert!(EntryList::merge(&merged, &rejoined).servers.contains_key(&b));
        let stale = EntryList { servers: BTreeMap::from([(b, entry("b", t0))]), ..Default::default() };
        assert!(!EntryList::merge(&merged, &stale).servers.contains_key(&b));
    }

    #[test]
    fn the_shared_identity_wins() {
        let shared = EntryList { profile: Some(UserProfile::new("first")), identity: Some("aWQ=".into()), ..Default::default() };
        let local = EntryList { profile: Some(UserProfile::new("second")), identity: Some("b3RoZXI=".into()), ..Default::default() };
        let merged = EntryList::merge(&shared, &local);
        assert_eq!(merged.profile.unwrap().username, "first");
        assert_eq!(merged.identity.as_deref(), Some("aWQ="));
        let merged = EntryList::merge(&EntryList::default(), &local);
        assert_eq!(merged.profile.unwrap().username, "second");
        assert_eq!(merged.identity.as_deref(), Some("b3RoZXI="));
    }

    fn shared_identity(identity: &Identity) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(data_encoding::HEXLOWER.encode(&identity.to_bytes()))
    }

    #[test]
    fn the_first_device_to_sync_publishes_the_missing_key() {
        let account = UserProfile::new("account");
        let shared = EntryList { profile: Some(account.clone()), ..Default::default() };
        let first = shared_identity(&Identity::generate());
        let local = EntryList { profile: Some(account.clone()), identity: Some(first.clone()), ..Default::default() };
        assert_eq!(EntryList::merge(&shared, &local).identity, Some(first.clone()));

        let published = EntryList::merge(&shared, &local);
        let second = EntryList { identity: Some(shared_identity(&Identity::generate())), ..local.clone() };
        assert_eq!(EntryList::merge(&published, &second).identity, Some(first));

        let stranger = EntryList { profile: Some(UserProfile::new("other")), ..second };
        assert_eq!(EntryList::merge(&shared, &stranger).identity, None);
    }

    #[test]
    fn devices_take_the_account_key_only_when_there_is_one() {
        let account = UserProfile::new("account");
        let key = Identity::generate();
        let ours = Identity::generate();
        let list = |profile: &UserProfile, identity: Option<&Identity>| EntryList {
            profile: Some(profile.clone()),
            identity: identity.map(shared_identity),
            ..Default::default()
        };
        let shared = list(&account, Some(&key));

        assert_eq!(identity_step(&list(&account, Some(&key)), &shared), IdentityStep::Keep);
        assert_eq!(identity_step(&list(&account, Some(&ours)), &list(&account, None)), IdentityStep::Keep);
        assert_eq!(identity_step(&list(&account, Some(&ours)), &EntryList::default()), IdentityStep::Keep);
        assert_eq!(
            identity_step(&list(&account, Some(&ours)), &shared),
            IdentityStep::UseShared(shared_identity(&key))
        );
        assert_eq!(identity_step(&list(&account, None), &shared), IdentityStep::UseShared(shared_identity(&key)));

        let device = UserProfile::new("new device");
        assert_eq!(identity_step(&list(&device, Some(&ours)), &shared), IdentityStep::Adopt);
        assert_eq!(identity_step(&list(&device, Some(&ours)), &list(&account, None)), IdentityStep::WaitForKey);
        let damaged = EntryList { identity: Some("bm90IGEga2V5".into()), ..shared.clone() };
        assert_eq!(identity_step(&list(&device, Some(&ours)), &damaged), IdentityStep::WaitForKey);
        assert_eq!(identity_step(&list(&account, Some(&ours)), &damaged), IdentityStep::Keep, "never a damaged key");
        let busy = EntryList {
            servers: BTreeMap::from([(ServerId::new(), entry("mine", Utc::now()))]),
            ..list(&device, Some(&ours))
        };
        assert_eq!(identity_step(&busy, &shared), IdentityStep::TakeOver);
        let started_elsewhere = EntryList {
            servers: BTreeMap::from([(ServerId::new(), entry("theirs", Utc::now()))]),
            ..shared.clone()
        };
        assert_eq!(identity_step(&busy, &started_elsewhere), IdentityStep::OwnIdentity);
    }

    #[test]
    fn a_device_with_servers_takes_over_a_list_started_empty_elsewhere() {
        let ours = Identity::generate();
        let mine = EntryList {
            profile: Some(UserProfile::new("desktop")),
            identity: Some(shared_identity(&ours)),
            servers: BTreeMap::from([(ServerId::new(), entry("mine", Utc::now()))]),
            ..Default::default()
        };
        let fresh = EntryList::fresh("from the browser", &Identity::generate());
        assert_eq!(identity_step(&mine, &fresh), IdentityStep::TakeOver);
        let merged = EntryList::merge(&EntryList::default(), &mine);
        assert_eq!(merged.identity, mine.identity);
        assert_eq!(merged.profile, mine.profile);
        assert_eq!(merged.servers, mine.servers);
        let newcomer = EntryList { profile: fresh.profile.clone(), identity: fresh.identity.clone(), ..Default::default() };
        assert_eq!(identity_step(&newcomer, &merged), IdentityStep::Adopt);
    }

    #[test]
    fn the_shared_key_is_written_for_this_user_only() {
        let dir = std::env::temp_dir().join(format!("commy-entry-identity-{}-{:x}", std::process::id(), rand_tag()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(IDENTITY_FILE);
        std::fs::write(&path, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let key = Identity::generate();
        assert!(write_identity(&dir, &shared_identity(&key)));
        let loaded = commy_core::identity::load_or_create(&dir).unwrap();
        assert_eq!(loaded.public(), key.public());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(!write_identity(&dir, "bm90IGEga2V5"));
        assert!(!write_identity(&dir, "%%%"));
        assert_eq!(commy_core::identity::load_or_create(&dir).unwrap().public(), key.public());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn rand_tag() -> u128 {
        std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
    }

    fn new_device(tag: &str, profile: &UserProfile) -> (App, std::path::PathBuf, Identity) {
        let dir = std::env::temp_dir().join(format!("commy-entry-step-{tag}-{}-{:x}", std::process::id(), rand_tag()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = App::default();
        app.data_dir.set(dir.clone()).unwrap();
        *app.profile.lock().unwrap() = Some(profile.clone());
        *app.node_hex.lock().unwrap() = Some("ab".repeat(32));
        app.mark_key_unsettled();
        app.reload_identity().unwrap();
        assert!(app.hold_unsettled_key(true, std::time::Duration::from_secs(120)));
        let ours = app.identity().unwrap();
        (app, dir, ours)
    }

    fn list_of(profile: &UserProfile, identity: Option<&Identity>) -> EntryList {
        EntryList { profile: Some(profile.clone()), identity: identity.map(shared_identity), ..Default::default() }
    }

    fn file_key(dir: &Path) -> commy_core::IdentityKey {
        commy_core::identity::load_or_create(dir).unwrap().public()
    }

    #[tokio::test]
    async fn the_same_person_switches_to_the_account_key_and_settles() {
        let account = UserProfile::new("account");
        let key = Identity::generate();
        let (app, dir, ours) = new_device("shared", &account);
        let shared = list_of(&account, Some(&key));
        let step = identity_step(&list_of(&account, Some(&ours)), &shared);
        assert_eq!(step, IdentityStep::UseShared(shared_identity(&key)));

        assert_eq!(take_identity_step(&app, &dir, step, &shared).await, AfterStep::Announce);
        assert_eq!(file_key(&dir), key.public());
        assert_eq!(app.identity().unwrap().public(), key.public(), "signs with it now");
        assert_eq!(app.profile.lock().unwrap().as_ref().unwrap().identity, Some(key.public()));
        assert!(app.key_settled() && !app.key_marked_unsettled());
        let _ = std::fs::remove_dir_all(&dir);

        let (app, dir, ours) = new_device("damaged", &account);
        let step = IdentityStep::UseShared("bm90IGEga2V5".into());
        assert_eq!(take_identity_step(&app, &dir, step, &shared).await, AfterStep::Merge);
        assert_eq!(file_key(&dir), ours.public());
        assert!(!app.key_settled() && app.key_marked_unsettled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_new_device_becomes_the_account_with_its_key() {
        let account = UserProfile::new("account");
        let key = Identity::generate();
        let device = UserProfile::new("device");
        let (app, dir, ours) = new_device("adopt", &device);
        let shared = list_of(&account, Some(&key));
        let step = identity_step(&list_of(&device, Some(&ours)), &shared);
        assert_eq!(step, IdentityStep::Adopt);

        assert_eq!(take_identity_step(&app, &dir, step, &shared).await, AfterStep::Announce);
        let profile = app.profile.lock().unwrap().clone().unwrap();
        assert_eq!((profile.id, profile.identity), (account.id, Some(key.public())));
        assert_eq!(profile.node, Some("ab".repeat(32)), "with this device's node");
        assert_eq!(file_key(&dir), key.public());
        assert!(app.key_settled() && !app.key_marked_unsettled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_new_device_without_the_account_key_waits_as_itself() {
        let account = UserProfile::new("account");
        let device = UserProfile::new("device");
        let (app, dir, ours) = new_device("wait", &device);
        let shared = list_of(&account, None);
        let step = identity_step(&list_of(&device, Some(&ours)), &shared);
        assert_eq!(step, IdentityStep::WaitForKey);
        assert_eq!(take_identity_step(&app, &dir, step, &shared).await, AfterStep::Wait);
        assert_eq!(take_identity_step(&app, &dir, IdentityStep::Adopt, &shared).await, AfterStep::Wait);
        assert_eq!(app.profile.lock().unwrap().as_ref().unwrap().id, device.id);
        assert_eq!(file_key(&dir), ours.public());
        assert!(!app.key_settled() && app.key_marked_unsettled(), "still held back");

        assert_eq!(take_identity_step(&app, &dir, IdentityStep::Keep, &shared).await, AfterStep::Merge);
        assert_eq!(take_identity_step(&app, &dir, IdentityStep::OwnIdentity, &shared).await, AfterStep::StayOut);
        assert_eq!(file_key(&dir), ours.public());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_unfinished_syncs_retry_when_the_app_comes_back() {
        let status = |state: &str| EntryStatus { state: state.into(), ..Default::default() };
        assert!(worth_retrying_on_resume(&status("error")));
        assert!(worth_retrying_on_resume(&status("waiting")));
        assert!(!worth_retrying_on_resume(&status("synced")));
        assert!(!worth_retrying_on_resume(&status("off")));
    }

    #[test]
    fn failed_syncs_back_off_and_then_hold_steady() {
        let secs: Vec<u64> = (0..5).map(|n| failure_retry_delay(n).as_secs()).collect();
        assert_eq!(secs, [15, 60, 300, 300, 300]);
    }

    #[test]
    fn one_retry_waits_for_the_account_key_at_a_time() {
        let wait = KeyWait(std::sync::atomic::AtomicBool::new(false));
        assert!(wait.start());
        assert!(!wait.start(), "a retry is already on its way");
        assert!(!wait.start());
        wait.done();
        assert!(wait.start(), "once it ran, the next wait schedules another");
    }

    #[tokio::test]
    async fn syncs_waiting_for_the_account_key_schedule_one_retry() {
        let account = UserProfile::new("account");
        let device = UserProfile::new("device");
        let (app, dir, ours) = new_device("retry", &device);
        let local = list_of(&device, Some(&ours));
        let shared = list_of(&account, None);
        let wait = KeyWait(std::sync::atomic::AtomicBool::new(false));

        assert_eq!(identity_part(&app, &dir, &local, &local, &wait).await, (AfterStep::Merge, false));
        assert_eq!(identity_part(&app, &dir, &local, &shared, &wait).await, (AfterStep::Wait, true));
        assert_eq!(identity_part(&app, &dir, &local, &shared, &wait).await, (AfterStep::Wait, false));
        assert_eq!(identity_part(&app, &dir, &local, &shared, &wait).await, (AfterStep::Wait, false));
        wait.done();
        assert_eq!(identity_part(&app, &dir, &local, &shared, &wait).await, (AfterStep::Wait, true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_this_account_left_on_another_device_is_left_here_unless_joined_here_since() {
        let me = UserProfile::new("me");
        let (app, dir, _) = new_device("left-elsewhere", &me);
        let owner = UserProfile::new("owner");
        let server = commy_core::Server::new("old test server", owner.id);
        let sid = server.id;
        let mut state = commy_core::ServerState::new(server);
        state.apply(commy_core::ServerEvent::MemberJoin { server: sid, profile: me.clone() }).unwrap();
        let left_at = Utc::now() - Duration::minutes(5);
        let leave = commy_core::SignedEvent::sign(sid, me.id, left_at.timestamp_millis(), commy_core::ServerEvent::MemberLeave { server: sid, user: me.id }, &Identity::generate());
        assert_eq!(state.apply_own(&leave), Ok(true));
        app.servers.lock().unwrap().insert(sid, state);
        update_record(&app, |record| {
            record.joined.insert(sid, left_at - Duration::days(30));
        });
        assert_eq!(left_on_other_devices(&app), vec![(sid, left_at.timestamp_millis())]);
        assert!(joined_here_before(&app, sid, left_at.timestamp_millis()));
        record_join(&app, sid);
        assert!(left_on_other_devices(&app).is_empty(), "joined again here after that leave");
        assert!(!joined_here_before(&app, sid, left_at.timestamp_millis()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_server_made_before_its_invite_keeps_the_device_from_adopting_the_browser_list() {
        let device = UserProfile::new("desktop");
        let (app, dir, _) = new_device("held", &device);
        let server = commy_core::Server::new("made offline", device.id);
        let sid = server.id;
        app.servers.lock().unwrap().insert(sid, commy_core::ServerState::new(server));
        let local = local_list(&app, &dir);
        assert!(local.servers.is_empty(), "no invite yet, so it is not listed");
        let browser = EntryList::fresh("from the browser", &Identity::generate());
        assert_eq!(identity_step(&local, &browser), IdentityStep::Adopt);
        let wait = KeyWait(std::sync::atomic::AtomicBool::new(false));
        assert_eq!(identity_part(&app, &dir, &local, &browser, &wait).await, (AfterStep::TakeOver, false));
        let elsewhere = EntryList {
            servers: BTreeMap::from([(ServerId::new(), entry("theirs", Utc::now()))]),
            ..browser.clone()
        };
        assert_eq!(identity_part(&app, &dir, &local, &elsewhere, &wait).await, (AfterStep::StayOut, false));
        assert_eq!(app.profile.lock().unwrap().as_ref().map(|p| p.id), Some(device.id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn switching_to_the_account_key_signs_our_work_again_before_settling() {
        let account = UserProfile::new("account");
        let key = Identity::generate();
        let (app, dir, ours) = new_device("resign", &account);
        let server = commy_core::Server::new("s", account.id);
        let (sid, channel) = (server.id, server.channels[0].id);
        let mut state = commy_core::ServerState::new(server);
        state.profiles.insert(account.id, app.profile.lock().unwrap().clone().unwrap());
        let mut message = commy_core::Message::new(channel, account.id, "written while held");
        message.sign(sid, &ours);
        let create = commy_core::ServerEvent::MessageCreate { message: message.clone() };
        state.apply(create.clone()).unwrap();
        app.servers.lock().unwrap().insert(sid, state);
        app.outbox.lock().unwrap().note_local(sid, &create, false);

        let shared = list_of(&account, Some(&key));
        let step = identity_step(&list_of(&account, Some(&ours)), &shared);
        assert_eq!(take_identity_step(&app, &dir, step, &shared).await, AfterStep::Announce);
        assert!(app.key_settled());
        let state = app.servers.lock().unwrap()[&sid].clone();
        assert!(state.message(message.id).unwrap().verify(sid, &key.public()));
        assert_eq!(state.identity_of(account.id), Some(key.public()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_newest_edit_of_the_same_identity_wins() {
        let t0 = Utc::now();
        let mut older = UserProfile::new("ferris");
        let mut newer = older.clone();
        newer.display_name = Some("Ferris the Crab".into());
        let shared = EntryList { profile: Some(older.clone()), profile_at: Some(t0), ..Default::default() };
        let local = EntryList { profile: Some(newer.clone()), profile_at: Some(t0 + Duration::seconds(1)), ..Default::default() };
        assert_eq!(EntryList::merge(&shared, &local).profile, Some(newer.clone()));
        let stale = EntryList { profile: Some(older.clone()), profile_at: Some(t0 - Duration::seconds(1)), ..Default::default() };
        let shared = EntryList { profile: Some(newer.clone()), profile_at: Some(t0), ..Default::default() };
        assert_eq!(EntryList::merge(&shared, &stale).profile, Some(newer));
        older.id = commy_core::UserId::new();
        let other = EntryList { profile: Some(older), profile_at: Some(t0 + Duration::days(1)), ..Default::default() };
        assert_eq!(EntryList::merge(&shared, &other).profile, shared.profile);
    }

    #[test]
    fn sealed_lists_reveal_nothing_and_need_the_key() {
        let key = SealKey::generate();
        let list = EntryList {
            profile: Some(UserProfile::new("ferris")),
            servers: BTreeMap::from([(ServerId::new(), entry("Pixel Pioneers", Utc::now()))]),
            ..Default::default()
        };
        let sealed = list.seal(&key);
        assert!(!sealed.contains("Pixel") && !sealed.contains("ferris"));
        assert_eq!(EntryList::open(&key, &sealed).unwrap(), list);
        assert!(EntryList::open(&SealKey::generate(), &sealed).is_err());
    }

    #[test]
    fn keys_belong_to_one_account() {
        let dir = std::env::temp_dir().join(format!("commy-entry-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key = SealKey::generate();
        save_key(&dir, "https://commy.chat", "acct-1", &key);
        assert_eq!(load_key(&dir, "https://commy.chat", "acct-1"), Some(key));
        assert_eq!(load_key(&dir, "https://commy.chat", "acct-2"), None);
        assert_eq!(load_key(&dir, "https://other.example", "acct-1"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn session_for(account: &str) -> Session {
        Session { server: "https://commy.chat".into(), token: "t".into(), account: account.into() }
    }

    fn scratch_base(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("commy-salvage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    fn open_folder(base: &Path, account: &str) -> PathBuf {
        let dir = crate::account_folder::folder(base, "https://commy.chat", account);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_key_left_in_the_old_profile_reaches_the_account_it_names() {
        let base = scratch_base("unclaimed");
        let unclaimed = base.join("accounts").join("unclaimed");
        std::fs::create_dir_all(&unclaimed).unwrap();
        let key = SealKey::generate();
        save_key(&unclaimed, "https://commy.chat", "acct-1", &key);

        let other = open_folder(&base, "acct-2");
        assert_eq!(own_key(Some(&base), &other, &session_for("acct-2"), None), None);

        let dir = open_folder(&base, "acct-1");
        let sealed = EntryList::default().seal(&key);
        assert_eq!(own_key(Some(&base), &dir, &session_for("acct-1"), Some(&sealed)), Some(key.clone()));
        assert_eq!(load_key(&dir, "https://commy.chat", "acct-1"), Some(key));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_found_key_must_open_the_accounts_server_list() {
        let base = scratch_base("check");
        let unclaimed = base.join("accounts").join("unclaimed");
        std::fs::create_dir_all(&unclaimed).unwrap();
        save_key(&unclaimed, "https://commy.chat", "acct-1", &SealKey::generate());
        let dir = open_folder(&base, "acct-1");
        let sealed = EntryList::default().seal(&SealKey::generate());
        assert_eq!(own_key(Some(&base), &dir, &session_for("acct-1"), Some(&sealed)), None);
        assert_eq!(load_key(&dir, "https://commy.chat", "acct-1"), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn another_accounts_key_is_set_aside_for_it_instead_of_overwritten() {
        let base = scratch_base("foreign");
        let key = SealKey::generate();
        let claimed = open_folder(&base, "acct-2");
        save_key(&claimed, "https://commy.chat", "acct-1", &key);
        assert_eq!(own_key(Some(&base), &claimed, &session_for("acct-2"), None), None);
        assert!(!claimed.join(KEY_FILE).exists());
        save_key(&claimed, "https://commy.chat", "acct-2", &SealKey::generate());

        let dir = open_folder(&base, "acct-1");
        assert_eq!(own_key(Some(&base), &dir, &session_for("acct-1"), None), Some(key));
        let _ = std::fs::remove_dir_all(&base);
    }
}
