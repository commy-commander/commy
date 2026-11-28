use commy_core::lock_or_recover::LockOrRecover;
use std::collections::{HashMap, VecDeque};

use commy_core::IdentityKey;
use commy_privacy::{ClaimedKeys, KeyUpload, OneTimeKey, SignedDeviceList, ONE_TIME_KEYS_TO_PUBLISH};
use commy_sync::wire::{Blob, Bytes, ErrorCode, ServerFrame, MAX_DEVICES_PER_CLAIM};
use sqlx::Row;

use crate::limits::{AddressKey, Refusal};
use crate::store::{Store, StoreError};
use crate::Service;

pub const DEVICE_KEYS_KEPT_DAYS: i64 = 120;

pub(crate) const KEY_SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS sync_device_lists (account BYTEA PRIMARY KEY, version BIGINT NOT NULL, body BYTEA NOT NULL, touched BIGINT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS sync_device_uploads (device BYTEA PRIMARY KEY, account BYTEA NOT NULL, last_at BIGINT NOT NULL, seen BIGINT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS sync_device_uploads_account ON sync_device_uploads (account)",
    "CREATE INDEX IF NOT EXISTS sync_device_uploads_seen ON sync_device_uploads (seen)",
    "CREATE TABLE IF NOT EXISTS sync_device_keys (device BYTEA NOT NULL, key BYTEA NOT NULL, account BYTEA NOT NULL, fallback BOOLEAN NOT NULL, body BYTEA NOT NULL, added BIGINT NOT NULL, PRIMARY KEY (device, key))",
    "CREATE INDEX IF NOT EXISTS sync_device_keys_taking ON sync_device_keys (device, account, fallback, added)",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredUpload {
    pub account: [u8; 32],
    pub device: [u8; 32],
    pub at: i64,
    pub list: Option<(u64, Vec<u8>)>,
    pub removed_devices: Vec<[u8; 32]>,
    pub one_time_keys: Vec<([u8; 32], Vec<u8>)>,
    pub fallback: Option<([u8; 32], Vec<u8>)>,
}

type DeviceSlot = ([u8; 32], [u8; 32]);
type HeldKey = ([u8; 32], Vec<u8>);

#[derive(Default)]
pub struct MemoryKeys {
    lists: HashMap<[u8; 32], (u64, Vec<u8>, i64)>,
    uploads: HashMap<[u8; 32], ([u8; 32], i64, i64)>,
    one_time: HashMap<DeviceSlot, VecDeque<HeldKey>>,
    fallback: HashMap<DeviceSlot, Vec<u8>>,
}

pub(crate) async fn publish(service: &Service, key: AddressKey, upload: &[u8]) -> ServerFrame {
    if let Err(refusal) = service.limiter.key_publish(key) {
        return limited(refusal);
    }
    let Ok(upload) = KeyUpload::from_bytes(upload) else {
        return ServerFrame::error(ErrorCode::BadFrame);
    };
    let account = upload.account.0;
    let held = match service.store.device_list(&account).await {
        Ok(held) => held.and_then(|body| SignedDeviceList::from_bytes(&body).ok()),
        Err(e) => return unavailable(e),
    };
    let last_at = match service.store.last_key_upload(&upload.device.0).await {
        Ok(last_at) => last_at,
        Err(e) => return unavailable(e),
    };
    let checked = match upload.check(held.as_ref(), last_at, crate::now_ms()) {
        Ok(checked) => checked,
        Err(commy_privacy::PrivacyError::StaleUpload) => return ServerFrame::error(ErrorCode::Expired),
        Err(_) => return ServerFrame::error(ErrorCode::BadSignature),
    };
    let list = match checked.list.as_ref().map(|list| list.to_bytes().map(|body| (list.list.version, body))).transpose() {
        Ok(list) => list,
        Err(_) => return ServerFrame::error(ErrorCode::BadFrame),
    };
    let encoded = |key: &OneTimeKey| key_body(key).map(|body| (key.key, body));
    let Some(one_time_keys) = checked.one_time_keys.iter().map(encoded).collect::<Option<Vec<_>>>() else {
        return ServerFrame::error(ErrorCode::BadFrame);
    };
    let fallback = match checked.fallback.as_ref().map(encoded) {
        Some(None) => return ServerFrame::error(ErrorCode::BadFrame),
        Some(Some(fallback)) => Some(fallback),
        None => None,
    };
    let stored = StoredUpload {
        account,
        device: upload.device.0,
        at: upload.at,
        list,
        removed_devices: checked.removed_devices.iter().map(|device| device.0).collect(),
        one_time_keys,
        fallback,
    };
    match service.store.take_key_upload(&stored, crate::now_ms()).await {
        Ok(Some(left)) => ServerFrame::KeysPublished { device: Bytes(stored.device), left },
        Ok(None) => ServerFrame::error(ErrorCode::Expired),
        Err(e) => unavailable(e),
    }
}

pub(crate) async fn claim(service: &Service, key: AddressKey, account: [u8; 32], devices: Vec<Bytes<32>>) -> ServerFrame {
    if devices.len() > MAX_DEVICES_PER_CLAIM {
        return ServerFrame::error(ErrorCode::BadFrame);
    }
    if let Err(refusal) = service.limiter.key_claim(key, &account) {
        return limited(refusal);
    }
    let Some(list) = (match service.store.device_list(&account).await {
        Ok(held) => held.and_then(|body| SignedDeviceList::from_bytes(&body).ok()),
        Err(e) => return unavailable(e),
    }) else {
        return ServerFrame::Keys { account: Bytes(account), found: None };
    };
    let on_list: Vec<[u8; 32]> = match list.verified_for(&IdentityKey(account)) {
        Some(verified) => devices.iter().map(|device| device.0).filter(|device| verified.devices.iter().any(|d| d.key.0 == *device)).collect(),
        None => return ServerFrame::Keys { account: Bytes(account), found: None },
    };
    let bodies = match service.store.claim_device_keys(&account, &on_list, crate::now_ms()).await {
        Ok(bodies) => bodies,
        Err(e) => return unavailable(e),
    };
    let keys = bodies.iter().filter_map(|body| commy_core::wire_layout::decode::<OneTimeKey>(body).ok()).collect();
    match (ClaimedKeys { list: Some(list), keys }).to_bytes() {
        Ok(found) => ServerFrame::Keys { account: Bytes(account), found: Some(Blob(found)) },
        Err(_) => ServerFrame::error(ErrorCode::BadFrame),
    }
}

fn key_body(key: &OneTimeKey) -> Option<Vec<u8>> {
    commy_core::wire_layout::encode(key).ok()
}

fn limited(refusal: Refusal) -> ServerFrame {
    let retry_after_ms = match refusal {
        Refusal::Wait(wait) => Some(wait.as_millis().max(100) as u64),
        Refusal::Full => None,
    };
    ServerFrame::Error { code: ErrorCode::RateLimited, stream: None, nonce: None, retry_after_ms }
}

fn unavailable(e: StoreError) -> ServerFrame {
    tracing::warn!("sync: the device key directory failed: {e}");
    ServerFrame::Error { code: ErrorCode::Unavailable, stream: None, nonce: None, retry_after_ms: Some(5_000) }
}

impl MemoryKeys {
    fn take(&mut self, upload: &StoredUpload, now: i64) -> Option<u32> {
        if self.uploads.get(&upload.device).is_some_and(|(_, last_at, _)| *last_at >= upload.at) {
            return None;
        }
        if let Some((version, body)) = &upload.list {
            let newer = self.lists.get(&upload.account).is_none_or(|(held, _, _)| held < version);
            if newer {
                self.lists.insert(upload.account, (*version, body.clone(), now));
            }
        }
        for removed in &upload.removed_devices {
            self.uploads.remove(removed);
            self.one_time.remove(&(*removed, upload.account));
            self.fallback.remove(&(*removed, upload.account));
        }
        self.uploads.insert(upload.device, (upload.account, upload.at, now));
        let slot = (upload.device, upload.account);
        let queue = self.one_time.entry(slot).or_default();
        for (key, body) in &upload.one_time_keys {
            if !queue.iter().any(|(held, _)| held == key) {
                queue.push_back((*key, body.clone()));
            }
        }
        while queue.len() > ONE_TIME_KEYS_TO_PUBLISH {
            queue.pop_front();
        }
        let left = queue.len() as u32;
        if let Some((_, body)) = &upload.fallback {
            self.fallback.insert(slot, body.clone());
        }
        Some(left)
    }

    fn claim(&mut self, account: &[u8; 32], devices: &[[u8; 32]], now: i64) -> Vec<Vec<u8>> {
        if let Some(list) = self.lists.get_mut(account) {
            list.2 = now;
        }
        devices
            .iter()
            .filter_map(|device| {
                let slot = (*device, *account);
                let one_time = self.one_time.get_mut(&slot).and_then(VecDeque::pop_front).map(|(_, body)| body);
                one_time.or_else(|| self.fallback.get(&slot).cloned())
            })
            .collect()
    }

    fn prune(&mut self, before: i64) -> u64 {
        let stale: Vec<DeviceSlot> =
            self.uploads.iter().filter(|(_, (_, _, seen))| *seen < before).map(|(device, (account, _, _))| (*device, *account)).collect();
        for (device, account) in &stale {
            self.uploads.remove(device);
            self.one_time.remove(&(*device, *account));
            self.fallback.remove(&(*device, *account));
        }
        let uploads = &self.uploads;
        self.lists.retain(|account, _| uploads.values().any(|(held, _, _)| held == account));
        stale.len() as u64
    }
}

impl Store {
    pub async fn device_list(&self, account: &[u8; 32]) -> Result<Option<Vec<u8>>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.keys.lock_or_recover().lists.get(account).map(|(_, body, _)| body.clone())),
            Store::Postgres(p) => Ok(sqlx::query("SELECT body FROM sync_device_lists WHERE account = $1")
                .bind(&account[..])
                .fetch_optional(&p.pool)
                .await?
                .map(|row| row.get::<Vec<u8>, _>(0))),
        }
    }

    pub async fn last_key_upload(&self, device: &[u8; 32]) -> Result<Option<i64>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.keys.lock_or_recover().uploads.get(device).map(|(_, last_at, _)| *last_at)),
            Store::Postgres(p) => Ok(sqlx::query("SELECT last_at FROM sync_device_uploads WHERE device = $1")
                .bind(&device[..])
                .fetch_optional(&p.pool)
                .await?
                .map(|row| row.get::<i64, _>(0))),
        }
    }

    pub async fn take_key_upload(&self, upload: &StoredUpload, now: i64) -> Result<Option<u32>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.keys.lock_or_recover().take(upload, now)),
            Store::Postgres(p) => {
                let mut tx = p.pool.begin().await?;
                let claimed_at = sqlx::query(
                    "INSERT INTO sync_device_uploads (device, account, last_at, seen) VALUES ($1, $2, $3, $4) \
                     ON CONFLICT (device) DO UPDATE SET account = EXCLUDED.account, last_at = EXCLUDED.last_at, seen = EXCLUDED.seen \
                     WHERE sync_device_uploads.last_at < EXCLUDED.last_at",
                )
                .bind(&upload.device[..])
                .bind(&upload.account[..])
                .bind(upload.at)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                if claimed_at.rows_affected() == 0 {
                    return Ok(None);
                }
                if let Some((version, body)) = &upload.list {
                    sqlx::query(
                        "INSERT INTO sync_device_lists (account, version, body, touched) VALUES ($1, $2, $3, $4) \
                         ON CONFLICT (account) DO UPDATE SET version = EXCLUDED.version, body = EXCLUDED.body, touched = EXCLUDED.touched \
                         WHERE sync_device_lists.version < EXCLUDED.version",
                    )
                    .bind(&upload.account[..])
                    .bind(i64::try_from(*version).unwrap_or(i64::MAX))
                    .bind(body)
                    .bind(now)
                    .execute(&mut *tx)
                    .await?;
                }
                for removed in &upload.removed_devices {
                    sqlx::query("DELETE FROM sync_device_keys WHERE device = $1 AND account = $2").bind(&removed[..]).bind(&upload.account[..]).execute(&mut *tx).await?;
                    sqlx::query("DELETE FROM sync_device_uploads WHERE device = $1 AND account = $2").bind(&removed[..]).bind(&upload.account[..]).execute(&mut *tx).await?;
                }
                for (key, body) in &upload.one_time_keys {
                    sqlx::query(
                        "INSERT INTO sync_device_keys (device, key, account, fallback, body, added) VALUES ($1, $2, $3, FALSE, $4, $5) ON CONFLICT (device, key) DO NOTHING",
                    )
                    .bind(&upload.device[..])
                    .bind(&key[..])
                    .bind(&upload.account[..])
                    .bind(body)
                    .bind(now)
                    .execute(&mut *tx)
                    .await?;
                }
                sqlx::query(
                    "DELETE FROM sync_device_keys WHERE device = $1 AND account = $2 AND NOT fallback AND key NOT IN \
                     (SELECT key FROM sync_device_keys WHERE device = $1 AND account = $2 AND NOT fallback ORDER BY added DESC, key LIMIT $3)",
                )
                .bind(&upload.device[..])
                .bind(&upload.account[..])
                .bind(ONE_TIME_KEYS_TO_PUBLISH as i64)
                .execute(&mut *tx)
                .await?;
                if let Some((key, body)) = &upload.fallback {
                    sqlx::query("DELETE FROM sync_device_keys WHERE device = $1 AND account = $2 AND fallback").bind(&upload.device[..]).bind(&upload.account[..]).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO sync_device_keys (device, key, account, fallback, body, added) VALUES ($1, $2, $3, TRUE, $4, $5) ON CONFLICT (device, key) DO NOTHING")
                        .bind(&upload.device[..])
                        .bind(&key[..])
                        .bind(&upload.account[..])
                        .bind(body)
                        .bind(now)
                        .execute(&mut *tx)
                        .await?;
                }
                let left: i64 = sqlx::query("SELECT COUNT(*) FROM sync_device_keys WHERE device = $1 AND account = $2 AND NOT fallback")
                    .bind(&upload.device[..])
                    .bind(&upload.account[..])
                    .fetch_one(&mut *tx)
                    .await?
                    .get(0);
                tx.commit().await?;
                Ok(Some(u32::try_from(left).unwrap_or(u32::MAX)))
            }
        }
    }

    pub async fn claim_device_keys(&self, account: &[u8; 32], devices: &[[u8; 32]], now: i64) -> Result<Vec<Vec<u8>>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.keys.lock_or_recover().claim(account, devices, now)),
            Store::Postgres(p) => {
                sqlx::query("UPDATE sync_device_lists SET touched = $2 WHERE account = $1").bind(&account[..]).bind(now).execute(&p.pool).await?;
                let mut bodies = Vec::with_capacity(devices.len());
                for device in devices {
                    let taken = sqlx::query(
                        "DELETE FROM sync_device_keys WHERE (device, key) IN \
                         (SELECT device, key FROM sync_device_keys WHERE device = $1 AND account = $2 AND NOT fallback ORDER BY added, key LIMIT 1 FOR UPDATE SKIP LOCKED) \
                         RETURNING body",
                    )
                    .bind(&device[..])
                    .bind(&account[..])
                    .fetch_optional(&p.pool)
                    .await?;
                    let body = match taken {
                        Some(row) => Some(row.get::<Vec<u8>, _>(0)),
                        None => sqlx::query("SELECT body FROM sync_device_keys WHERE device = $1 AND account = $2 AND fallback")
                            .bind(&device[..])
                            .bind(&account[..])
                            .fetch_optional(&p.pool)
                            .await?
                            .map(|row| row.get::<Vec<u8>, _>(0)),
                    };
                    bodies.extend(body);
                }
                Ok(bodies)
            }
        }
    }

    pub async fn prune_device_keys(&self, before: i64) -> Result<u64, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.keys.lock_or_recover().prune(before)),
            Store::Postgres(p) => {
                let mut tx = p.pool.begin().await?;
                let gone = sqlx::query("DELETE FROM sync_device_uploads WHERE seen < $1 RETURNING device, account").bind(before).fetch_all(&mut *tx).await?;
                for row in &gone {
                    let device: Vec<u8> = row.get(0);
                    let account: Vec<u8> = row.get(1);
                    sqlx::query("DELETE FROM sync_device_keys WHERE device = $1 AND account = $2").bind(&device).bind(&account).execute(&mut *tx).await?;
                }
                sqlx::query("DELETE FROM sync_device_lists l WHERE NOT EXISTS (SELECT 1 FROM sync_device_uploads u WHERE u.account = l.account)").execute(&mut *tx).await?;
                tx.commit().await?;
                Ok(gone.len() as u64)
            }
        }
    }
}
