use crate::lock_or_recover::LockOrRecover;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use chrono::Utc;
use commy_sync::wake::{
    quiet_due, seat_tag, sealed_preview, wake_day, Quiet, RingTags, WakeForget, WakeQuiet, WakeRegister, WakeRing, WakeSeat, MAX_DAYS_AHEAD, MAX_RING_TAGS,
    MAX_URGENT_TAGS,
};
use commy_sync::StreamKeys;
use commy_core::{Presence, ServerId};
use commy_sync::wire::Bytes;
use data_encoding::BASE64;
use rand::Rng;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::state::App;
use crate::{dm_sync, server_wake, sync_link};

const RING_DELAY_MS: std::ops::Range<u64> = 1_000..4_000;
const REGISTER_GAP_MS: std::ops::Range<u64> = 300..1_500;
const FRESH_GAP_MS: std::ops::Range<u64> = 50..250;
const FRESH_BURST: usize = 100;
const PACED_GAP_MS: std::ops::Range<u64> = 1_100..1_400;
const LIMIT_PAUSE: Duration = Duration::from_secs(15);
const LIMIT_PAUSES_PER_PASS: usize = 8;
pub const KEPT_FILE: &str = "wake-tags.json";
const SEND_RETRIES: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(10)];
const RETRY_LATER: Duration = Duration::from_secs(60);
const FORGET_EVERYTHING_WAIT: Duration = Duration::from_secs(15);
const QUIET_CHECK_EVERY: Duration = Duration::from_secs(15);
const QUIET_RETRY_MAX: Duration = Duration::from_secs(5 * 60);

type Tag = ([u8; 32], i64);
type Tagged = Vec<(Tag, Source)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    Dm,
    Server(ServerId),
    Seat,
}

struct Registered {
    push: String,
    base: String,
    tags: HashMap<Tag, Source>,
    earlier: HashMap<Tag, Source>,
    swept: HashSet<Tag>,
    kept_whole: bool,
    off_on: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    push: String,
    base: String,
    tags: Vec<(Bytes<32>, i64, Source)>,
}

static TOKEN: Mutex<Option<String>> = Mutex::new(None);
static REGISTERED: Mutex<Option<Registered>> = Mutex::new(None);
static REGISTERING: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);
static RETRY_SOON: AtomicBool = AtomicBool::new(false);
static MAY_NOTIFY: AtomicBool = AtomicBool::new(false);
static HANDLE: OnceLock<AppHandle> = OnceLock::new();

pub use commy_net::server_wake::wake_url;

pub fn today() -> i64 {
    wake_day(Utc::now().timestamp_millis())
}

pub fn preview(app: &App, keys: &StreamKeys, author: &str, channel: Option<String>, text: &str, call: bool, ended: bool) -> Option<String> {
    let identity = app.identity()?;
    sealed_preview(keys, today(), |msg| identity.sign(msg).0, author, channel, text, call, ended)
}

pub async fn ring_tags(http: reqwest::Client, tags: RingTags, preview: Option<String>) {
    ring_tags_at(http, None, tags, preview).await;
}

fn ring_base(home_sync: Option<String>) -> Option<String> {
    home_sync.or_else(sync_link::url).as_deref().and_then(wake_url)
}

pub async fn ring_tags_at(http: reqwest::Client, home_sync: Option<String>, tags: RingTags, preview: Option<String>) {
    let Some(base) = ring_base(home_sync) else { return };
    if tags.is_empty() {
        return;
    }
    let delay = rand::thread_rng().gen_range(RING_DELAY_MS);
    tokio::time::sleep(Duration::from_millis(delay)).await;
    for body in tags.rings(preview) {
        post_ring(&http, &base, &body).await;
    }
}

async fn post_ring(http: &reqwest::Client, base: &str, body: &WakeRing) {
    match http.post(format!("{base}/ring")).json(body).send().await {
        Ok(res) if res.status().is_success() => tracing::info!("rang {} wake-up tags", body.tags.len()),
        Ok(res) => tracing::info!("the sync service refused a wake-up ring: {}", res.status()),
        Err(e) => tracing::info!("could not ring a wake-up: {e}"),
    }
}

pub async fn ring_at(http: reqwest::Client, home_sync: Option<String>, tags: Vec<[u8; 32]>, preview: Option<String>, urgent: bool) {
    let Some(base) = ring_base(home_sync) else { return };
    if tags.is_empty() {
        return;
    }
    let delay = rand::thread_rng().gen_range(RING_DELAY_MS);
    tokio::time::sleep(Duration::from_millis(delay)).await;
    let chunk_size = if urgent { MAX_URGENT_TAGS } else { MAX_RING_TAGS };
    for chunk in tags.chunks(chunk_size) {
        let body = WakeRing { tags: chunk.iter().map(|tag| Bytes(*tag)).collect(), preview: preview.clone(), urgent, ..Default::default() };
        post_ring(&http, &base, &body).await;
    }
}

fn seat_tags(app: &App, days: &[i64]) -> Option<Vec<Tag>> {
    let identity = app.identity()?;
    let me = app.profile.lock_or_recover().as_ref()?.id.to_string();
    Some(days.iter().map(|day| (seat_tag(&identity.to_bytes(), &me, *day), *day)).collect())
}

pub fn hush_own_phones(app: &App, tags: &mut RingTags) {
    let Some(seats) = seat_tags(app, &[today()]) else { return };
    tags.hush.extend(seats.into_iter().map(|(seat, _)| seat));
}

pub async fn beat_seat(app: &App) {
    let Some(base) = sync_link::url().as_deref().and_then(wake_url) else { return };
    let Some(seats) = seat_tags(app, &[today()]) else { return };
    for (seat, _) in seats {
        match app.http.post(format!("{base}/seat")).json(&WakeSeat { seat: Bytes(seat) }).send().await {
            Ok(res) if res.status().is_success() => tracing::debug!("told the sync service you are at this computer"),
            Ok(res) => tracing::debug!("the sync service did not take the seat beat: {}", res.status()),
            Err(e) => tracing::debug!("could not send the seat beat: {e}"),
        }
    }
}

fn quiet_wanted(app: &App) -> Option<Quiet> {
    let profile = app.profile.lock_or_recover().clone()?;
    Some(Quiet::of(profile.presence == Presence::DoNotDisturb, profile.presence_until.map(|secs| secs.saturating_mul(1000))))
}

async fn tell_quiet(app: &App, quiet: Quiet) -> bool {
    let Some(base) = sync_link::url().as_deref().and_then(wake_url) else { return false };
    let Some(seats) = seat_tags(app, &[today()]) else { return false };
    let until_ms = quiet.until_ms(Utc::now().timestamp_millis());
    let mut told = true;
    for (seat, _) in seats {
        match app.http.post(format!("{base}/quiet")).json(&WakeQuiet { seat: Bytes(seat), until_ms }).send().await {
            Ok(res) if res.status().is_success() => tracing::info!("told the sync service about do not disturb: {quiet:?}"),
            Ok(res) => tracing::info!("the sync service did not take do not disturb: {}", res.status()),
            Err(e) => {
                tracing::info!("could not tell the sync service about do not disturb: {e}");
                told = false;
            }
        }
    }
    told
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QuietMiss {
    quiet: Quiet,
    misses: u32,
    at_ms: i64,
}

fn quiet_retry_ms(misses: u32) -> i64 {
    (QUIET_CHECK_EVERY.as_millis() as i64).saturating_mul(1 << misses.min(5)).min(QUIET_RETRY_MAX.as_millis() as i64)
}

fn quiet_held_back(missed: Option<QuietMiss>, wanted: Quiet, now_ms: i64) -> bool {
    missed.is_some_and(|miss| miss.quiet == wanted && now_ms - miss.at_ms < quiet_retry_ms(miss.misses))
}

fn quiet_missed(missed: Option<QuietMiss>, wanted: Quiet, now_ms: i64) -> QuietMiss {
    let misses = missed.filter(|miss| miss.quiet == wanted).map_or(0, |miss| miss.misses + 1);
    QuietMiss { quiet: wanted, misses, at_ms: now_ms }
}

pub async fn run_quiet_hours(handle: AppHandle) {
    let mut sent: Option<(Quiet, i64)> = None;
    let mut missed: Option<QuietMiss> = None;
    loop {
        tokio::time::sleep(QUIET_CHECK_EVERY).await;
        let app = handle.state::<App>();
        let Some(wanted) = quiet_wanted(&app) else { continue };
        let now_ms = Utc::now().timestamp_millis();
        if !quiet_due(wanted, sent, now_ms) || quiet_held_back(missed, wanted, now_ms) {
            continue;
        }
        if tell_quiet(&app, wanted).await {
            sent = Some((wanted, now_ms));
            missed = None;
        } else {
            missed = Some(quiet_missed(missed, wanted, now_ms));
        }
    }
}

#[cfg(mobile)]
pub fn set_token(handle: &AppHandle, push: Option<String>, allowed: bool) {
    let token = push.filter(|push| commy_sync::wake::push_target(push).is_some());
    let newly_allowed = allowed && !MAY_NOTIFY.swap(allowed, Ordering::SeqCst);
    let changed = {
        let mut held = TOKEN.lock_or_recover();
        let changed = *held != token;
        *held = token;
        changed
    };
    if changed || newly_allowed {
        register(handle);
    }
}

pub fn handle() -> Option<AppHandle> {
    HANDLE.get().cloned()
}

pub fn register_again() {
    if let Some(handle) = HANDLE.get() {
        register(handle);
    }
}

fn target() -> Option<(String, String)> {
    let push = TOKEN.lock_or_recover().clone()?;
    let base = sync_link::url().as_deref().and_then(wake_url)?;
    Some((push, base))
}

pub fn register(handle: &AppHandle) {
    let _ = HANDLE.set(handle.clone());
    if cfg!(mobile) {
        if let Some(app) = handle.try_state::<App>() {
            server_wake::wake_when_mutes_end(&app, handle);
        }
    }
    if target().is_none() {
        ask_token(handle);
        return;
    }
    if REGISTERING.swap(true, Ordering::SeqCst) {
        AGAIN.store(true, Ordering::SeqCst);
        return;
    }
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            AGAIN.store(false, Ordering::SeqCst);
            let done = match target() {
                Some((push, base)) => register_now(&handle, push, base).await,
                None => true,
            };
            if !done {
                retry_later();
            }
            REGISTERING.store(false, Ordering::SeqCst);
            if !AGAIN.load(Ordering::SeqCst) || REGISTERING.swap(true, Ordering::SeqCst) {
                break;
            }
        }
    });
}

pub async fn forget_everything(app: &App) {
    if cfg!(mobile) {
        phone::save_previews(serde_json::json!({ "keys": [] }));
    }
    let Some((push, base)) = target() else { return };
    let today = today();
    let held: Vec<Tag> = {
        let guard = REGISTERED.lock_or_recover();
        let Some(registered) = guard.as_ref().filter(|r| r.push == push) else { return };
        let all: HashSet<Tag> = registered.tags.keys().chain(registered.earlier.keys()).filter(|tag| tag.1 >= today).copied().collect();
        all.into_iter().collect()
    };
    if held.is_empty() {
        return;
    }
    let http = app.http.clone();
    if tokio::time::timeout(FORGET_EVERYTHING_WAIT, forget(app, &http, &push, &base, today, held)).await.is_err() {
        tracing::info!("some wake-up tags were left to expire on their own");
    }
}

fn days_from(today: i64) -> Vec<i64> {
    (0..MAX_DAYS_AHEAD).map(|ahead| today + ahead).collect()
}

fn begin(push: &str, base: &str, earlier: impl FnOnce() -> Option<HashMap<Tag, Source>>) {
    let mut guard = REGISTERED.lock_or_recover();
    if guard.as_ref().is_none_or(|r| r.push != push || r.base != base) {
        let earlier = earlier();
        let kept_whole = earlier.is_some();
        *guard = Some(Registered {
            push: push.to_string(),
            base: base.to_string(),
            tags: HashMap::new(),
            earlier: earlier.unwrap_or_default(),
            swept: HashSet::new(),
            kept_whole,
            off_on: None,
        });
    }
}

fn still_needed(push: &str, today: i64, wanted: Vec<(Tag, Source)>) -> Vec<(Tag, Source)> {
    let mut guard = REGISTERED.lock_or_recover();
    let Some(registered) = guard.as_mut().filter(|r| r.push == push) else { return Vec::new() };
    if registered.off_on == Some(today) {
        return Vec::new();
    }
    registered.tags.retain(|(_, day), _| *day >= today);
    wanted.into_iter().filter(|(tag, _)| !registered.tags.contains_key(tag)).collect()
}

fn fresh_first(push: &str, needed: Vec<(Tag, Source)>) -> (Tagged, Tagged) {
    let guard = REGISTERED.lock_or_recover();
    let Some(registered) = guard.as_ref().filter(|r| r.push == push) else { return (needed, Vec::new()) };
    needed.into_iter().partition(|(tag, _)| !registered.earlier.contains_key(tag))
}

fn no_longer_wanted(push: &str, today: i64, wanted: &[(Tag, Source)], settled: impl Fn(&Source) -> bool) -> Vec<Tag> {
    let guard = REGISTERED.lock_or_recover();
    let Some(registered) = guard.as_ref().filter(|r| r.push == push) else { return Vec::new() };
    let wanted: HashSet<&Tag> = wanted.iter().map(|(tag, _)| tag).collect();
    let stale: HashSet<Tag> = registered
        .tags
        .iter()
        .chain(&registered.earlier)
        .filter(|(tag, source)| tag.1 >= today && !wanted.contains(tag) && settled(source))
        .map(|(tag, _)| *tag)
        .collect();
    stale.into_iter().collect()
}

fn to_sweep(push: &str, today: i64, wanted: &[(Tag, Source)], unwanted: Vec<Tag>) -> Vec<Tag> {
    let guard = REGISTERED.lock_or_recover();
    let Some(registered) = guard.as_ref().filter(|r| r.push == push && !r.kept_whole) else { return Vec::new() };
    let wanted: HashSet<&Tag> = wanted.iter().map(|(tag, _)| tag).collect();
    let sweep: HashSet<Tag> = unwanted.into_iter().filter(|tag| tag.1 >= today && !wanted.contains(tag) && !registered.swept.contains(tag)).collect();
    sweep.into_iter().collect()
}

fn kept_now(push: &str, today: i64) -> Option<Kept> {
    let guard = REGISTERED.lock_or_recover();
    let registered = guard.as_ref().filter(|r| r.push == push)?;
    let held: HashMap<&Tag, &Source> = registered.earlier.iter().chain(&registered.tags).filter(|(tag, _)| tag.1 >= today).collect();
    Some(Kept { push: registered.push.clone(), base: registered.base.clone(), tags: held.into_iter().map(|((tag, day), source)| (Bytes(*tag), *day, *source)).collect() })
}

fn kept_path(app: &App) -> Option<PathBuf> {
    app.base_dir().map(|dir| dir.join(KEPT_FILE))
}

fn load_kept(app: &App, push: &str, base: &str) -> Option<HashMap<Tag, Source>> {
    let kept = kept_path(app).and_then(|path| crate::persist::read_json::<Kept>(&path))?;
    if kept.push != push || kept.base != base {
        tracing::info!("the wake-up tags kept from an earlier run were for another push token or sync service");
        return None;
    }
    tracing::info!("{} wake-up tags kept from an earlier run", kept.tags.len());
    Some(kept.tags.into_iter().map(|(tag, day, source)| ((tag.0, day), source)).collect())
}

fn save_kept(app: &App, push: &str, today: i64) {
    let (Some(path), Some(kept)) = (kept_path(app), kept_now(push, today)) else { return };
    if let Err(e) = crate::persist::write_secret_json(&path, &kept) {
        tracing::info!("could not remember the wake-up tags: {e}");
    }
}

fn note(push: &str, update: impl FnOnce(&mut Registered)) {
    if let Some(registered) = REGISTERED.lock_or_recover().as_mut().filter(|r| r.push == push) {
        update(registered);
    }
}

fn retry_later() {
    if RETRY_SOON.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async {
        tokio::time::sleep(RETRY_LATER).await;
        RETRY_SOON.store(false, Ordering::SeqCst);
        register_again();
    });
}

async fn post(http: &reqwest::Client, url: &str, body: &impl Serialize) -> Result<StatusCode, reqwest::Error> {
    let mut waits = SEND_RETRIES.iter();
    loop {
        match http.post(url).json(body).send().await {
            Ok(res) => return Ok(res.status()),
            Err(e) => match waits.next() {
                Some(wait) => {
                    tracing::info!("retrying a wake-up request: {e}");
                    tokio::time::sleep(*wait).await;
                }
                None => return Err(e),
            },
        }
    }
}

async fn register_now(handle: &AppHandle, push: String, base: String) -> bool {
    let app = handle.state::<App>();
    let today = today();
    begin(&push, &base, || load_kept(&app, &push, &base));
    share_previews(&app, today);
    let done = sync_tags(&app, &push, &base, today).await;
    save_kept(&app, &push, today);
    if done && cfg!(mobile) && MAY_NOTIFY.load(Ordering::SeqCst) {
        crate::note_phone_reachable(&app, handle).await;
    }
    done
}

fn phone_previews(app: &App, days: &[i64]) -> serde_json::Value {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id.to_string());
    let mut keys: Vec<serde_json::Value> = dm_sync::preview_keys(app, days).iter().map(|key| serde_json::json!({ "k": BASE64.encode(key) })).collect();
    keys.extend(server_wake::preview_keys(app, days).iter().map(|(server, key)| serde_json::json!({ "k": BASE64.encode(key), "s": server.to_string() })));
    let users: std::collections::BTreeMap<String, String> =
        app.dms.lock_or_recover().contacts.iter().map(|(id, profile)| (id.to_string(), profile.visible_name().to_string())).collect();
    serde_json::json!({ "me": me, "keys": keys, "servers": server_wake::labels(app), "users": users, "userKeys": dm_sync::signer_keys(app) })
}

fn share_previews(app: &App, today: i64) {
    if cfg!(mobile) {
        phone::save_previews(phone_previews(app, &days_from(today)));
    }
}

async fn sync_tags(app: &App, push: &str, base: &str, today: i64) -> bool {
    let push = push.to_string();
    let days = days_from(today);
    let dm = dm_sync::wake_tags(app, &days);
    let servers = server_wake::wake_tags(app, &days);
    let seats = seat_tags(app, &days);
    let dm_settled = dm.is_some();
    let seat_settled = seats.is_some();
    let mut wanted: Vec<(Tag, Source)> = dm.unwrap_or_default().into_iter().map(|tag| (tag, Source::Dm)).collect();
    wanted.extend(servers.tags.into_iter().map(|(server, tag)| (tag, Source::Server(server))));
    wanted.extend(seats.unwrap_or_default().into_iter().map(|tag| (tag, Source::Seat)));
    let stale = no_longer_wanted(&push, today, &wanted, |source| match source {
        Source::Dm => dm_settled,
        Source::Server(server) => !servers.unsettled.contains(server),
        Source::Seat => seat_settled,
    });
    let http = app.http.clone();
    let (fresh, kept) = fresh_first(&push, still_needed(&push, today, wanted.clone()));
    if let Err(done) = register_tags(app, &http, &push, base, today, soonest_first(fresh), Pass::Fresh).await {
        return done;
    }
    if AGAIN.load(Ordering::SeqCst) {
        tracing::info!("registered the new wake-up tags, then started over for newer settings");
        return true;
    }
    let forgotten = forget(app, &http, &push, base, today, stale).await;
    let sweep = to_sweep(&push, today, &wanted, servers.unwanted.into_iter().map(|(_, tag)| tag).collect());
    let swept = forget(app, &http, &push, base, today, sweep).await;
    if let Err(done) = register_tags(app, &http, &push, base, today, kept, Pass::Kept).await {
        return done;
    }
    forgotten && swept
}

fn soonest_first(mut tags: Tagged) -> Tagged {
    tags.sort_by_key(|((_, day), _)| *day);
    tags
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    Fresh,
    Kept,
}

impl Pass {
    fn gap_ms(self, sent: usize, paused: bool) -> std::ops::Range<u64> {
        match self {
            _ if paused => PACED_GAP_MS,
            Pass::Fresh if sent < FRESH_BURST => FRESH_GAP_MS,
            Pass::Fresh => PACED_GAP_MS,
            Pass::Kept => REGISTER_GAP_MS,
        }
    }

    fn yields_to_newer_settings(self) -> bool {
        self == Pass::Kept
    }
}

async fn register_tags(app: &App, http: &reqwest::Client, push: &str, base: &str, today: i64, tags: Tagged, pass: Pass) -> Result<(), bool> {
    let mut registered = 0;
    let mut pauses = 0;
    for ((tag, day), source) in tags {
        let status = loop {
            let gap = rand::thread_rng().gen_range(pass.gap_ms(registered, pauses > 0));
            tokio::time::sleep(Duration::from_millis(gap)).await;
            let body = WakeRegister { tag: Bytes(tag), push: push.to_string(), until: day };
            let status = post(http, &format!("{base}/register"), &body).await;
            if !matches!(status, Ok(StatusCode::TOO_MANY_REQUESTS)) || !wait_out_limit(pauses) {
                break status;
            }
            pauses += 1;
            tracing::info!("wake-up registration slowed after {registered}: too many at once, going on at a gentler pace");
            tokio::time::sleep(LIMIT_PAUSE).await;
        };
        match status {
            Ok(status) if status.is_success() => {
                registered += 1;
                note(push, |r| {
                    r.tags.insert((tag, day), source);
                    r.swept.remove(&(tag, day));
                });
                save_kept(app, push, today);
                if pass.yields_to_newer_settings() && AGAIN.load(Ordering::SeqCst) {
                    tracing::info!("registered {registered} wake-up tags, then started over for newer settings");
                    return Err(true);
                }
            }
            Ok(StatusCode::NOT_FOUND) => {
                tracing::info!("the sync service does not offer wake-ups");
                note(push, |r| r.off_on = Some(today));
                return Err(true);
            }
            Ok(StatusCode::TOO_MANY_REQUESTS) => {
                tracing::info!("wake-up registration paused after {registered}: too many at once");
                return Err(false);
            }
            Ok(status) => tracing::info!("the sync service refused a wake-up registration: {status}"),
            Err(e) => {
                tracing::info!("could not register for wake-ups: {e}");
                return Err(false);
            }
        }
    }
    if registered > 0 {
        tracing::info!("registered {registered} wake-up tags");
    }
    Ok(())
}

fn wait_out_limit(pauses: usize) -> bool {
    pauses < LIMIT_PAUSES_PER_PASS
}

async fn forget(app: &App, http: &reqwest::Client, push: &str, base: &str, today: i64, stale: Vec<Tag>) -> bool {
    let mut forgotten = 0;
    for (tag, day) in stale {
        let gap = rand::thread_rng().gen_range(REGISTER_GAP_MS);
        tokio::time::sleep(Duration::from_millis(gap)).await;
        let body = WakeForget { tag: Bytes(tag), push: push.to_string() };
        match post(http, &format!("{base}/forget"), &body).await {
            Ok(status) if status.is_success() || status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED => {
                forgotten += 1;
                note(push, |r| {
                    r.tags.remove(&(tag, day));
                    r.earlier.remove(&(tag, day));
                    r.swept.insert((tag, day));
                });
                save_kept(app, push, today);
            }
            Ok(status) => {
                tracing::info!("the sync service did not drop a wake-up tag: {status}");
                return false;
            }
            Err(e) => {
                tracing::info!("could not drop a wake-up tag: {e}");
                return false;
            }
        }
    }
    if forgotten > 0 {
        tracing::info!("dropped {forgotten} wake-up tags no longer wanted");
    }
    true
}

#[cfg(mobile)]
mod phone_push {
    use crate::lock_or_recover::LockOrRecover;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use serde::Deserialize;
    use tauri::plugin::PluginHandle;
    use tauri::{AppHandle, Wry};

    #[derive(Deserialize, Default)]
    struct TokenAnswer {
        #[serde(default)]
        token: Option<String>,
        #[serde(default = "firebase")]
        service: String,
        #[serde(default)]
        allowed: bool,
        #[serde(default)]
        problem: Option<String>,
    }

    fn firebase() -> String {
        commy_sync::wake::PushService::Fcm.prefix().to_string()
    }

    impl TokenAnswer {
        fn push(&self) -> Option<String> {
            self.token.as_ref().map(|token| format!("{}:{token}", self.service))
        }

        fn summary(&self) -> String {
            let token = match (&self.token, &self.problem) {
                (Some(_), _) => format!("a {} push token", self.service),
                (None, Some(problem)) => format!("no push token ({problem})"),
                (None, None) => "no push token".to_string(),
            };
            let notify = if self.allowed { "allowed" } else { "not allowed" };
            format!("{token}, notifications {notify}")
        }
    }

    static LAST_SUMMARY: Mutex<Option<String>> = Mutex::new(None);

    fn note_answer(answer: &TokenAnswer) {
        let summary = answer.summary();
        let mut last = LAST_SUMMARY.lock_or_recover();
        if last.as_deref() != Some(summary.as_str()) {
            tracing::info!("the phone gave {summary}");
            *last = Some(summary);
        }
    }

    static PLUGIN: Mutex<Option<PluginHandle<Wry>>> = Mutex::new(None);
    static ASKING: AtomicBool = AtomicBool::new(false);

    pub fn init() -> tauri::plugin::TauriPlugin<Wry> {
        tauri::plugin::Builder::new("push-wake")
            .setup(|app, api| {
                #[cfg(target_os = "android")]
                let plugin = api.register_android_plugin("chat.commy.mobile", "PushPlugin")?;
                #[cfg(target_os = "ios")]
                let plugin = commy_ios_push::register(&api)?;
                *PLUGIN.lock_or_recover() = Some(plugin);
                fetch_token(app.clone());
                Ok(())
            })
            .build()
    }

    fn plugin() -> Option<PluginHandle<Wry>> {
        PLUGIN.lock_or_recover().clone()
    }

    #[derive(Deserialize, Default)]
    struct TargetAnswer {
        #[serde(default)]
        target: Option<String>,
    }

    pub fn save_previews(previews: serde_json::Value) {
        let Some(plugin) = plugin() else { return };
        #[cfg(target_os = "ios")]
        let previews = serde_json::json!({ "json": previews.to_string() });
        let _ = std::thread::Builder::new().name("push-previews".into()).spawn(move || {
            if let Err(e) = plugin.run_mobile_plugin::<serde_json::Value>("previews", previews) {
                tracing::info!("could not hand message previews to the phone: {e}");
            }
        });
    }

    pub fn take_target() -> Option<String> {
        let plugin = plugin()?;
        plugin.run_mobile_plugin::<TargetAnswer>("takeTarget", serde_json::json!({})).ok()?.target
    }

    #[cfg(target_os = "android")]
    pub fn show(title: &str, body: &str, target: Option<String>) -> Result<(), String> {
        let plugin = plugin().ok_or("notifications are not ready")?;
        let args = serde_json::json!({ "title": title, "body": body, "target": target });
        std::thread::Builder::new()
            .name("push-show".into())
            .spawn(move || {
                if let Err(e) = plugin.run_mobile_plugin::<serde_json::Value>("show", args) {
                    tracing::info!("could not show a notification: {e}");
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn fetch_token(handle: AppHandle) {
        let Some(plugin) = plugin() else { return };
        if ASKING.swap(true, Ordering::SeqCst) {
            return;
        }
        let asked = std::thread::Builder::new().name("push-token".into()).spawn(move || {
            let answer = plugin.run_mobile_plugin::<TokenAnswer>("token", serde_json::json!({}));
            ASKING.store(false, Ordering::SeqCst);
            match answer {
                Ok(answer) => {
                    note_answer(&answer);
                    super::set_token(&handle, answer.push(), answer.allowed)
                }
                Err(e) => tracing::info!("no push token: {e}"),
            }
        });
        if asked.is_err() {
            ASKING.store(false, Ordering::SeqCst);
        }
    }
}

#[cfg(mobile)]
pub use phone_push::init;

#[cfg(target_os = "android")]
pub use phone_push::show;

#[cfg(mobile)]
use phone_push as phone;

#[cfg(not(mobile))]
mod phone {
    pub fn save_previews(_previews: serde_json::Value) {}

    pub fn take_target() -> Option<String> {
        None
    }
}

static TARGET: Mutex<Option<String>> = Mutex::new(None);
static UI_TAKES_TARGETS: AtomicBool = AtomicBool::new(false);

fn opened(handle: &AppHandle, target: Option<String>) -> Option<String> {
    let target = target?;
    match target.strip_prefix("call:") {
        Some(user) => {
            let target = format!("dm:{user}");
            if !crate::toast::valid_target(&target) {
                return None;
            }
            crate::calls::answer_from_notification(handle, user);
            Some(target)
        }
        None => Some(target).filter(|t| crate::toast::valid_target(t)),
    }
}

fn tapped(handle: &AppHandle) -> bool {
    let Some(target) = opened(handle, phone::take_target()) else { return false };
    if let Some(target) = for_open_page(target) {
        use tauri::Emitter;
        let _ = handle.emit("notification-clicked", target);
    }
    true
}

fn for_open_page(target: String) -> Option<String> {
    if UI_TAKES_TARGETS.load(Ordering::SeqCst) {
        return Some(target);
    }
    *TARGET.lock_or_recover() = Some(target);
    None
}

const IOS_TAP_LOOKS_MS: [u64; 5] = [0, 300, 700, 1500, 3000];
const ANDROID_TAP_LOOKS_MS: [u64; 1] = [0];

fn tap_looks_ms() -> &'static [u64] {
    if cfg!(target_os = "ios") {
        &IOS_TAP_LOOKS_MS
    } else {
        &ANDROID_TAP_LOOKS_MS
    }
}

fn look_for_tap(handle: &AppHandle) {
    for wait in tap_looks_ms() {
        std::thread::sleep(std::time::Duration::from_millis(*wait));
        if tapped(handle) {
            return;
        }
    }
}

fn look_for_tap_soon(handle: &AppHandle) {
    let handle = handle.clone();
    let _ = std::thread::Builder::new().name("push-tap".into()).spawn(move || look_for_tap(&handle));
}

pub fn page_reloading() {
    UI_TAKES_TARGETS.store(false, Ordering::SeqCst);
}

#[tauri::command]
pub async fn take_notification_target(handle: AppHandle) -> Option<String> {
    UI_TAKES_TARGETS.store(true, Ordering::SeqCst);
    if let Some(target) = TARGET.lock_or_recover().take() {
        return Some(target);
    }
    let target = tauri::async_runtime::spawn_blocking(phone::take_target).await.ok().flatten();
    let target = opened(&handle, target);
    if target.is_none() && cfg!(target_os = "ios") {
        look_for_tap_soon(&handle);
    }
    target
}

#[cfg(mobile)]
fn ask_token(handle: &AppHandle) {
    if TOKEN.lock_or_recover().is_none() {
        phone_push::fetch_token(handle.clone());
    }
}

#[cfg(desktop)]
fn ask_token(_handle: &AppHandle) {}

pub fn on_resumed(handle: &AppHandle) {
    #[cfg(mobile)]
    phone_push::fetch_token(handle.clone());
    if cfg!(mobile) {
        look_for_tap_soon(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_while_the_page_reloads_waits_for_the_new_page() {
        let target = "channel:11111111-1111-1111-1111-111111111111:22222222-2222-2222-2222-222222222222".to_string();
        UI_TAKES_TARGETS.store(true, Ordering::SeqCst);
        assert_eq!(for_open_page(target.clone()), Some(target.clone()), "a started page opens the tap itself");
        page_reloading();
        assert_eq!(for_open_page(target.clone()), None, "a reloading page has nobody listening yet");
        assert_eq!(TARGET.lock_or_recover().take(), Some(target), "the tap is kept for the new page to take");
    }

    #[test]
    fn your_own_ring_hushes_your_own_phones_beside_the_channel() {
        let app = App::default();
        let mut tags = RingTags { broad: vec![[1; 32]], hush: vec![[2; 32]], ..Default::default() };
        hush_own_phones(&app, &mut tags);
        assert_eq!(tags.hush, vec![[2; 32]], "nothing to hush before sign-in");

        let identity = commy_core::Identity::generate();
        let profile = commy_core::UserProfile::new("ferris");
        let seat = seat_tag(&identity.to_bytes(), &profile.id.to_string(), today());
        *app.identity.lock_or_recover() = Some(identity);
        *app.profile.lock_or_recover() = Some(profile);
        hush_own_phones(&app, &mut tags);
        let rings = tags.rings(None);
        assert!(rings.iter().all(|ring| ring.hush == vec![Bytes([2; 32]), Bytes(seat)] && ring.hush_ok()));
    }

    #[test]
    fn a_new_phone_sends_one_quick_burst_then_keeps_under_the_servers_refill() {
        assert_eq!(Pass::Fresh.gap_ms(0, false), FRESH_GAP_MS);
        assert_eq!(Pass::Fresh.gap_ms(FRESH_BURST - 1, false), FRESH_GAP_MS);
        assert_eq!(Pass::Fresh.gap_ms(FRESH_BURST, false), PACED_GAP_MS);
        assert_eq!(Pass::Fresh.gap_ms(3, true), PACED_GAP_MS, "once the server pushed back, stay gentle");
        assert_eq!(Pass::Kept.gap_ms(500, false), REGISTER_GAP_MS);
        assert!(PACED_GAP_MS.start >= 1_000, "the sync server refills one wake request a second");
        assert!(FRESH_BURST < 120, "the first burst stays inside the server's allowance");
    }

    #[test]
    fn a_limit_pauses_registration_a_few_times_before_giving_up_for_later() {
        assert!(wait_out_limit(0));
        assert!(wait_out_limit(LIMIT_PAUSES_PER_PASS - 1));
        assert!(!wait_out_limit(LIMIT_PAUSES_PER_PASS));
    }

    #[test]
    fn wake_ups_live_beside_the_sync_socket() {
        assert_eq!(wake_url("wss://commy.chat/sync").as_deref(), Some("https://commy.chat/sync/wake"));
        assert_eq!(wake_url("wss://commy.chat:8443/sync/").as_deref(), Some("https://commy.chat:8443/sync/wake"));
        assert_eq!(wake_url("ws://localhost:3002/sync").as_deref(), Some("http://localhost:3002/sync/wake"));
        assert_eq!(wake_url("https://commy.chat/sync"), None);
    }

    #[tokio::test]
    async fn a_dropped_connection_is_tried_again() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/sync/wake/forget", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (first, _) = listener.accept().await.unwrap();
            drop(first);
            let (mut second, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let _ = second.read(&mut request).await;
            second.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n").await.unwrap();
        });
        let http = reqwest::Client::new();
        let status = post(&http, &url, &serde_json::json!({ "tag": "x" })).await.unwrap();
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    #[test]
    fn a_phone_registers_today_and_tomorrow_and_only_once() {
        let base = "https://x/sync/wake";
        let server = ServerId::new();
        let s = Source::Server(server);
        let all = |_: &Source| true;
        assert_eq!(days_from(20_000), vec![20_000, 20_001]);
        let wanted = vec![(([1; 32], 20_000), Source::Dm), (([2; 32], 20_001), s)];
        begin("fcm:a", base, || None);
        assert_eq!(still_needed("fcm:a", 20_000, wanted.clone()), wanted);
        note("fcm:a", |r| {
            r.tags.insert(([1; 32], 20_000), Source::Dm);
        });
        assert_eq!(still_needed("fcm:a", 20_000, wanted.clone()), vec![(([2; 32], 20_001), s)]);
        note("fcm:a", |r| r.off_on = Some(20_000));
        assert!(still_needed("fcm:a", 20_000, wanted.clone()).is_empty(), "a service without wake-ups is not asked again that day");
        begin("fcm:b", base, || None);
        assert_eq!(still_needed("fcm:b", 20_000, wanted.clone()), wanted, "a new token starts over");
        note("fcm:b", |r| {
            r.tags.insert(([1; 32], 20_000), Source::Dm);
            r.tags.insert(([3; 32], 20_001), s);
            r.tags.insert(([4; 32], 19_999), s);
        });
        assert_eq!(no_longer_wanted("fcm:b", 20_000, &wanted, all), vec![([3; 32], 20_001)], "settings that changed drop their tags");
        assert!(no_longer_wanted("fcm:a", 20_000, &wanted, all).is_empty());

        let earlier = HashMap::from([(([5; 32], 20_000), s), (([7; 32], 20_000), Source::Dm), (([1; 32], 20_000), Source::Dm), (([6; 32], 19_999), s)]);
        begin("fcm:c", base, || Some(earlier.clone()));
        begin("fcm:c", base, || panic!("tags kept from an earlier run are read once"));
        assert_eq!(still_needed("fcm:c", 20_000, wanted.clone()), wanted, "a restarted app registers what it wants again");
        assert_eq!(fresh_first("fcm:c", wanted.clone()), (vec![(([2; 32], 20_001), s)], vec![(([1; 32], 20_000), Source::Dm)]), "new tags go first and kept ones are confirmed after the drops");
        let mut stale = no_longer_wanted("fcm:c", 20_000, &wanted, all);
        stale.sort();
        assert_eq!(stale, vec![([5; 32], 20_000), ([7; 32], 20_000)], "tags from before a restart are dropped when no longer wanted");
        assert_eq!(no_longer_wanted("fcm:c", 20_000, &wanted, |source| *source != s), vec![([7; 32], 20_000)], "a server not synced yet keeps its tags");
        assert!(no_longer_wanted("fcm:c", 20_000, &wanted, |source| *source != Source::Dm).iter().all(|tag| *tag != ([7; 32], 20_000)), "so do direct messages until they are");
        note("fcm:c", |r| {
            r.tags.insert(([2; 32], 20_001), s);
            r.earlier.remove(&([5; 32], 20_000));
            r.earlier.remove(&([7; 32], 20_000));
        });
        let mut kept: Vec<(Tag, Source)> = kept_now("fcm:c", 20_000).unwrap().tags.into_iter().map(|(tag, day, source)| ((tag.0, day), source)).collect();
        kept.sort_by_key(|(tag, _)| *tag);
        assert_eq!(kept, vec![(([1; 32], 20_000), Source::Dm), (([2; 32], 20_001), s)], "what is kept for the next run holds both, without past days");
        assert!(kept_now("fcm:a", 20_000).is_none());
        let saved = serde_json::to_string(&kept_now("fcm:c", 20_000).unwrap()).unwrap();
        let back: Kept = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.tags.len(), 2);

        let unwanted = vec![([8; 32], 20_000), ([1; 32], 20_000), ([9; 32], 19_999)];
        assert!(to_sweep("fcm:c", 20_000, &wanted, unwanted.clone()).is_empty(), "a run that kept its tags drops only what it kept");
        begin("fcm:d", base, || None);
        assert_eq!(to_sweep("fcm:d", 20_000, &wanted, unwanted.clone()), vec![([8; 32], 20_000)], "tags the settings rule out are dropped when no run remembers them");
        note("fcm:d", |r| {
            r.swept.insert(([8; 32], 20_000));
        });
        assert!(to_sweep("fcm:d", 20_000, &wanted, unwanted).is_empty(), "and only once");
    }

    #[test]
    fn new_tags_go_out_quickly_and_finish_before_newer_settings_restart_the_pass() {
        assert!(Pass::Fresh.gap_ms(0, false).end <= Pass::Kept.gap_ms(0, false).start);
        assert!(!Pass::Fresh.yields_to_newer_settings(), "a phone that locks soon after starting still gets every new tag signed up");
        assert!(Pass::Kept.yields_to_newer_settings());
    }

    #[test]
    fn do_not_disturb_waits_longer_after_each_miss_and_goes_at_once_when_it_changes() {
        let start = 1_000_000;
        let first = quiet_missed(None, Quiet::Off, start);
        assert_eq!(first.misses, 0);
        assert!(quiet_held_back(Some(first), Quiet::Off, start + 10_000));
        assert!(!quiet_held_back(Some(first), Quiet::Off, start + 15_000));
        let later = quiet_missed(Some(first), Quiet::Off, start + 15_000);
        assert!(quiet_held_back(Some(later), Quiet::Off, start + 15_000 + 20_000), "the second miss waits 30 s");
        let mut miss = later;
        for _ in 0..10 {
            miss = quiet_missed(Some(miss), Quiet::Off, miss.at_ms);
        }
        assert!(!quiet_held_back(Some(miss), Quiet::Off, miss.at_ms + QUIET_RETRY_MAX.as_millis() as i64), "never more than five minutes");
        assert!(!quiet_held_back(Some(miss), Quiet::UntilTurnedOff, miss.at_ms), "a new choice is told at once");
        assert_eq!(quiet_missed(Some(miss), Quiet::UntilTurnedOff, miss.at_ms).misses, 0);
    }

    #[test]
    fn a_new_token_covers_today_before_tomorrow() {
        let s = Source::Server(ServerId::new());
        let tags = vec![(([1; 32], 20_001), Source::Dm), (([1; 32], 20_000), Source::Dm), (([2; 32], 20_001), s), (([2; 32], 20_000), s)];
        let order: Vec<(Tag, Source)> = soonest_first(tags);
        assert_eq!(order, vec![(([1; 32], 20_000), Source::Dm), (([2; 32], 20_000), s), (([1; 32], 20_001), Source::Dm), (([2; 32], 20_001), s)]);
    }
}
