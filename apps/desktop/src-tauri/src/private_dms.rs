use crate::lock_or_recover::LockOrRecover;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::Utc;
use commy_core::{at_rest, DmMessage, Identity, IdentityKey, UserId, UserProfile};
use commy_net::private_dm::{self, Keeper, Opened, Privacy};
use commy_net::private_backup::{self, BackupDue, BackupKey, BackupState};
use commy_net::private_group::MailboxItem;
use commy_net::private_history;
use commy_net::DmEnvelope;
use commy_privacy::DeviceKey;
use commy_sync::key_directory::{self, KeyAsk, KeyDirectoryError};
use commy_sync::{SyncClient, SyncEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::App;
use crate::{dm_sync, sync_link};

pub const FILE: &str = "private-device.bin";
const WAITING_RECHECK_MS: i64 = 5 * 60 * 1000;
const OWN_LIST_EVERY_MS: i64 = 15 * 60 * 1000;
const COPY_AT_MOST: usize = 5_000;
pub(crate) const APPEND_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

struct Mailbox {
    url: String,
    device: DeviceKey,
    task: tauri::async_runtime::JoinHandle<()>,
}

static MAILBOX: Mutex<Option<Mailbox>> = Mutex::new(None);
static OWN_CHECKED_MS: Mutex<i64> = Mutex::new(0);

struct Held {
    dir: PathBuf,
    keeper: Keeper,
    save_key: [u8; 32],
}

const NOT_OFFERED: &str = "Private conversations aren't available in this version.";
static KEEPER: Mutex<Option<Held>> = Mutex::new(None);
static TENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn save_key(identity: &Identity) -> [u8; 32] {
    private_dm::save_key(identity)
}

fn load(dir: &std::path::Path, identity: &Identity) -> Keeper {
    let me = identity.public();
    let path = dir.join(FILE);
    match at_rest::read(&path) {
        Ok(bytes) => match Keeper::load(&bytes, &save_key(identity)) {
            Ok(keeper) if keeper.me() == me => keeper,
            Ok(_) => {
                tracing::info!("the private conversation keys on this device belong to another identity; starting fresh");
                Keeper::new(me)
            }
            Err(e) => {
                tracing::warn!("could not read the private conversation keys on this device: {e}");
                Keeper::new(me)
            }
        },
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("could not read the private conversation keys on this device: {e}");
            }
            Keeper::new(me)
        }
    }
}

pub(crate) fn with_keeper<R>(app: &App, f: impl FnOnce(&mut Keeper) -> R) -> Option<R> {
    let dir = app.data_dir()?.clone();
    let identity = app.identity()?;
    let me = identity.public();
    let mut held = KEEPER.lock_or_recover();
    if held.as_ref().is_none_or(|held| held.dir != dir || held.keeper.me() != me) {
        *held = Some(Held { keeper: load(&dir, &identity), dir, save_key: save_key(&identity) });
    }
    held.as_mut().map(|held| f(&mut held.keeper))
}

pub(crate) fn with_loaded_keeper<R>(f: impl FnOnce(&mut Keeper) -> R) -> Option<R> {
    KEEPER.lock_or_recover().as_mut().map(|held| f(&mut held.keeper))
}

pub(crate) fn save_loaded() {
    let saved = {
        let held = KEEPER.lock_or_recover();
        let Some(held) = held.as_ref() else { return };
        match held.keeper.save(&held.save_key) {
            Ok(bytes) => (held.dir.join(FILE), bytes),
            Err(e) => {
                tracing::warn!("could not save the private conversation keys: {e}");
                return;
            }
        }
    };
    if let Err(e) = crate::persist::write_secret(&saved.0, &saved.1) {
        tracing::warn!("could not save the private conversation keys: {e}");
    }
}

pub(crate) fn save(app: &App) {
    let Some(identity) = app.identity() else { return };
    let saved = {
        let held = KEEPER.lock_or_recover();
        let Some(held) = held.as_ref().filter(|held| held.keeper.me() == identity.public()) else { return };
        match held.keeper.save(&save_key(&identity)) {
            Ok(bytes) => (held.dir.join(FILE), bytes),
            Err(e) => {
                tracing::warn!("could not save the private conversation keys: {e}");
                return;
            }
        }
    };
    if app.data_dir().is_none() {
        return;
    }
    if let Err(e) = crate::persist::write_secret(&saved.0, &saved.1) {
        tracing::warn!("could not save the private conversation keys: {e}");
    }
}

pub fn forget() {
    *KEEPER.lock_or_recover() = None;
    *OWN_CHECKED_MS.lock_or_recover() = 0;
    if let Some(old) = MAILBOX.lock_or_recover().take() {
        old.task.abort();
    }
}

pub fn private_on(app: &App) -> bool {
    with_keeper(app, |keeper| keeper.private_on()).unwrap_or(false)
}

pub fn set_private(handle: &AppHandle, on: bool) -> bool {
    let app = handle.state::<App>();
    if with_keeper(&app, |keeper| keeper.set_private(on)).is_none() {
        return false;
    }
    save(&app);
    tend(handle);
    true
}

pub fn privacy_with(app: &App, partner: UserId) -> Privacy {
    if !private_dm::OFFERED {
        return Privacy::Plain;
    }
    let Some(key) = dm_sync::partner_key(app, partner) else {
        return match with_keeper(app, |keeper| keeper.own_setting()) {
            None | Some(Some(false)) => Privacy::Plain,
            Some(Some(true)) => Privacy::OlderApp,
            Some(None) => Privacy::WaitingForUs,
        };
    };
    with_keeper(app, |keeper| keeper.privacy_with(&key)).unwrap_or(Privacy::Plain)
}

pub(crate) async fn know_own(app: &App) {
    let Some(me) = app.identity().map(|identity| identity.public()) else { return };
    if with_keeper(app, |keeper| keeper.own_known()).unwrap_or(true) {
        return;
    }
    match sync_link::url() {
        Some(url) => {
            claim_into(app, &url, me, &[]).await;
        }
        None if sync_link::absent() => {
            with_keeper(app, |keeper| keeper.note_claimed(&me, None, now_ms()));
        }
        None => {}
    }
}

pub fn state_name(privacy: Privacy) -> &'static str {
    match privacy {
        Privacy::Plain => "plain",
        Privacy::Private => "private",
        Privacy::WaitingForThem => "waiting_for_them",
        Privacy::WaitingForUs => "waiting_for_us",
        Privacy::OlderApp => "older_app",
    }
}

pub fn tend(handle: &AppHandle) {
    if sync_link::url().is_none() {
        return;
    }
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        let Ok(_tending) = TENDING.try_lock() else { return };
        let app = handle.state::<App>();
        if !private_dm::OFFERED && private_on(&app) {
            with_keeper(&app, |keeper| keeper.set_private(false));
            save(&app);
        }
        let before = private_on(&app);
        if private_dm::OFFERED {
            publish_own(&app).await;
        }
        refresh_own_list(&app).await;
        if private_dm::OFFERED {
            meet_own_devices(&app).await;
        }
        watch_mailbox(&handle);
        copy_history(&app).await;
        back_up(&app).await;
        if private_on(&app) != before {
            handle.emit("private-dms-changed", serde_json::Value::Null).ok();
        }
    });
}

async fn publish_own(app: &App) {
    let (Some(url), Some(identity)) = (sync_link::url(), app.identity()) else { return };
    let now = now_ms();
    if !with_keeper(app, |keeper| keeper.publish_due(now)).unwrap_or(false) {
        return;
    }
    match publish_now(app, &url, &identity, now).await {
        Ok(left) => tracing::info!(left, "published this device's keys for private conversations"),
        Err(why) => {
            let wait_ms = with_keeper(app, |keeper| keeper.publish_failed(now)).unwrap_or(private_dm::PUBLISH_RETRY_FIRST_MS);
            tracing::info!("{why}; trying again in {} min", wait_ms / 60_000);
        }
    }
}

async fn publish_now(app: &App, url: &str, identity: &Identity, now: i64) -> Result<u32, String> {
    let me = identity.public();
    let ask = KeyAsk { account: me.0, devices: Vec::new() };
    let fetched = match key_directory::claim(url, &[ask]).await {
        Ok(answers) => answers.into_iter().find(|answer| answer.account == me.0).and_then(|answer| answer.found),
        Err(KeyDirectoryError::TooOld) => return Err("the sync service does not keep device keys yet".into()),
        Err(e) => return Err(format!("could not fetch our own device list: {e:?}")),
    };
    let pending = match with_keeper(app, |keeper| keeper.upload(identity, fetched.as_deref(), now)) {
        Some(Ok(pending)) => pending,
        Some(Err(e)) => return Err(format!("could not prepare our device keys: {e}")),
        None => return Err("signed out before our device keys were ready".into()),
    };
    save(app);
    let bytes = pending.upload.to_bytes().map_err(|e| format!("could not encode our device keys: {e}"))?;
    let left = key_directory::publish(url, bytes).await.map_err(|e| format!("the sync service did not take this device's keys: {e:?}"))?;
    with_keeper(app, |keeper| keeper.published(pending, left, now));
    save(app);
    Ok(left)
}

pub(crate) async fn meet_own_devices(app: &App) {
    let Some(me) = app.identity().map(|identity| identity.public()) else { return };
    let missing = with_keeper(app, |keeper| keeper.missing_sessions(&me).0).unwrap_or_default();
    if missing.is_empty() {
        return;
    }
    let Some(url) = sync_link::url() else { return };
    claim_into(app, &url, me, &missing).await;
}

pub(crate) async fn claim_into(app: &App, url: &str, account: IdentityKey, devices: &[DeviceKey]) -> bool {
    let ask = KeyAsk { account: account.0, devices: devices.iter().map(|device| device.0).collect() };
    let found = match key_directory::claim(url, &[ask]).await {
        Ok(answers) => answers.into_iter().find(|answer| answer.account == account.0).and_then(|answer| answer.found),
        Err(KeyDirectoryError::TooOld) => None,
        Err(e) => {
            tracing::debug!("could not fetch device keys: {e:?}");
            return false;
        }
    };
    let now = now_ms();
    with_keeper(app, |keeper| {
        let keys = keeper.note_claimed(&account, found.as_deref(), now);
        keeper.start_sessions(&account, &keys);
    });
    save(app);
    true
}

pub(crate) fn partner_url(app: &App, partner: UserId) -> Option<String> {
    dm_sync::partner_sync(app, partner).or_else(sync_link::url)
}

pub(crate) async fn refresh_partner(app: &App, partner: UserId, key: IdentityKey) {
    let Some(url) = partner_url(app, partner) else {
        if sync_link::absent() {
            with_keeper(app, |keeper| keeper.note_claimed(&key, None, now_ms()));
        }
        return;
    };
    let missing = with_keeper(app, |keeper| keeper.missing_sessions(&key).1).unwrap_or_default();
    if claim_into(app, &url, key, &missing).await {
        let still = with_keeper(app, |keeper| keeper.missing_sessions(&key).1).unwrap_or_default();
        if !still.is_empty() && still != missing {
            claim_into(app, &url, key, &still).await;
        }
    }
}

pub async fn prepare(app: &App, partner: UserId) -> Privacy {
    if !private_dm::OFFERED {
        return Privacy::Plain;
    }
    know_own(app).await;
    let Some(key) = dm_sync::partner_key(app, partner) else { return privacy_with(app, partner) };
    let now = now_ms();
    let (privacy, checked, missing) = with_keeper(app, |keeper| {
        (keeper.privacy_with(&key), keeper.partner_checked_ms(&key), keeper.missing_sessions(&key).1)
    })
    .unwrap_or((Privacy::Plain, None, Vec::new()));
    let fresh_for = match privacy {
        Privacy::WaitingForThem | Privacy::WaitingForUs | Privacy::OlderApp => WAITING_RECHECK_MS,
        _ => private_dm::PARTNER_FRESH_MS,
    };
    let stale = checked.is_none_or(|at| now - at >= fresh_for);
    let wants_sessions = privacy == Privacy::Private && !missing.is_empty();
    if stale || wants_sessions {
        refresh_partner(app, partner, key).await;
        meet_own_devices(app).await;
    }
    with_keeper(app, |keeper| keeper.privacy_with(&key)).unwrap_or(Privacy::Plain)
}

pub async fn outgoing(app: &App, partner: UserId, envelope: DmEnvelope) -> Option<DmEnvelope> {
    if !commy_view::dms::syncable(&envelope.message) || private_dm::is_private(&envelope.message) {
        return Some(envelope);
    }
    match prepare(app, partner).await {
        Privacy::Plain => Some(envelope),
        Privacy::OlderApp => {
            tracing::info!("sending a regular message to {partner}: they are on an app without private conversations");
            Some(envelope)
        }
        privacy @ (Privacy::WaitingForThem | Privacy::WaitingForUs) => {
            tracing::info!("holding a message for {partner}: private conversations are {}", state_name(privacy));
            None
        }
        Privacy::Private => {
            let (Some(identity), Some(key)) = (app.identity(), dm_sync::partner_key(app, partner)) else { return None };
            let node = app.node_hex.lock_or_recover().clone().unwrap_or_default();
            let sealed = with_keeper(app, |keeper| keeper.seal(&identity, &node, &key, &envelope));
            save(app);
            match sealed {
                Some(Ok(sealed)) => Some(sealed),
                Some(Err(e)) => {
                    tracing::info!("could not seal a private message yet: {e}");
                    None
                }
                None => None,
            }
        }
    }
}

pub fn is_private(envelope: &DmEnvelope) -> bool {
    private_dm::is_private(&envelope.message)
}

fn open_now(app: &App, envelope: &DmEnvelope) -> Opened {
    let opened = with_keeper(app, |keeper| keeper.open(envelope)).unwrap_or(Opened::Unreadable);
    if matches!(opened, Opened::Private(_)) {
        save(app);
    }
    opened
}

fn already_have(app: &App, envelope: &DmEnvelope, partner: UserId) -> bool {
    app.dms.lock_or_recover().conversation(partner).iter().any(|message| message.id == envelope.message.id)
}

fn conversation_of(app: &App, envelope: &DmEnvelope) -> UserId {
    let me = app.profile.lock_or_recover().as_ref().map(|profile| profile.id);
    if Some(envelope.message.from) == me {
        envelope.message.to
    } else {
        envelope.message.from
    }
}

fn unreadable(app: &App, envelope: &DmEnvelope) {
    let partner = conversation_of(app, envelope);
    if !already_have(app, envelope, partner) {
        tracing::info!("a private message from {partner} could not be opened on this device");
    }
}

fn learned_their_setting(handle: &AppHandle, partner: UserId) {
    handle.emit("private-dms-changed", serde_json::json!({ "user": partner.to_string() })).ok();
}

pub fn open_then(handle: &AppHandle, envelope: DmEnvelope, then: impl FnOnce(DmEnvelope) + Send + 'static) {
    if !is_private(&envelope) {
        then(envelope);
        return;
    }
    let app = handle.state::<App>();
    match open_now(&app, &envelope) {
        Opened::Plain(plain) => then(plain),
        Opened::Private(inner) => then(inner),
        Opened::Unreadable => unreadable(&app, &envelope),
        Opened::NeedsList(sender) => {
            let handle = handle.clone();
            crate::account_session::spawn(async move {
                if let Some(inner) = open_after_refresh(&handle, envelope, sender).await {
                    then(inner);
                }
            });
        }
    }
}

pub async fn open(handle: &AppHandle, envelope: DmEnvelope) -> Option<DmEnvelope> {
    if !is_private(&envelope) {
        return Some(envelope);
    }
    let app = handle.state::<App>();
    match open_now(&app, &envelope) {
        Opened::Plain(plain) => Some(plain),
        Opened::Private(inner) => Some(inner),
        Opened::Unreadable => {
            unreadable(&app, &envelope);
            None
        }
        Opened::NeedsList(sender) => open_after_refresh(handle, envelope, sender).await,
    }
}

async fn open_after_refresh(handle: &AppHandle, envelope: DmEnvelope, sender: IdentityKey) -> Option<DmEnvelope> {
    let app = handle.state::<App>();
    let me = app.identity()?.public();
    let partner = conversation_of(&app, &envelope);
    let url = if sender == me { sync_link::url() } else { partner_url(&app, partner) }?;
    claim_into(&app, &url, sender, &[]).await;
    learned_their_setting(handle, partner);
    match open_now(&app, &envelope) {
        Opened::Private(inner) => Some(inner),
        Opened::Plain(plain) => Some(plain),
        _ => {
            unreadable(&app, &envelope);
            None
        }
    }
}

#[tauri::command]
pub fn private_dms_on(app: tauri::State<'_, App>) -> bool {
    private_dm::OFFERED && private_on(&app)
}

#[tauri::command]
pub fn privacy_mode_offered() -> bool {
    private_dm::OFFERED
}

#[tauri::command]
pub fn set_private_dms(handle: AppHandle, on: bool) -> Result<bool, String> {
    if !private_dm::OFFERED && on {
        return Err(NOT_OFFERED.into());
    }
    if !set_private(&handle, on) {
        return Err("sign in first to change this".into());
    }
    handle.emit("private-dms-changed", serde_json::Value::Null).ok();
    Ok(on)
}

#[tauri::command]
pub async fn dm_privacy(app: tauri::State<'_, App>, user_id: String) -> Result<&'static str, String> {
    let partner: UserId = user_id.parse().map_err(|_| "unknown person".to_string())?;
    if !private_dm::OFFERED {
        return Ok(private_dm::HIDDEN_STATE);
    }
    Ok(state_name(prepare(&app, partner).await))
}

async fn refresh_own_list(app: &App) {
    let now = now_ms();
    {
        let mut checked = OWN_CHECKED_MS.lock_or_recover();
        if now - *checked < OWN_LIST_EVERY_MS {
            return;
        }
        *checked = now;
    }
    let (Some(url), Some(identity)) = (sync_link::url(), app.identity()) else { return };
    claim_into(app, &url, identity.public(), &[]).await;
}

fn watch_mailbox(handle: &AppHandle) {
    let app = handle.state::<App>();
    let (Some(url), Some(device)) = (sync_link::url(), with_keeper(&app, |keeper| keeper.device_key())) else { return };
    let mut live = MAILBOX.lock_or_recover();
    if live.as_ref().is_some_and(|live| live.url == url && live.device == device && !live.task.inner().is_finished()) {
        return;
    }
    if let Some(old) = live.take() {
        old.task.abort();
    }
    let task = crate::account_session::spawn(read_mailbox(handle.clone(), url.clone(), device));
    *live = Some(Mailbox { url, device, task });
}

async fn read_mailbox(handle: AppHandle, url: String, device: DeviceKey) {
    let keys = private_history::mailbox(&device);
    let stream = keys.id;
    let (client, mut events) = SyncClient::spawn(url);
    client.follow_tail(keys, 0, Some(private_history::MAILBOX_TAIL));
    while let Some(event) = events.recv().await {
        if let SyncEvent::Entry { stream: from, plain, .. } = event {
            if from == stream {
                take_mailbox(&handle, &plain);
            }
        }
    }
}

fn take_mailbox(handle: &AppHandle, sealed: &[u8]) {
    let app = handle.state::<App>();
    match with_keeper(&app, |keeper| keeper.open_mailbox(sealed)).unwrap_or(MailboxItem::Nothing) {
        MailboxItem::History(plain) => {
            save(&app);
            take_history(handle, &plain);
        }
        MailboxItem::SenderKey(group) => {
            save(&app);
            crate::private_groups::key_arrived(handle, group);
        }
        MailboxItem::NeedsList(account) => {
            let (handle, sealed) = (handle.clone(), sealed.to_vec());
            crate::account_session::spawn(async move {
                let app = handle.state::<App>();
                let me = app.identity().map(|identity| identity.public());
                let url = match me == Some(account) {
                    true => sync_link::url(),
                    false => crate::private_groups::url_of_account(&app, &account),
                };
                let Some(url) = url else { return };
                claim_into(&app, &url, account, &[]).await;
                let again = with_keeper(&app, |keeper| keeper.open_mailbox(&sealed)).unwrap_or(MailboxItem::Nothing);
                match again {
                    MailboxItem::History(plain) => {
                        save(&app);
                        take_history(&handle, &plain);
                    }
                    MailboxItem::SenderKey(group) => {
                        save(&app);
                        crate::private_groups::key_arrived(&handle, group);
                    }
                    _ => {}
                }
            });
        }
        MailboxItem::Nothing => {}
    }
}

fn take_history(handle: &AppHandle, plain: &[u8]) {
    if let Some(chunk) = private_history::decode(plain) {
        if let Some(partner) = apply_chunk(handle, chunk) {
            tracing::info!("copied private messages with {partner} from another of our devices");
        }
    }
}

fn apply_chunk(handle: &AppHandle, chunk: private_history::HistoryChunk) -> Option<UserId> {
    let app = handle.state::<App>();
    let partner = chunk.partner.id;
    let me = app.profile.lock_or_recover().as_ref().map(|profile| profile.id)?;
    if partner == me {
        return None;
    }
    let changed = {
        let mut dms = app.dms.lock_or_recover();
        let mut changed = dms.remember_contact(chunk.partner);
        for message in chunk.messages {
            let ours = message.from == me && message.to == partner;
            let theirs = message.from == partner && message.to == me;
            if ours || theirs {
                changed |= dms.apply(partner, message);
            }
        }
        changed
    };
    if !changed {
        return None;
    }
    app.persist_dms();
    handle.emit("dm-changed", partner.to_string()).ok();
    Some(partner)
}

fn private_conversations(app: &App) -> Vec<(UserProfile, Vec<DmMessage>)> {
    let partners = app.dms.lock_or_recover().partners();
    partners
        .into_iter()
        .filter_map(|partner| {
            let key = dm_sync::partner_key(app, partner)?;
            let private = private_dm::OFFERED && with_keeper(app, |keeper| keeper.privacy_with(&key) == Privacy::Private).unwrap_or(false);
            if !private {
                return None;
            }
            let profile = dm_sync::partner_profile(app, partner)?;
            let dms = app.dms.lock_or_recover();
            let all = dms.conversation(partner);
            let recent = all[all.len().saturating_sub(COPY_AT_MOST)..].to_vec();
            Some((profile, recent))
        })
        .collect()
}

async fn copy_history(app: &App) {
    let targets = with_keeper(app, |keeper| keeper.copy_targets()).unwrap_or_default();
    if targets.is_empty() {
        return;
    }
    let Some(url) = sync_link::url() else { return };
    let chunks: Vec<Vec<u8>> = private_conversations(app)
        .iter()
        .flat_map(|(profile, messages)| private_history::chunks(profile, messages))
        .collect();
    for target in targets {
        if copy_to(app, &url, target, &chunks).await {
            with_keeper(app, |keeper| keeper.mark_copied(target));
            save(app);
            tracing::info!(chunks = chunks.len(), "copied private conversations to a newly added device");
        }
    }
}

async fn copy_to(app: &App, url: &str, target: DeviceKey, chunks: &[Vec<u8>]) -> bool {
    if chunks.is_empty() {
        return true;
    }
    let keys = private_history::mailbox(&target);
    let stream = keys.id;
    let (client, _events) = SyncClient::spawn(url.to_string());
    client.follow_tail(keys, 0, Some(0));
    for chunk in chunks {
        let sealed = with_keeper(app, |keeper| keeper.seal_for_own_device(target, chunk));
        save(app);
        let Some(Ok(sealed)) = sealed else { return false };
        match tokio::time::timeout(APPEND_WAIT, client.append(stream, sealed)).await {
            Ok(Ok(_)) => {}
            _ => {
                tracing::info!("could not leave private history for a newly added device; trying again later");
                return false;
            }
        }
    }
    true
}

const RESTORE_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

async fn back_up(app: &App) {
    let now = now_ms();
    let Some((due, key)) = with_keeper(app, |keeper| (keeper.backup_due(now), keeper.backup().map(|backup| backup.key.clone()))) else { return };
    let (Some(key), Some(url)) = (key, sync_link::url()) else { return };
    if due == BackupDue::Nothing {
        return;
    }
    let chunks: Vec<Vec<u8>> = private_conversations(app)
        .iter()
        .flat_map(|(profile, messages)| match due {
            BackupDue::Since(since) => private_history::chunks(profile, &private_backup::written_since(messages, since)),
            _ => private_history::chunks(profile, messages),
        })
        .collect();
    if !chunks.is_empty() && !write_backup(&url, &key, &chunks).await {
        return;
    }
    with_keeper(app, |keeper| keeper.backup_written(due, now));
    save(app);
    tracing::info!(parts = chunks.len(), "backed up private conversations");
}

async fn write_backup(url: &str, key: &BackupKey, chunks: &[Vec<u8>]) -> bool {
    let keys = key.stream();
    let stream = keys.id;
    let (client, _events) = SyncClient::spawn(url.to_string());
    client.follow_tail(keys, 0, Some(0));
    for chunk in chunks {
        if !matches!(tokio::time::timeout(APPEND_WAIT, client.append(stream, chunk.clone())).await, Ok(Ok(_))) {
            tracing::info!("could not write the private message backup; trying again later");
            return false;
        }
    }
    true
}

async fn read_backup(handle: &AppHandle, url: &str, key: &BackupKey) -> Result<usize, String> {
    let keys = key.stream();
    let stream = keys.id;
    let (client, mut events) = SyncClient::spawn(url.to_string());
    client.follow_tail(keys, 0, Some(private_backup::READ_TAIL));
    let mut parts = 0;
    let mut people = std::collections::HashSet::new();
    let read = tokio::time::timeout(RESTORE_WAIT, async {
        while let Some(event) = events.recv().await {
            match event {
                SyncEvent::Entry { stream: from, plain, .. } if from == stream => {
                    if let Some(chunk) = private_history::decode(&plain) {
                        parts += 1;
                        people.insert(chunk.partner.id);
                        apply_chunk(handle, chunk);
                    }
                }
                SyncEvent::CaughtUp { stream: from, .. } if from == stream => return true,
                _ => {}
            }
        }
        false
    })
    .await;
    match read {
        Ok(true) if parts == 0 => Err("No backup was found for that key.".into()),
        Ok(true) => Ok(people.len()),
        _ => Err("Could not reach the backup right now. Try again in a minute.".into()),
    }
}

#[derive(serde::Serialize)]
pub struct BackupStatus {
    on: bool,
    last_ms: Option<i64>,
}

#[tauri::command]
pub fn private_backup_status(app: tauri::State<'_, App>) -> BackupStatus {
    let state = with_keeper(&app, |keeper| keeper.backup().map(|backup| backup.done_ms)).flatten();
    BackupStatus { on: state.is_some(), last_ms: state.flatten() }
}

#[tauri::command]
pub fn turn_on_private_backup(handle: AppHandle) -> Result<String, String> {
    let app = handle.state::<App>();
    let key = BackupKey::generate();
    with_keeper(&app, |keeper| keeper.set_backup(Some(BackupState::new(key.clone())))).ok_or("Sign in first to turn this on.")?;
    save(&app);
    tend(&handle);
    Ok(key.to_text())
}

#[tauri::command]
pub fn turn_off_private_backup(handle: AppHandle) -> Result<(), String> {
    let app = handle.state::<App>();
    with_keeper(&app, |keeper| keeper.set_backup(None)).ok_or("Sign in first to change this.")?;
    save(&app);
    Ok(())
}

#[tauri::command]
pub async fn restore_private_backup(handle: AppHandle, code: String) -> Result<usize, String> {
    let key = BackupKey::from_text(&code).ok_or("That isn't a backup key. Check it and try again.")?;
    let url = sync_link::url().ok_or("Connect to Commy first, then try again.")?;
    let people = read_backup(&handle, &url, &key).await?;
    let app = handle.state::<App>();
    with_keeper(&app, |keeper| {
        if keeper.backup().is_none() {
            keeper.set_backup(Some(BackupState::new(key)));
        }
    });
    save(&app);
    Ok(people)
}
