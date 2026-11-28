use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::Utc;
use commy_core::{Identity, IdentityKey, UserId};
use commy_net::private_dm::{self, Keeper, Opened, Privacy};
use commy_net::DmEnvelope;
use commy_privacy::DeviceKey;
use commy_sync::key_directory::{self, KeyAsk, KeyDirectoryError};
use data_encoding::BASE64;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;

use super::Session;

const WAITING_RECHECK_MS: i64 = 5 * 60 * 1000;

thread_local! {
    static KEEPER: RefCell<Option<(String, Keeper)>> = const { RefCell::new(None) };
    static TENDING: Cell<bool> = const { Cell::new(false) };
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn save_key(identity: &Identity) -> Option<[u8; 32]> {
    Some(private_dm::save_key(identity))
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
    }
}

impl Session {
    fn with_keeper<R>(&self, f: impl FnOnce(&mut Keeper) -> R) -> Option<R> {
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

    fn save_keeper(&self) {
        let Some((_, identity)) = self.me_and_key() else { return };
        let Some(key) = save_key(&identity) else { return };
        let saved = KEEPER.with(|cell| cell.borrow().as_ref().and_then(|(account, keeper)| keeper.save(&key).ok().map(|bytes| (account.clone(), bytes))));
        if let Some((account, bytes)) = saved {
            self.host.save(&storage_key(&account), &BASE64.encode(&bytes));
        }
    }

    pub(super) fn forget_private_dms() {
        KEEPER.with(|cell| *cell.borrow_mut() = None);
    }

    fn own_sync(&self) -> Option<String> {
        self.sync.borrow().as_ref().map(|live| live.home().to_string())
    }

    fn partner_identity(&self, partner: UserId) -> Option<IdentityKey> {
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        self.dms.borrow().partner_key(&servers, partner)
    }

    pub(super) fn private_dms_on(&self) -> bool {
        self.with_keeper(|keeper| keeper.private_on()).unwrap_or(false)
    }

    pub(super) fn set_private_dms(self: &Rc<Self>, on: bool) -> Result<bool, String> {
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
        let this = self.clone();
        spawn_local(async move {
            this.publish_own_keys().await;
            this.meet_own_devices().await;
            TENDING.with(|tending| tending.set(false));
        });
    }

    async fn publish_own_keys(&self) {
        let (Some(url), Some((_, identity))) = (self.own_sync(), self.me_and_key()) else { return };
        let now = now_ms();
        if !self.with_keeper(|keeper| keeper.publish_due(now)).unwrap_or(false) {
            return;
        }
        let me = identity.public();
        let fetched = match key_directory::claim(&url, &[KeyAsk { account: me.0, devices: Vec::new() }]).await {
            Ok(answers) => answers.into_iter().find(|answer| answer.account == me.0).and_then(|answer| answer.found),
            Err(_) => return,
        };
        let Some(Ok(pending)) = self.with_keeper(|keeper| keeper.upload(&identity, fetched.as_deref(), now)) else { return };
        self.save_keeper();
        let Ok(bytes) = pending.upload.to_bytes() else { return };
        if let Ok(left) = key_directory::publish(&url, bytes).await {
            self.with_keeper(|keeper| keeper.published(pending, left, now));
            self.save_keeper();
        }
    }

    async fn meet_own_devices(&self) {
        let Some((_, identity)) = self.me_and_key() else { return };
        let me = identity.public();
        let missing = self.with_keeper(|keeper| keeper.missing_sessions(&me).0).unwrap_or_default();
        if missing.is_empty() {
            return;
        }
        let Some(url) = self.own_sync() else { return };
        self.claim_into(&url, me, &missing).await;
    }

    async fn claim_into(&self, url: &str, account: IdentityKey, devices: &[DeviceKey]) -> bool {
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

    fn partner_keys_url(&self, partner: UserId) -> Option<String> {
        self.partner_sync(partner).or_else(|| self.own_sync())
    }

    pub(super) async fn prepare_private(&self, partner: UserId) -> Privacy {
        let Some(key) = self.partner_identity(partner) else {
            return if self.private_dms_on() { Privacy::WaitingForThem } else { Privacy::Plain };
        };
        let now = now_ms();
        let Some((privacy, checked, missing)) =
            self.with_keeper(|keeper| (keeper.privacy_with(&key), keeper.partner_checked_ms(&key), keeper.missing_sessions(&key).1))
        else {
            return Privacy::Plain;
        };
        let fresh_for = match privacy {
            Privacy::WaitingForThem | Privacy::WaitingForUs => WAITING_RECHECK_MS,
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
            Privacy::Plain => Some(envelope),
            Privacy::WaitingForThem | Privacy::WaitingForUs => None,
            Privacy::Private => {
                let (Some((_, identity)), Some(key), Some(node)) = (self.me_and_key(), self.partner_identity(partner), self.node_hex()) else {
                    return None;
                };
                let sealed = self.with_keeper(|keeper| keeper.seal(&identity, &node, &key, &envelope));
                self.save_keeper();
                match sealed {
                    Some(Ok(sealed)) => Some(sealed),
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
        match self.with_keeper(|keeper| keeper.open(&envelope)).unwrap_or(Opened::Unreadable) {
            Opened::Plain(plain) => then(self, plain),
            Opened::Private(inner) => {
                self.save_keeper();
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
                        then(&this, inner);
                    }
                });
            }
        }
    }
}
