use std::cell::{Cell, RefCell};
use std::rc::Rc;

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
use data_encoding::BASE64;
use serde_json::json;
use crate::rt::spawn_local;

use super::Session;

const WAITING_RECHECK_MS: i64 = 5 * 60 * 1000;
const OWN_LIST_EVERY_MS: i64 = 15 * 60 * 1000;
const COPY_AT_MOST: usize = 5_000;
const OPENED_KEEP: usize = 2_000;
pub(super) const APPEND_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

const NOT_OFFERED: &str = "Private conversations aren't available in this version.";

thread_local! {
    static KEEPER: RefCell<Option<(String, Keeper)>> = const { RefCell::new(None) };
    static TENDING: Cell<bool> = const { Cell::new(false) };
    static OPENED: RefCell<Option<(String, Vec<DmMessage>)>> = const { RefCell::new(None) };
    static OWN_CHECKED_MS: Cell<i64> = const { Cell::new(0) };
    static MAILBOX: RefCell<Option<DeviceKey>> = const { RefCell::new(None) };
}

pub(super) fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn save_key(identity: &Identity) -> Option<[u8; 32]> {
    Some(private_dm::save_key(identity))
}

fn opened_key(account: &str) -> String {
    format!("commy.private-messages.{account}")
}

fn opened_save_key(identity: &Identity) -> [u8; 32] {
    commy_privacy::save_key_for(&private_dm::save_key(identity))
}

fn storage_key(account: &str) -> String {
    format!("commy.private-device.{account}")
}

pub(super) fn state_name(privacy: Privacy) -> &'static str {
    match privacy {
        Privacy::Plain => "plain",
        Privacy::Private => "private",
        Privacy::WaitingForThem => "waiting_for_them",
        Privacy::WaitingForUs => "waiting_for_us",
        Privacy::OlderApp => "older_app",
    }
}

pub(super) fn with_loaded_keeper<R>(f: impl FnOnce(&mut Keeper) -> R) -> Option<R> {
    KEEPER.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(|(_, keeper)| f(keeper)))
}

impl Session {
    pub(super) fn with_keeper<R>(&self, f: impl FnOnce(&mut Keeper) -> R) -> Option<R> {
        let account = self.account().ok()?.id;
        let (_, identity) = self.me_and_key()?;
        let me = identity.public();
        KEEPER.with(|cell| {
            let mut held = cell.borrow_mut();
            if held.as_ref().is_none_or(|(id, keeper)| *id != account || keeper.me() != me) {
                let loaded = self
                    .host
                    .load(&storage_key(&account))
                    .and_then(|raw| BASE64.decode(raw.as_bytes()).ok())
                    .zip(save_key(&identity))
                    .and_then(|(bytes, key)| Keeper::load(&bytes, &key).ok())
                    .filter(|keeper| keeper.me() == me);
                *held = Some((account, loaded.unwrap_or_else(|| Keeper::new(me))));
            }
            held.as_mut().map(|(_, keeper)| f(keeper))
        })
    }

    pub(super) fn save_keeper(&self) {
        let Some((_, identity)) = self.me_and_key() else { return };
        let Some(key) = save_key(&identity) else { return };
        let saved = KEEPER.with(|cell| cell.borrow().as_ref().and_then(|(account, keeper)| keeper.save(&key).ok().map(|bytes| (account.clone(), bytes))));
        if let Some((account, bytes)) = saved {
            self.host.save(&storage_key(&account), &BASE64.encode(&bytes));
        }
    }

    pub(super) fn forget_private_dms() {
        KEEPER.with(|cell| *cell.borrow_mut() = None);
        OPENED.with(|cell| *cell.borrow_mut() = None);
        OWN_CHECKED_MS.with(|cell| cell.set(0));
        MAILBOX.with(|cell| *cell.borrow_mut() = None);
    }

    pub(super) fn own_sync(&self) -> Option<String> {
        self.sync.borrow().as_ref().map(|live| live.home().to_string())
    }

    fn partner_identity(&self, partner: UserId) -> Option<IdentityKey> {
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        self.dms.borrow().partner_key(&servers, partner)
    }

    pub(super) fn private_dms_on(&self) -> bool {
        private_dm::OFFERED && self.with_keeper(|keeper| keeper.private_on()).unwrap_or(false)
    }

    pub(super) fn set_private_dms(self: &Rc<Self>, on: bool) -> Result<bool, String> {
        if !private_dm::OFFERED && on {
            return Err(NOT_OFFERED.into());
        }
        self.with_keeper(|keeper| keeper.set_private(on)).ok_or("Sign in first")?;
        self.save_keeper();
        self.tend_private_dms();
        self.emit("private-dms-changed", serde_json::Value::Null);
        Ok(on)
    }

    pub(super) fn tend_private_dms(self: &Rc<Self>) {
        if self.own_sync().is_none() || TENDING.with(|tending| tending.replace(true)) {
            return;
        }
        if !private_dm::OFFERED && self.with_keeper(|keeper| keeper.private_on()).unwrap_or(false) {
            self.with_keeper(|keeper| keeper.set_private(false));
            self.save_keeper();
        }
        let this = self.clone();
        spawn_local(async move {
            if private_dm::OFFERED {
                this.publish_own_keys().await;
            }
            this.refresh_own_list().await;
            if private_dm::OFFERED {
                this.meet_own_devices().await;
            }
            this.watch_history_mailbox();
            this.copy_history().await;
            this.back_up().await;
            TENDING.with(|tending| tending.set(false));
        });
    }

    async fn publish_own_keys(&self) {
        let (Some(url), Some((_, identity))) = (self.own_sync(), self.me_and_key()) else { return };
        let now = now_ms();
        if !self.with_keeper(|keeper| keeper.publish_due(now)).unwrap_or(false) {
            return;
        }
        if !self.publish_keys_now(&url, &identity, now).await {
            self.with_keeper(|keeper| keeper.publish_failed(now));
        }
    }

    async fn publish_keys_now(&self, url: &str, identity: &Identity, now: i64) -> bool {
        let me = identity.public();
        let fetched = match key_directory::claim(url, &[KeyAsk { account: me.0, devices: Vec::new() }]).await {
            Ok(answers) => answers.into_iter().find(|answer| answer.account == me.0).and_then(|answer| answer.found),
            Err(_) => return false,
        };
        let Some(Ok(pending)) = self.with_keeper(|keeper| keeper.upload(identity, fetched.as_deref(), now)) else { return false };
        self.save_keeper();
        let Ok(bytes) = pending.upload.to_bytes() else { return false };
        let Ok(left) = key_directory::publish(url, bytes).await else { return false };
        self.with_keeper(|keeper| keeper.published(pending, left, now));
        self.save_keeper();
        true
    }

    pub(super) async fn meet_own_devices(&self) {
        let Some((_, identity)) = self.me_and_key() else { return };
        let me = identity.public();
        let missing = self.with_keeper(|keeper| keeper.missing_sessions(&me).0).unwrap_or_default();
        if missing.is_empty() {
            return;
        }
        let Some(url) = self.own_sync() else { return };
        self.claim_into(&url, me, &missing).await;
    }

    pub(super) async fn claim_into(&self, url: &str, account: IdentityKey, devices: &[DeviceKey]) -> bool {
        let ask = KeyAsk { account: account.0, devices: devices.iter().map(|device| device.0).collect() };
        let found = match key_directory::claim(url, &[ask]).await {
            Ok(answers) => answers.into_iter().find(|answer| answer.account == account.0).and_then(|answer| answer.found),
            Err(KeyDirectoryError::TooOld) => None,
            Err(_) => return false,
        };
        let now = now_ms();
        self.with_keeper(|keeper| {
            let keys = keeper.note_claimed(&account, found.as_deref(), now);
            keeper.start_sessions(&account, &keys);
        });
        self.save_keeper();
        true
    }

    pub(super) fn partner_keys_url(&self, partner: UserId) -> Option<String> {
        self.partner_sync(partner).or_else(|| self.own_sync())
    }

    pub(super) async fn know_own_setting(&self) {
        let Some((_, identity)) = self.me_and_key() else { return };
        if self.with_keeper(|keeper| keeper.own_known()).unwrap_or(true) {
            return;
        }
        if let Some(url) = self.own_sync() {
            self.claim_into(&url, identity.public(), &[]).await;
        }
    }

    pub(super) async fn prepare_private(&self, partner: UserId) -> Privacy {
        if !private_dm::OFFERED {
            return Privacy::Plain;
        }
        self.know_own_setting().await;
        let Some(key) = self.partner_identity(partner) else {
            return match self.with_keeper(|keeper| keeper.own_setting()) {
                None | Some(Some(false)) => Privacy::Plain,
                Some(Some(true)) => Privacy::OlderApp,
                Some(None) => Privacy::WaitingForUs,
            };
        };
        let now = now_ms();
        let Some((privacy, checked, missing)) =
            self.with_keeper(|keeper| (keeper.privacy_with(&key), keeper.partner_checked_ms(&key), keeper.missing_sessions(&key).1))
        else {
            return Privacy::Plain;
        };
        let fresh_for = match privacy {
            Privacy::WaitingForThem | Privacy::WaitingForUs | Privacy::OlderApp => WAITING_RECHECK_MS,
            _ => private_dm::PARTNER_FRESH_MS,
        };
        let stale = checked.is_none_or(|at| now - at >= fresh_for);
        if stale || (privacy == Privacy::Private && !missing.is_empty()) {
            if let Some(url) = self.partner_keys_url(partner) {
                let missing = self.with_keeper(|keeper| keeper.missing_sessions(&key).1).unwrap_or_default();
                if self.claim_into(&url, key, &missing).await {
                    let still = self.with_keeper(|keeper| keeper.missing_sessions(&key).1).unwrap_or_default();
                    if !still.is_empty() && still != missing {
                        self.claim_into(&url, key, &still).await;
                    }
                }
            }
            self.meet_own_devices().await;
        }
        self.with_keeper(|keeper| keeper.privacy_with(&key)).unwrap_or(Privacy::Plain)
    }

    pub(super) async fn outgoing_private(&self, partner: UserId, envelope: DmEnvelope) -> Option<DmEnvelope> {
        if !commy_view::dms::syncable(&envelope.message) || private_dm::is_private(&envelope.message) {
            return Some(envelope);
        }
        match self.prepare_private(partner).await {
            Privacy::Plain | Privacy::OlderApp => Some(envelope),
            Privacy::WaitingForThem | Privacy::WaitingForUs => None,
            Privacy::Private => {
                let (Some((_, identity)), Some(key), Some(node)) = (self.me_and_key(), self.partner_identity(partner), self.node_hex()) else {
                    return None;
                };
                let sealed = self.with_keeper(|keeper| keeper.seal(&identity, &node, &key, &envelope));
                self.save_keeper();
                match sealed {
                    Some(Ok(sealed)) => {
                        self.remember_opened(&envelope.message);
                        Some(sealed)
                    }
                    _ => None,
                }
            }
        }
    }

    pub(super) fn open_private_then(self: &Rc<Self>, envelope: DmEnvelope, then: impl FnOnce(&Rc<Self>, DmEnvelope) + 'static) {
        if !private_dm::is_private(&envelope.message) {
            then(self, envelope);
            return;
        }
        if let Some(inner) = self.cached_inner(&envelope) {
            then(self, inner);
            return;
        }
        match self.with_keeper(|keeper| keeper.open(&envelope)).unwrap_or(Opened::Unreadable) {
            Opened::Plain(plain) => then(self, plain),
            Opened::Private(inner) => {
                self.save_keeper();
                self.remember_opened(&inner.message);
                then(self, inner);
            }
            Opened::Unreadable => {}
            Opened::NeedsList(sender) => {
                let this = self.clone();
                spawn_local(async move {
                    let me = this.me_and_key().map(|(_, identity)| identity.public());
                    let partner = if Some(sender) == me { envelope.message.to } else { envelope.message.from };
                    let url = if Some(sender) == me { this.own_sync() } else { this.partner_keys_url(partner) };
                    let Some(url) = url else { return };
                    this.claim_into(&url, sender, &[]).await;
                    this.emit("private-dms-changed", json!({ "user": partner.to_string() }));
                    if let Some(Opened::Private(inner)) = this.with_keeper(|keeper| keeper.open(&envelope)) {
                        this.save_keeper();
                        this.remember_opened(&inner.message);
                        then(&this, inner);
                    }
                });
            }
        }
    }

    fn with_opened<R>(&self, f: impl FnOnce(&mut Vec<DmMessage>) -> R) -> Option<R> {
        let account = self.account().ok()?.id;
        let (_, identity) = self.me_and_key()?;
        OPENED.with(|cell| {
            let mut held = cell.borrow_mut();
            if held.as_ref().is_none_or(|(id, _)| *id != account) {
                let key = opened_save_key(&identity);
                let loaded = self
                    .host
                    .load(&opened_key(&account))
                    .and_then(|raw| BASE64.decode(raw.as_bytes()).ok())
                    .filter(|bytes| at_rest::is_sealed(bytes))
                    .and_then(|bytes| at_rest::open_with(Some(&key), bytes).ok())
                    .and_then(|plain| commy_core::wire_layout::decode::<Vec<DmMessage>>(&plain).ok());
                *held = Some((account, loaded.unwrap_or_default()));
            }
            held.as_mut().map(|(_, opened)| f(opened))
        })
    }

    fn remember_opened(&self, inner: &DmMessage) {
        let added = self.with_opened(|opened| {
            if opened.iter().any(|known| known.id == inner.id) {
                return false;
            }
            opened.push(inner.clone());
            let extra = opened.len().saturating_sub(OPENED_KEEP);
            opened.drain(..extra);
            true
        });
        if added != Some(true) {
            return;
        }
        let (Ok(account), Some((_, identity))) = (self.account(), self.me_and_key()) else { return };
        let Some(Ok(plain)) = self.with_opened(|opened| commy_core::wire_layout::encode(&*opened)) else { return };
        let sealed = at_rest::seal_with(&opened_save_key(&identity), &plain);
        self.host.save(&opened_key(&account.id), &BASE64.encode(&sealed));
    }

    fn cached_inner(&self, outer: &DmEnvelope) -> Option<DmEnvelope> {
        let found = self.with_opened(|opened| opened.iter().find(|known| known.id == outer.message.id).cloned()).flatten()?;
        let fits = found.from == outer.message.from && found.to == outer.message.to;
        fits.then(|| DmEnvelope { message: found, sender: outer.sender.clone(), note: outer.note.clone() })
    }

    async fn refresh_own_list(&self) {
        let now = now_ms();
        if now - OWN_CHECKED_MS.with(Cell::get) < OWN_LIST_EVERY_MS {
            return;
        }
        OWN_CHECKED_MS.with(|cell| cell.set(now));
        let (Some(url), Some((_, identity))) = (self.own_sync(), self.me_and_key()) else { return };
        self.claim_into(&url, identity.public(), &[]).await;
    }

    fn watch_history_mailbox(self: &Rc<Self>) {
        let (Some(url), Some(device)) = (self.own_sync(), self.with_keeper(|keeper| keeper.device_key())) else { return };
        if MAILBOX.with(|cell| *cell.borrow() == Some(device)) {
            return;
        }
        MAILBOX.with(|cell| *cell.borrow_mut() = Some(device));
        let this = self.clone();
        spawn_local(async move {
            let keys = private_history::mailbox(&device);
            let stream = keys.id;
            let (client, mut events) = SyncClient::spawn(url);
            client.follow_tail(keys, 0, Some(private_history::MAILBOX_TAIL));
            while let Some(event) = events.recv().await {
                if MAILBOX.with(|cell| *cell.borrow() != Some(device)) {
                    break;
                }
                if let SyncEvent::Entry { stream: from, plain, .. } = event {
                    if from == stream {
                        this.take_mailbox(&plain);
                    }
                }
            }
        });
    }

    fn take_mailbox(self: &Rc<Self>, sealed: &[u8]) {
        match self.with_keeper(|keeper| keeper.open_mailbox(sealed)).unwrap_or(MailboxItem::Nothing) {
            MailboxItem::NeedsList(account) => {
                let (this, sealed) = (self.clone(), sealed.to_vec());
                spawn_local(async move {
                    let me = this.me_and_key().map(|(_, identity)| identity.public());
                    let url = if Some(account) == me { this.own_sync() } else { this.account_keys_url(&account) };
                    let Some(url) = url else { return };
                    this.claim_into(&url, account, &[]).await;
                    let again = this.with_keeper(|keeper| keeper.open_mailbox(&sealed)).unwrap_or(MailboxItem::Nothing);
                    this.take_opened(again);
                });
            }
            item => self.take_opened(item),
        }
    }

    fn take_opened(&self, item: MailboxItem) {
        match item {
            MailboxItem::History(plain) => {
                self.save_keeper();
                if let Some(chunk) = private_history::decode(&plain) {
                    self.apply_chunk(chunk);
                }
            }
            MailboxItem::SenderKey(group) => {
                self.save_keeper();
                self.emit("server-event", json!(group.to_string()));
            }
            MailboxItem::NeedsList(_) | MailboxItem::Nothing => {}
        }
    }

    fn apply_chunk(&self, chunk: private_history::HistoryChunk) -> bool {
        let Some((me, _)) = self.me_and_key() else { return false };
        let partner = chunk.partner.id;
        if partner == me.id {
            return false;
        }
        let mut changed = false;
        let mut kept = Vec::new();
        {
            let mut book = self.dms.borrow_mut();
            changed |= book.store.remember_contact(chunk.partner);
            for message in chunk.messages {
                let ours = message.from == me.id && message.to == partner;
                let theirs = message.from == partner && message.to == me.id;
                if ours || theirs {
                    kept.push(message.clone());
                    changed |= book.store.apply(partner, message);
                }
            }
        }
        for message in &kept {
            self.remember_opened(message);
        }
        if changed {
            self.emit("dm-changed", json!(partner.to_string()));
        }
        changed
    }

    fn private_conversations(&self) -> Vec<(UserProfile, Vec<DmMessage>)> {
        let partners = self.dms.borrow().store.partners();
        partners
            .into_iter()
            .filter_map(|partner| {
                let key = self.partner_identity(partner)?;
                let private = private_dm::OFFERED && self.with_keeper(|keeper| keeper.privacy_with(&key) == Privacy::Private).unwrap_or(false);
                if !private {
                    return None;
                }
                let profile = {
                    let client = self.client.borrow();
                    let servers = client.servers.lock().unwrap();
                    self.dms.borrow().partner_profile(&servers, partner)
                }?;
                let book = self.dms.borrow();
                let all = book.store.conversation(partner);
                Some((profile, all[all.len().saturating_sub(COPY_AT_MOST)..].to_vec()))
            })
            .collect()
    }

    async fn copy_history(&self) {
        let targets = self.with_keeper(|keeper| keeper.copy_targets()).unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        let Some(url) = self.own_sync() else { return };
        let chunks: Vec<Vec<u8>> =
            self.private_conversations().iter().flat_map(|(profile, messages)| private_history::chunks(profile, messages)).collect();
        for target in targets {
            if self.copy_to(&url, target, &chunks).await {
                self.with_keeper(|keeper| keeper.mark_copied(target));
                self.save_keeper();
            }
        }
    }

    async fn copy_to(&self, url: &str, target: DeviceKey, chunks: &[Vec<u8>]) -> bool {
        if chunks.is_empty() {
            return true;
        }
        let keys = private_history::mailbox(&target);
        let stream = keys.id;
        let (client, _events) = SyncClient::spawn(url.to_string());
        client.follow_tail(keys, 0, Some(0));
        for chunk in chunks {
            let sealed = self.with_keeper(|keeper| keeper.seal_for_own_device(target, chunk));
            self.save_keeper();
            let Some(Ok(sealed)) = sealed else { return false };
            if !matches!(n0_future::time::timeout(APPEND_WAIT, client.append(stream, sealed)).await, Ok(Ok(_))) {
                return false;
            }
        }
        true
    }

    async fn back_up(&self) {
        let now = now_ms();
        let Some((due, key)) = self.with_keeper(|keeper| (keeper.backup_due(now), keeper.backup().map(|backup| backup.key.clone()))) else { return };
        let (Some(key), Some(url)) = (key, self.own_sync()) else { return };
        if due == BackupDue::Nothing {
            return;
        }
        let chunks: Vec<Vec<u8>> = self
            .private_conversations()
            .iter()
            .flat_map(|(profile, messages)| match due {
                BackupDue::Since(since) => private_history::chunks(profile, &private_backup::written_since(messages, since)),
                _ => private_history::chunks(profile, messages),
            })
            .collect();
        if !chunks.is_empty() {
            let keys = key.stream();
            let stream = keys.id;
            let (client, _events) = SyncClient::spawn(url);
            client.follow_tail(keys, 0, Some(0));
            for chunk in chunks {
                if !matches!(n0_future::time::timeout(APPEND_WAIT, client.append(stream, chunk)).await, Ok(Ok(_))) {
                    return;
                }
            }
        }
        self.with_keeper(|keeper| keeper.backup_written(due, now));
        self.save_keeper();
    }

    pub(super) fn private_backup_status(&self) -> serde_json::Value {
        let state = self.with_keeper(|keeper| keeper.backup().map(|backup| backup.done_ms)).flatten();
        json!({ "on": state.is_some(), "last_ms": state.flatten() })
    }

    pub(super) fn turn_on_private_backup(self: &Rc<Self>) -> Result<String, String> {
        let key = BackupKey::generate();
        self.with_keeper(|keeper| keeper.set_backup(Some(BackupState::new(key.clone())))).ok_or("Sign in first to turn this on.")?;
        self.save_keeper();
        self.tend_private_dms();
        Ok(key.to_text())
    }

    pub(super) fn turn_off_private_backup(&self) -> Result<(), String> {
        self.with_keeper(|keeper| keeper.set_backup(None)).ok_or("Sign in first to change this.")?;
        self.save_keeper();
        Ok(())
    }

    pub(super) async fn restore_private_backup(&self, code: &str) -> Result<usize, String> {
        let key = BackupKey::from_text(code).ok_or("That isn't a backup key. Check it and try again.")?;
        let url = self.own_sync().ok_or("Connect to Commy first, then try again.")?;
        let keys = key.stream();
        let stream = keys.id;
        let (client, mut events) = SyncClient::spawn(url);
        client.follow_tail(keys, 0, Some(private_backup::READ_TAIL));
        let mut parts = 0;
        let mut people = std::collections::HashSet::new();
        let read = n0_future::time::timeout(std::time::Duration::from_secs(90), async {
            while let Some(event) = events.recv().await {
                match event {
                    SyncEvent::Entry { stream: from, plain, .. } if from == stream => {
                        if let Some(chunk) = private_history::decode(&plain) {
                            parts += 1;
                            people.insert(chunk.partner.id);
                            self.apply_chunk(chunk);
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
            Ok(true) => {
                self.with_keeper(|keeper| {
                    if keeper.backup().is_none() {
                        keeper.set_backup(Some(BackupState::new(key)));
                    }
                });
                self.save_keeper();
                Ok(people.len())
            }
            _ => Err("Could not reach the backup right now. Try again in a minute.".into()),
        }
    }
}
