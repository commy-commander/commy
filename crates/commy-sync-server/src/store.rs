use commy_core::lock_or_recover::LockOrRecover;
use std::collections::HashMap;
use std::sync::Mutex;

use commy_sync::stream::{StreamId, APPEND_NONCE_BYTES};
use commy_sync::wire::{Blob, WireEntry};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{ConnectOptions, Row};

use crate::batch_writes::{NewEntry, Writers};

const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS sync_streams (id BYTEA PRIMARY KEY, head BIGINT NOT NULL, last_at BIGINT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS sync_entries (stream BYTEA NOT NULL, seq BIGINT NOT NULL, nonce BYTEA NOT NULL, at BIGINT NOT NULL, body BYTEA NOT NULL, PRIMARY KEY (stream, seq))",
    "CREATE UNIQUE INDEX IF NOT EXISTS sync_entries_nonce ON sync_entries (stream, nonce)",
    "CREATE INDEX IF NOT EXISTS sync_entries_at ON sync_entries (at)",
    "CREATE TABLE IF NOT EXISTS sync_wakes (tag BYTEA NOT NULL, push TEXT NOT NULL, until_day BIGINT NOT NULL, PRIMARY KEY (tag, push))",
    "ALTER TABLE sync_wakes ADD COLUMN IF NOT EXISTS holder BIGINT NOT NULL DEFAULT 0",
    "CREATE INDEX IF NOT EXISTS sync_wakes_until ON sync_wakes (until_day)",
    "CREATE TABLE IF NOT EXISTS sync_pictures (id BYTEA PRIMARY KEY, body BYTEA NOT NULL, touched BIGINT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS sync_pictures_touched ON sync_pictures (touched)",
    "CREATE TABLE IF NOT EXISTS sync_erasers (stream BYTEA PRIMARY KEY, eraser BYTEA NOT NULL, claimed BIGINT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS sync_quiet (push TEXT PRIMARY KEY, until_ms BIGINT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS sync_reports (id TEXT PRIMARY KEY, received BIGINT NOT NULL, state TEXT NOT NULL, body TEXT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS sync_reports_state ON sync_reports (state, received)",
    "CREATE TABLE IF NOT EXISTS sync_dropped (stream BYTEA PRIMARY KEY, dropped BIGINT NOT NULL, report TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS sync_server_key (id SMALLINT PRIMARY KEY CHECK (id = 1), seed BYTEA NOT NULL)",
];

pub const DEFAULT_POOL_SIZE: u32 = 24;
pub const MAX_POOL_SIZE: u32 = 200;
const POOL_KEPT_WARM: u32 = 2;

pub const TOUCH_EVERY_MS: i64 = 24 * 60 * 60 * 1000;
pub const MAX_PUSHES_PER_HOLDER: usize = 2;

pub enum Seat {
    Free,
    Evict(String),
    Refused,
}

pub fn seat_for(others: &[(String, i64, i64)], holder: i64) -> Seat {
    if others.len() < MAX_PUSHES_PER_TAG {
        return Seat::Free;
    }
    let count = |h: i64| others.iter().filter(|(_, o, _)| *o == h).count();
    if count(holder) >= MAX_PUSHES_PER_HOLDER {
        return Seat::Refused;
    }
    let crowded = others
        .iter()
        .filter(|(_, h, _)| count(*h) > 1)
        .max_by(|a, b| count(a.1).cmp(&count(b.1)).then_with(|| b.2.cmp(&a.2)).then_with(|| b.0.cmp(&a.0)));
    match crowded {
        Some((push, _, _)) => Seat::Evict(push.clone()),
        None => Seat::Refused,
    }
}

pub const MAX_PUSHES_PER_TAG: usize = 16;

pub(crate) const UNIQUE_VIOLATION: &str = "23505";
const INVALID_CATALOG_NAME: &str = "3D000";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appended {
    pub seq: u64,
    pub at: i64,
    pub fresh: bool,
}

pub enum Store {
    Memory(MemoryStore),
    Postgres(PgStore),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Totals {
    pub streams: u64,
    pub entries: u64,
    pub bytes: u64,
}

impl Store {
    pub fn memory() -> Self {
        Store::Memory(MemoryStore::default())
    }

    pub async fn postgres(url: &str) -> Result<Self, StoreError> {
        Self::postgres_pooled(url, DEFAULT_POOL_SIZE).await
    }

    pub async fn postgres_pooled(url: &str, pool_size: u32) -> Result<Self, StoreError> {
        Self::postgres_with_owner(url, None, pool_size).await
    }

    pub async fn postgres_with_owner(url: &str, owner_url: Option<&str>, pool_size: u32) -> Result<Self, StoreError> {
        Ok(Store::Postgres(PgStore::connect(url, owner_url, pool_size).await?))
    }

    pub async fn append(&self, stream: &StreamId, nonce: &[u8; APPEND_NONCE_BYTES], body: &[u8], at: i64) -> Result<Appended, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.append(stream, nonce, body, at)),
            Store::Postgres(p) => p.append(stream, nonce, body, at).await,
        }
    }

    pub async fn page(&self, stream: &StreamId, after: u64, limit: usize) -> Result<Vec<WireEntry>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.page(stream, after, limit)),
            Store::Postgres(p) => p.page(stream, after, limit).await,
        }
    }

    pub async fn head(&self, stream: &StreamId) -> Result<u64, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.head(stream)),
            Store::Postgres(p) => p.head(stream).await,
        }
    }

    pub async fn heads(&self, streams: &[StreamId]) -> Result<HashMap<StreamId, u64>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.heads(streams)),
            Store::Postgres(p) => p.heads(streams).await,
        }
    }

    pub async fn prune(&self, before: i64) -> Result<u64, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.prune(before)),
            Store::Postgres(p) => p.prune(before).await,
        }
    }

    pub async fn register_wake(&self, tag: &[u8; 32], push: &str, until: i64, today: i64, holder: i64) -> Result<bool, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.register_wake(tag, push, until, today, holder)),
            Store::Postgres(p) => p.register_wake(tag, push, until, today, holder).await,
        }
    }

    pub async fn wake_targets(&self, tags: &[[u8; 32]], today: i64) -> Result<Vec<String>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.wake_targets(tags, today)),
            Store::Postgres(p) => p.wake_targets(tags, today).await,
        }
    }

    pub async fn forget_wake(&self, tag: &[u8; 32], push: &str) -> Result<(), StoreError> {
        match self {
            Store::Memory(m) => {
                m.forget_wake(tag, push);
                Ok(())
            }
            Store::Postgres(p) => p.forget_wake(tag, push).await,
        }
    }

    pub async fn forget_push(&self, push: &str) -> Result<(), StoreError> {
        match self {
            Store::Memory(m) => {
                m.forget_push(push);
                Ok(())
            }
            Store::Postgres(p) => p.forget_push(push).await,
        }
    }

    pub async fn prune_wakes(&self, today: i64) -> Result<u64, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.prune_wakes(today)),
            Store::Postgres(p) => p.prune_wakes(today).await,
        }
    }

    pub async fn server_key_seed(&self, fresh: [u8; 32]) -> Result<[u8; 32], StoreError> {
        match self {
            Store::Memory(_) => Ok(fresh),
            Store::Postgres(p) => p.server_key_seed(fresh).await,
        }
    }

    pub async fn set_quiet(&self, pushes: &[String], until_ms: Option<i64>) -> Result<(), StoreError> {
        match self {
            Store::Memory(m) => {
                m.set_quiet(pushes, until_ms);
                Ok(())
            }
            Store::Postgres(p) => p.set_quiet(pushes, until_ms).await,
        }
    }

    pub async fn quiet_pushes(&self, pushes: &[String], now_ms: i64) -> Result<Vec<String>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.quiet_pushes(pushes, now_ms)),
            Store::Postgres(p) => p.quiet_pushes(pushes, now_ms).await,
        }
    }

    pub async fn prune_quiet(&self, now_ms: i64) -> Result<u64, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.prune_quiet(now_ms)),
            Store::Postgres(p) => p.prune_quiet(now_ms).await,
        }
    }

    pub async fn put_picture(&self, id: &[u8; 32], body: &[u8], at: i64) -> Result<(), StoreError> {
        match self {
            Store::Memory(m) => {
                m.pictures.lock_or_recover().insert(*id, (body.to_vec(), at));
                Ok(())
            }
            Store::Postgres(p) => p.put_picture(id, body, at).await,
        }
    }

    pub async fn get_picture(&self, id: &[u8; 32], at: i64) -> Result<Option<Vec<u8>>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.pictures.lock_or_recover().get_mut(id).map(|(body, touched)| {
                *touched = (*touched).max(at);
                body.clone()
            })),
            Store::Postgres(p) => p.get_picture(id, at).await,
        }
    }

    pub async fn prune_pictures(&self, before: i64) -> Result<u64, StoreError> {
        match self {
            Store::Memory(m) => {
                let mut pictures = m.pictures.lock_or_recover();
                let had = pictures.len();
                pictures.retain(|_, (_, touched)| *touched >= before);
                Ok((had - pictures.len()) as u64)
            }
            Store::Postgres(p) => p.prune_pictures(before).await,
        }
    }

    pub async fn claim(&self, stream: &StreamId, eraser: &[u8; 32], at: i64) -> Result<bool, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.claim(stream, eraser, at)),
            Store::Postgres(p) => p.claim(stream, eraser, at).await,
        }
    }

    pub async fn eraser(&self, stream: &StreamId) -> Result<Option<[u8; 32]>, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.erasers.lock_or_recover().get(stream).map(|(eraser, _)| *eraser)),
            Store::Postgres(p) => p.eraser(stream).await,
        }
    }

    pub async fn release(&self, stream: &StreamId, eraser: &[u8; 32]) -> Result<(), StoreError> {
        match self {
            Store::Memory(m) => {
                m.erasers.lock_or_recover().retain(|held, (key, _)| held != stream || key != eraser);
                Ok(())
            }
            Store::Postgres(p) => p.release(stream, eraser).await,
        }
    }

    pub async fn erase(&self, stream: &StreamId, through: u64) -> Result<u64, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.erase(stream, through)),
            Store::Postgres(p) => p.erase(stream, through).await,
        }
    }

    pub async fn totals(&self) -> Result<Totals, StoreError> {
        match self {
            Store::Memory(m) => Ok(m.totals()),
            Store::Postgres(p) => p.totals().await,
        }
    }

    pub async fn ping(&self) -> bool {
        match self {
            Store::Memory(_) => true,
            Store::Postgres(p) => sqlx::query("SELECT 1").execute(&p.pool).await.is_ok(),
        }
    }
}

#[derive(Default)]
struct MemoryStream {
    head: u64,
    last_at: i64,
    entries: Vec<(u64, [u8; APPEND_NONCE_BYTES], i64, Vec<u8>)>,
}

type StoredPicture = (Vec<u8>, i64);

#[derive(Default)]
pub struct MemoryStore {
    streams: Mutex<HashMap<StreamId, MemoryStream>>,
    wakes: Mutex<HashMap<[u8; 32], HashMap<String, i64>>>,
    wake_holders: Mutex<HashMap<([u8; 32], String), i64>>,
    pictures: Mutex<HashMap<[u8; 32], StoredPicture>>,
    erasers: Mutex<HashMap<StreamId, ([u8; 32], i64)>>,
    quiet: Mutex<HashMap<String, i64>>,
    pub(crate) reports: Mutex<crate::reports::MemoryReports>,
    pub(crate) gateway: Mutex<crate::gateway_store::MemoryGateway>,
    pub(crate) keys: Mutex<crate::key_directory::MemoryKeys>,
    pub(crate) spent_passes: Mutex<HashMap<[u8; commy_sync::pass::PASS_TOKEN_BYTES], u32>>,
}

impl MemoryStore {
    fn totals(&self) -> Totals {
        let streams = self.streams.lock_or_recover();
        let entries = streams.values().map(|s| s.entries.len() as u64).sum();
        let bytes = streams.values().flat_map(|s| s.entries.iter()).map(|e| e.3.len() as u64).sum();
        Totals { streams: streams.len() as u64, entries, bytes }
    }

    pub(crate) fn forget_stream(&self, stream: &StreamId) -> u64 {
        self.erasers.lock_or_recover().remove(stream);
        self.streams.lock_or_recover().remove(stream).map_or(0, |gone| gone.entries.len() as u64)
    }

    fn claim(&self, stream: &StreamId, eraser: &[u8; 32], at: i64) -> bool {
        let mut erasers = self.erasers.lock_or_recover();
        let held = erasers.entry(*stream).or_insert((*eraser, at));
        if held.0 != *eraser {
            return false;
        }
        held.1 = held.1.max(at);
        true
    }

    fn erase(&self, stream: &StreamId, through: u64) -> u64 {
        let mut streams = self.streams.lock_or_recover();
        let Some(s) = streams.get_mut(stream) else { return 0 };
        let had = s.entries.len();
        s.entries.retain(|(seq, ..)| *seq > through);
        (had - s.entries.len()) as u64
    }

    fn register_wake(&self, tag: &[u8; 32], push: &str, until: i64, today: i64, holder: i64) -> bool {
        let mut wakes = self.wakes.lock_or_recover();
        let mut holders = self.wake_holders.lock_or_recover();
        let pushes = wakes.entry(*tag).or_default();
        pushes.retain(|_, kept| *kept >= today);
        if !pushes.contains_key(push) {
            let others: Vec<(String, i64, i64)> = pushes
                .iter()
                .map(|(p, until)| (p.clone(), holders.get(&(*tag, p.clone())).copied().unwrap_or_default(), *until))
                .collect();
            match seat_for(&others, holder) {
                Seat::Free => {}
                Seat::Evict(gone) => {
                    pushes.remove(&gone);
                    holders.remove(&(*tag, gone));
                }
                Seat::Refused => return false,
            }
        }
        holders.insert((*tag, push.to_string()), holder);
        let kept = pushes.entry(push.to_string()).or_insert(until);
        *kept = (*kept).max(until);
        true
    }

    fn wake_targets(&self, tags: &[[u8; 32]], today: i64) -> Vec<String> {
        let wakes = self.wakes.lock_or_recover();
        let mut out: Vec<String> = tags
            .iter()
            .filter_map(|tag| wakes.get(tag))
            .flat_map(|pushes| pushes.iter().filter(|(_, until)| **until >= today).map(|(push, _)| push.clone()))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn forget_wake(&self, tag: &[u8; 32], push: &str) {
        let mut wakes = self.wakes.lock_or_recover();
        if let Some(pushes) = wakes.get_mut(tag) {
            pushes.remove(push);
            if pushes.is_empty() {
                wakes.remove(tag);
            }
        }
    }

    fn set_quiet(&self, pushes: &[String], until_ms: Option<i64>) {
        let mut quiet = self.quiet.lock_or_recover();
        for push in pushes {
            match until_ms {
                Some(until) => quiet.insert(push.clone(), until),
                None => quiet.remove(push),
            };
        }
    }

    fn quiet_pushes(&self, pushes: &[String], now_ms: i64) -> Vec<String> {
        let quiet = self.quiet.lock_or_recover();
        pushes.iter().filter(|push| quiet.get(*push).is_some_and(|until| *until > now_ms)).cloned().collect()
    }

    fn prune_quiet(&self, now_ms: i64) -> u64 {
        let mut quiet = self.quiet.lock_or_recover();
        let had = quiet.len();
        quiet.retain(|_, until| *until > now_ms);
        (had - quiet.len()) as u64
    }

    fn forget_push(&self, push: &str) {
        self.quiet.lock_or_recover().remove(push);
        let mut wakes = self.wakes.lock_or_recover();
        for pushes in wakes.values_mut() {
            pushes.remove(push);
        }
        wakes.retain(|_, pushes| !pushes.is_empty());
    }

    fn prune_wakes(&self, today: i64) -> u64 {
        let mut wakes = self.wakes.lock_or_recover();
        let mut removed = 0u64;
        for pushes in wakes.values_mut() {
            let had = pushes.len();
            pushes.retain(|_, until| *until >= today);
            removed += (had - pushes.len()) as u64;
        }
        wakes.retain(|_, pushes| !pushes.is_empty());
        removed
    }

    fn append(&self, stream: &StreamId, nonce: &[u8; APPEND_NONCE_BYTES], body: &[u8], at: i64) -> Appended {
        let mut streams = self.streams.lock_or_recover();
        let s = streams.entry(*stream).or_default();
        if let Some((seq, _, at, _)) = s.entries.iter().find(|(_, n, _, _)| n == nonce) {
            return Appended { seq: *seq, at: *at, fresh: false };
        }
        s.head += 1;
        s.last_at = at;
        s.entries.push((s.head, *nonce, at, body.to_vec()));
        Appended { seq: s.head, at, fresh: true }
    }

    fn page(&self, stream: &StreamId, after: u64, limit: usize) -> Vec<WireEntry> {
        let streams = self.streams.lock_or_recover();
        let Some(s) = streams.get(stream) else { return Vec::new() };
        s.entries
            .iter()
            .filter(|(seq, ..)| *seq > after)
            .take(limit)
            .map(|(seq, _, at, body)| WireEntry { seq: *seq, at: *at, body: Blob(body.clone()) })
            .collect()
    }

    fn heads(&self, streams: &[StreamId]) -> HashMap<StreamId, u64> {
        let held = self.streams.lock_or_recover();
        streams.iter().filter_map(|stream| held.get(stream).map(|s| (*stream, s.head))).collect()
    }

    fn head(&self, stream: &StreamId) -> u64 {
        self.streams.lock_or_recover().get(stream).map_or(0, |s| s.head)
    }

    fn prune(&self, before: i64) -> u64 {
        let mut streams = self.streams.lock_or_recover();
        let mut removed = 0u64;
        for s in streams.values_mut() {
            let had = s.entries.len();
            s.entries.retain(|(_, _, at, _)| *at >= before);
            removed += (had - s.entries.len()) as u64;
        }
        streams.retain(|_, s| !s.entries.is_empty() || s.last_at >= before);
        self.erasers.lock_or_recover().retain(|stream, (_, claimed)| *claimed >= before || streams.contains_key(stream));
        removed
    }
}

pub struct PgStore {
    pub(crate) pool: PgPool,
    writers: Writers,
}

pub(crate) fn code_of(e: &sqlx::Error) -> Option<String> {
    match e {
        sqlx::Error::Database(db) => db.code().map(|c| c.into_owned()),
        _ => None,
    }
}

impl PgStore {
    pub async fn connect(url: &str, owner_url: Option<&str>, pool_size: u32) -> Result<Self, StoreError> {
        let owner = Self::open(owner_url.unwrap_or(url), 1).await?;
        let applied = Self::apply_schema(&owner).await;
        owner.close().await;
        applied?;
        let pool = Self::open(url, pool_size).await?;
        let writers = Writers::spawn(pool.clone());
        Ok(Self { pool, writers })
    }

    async fn open(url: &str, pool_size: u32) -> Result<PgPool, StoreError> {
        let options: PgConnectOptions = url.parse()?;
        let options = options.disable_statement_logging();
        let pool_size = pool_size.clamp(1, MAX_POOL_SIZE);
        let sized = || PgPoolOptions::new().max_connections(pool_size).min_connections(POOL_KEPT_WARM.min(pool_size));
        match sized().connect_with(options.clone()).await {
            Ok(pool) => Ok(pool),
            Err(e) if code_of(&e).as_deref() == Some(INVALID_CATALOG_NAME) => {
                Self::create_database(&options).await?;
                Ok(sized().connect_with(options).await?)
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn apply_schema(pool: &PgPool) -> Result<(), StoreError> {
        for statement in SCHEMA.iter().chain(crate::gateway_store::GATEWAY_SCHEMA).chain(crate::passes::PASS_SCHEMA).chain(crate::key_directory::KEY_SCHEMA) {
            sqlx::query(statement).execute(pool).await?;
        }
        Ok(())
    }

    async fn create_database(options: &PgConnectOptions) -> Result<(), StoreError> {
        let name = options.get_database().unwrap_or("commy_sync").to_string();
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(sqlx::Error::Configuration("the database name may only use letters, digits and _".into()).into());
        }
        let maintenance = options.clone().database("postgres");
        let mut connection = maintenance.connect().await?;
        let created = sqlx::query(&format!("CREATE DATABASE \"{name}\"")).execute(&mut connection).await;
        match created {
            Ok(_) => Ok(()),
            Err(e) if code_of(&e).as_deref() == Some("42P04") => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    async fn totals(&self) -> Result<Totals, StoreError> {
        let row = sqlx::query(
            "SELECT (SELECT count(*) FROM sync_streams), (SELECT count(*) FROM sync_entries), pg_database_size(current_database())",
        )
        .fetch_one(&self.pool)
        .await?;
        let count = |at: usize| row.get::<i64, _>(at).max(0) as u64;
        Ok(Totals { streams: count(0), entries: count(1), bytes: count(2) })
    }

    async fn server_key_seed(&self, fresh: [u8; 32]) -> Result<[u8; 32], StoreError> {
        sqlx::query("INSERT INTO sync_server_key (id, seed) VALUES (1, $1) ON CONFLICT (id) DO NOTHING").bind(&fresh[..]).execute(&self.pool).await?;
        let seed: Vec<u8> = sqlx::query("SELECT seed FROM sync_server_key WHERE id = 1").fetch_one(&self.pool).await?.get(0);
        seed.try_into().map_err(|_| StoreError::Database(sqlx::Error::Decode("the stored server key is not 32 bytes".into())))
    }

    async fn append(&self, stream: &StreamId, nonce: &[u8; APPEND_NONCE_BYTES], body: &[u8], at: i64) -> Result<Appended, StoreError> {
        self.writers.append(NewEntry { stream: *stream, nonce: *nonce, body: body.to_vec(), at }).await
    }

    async fn page(&self, stream: &StreamId, after: u64, limit: usize) -> Result<Vec<WireEntry>, StoreError> {
        let rows = sqlx::query("SELECT seq, at, body FROM sync_entries WHERE stream = $1 AND seq > $2 ORDER BY seq LIMIT $3")
            .bind(&stream.0[..])
            .bind(after.min(i64::MAX as u64) as i64)
            .bind(limit as i64)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| WireEntry { seq: row.get::<i64, _>(0) as u64, at: row.get(1), body: Blob(row.get(2)) })
            .collect())
    }

    async fn heads(&self, streams: &[StreamId]) -> Result<HashMap<StreamId, u64>, StoreError> {
        let ids: Vec<Vec<u8>> = streams.iter().map(|s| s.0.to_vec()).collect();
        let rows = sqlx::query("SELECT id, head FROM sync_streams WHERE id = ANY($1)").bind(&ids).fetch_all(&self.pool).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let id: [u8; 32] = row.get::<Vec<u8>, _>(0).try_into().ok()?;
                Some((StreamId(id), row.get::<i64, _>(1) as u64))
            })
            .collect())
    }

    async fn head(&self, stream: &StreamId) -> Result<u64, StoreError> {
        let row = sqlx::query("SELECT head FROM sync_streams WHERE id = $1").bind(&stream.0[..]).fetch_optional(&self.pool).await?;
        Ok(row.map_or(0, |row| row.get::<i64, _>(0) as u64))
    }

    async fn register_wake(&self, tag: &[u8; 32], push: &str, until: i64, today: i64, holder: i64) -> Result<bool, StoreError> {
        let others: Vec<(String, i64, i64)> = sqlx::query("SELECT push, holder, until_day FROM sync_wakes WHERE tag = $1 AND push <> $2 AND until_day >= $3")
            .bind(&tag[..])
            .bind(push)
            .bind(today)
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(|row| (row.get(0), row.get(1), row.get(2)))
            .collect();
        let renewing: bool = sqlx::query("SELECT EXISTS (SELECT 1 FROM sync_wakes WHERE tag = $1 AND push = $2 AND until_day >= $3)")
            .bind(&tag[..])
            .bind(push)
            .bind(today)
            .fetch_one(&self.pool)
            .await?
            .get(0);
        if !renewing {
            match seat_for(&others, holder) {
                Seat::Free => {}
                Seat::Evict(gone) => {
                    sqlx::query("DELETE FROM sync_wakes WHERE tag = $1 AND push = $2").bind(&tag[..]).bind(&gone).execute(&self.pool).await?;
                }
                Seat::Refused => return Ok(false),
            }
        }
        sqlx::query(
            "INSERT INTO sync_wakes (tag, push, until_day, holder) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (tag, push) DO UPDATE SET until_day = GREATEST(sync_wakes.until_day, EXCLUDED.until_day), holder = EXCLUDED.holder",
        )
        .bind(&tag[..])
        .bind(push)
        .bind(until)
        .bind(holder)
        .execute(&self.pool)
        .await?;
        Ok(true)
    }

    async fn wake_targets(&self, tags: &[[u8; 32]], today: i64) -> Result<Vec<String>, StoreError> {
        let tags: Vec<Vec<u8>> = tags.iter().map(|t| t.to_vec()).collect();
        let rows = sqlx::query("SELECT DISTINCT push FROM sync_wakes WHERE tag = ANY($1) AND until_day >= $2 ORDER BY push")
            .bind(&tags)
            .bind(today)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|row| row.get(0)).collect())
    }

    async fn forget_wake(&self, tag: &[u8; 32], push: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM sync_wakes WHERE tag = $1 AND push = $2").bind(&tag[..]).bind(push).execute(&self.pool).await?;
        Ok(())
    }

    async fn forget_push(&self, push: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM sync_wakes WHERE push = $1").bind(push).execute(&self.pool).await?;
        sqlx::query("DELETE FROM sync_quiet WHERE push = $1").bind(push).execute(&self.pool).await?;
        Ok(())
    }

    async fn set_quiet(&self, pushes: &[String], until_ms: Option<i64>) -> Result<(), StoreError> {
        match until_ms {
            Some(until) => {
                sqlx::query(
                    "INSERT INTO sync_quiet (push, until_ms) SELECT unnest($1::text[]), $2 \
                     ON CONFLICT (push) DO UPDATE SET until_ms = EXCLUDED.until_ms",
                )
                .bind(pushes)
                .bind(until)
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM sync_quiet WHERE push = ANY($1)").bind(pushes).execute(&self.pool).await?;
            }
        }
        Ok(())
    }

    async fn quiet_pushes(&self, pushes: &[String], now_ms: i64) -> Result<Vec<String>, StoreError> {
        let rows = sqlx::query("SELECT push FROM sync_quiet WHERE push = ANY($1) AND until_ms > $2 ORDER BY push")
            .bind(pushes)
            .bind(now_ms)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|row| row.get(0)).collect())
    }

    async fn prune_quiet(&self, now_ms: i64) -> Result<u64, StoreError> {
        Ok(sqlx::query("DELETE FROM sync_quiet WHERE until_ms <= $1").bind(now_ms).execute(&self.pool).await?.rows_affected())
    }

    async fn prune_wakes(&self, today: i64) -> Result<u64, StoreError> {
        Ok(sqlx::query("DELETE FROM sync_wakes WHERE until_day < $1").bind(today).execute(&self.pool).await?.rows_affected())
    }

    async fn put_picture(&self, id: &[u8; 32], body: &[u8], at: i64) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO sync_pictures (id, body, touched) VALUES ($1, $2, $3) ON CONFLICT (id) DO UPDATE SET body = EXCLUDED.body, touched = EXCLUDED.touched")
            .bind(&id[..])
            .bind(body)
            .bind(at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn get_picture(&self, id: &[u8; 32], at: i64) -> Result<Option<Vec<u8>>, StoreError> {
        let row = sqlx::query("SELECT body, touched FROM sync_pictures WHERE id = $1").bind(&id[..]).fetch_optional(&self.pool).await?;
        let Some(row) = row else { return Ok(None) };
        let touched: i64 = row.try_get("touched")?;
        if at - touched >= TOUCH_EVERY_MS {
            sqlx::query("UPDATE sync_pictures SET touched = $2 WHERE id = $1").bind(&id[..]).bind(at).execute(&self.pool).await?;
        }
        Ok(Some(row.try_get("body")?))
    }

    async fn prune_pictures(&self, before: i64) -> Result<u64, StoreError> {
        Ok(sqlx::query("DELETE FROM sync_pictures WHERE touched < $1").bind(before).execute(&self.pool).await?.rows_affected())
    }

    async fn prune(&self, before: i64) -> Result<u64, StoreError> {
        let removed = sqlx::query("DELETE FROM sync_entries WHERE at < $1").bind(before).execute(&self.pool).await?.rows_affected();
        sqlx::query("DELETE FROM sync_streams s WHERE s.last_at < $1 AND NOT EXISTS (SELECT 1 FROM sync_entries e WHERE e.stream = s.id)")
            .bind(before)
            .execute(&self.pool)
            .await?;
        sqlx::query("DELETE FROM sync_erasers e WHERE e.claimed < $1 AND NOT EXISTS (SELECT 1 FROM sync_streams s WHERE s.id = e.stream)")
            .bind(before)
            .execute(&self.pool)
            .await?;
        Ok(removed)
    }

    async fn claim(&self, stream: &StreamId, eraser: &[u8; 32], at: i64) -> Result<bool, StoreError> {
        let row = sqlx::query(
            "INSERT INTO sync_erasers (stream, eraser, claimed) VALUES ($1, $2, $3) \
             ON CONFLICT (stream) DO UPDATE SET claimed = GREATEST(sync_erasers.claimed, EXCLUDED.claimed) \
             WHERE sync_erasers.eraser = EXCLUDED.eraser RETURNING eraser",
        )
        .bind(&stream.0[..])
        .bind(&eraser[..])
        .bind(at)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    async fn eraser(&self, stream: &StreamId) -> Result<Option<[u8; 32]>, StoreError> {
        let row = sqlx::query("SELECT eraser FROM sync_erasers WHERE stream = $1").bind(&stream.0[..]).fetch_optional(&self.pool).await?;
        Ok(row.and_then(|row| row.get::<Vec<u8>, _>(0).try_into().ok()))
    }

    async fn release(&self, stream: &StreamId, eraser: &[u8; 32]) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM sync_erasers WHERE stream = $1 AND eraser = $2").bind(&stream.0[..]).bind(&eraser[..]).execute(&self.pool).await?;
        Ok(())
    }

    async fn erase(&self, stream: &StreamId, through: u64) -> Result<u64, StoreError> {
        let through = through.min(i64::MAX as u64) as i64;
        let removed = sqlx::query("DELETE FROM sync_entries WHERE stream = $1 AND seq <= $2").bind(&stream.0[..]).bind(through).execute(&self.pool).await?;
        Ok(removed.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_sync::StreamSecret;

    async fn exercise(store: &Store) {
        let a = StreamSecret::random().keys().id;
        let b = StreamSecret::random().keys().id;
        assert_eq!(store.head(&a).await.unwrap(), 0);
        assert!(store.page(&a, 0, 10).await.unwrap().is_empty());

        let first = store.append(&a, &[1; 16], b"one", 1_000).await.unwrap();
        assert_eq!(first, Appended { seq: 1, at: 1_000, fresh: true });
        let again = store.append(&a, &[1; 16], b"one", 9_999).await.unwrap();
        assert_eq!(again, Appended { seq: 1, at: 1_000, fresh: false }, "a retried append is not stored twice");
        assert_eq!(store.append(&a, &[2; 16], b"two", 2_000).await.unwrap().seq, 2);
        assert_eq!(store.append(&b, &[1; 16], b"other", 2_500).await.unwrap().seq, 1, "each stream counts on its own");
        assert_eq!(store.append(&a, &[3; 16], b"three", 3_000).await.unwrap().seq, 3);
        assert_eq!(store.head(&a).await.unwrap(), 3);
        let unknown = StreamSecret::random().keys().id;
        let heads = store.heads(&[a, b, unknown]).await.unwrap();
        assert_eq!(heads, HashMap::from([(a, 3), (b, 1)]), "streams with nothing stored are left out");
        assert!(store.heads(&[]).await.unwrap().is_empty());
        let totals = store.totals().await.unwrap();
        assert_eq!((totals.streams, totals.entries), (2, 4));
        assert!(totals.bytes >= 16, "the size counts what is stored");

        let all = store.page(&a, 0, 10).await.unwrap();
        assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(all[1].body.0, b"two");
        assert_eq!(all[1].at, 2_000);
        let later = store.page(&a, 1, 1).await.unwrap();
        assert_eq!(later.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2]);

        assert_eq!(store.prune(2_200).await.unwrap(), 2);
        assert_eq!(store.page(&a, 0, 10).await.unwrap().iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3]);
        assert_eq!(store.head(&a).await.unwrap(), 3, "numbering carries on after old entries go");
        assert_eq!(store.append(&a, &[4; 16], b"four", 4_000).await.unwrap().seq, 4);
        assert_eq!(store.prune(10_000).await.unwrap(), 3);
        assert_eq!(store.head(&b).await.unwrap(), 0, "an emptied, idle stream is forgotten");
        assert!(store.ping().await);

        exercise_wakes(store).await;
        exercise_quiet(store).await;
        exercise_pictures(store).await;
        exercise_erasers(store).await;
    }

    async fn exercise_quiet(store: &Store) {
        let (a, b) = ("fcm:quiet-a".to_string(), "fcm:quiet-b".to_string());
        let both = [a.clone(), b.clone()];
        assert!(store.quiet_pushes(&both, 1_000).await.unwrap().is_empty());
        store.set_quiet(std::slice::from_ref(&a), Some(5_000)).await.unwrap();
        assert_eq!(store.quiet_pushes(&both, 1_000).await.unwrap(), vec![a.clone()], "only the phone that asked is quiet");
        assert!(store.quiet_pushes(&both, 5_000).await.unwrap().is_empty(), "quiet ends on time");
        store.set_quiet(std::slice::from_ref(&a), Some(9_000)).await.unwrap();
        assert_eq!(store.quiet_pushes(&both, 6_000).await.unwrap(), vec![a.clone()], "asking again moves the end");
        store.set_quiet(std::slice::from_ref(&a), None).await.unwrap();
        assert!(store.quiet_pushes(&both, 6_000).await.unwrap().is_empty(), "turning it off lifts it at once");
        store.set_quiet(&both, Some(9_000)).await.unwrap();
        store.forget_push(&b).await.unwrap();
        assert_eq!(store.quiet_pushes(&both, 6_000).await.unwrap(), vec![a.clone()], "a phone that is gone takes its quiet with it");
        assert_eq!(store.prune_quiet(9_000).await.unwrap(), 1);
    }

    async fn exercise_erasers(store: &Store) {
        let stream = StreamSecret::random().keys().id;
        let (owner, member) = ([7u8; 32], [8u8; 32]);
        assert_eq!(store.eraser(&stream).await.unwrap(), None);
        assert!(store.claim(&stream, &owner, 1_000).await.unwrap(), "the first claim wins");
        assert!(store.claim(&stream, &owner, 2_000).await.unwrap(), "claiming again is fine");
        assert!(!store.claim(&stream, &member, 2_000).await.unwrap(), "nobody else can take it over");
        assert_eq!(store.eraser(&stream).await.unwrap(), Some(owner));

        for (n, at) in [(1u8, 10_000), (2, 11_000), (3, 12_000)] {
            store.append(&stream, &[n; 16], &[n], at).await.unwrap();
        }
        assert_eq!(store.erase(&stream, 2).await.unwrap(), 2);
        assert_eq!(store.page(&stream, 0, 10).await.unwrap().iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3], "what came after stays");
        assert_eq!(store.erase(&stream, commy_sync::wire::ERASE_EVERYTHING).await.unwrap(), 1);
        assert!(store.page(&stream, 0, 10).await.unwrap().is_empty());
        assert_eq!(store.head(&stream).await.unwrap(), 3, "numbering carries on so devices notice nothing new");
        assert_eq!(store.erase(&StreamSecret::random().keys().id, 9).await.unwrap(), 0);

        store.release(&stream, &member).await.unwrap();
        assert_eq!(store.eraser(&stream).await.unwrap(), Some(owner), "only the holder lets go");
        store.release(&stream, &owner).await.unwrap();
        assert_eq!(store.eraser(&stream).await.unwrap(), None);
        assert!(store.claim(&stream, &member, 3_000).await.unwrap(), "a released stream can be claimed by the next owner");

        let idle = StreamSecret::random().keys().id;
        assert!(store.claim(&idle, &owner, 3_000).await.unwrap());
        store.append(&stream, &[4; 16], b"after", 20_000).await.unwrap();
        store.prune(13_000).await.unwrap();
        assert_eq!(store.eraser(&idle).await.unwrap(), None, "a claim on a stream that never held anything goes with retention");
        assert_eq!(store.eraser(&stream).await.unwrap(), Some(member), "a claim on a known stream stays");
    }

    async fn exercise_pictures(store: &Store) {
        let (id, other) = ([3u8; 32], [4u8; 32]);
        assert_eq!(store.get_picture(&id, 1_000).await.unwrap(), None);
        store.put_picture(&id, b"first", 1_000).await.unwrap();
        store.put_picture(&id, b"sealed", 2_000).await.unwrap();
        store.put_picture(&other, b"old", 1_000).await.unwrap();
        assert_eq!(store.get_picture(&id, 2_000 + TOUCH_EVERY_MS).await.unwrap().as_deref(), Some(&b"sealed"[..]), "the latest copy wins");
        assert_eq!(store.prune_pictures(1_500 + TOUCH_EVERY_MS).await.unwrap(), 1, "a picture nobody fetched or stored again goes");
        assert_eq!(store.get_picture(&other, 3_000).await.unwrap(), None);
        assert!(store.get_picture(&id, 3_000).await.unwrap().is_some(), "fetching a picture keeps it");
    }

    async fn exercise_wakes(store: &Store) {
        let (tag, other) = ([1u8; 32], [2u8; 32]);
        assert!(store.wake_targets(&[tag], 100).await.unwrap().is_empty());
        assert!(store.register_wake(&tag, "fcm:a", 101, 100, 1).await.unwrap());
        assert!(store.register_wake(&tag, "fcm:b", 100, 100, 2).await.unwrap());
        assert!(store.register_wake(&other, "fcm:a", 101, 100, 1).await.unwrap());
        assert!(store.register_wake(&tag, "fcm:a", 100, 100, 1).await.unwrap(), "a shorter renewal keeps the longer one");
        assert_eq!(store.wake_targets(&[tag, other], 100).await.unwrap(), vec!["fcm:a", "fcm:b"], "each phone once");
        assert_eq!(store.wake_targets(&[tag], 101).await.unwrap(), vec!["fcm:a"], "expired registrations are not woken");
        for n in 0..MAX_PUSHES_PER_TAG {
            let holder = (n / MAX_PUSHES_PER_HOLDER) as i64;
            assert!(store.register_wake(&[9; 32], &format!("fcm:p{n}"), 100, 100, holder).await.unwrap());
        }
        assert!(!store.register_wake(&[9; 32], "fcm:extra", 100, 100, 0).await.unwrap(), "a full holder cannot add more");
        assert!(store.register_wake(&[9; 32], "fcm:p0", 101, 100, 0).await.unwrap(), "renewing is always allowed");
        assert!(store.register_wake(&[9; 32], "fcm:newcomer", 100, 100, 99).await.unwrap(), "a new holder takes a seat from a crowded one");
        assert_eq!(store.wake_targets(&[[9; 32]], 100).await.unwrap().len(), MAX_PUSHES_PER_TAG);
        assert!(store.wake_targets(&[[9; 32]], 100).await.unwrap().contains(&"fcm:newcomer".to_string()));
        store.forget_push("fcm:a").await.unwrap();
        assert_eq!(store.wake_targets(&[tag, other], 100).await.unwrap(), vec!["fcm:b"]);
        assert_eq!(store.prune_wakes(101).await.unwrap(), MAX_PUSHES_PER_TAG as u64);
        assert!(store.wake_targets(&[tag], 100).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn memory_store_keeps_ordered_idempotent_streams() {
        exercise(&Store::memory()).await;
    }

    #[tokio::test]
    async fn postgres_store_keeps_ordered_idempotent_streams() {
        let Ok(url) = std::env::var("SYNC_POSTGRES_TEST_URL") else {
            eprintln!("SYNC_POSTGRES_TEST_URL is not set, skipping the Postgres store test");
            return;
        };
        let name = format!("commy_sync_test_{}", rand::random::<u32>());
        let url = format!("{}/{name}", url.trim_end_matches('/'));
        let store = Store::postgres(&url).await.expect("the store creates its own database");
        exercise(&store).await;
        let again = Store::postgres(&url).await.expect("the schema applies twice");
        assert!(again.ping().await);
    }

    async fn split_logins(admin_url: &str) -> (String, String) {
        let tag = rand::random::<u32>();
        let (database, owner, app) = (format!("commy_sync_split_{tag}"), format!("commy_sync_owner_{tag}"), format!("commy_sync_app_{tag}"));
        let admin: PgConnectOptions = admin_url.parse().unwrap();
        let mut server = admin.clone().database("postgres").connect().await.unwrap();
        for statement in [
            format!("CREATE ROLE {owner} LOGIN PASSWORD 'owner-secret'"),
            format!("CREATE ROLE {app} LOGIN PASSWORD 'app-secret'"),
            format!("CREATE DATABASE {database} OWNER {owner}"),
            format!("REVOKE ALL ON DATABASE {database} FROM PUBLIC"),
            format!("GRANT CONNECT ON DATABASE {database} TO {app}"),
        ] {
            sqlx::query(&statement).execute(&mut server).await.unwrap();
        }
        let mut inside = admin.clone().database(&database).connect().await.unwrap();
        for statement in [
            "REVOKE ALL ON SCHEMA public FROM PUBLIC".to_string(),
            format!("GRANT USAGE ON SCHEMA public TO {app}"),
            format!("ALTER DEFAULT PRIVILEGES FOR ROLE {owner} IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {app}"),
        ] {
            sqlx::query(&statement).execute(&mut inside).await.unwrap();
        }
        let login = |role: &str, password: &str| {
            format!("postgres://{role}:{password}@{}:{}/{database}", admin.get_host(), admin.get_port())
        };
        (login(&app, "app-secret"), login(&owner, "owner-secret"))
    }

    #[tokio::test]
    async fn postgres_app_login_runs_on_a_schema_its_owner_login_made() {
        let Ok(url) = std::env::var("SYNC_POSTGRES_TEST_URL") else { return };
        let (app, owner) = split_logins(&url).await;
        assert!(Store::postgres(&app).await.is_err(), "the app login cannot make tables");
        let store = Store::postgres_with_owner(&app, Some(&owner), 4).await.expect("the owner login makes the schema");
        exercise(&store).await;
        let Store::Postgres(pg) = &store else { unreachable!() };
        let made = sqlx::query("CREATE TABLE sync_extra (id INT)").execute(&pg.pool).await;
        assert!(made.is_err(), "the running store cannot change the schema");
        let again = Store::postgres_with_owner(&app, Some(&owner), 4).await.expect("the schema applies twice");
        assert!(again.ping().await);
    }

    #[tokio::test]
    async fn postgres_keeps_the_first_server_key_it_was_given() {
        let Ok(url) = std::env::var("SYNC_POSTGRES_TEST_URL") else { return };
        let url = format!("{}/commy_sync_key_{}", url.trim_end_matches('/'), rand::random::<u32>());
        let store = Store::postgres(&url).await.unwrap();
        assert_eq!(store.server_key_seed([1; 32]).await.unwrap(), [1; 32]);
        assert_eq!(store.server_key_seed([2; 32]).await.unwrap(), [1; 32]);
        let reopened = Store::postgres(&url).await.unwrap();
        assert_eq!(reopened.server_key_seed([3; 32]).await.unwrap(), [1; 32]);
    }

    #[tokio::test]
    async fn postgres_batches_many_streams_at_once_without_gaps_or_doubles() {
        let Ok(url) = std::env::var("SYNC_POSTGRES_TEST_URL") else { return };
        let url = format!("{}/commy_sync_batch_{}", url.trim_end_matches('/'), rand::random::<u32>());
        let store = std::sync::Arc::new(Store::postgres(&url).await.unwrap());
        let streams: Vec<StreamId> = (0..6).map(|_| StreamSecret::random().keys().id).collect();
        let mut tasks = Vec::new();
        for i in 0..600u16 {
            let store = store.clone();
            let stream = streams[usize::from(i) % streams.len()];
            let nonce = [(i % 250) as u8; 16];
            tasks.push(tokio::spawn(async move { (stream, nonce, store.append(&stream, &nonce, &i.to_le_bytes(), i64::from(i)).await.unwrap()) }));
        }
        let mut by_key: HashMap<(StreamId, [u8; 16]), u64> = HashMap::new();
        for task in tasks {
            let (stream, nonce, done) = task.await.unwrap();
            let seq = *by_key.entry((stream, nonce)).or_insert(done.seq);
            assert_eq!(seq, done.seq, "every copy of one nonce gets the same number");
        }
        for stream in &streams {
            let count = by_key.keys().filter(|(s, _)| s == stream).count() as u64;
            let seqs: Vec<u64> = store.page(stream, 0, 1_000).await.unwrap().iter().map(|e| e.seq).collect();
            assert_eq!(seqs, (1..=count).collect::<Vec<_>>());
            assert_eq!(store.head(stream).await.unwrap(), count);
        }
    }

    #[tokio::test]
    async fn postgres_appends_race_without_doubling() {
        let Ok(url) = std::env::var("SYNC_POSTGRES_TEST_URL") else { return };
        let url = format!("{}/commy_sync_race_{}", url.trim_end_matches('/'), rand::random::<u32>());
        let store = std::sync::Arc::new(Store::postgres(&url).await.unwrap());
        let stream = StreamSecret::random().keys().id;
        let mut tasks = Vec::new();
        for i in 0..40u8 {
            let store = store.clone();
            tasks.push(tokio::spawn(async move { store.append(&stream, &[i % 20; 16], &[i], 1).await.unwrap().seq }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        let seqs: Vec<u64> = store.page(&stream, 0, 100).await.unwrap().iter().map(|e| e.seq).collect();
        assert_eq!(seqs, (1..=20).collect::<Vec<_>>());
    }
}
