use crate::lock_or_recover::LockOrRecover;
use serde::{de::IgnoredAny, Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
#[cfg(desktop)]
use tauri_plugin_updater::UpdaterExt;

pub const VERSION: Option<&str> = option_env!("COMMY_VERSION");
const BUILD: Option<&str> = option_env!("COMMY_BUILD");
pub const RELEASES: &str = match option_env!("COMMY_RELEASES_URL") {
    Some(url) => url,
    None => "https://releases.commy.chat",
};
const DOWNLOAD_PAGE: &str = "https://commy.chat/download";
const MANIFEST: &str = "latest.json";
const VERSIONS: &str = "versions.json";
const STABLE_CHANNEL: &str = "stable";
const TEST_CHANNEL: &str = "rc";
const NIGHTLY_CHANNEL: &str = "nightly";
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const FIRST_CHECK: Duration = Duration::from_secs(30);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const FIRST_WITH_HOLDS: (u64, u64, u64) = (1, 2, 6);
const FIRST_BETA_WITH_HOLDS: &str = "1.3.0-rc.7";

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(mobile, allow(dead_code))]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Preview,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateHold {
    Lts,
    Pin(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePolicy {
    Nightly,
    Latest,
    Lts,
    Pin(String),
}

impl UpdatePolicy {
    pub fn settings(self, beta: bool) -> Result<(UpdateChannel, Option<UpdateHold>), String> {
        Ok(match (self, beta) {
            (UpdatePolicy::Latest, _) => (UpdateChannel::Stable, None),
            (UpdatePolicy::Nightly, false) => (UpdateChannel::Preview, None),
            (UpdatePolicy::Lts, false) => (UpdateChannel::Stable, Some(UpdateHold::Lts)),
            (UpdatePolicy::Pin(version), beta) => match parse_version(&version) {
                Some(found) if fits_build(&found, beta) => (UpdateChannel::Stable, Some(UpdateHold::Pin(found.to_string()))),
                _ => return Err(format!("{version} is not a version this app can install.")),
            },
            (_, true) => return Err("Commy Beta offers the newest Beta or one of the last Betas.".into()),
        })
    }
}

pub fn fits_build(version: &semver::Version, beta: bool) -> bool {
    if beta {
        version.pre.as_str().starts_with("rc.")
    } else {
        version.pre.is_empty()
    }
}

pub fn follows_holds(version: &semver::Version) -> bool {
    if fits_build(version, true) {
        return parse_version(FIRST_BETA_WITH_HOLDS).is_some_and(|first| version >= &first);
    }
    (version.major, version.minor, version.patch) >= FIRST_WITH_HOLDS
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Release {
    pub version: String,
    pub manifest: String,
}

#[derive(Debug, Deserialize)]
struct ReleaseList {
    versions: Vec<Release>,
}

pub fn held_release<'a>(hold: &UpdateHold, releases: &'a [Release]) -> Option<&'a Release> {
    match hold {
        UpdateHold::Lts => releases.get(1).or_else(|| releases.first()),
        UpdateHold::Pin(version) => {
            let wanted = parse_version(version)?;
            releases.iter().find(|release| parse_version(&release.version).as_ref() == Some(&wanted))
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Wanted {
    Newer(Track),
    Exactly(semver::Version),
}

impl Wanted {
    pub fn accepts(&self, remote: &semver::Version, current: &semver::Version) -> bool {
        match self {
            Wanted::Newer(track) => is_offered(remote, current, *track),
            Wanted::Exactly(target) => remote == target && remote != current,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    Stable,
    Preview,
    Test,
}

impl Track {
    pub fn pick(test_build: bool, channel: UpdateChannel) -> Self {
        match (test_build, channel) {
            (true, _) => Track::Test,
            (false, UpdateChannel::Stable) => Track::Stable,
            (false, UpdateChannel::Preview) => Track::Preview,
        }
    }

    pub fn feeds(self) -> &'static [&'static str] {
        match self {
            Track::Stable => &[STABLE_CHANNEL],
            Track::Preview => &[NIGHTLY_CHANNEL, STABLE_CHANNEL],
            Track::Test => &[TEST_CHANNEL],
        }
    }

    pub fn takes(self, remote: &semver::Version) -> bool {
        let is_final = remote.pre.is_empty();
        match self {
            Track::Stable => is_final,
            Track::Preview => is_final || is_nightly(remote),
            Track::Test => !is_final,
        }
    }
}

pub fn is_nightly(version: &semver::Version) -> bool {
    version.pre.as_str().split('.').next() == Some(NIGHTLY_CHANNEL)
}

pub fn platform_key() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    format!("{os}-{}", std::env::consts::ARCH)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub build: Option<String>,
    pub can_install: bool,
    pub can_choose_channel: bool,
    pub beta: bool,
    pub reason: Option<String>,
    pub phase: Phase,
    pub version: Option<String>,
    pub progress: Option<u8>,
    pub checked_at: Option<i64>,
    pub error: Option<String>,
    pub page: Option<String>,
    pub rollback: bool,
    pub pauses_auto_update: bool,
    pub versions: Vec<String>,
}

#[derive(Default)]
pub struct Updates {
    status: Mutex<UpdateStatus>,
    busy: AtomicBool,
    #[cfg(desktop)]
    pending: Mutex<Option<(tauri_plugin_updater::Update, Vec<u8>)>>,
}

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub platforms: HashMap<String, IgnoredAny>,
}

impl Manifest {
    pub fn serves(&self, platform: &str) -> bool {
        let installer_prefix = format!("{platform}-");
        self.platforms.keys().any(|key| key == platform || key.starts_with(&installer_prefix))
    }
}

pub fn parse_version(tag: &str) -> Option<semver::Version> {
    semver::Version::parse(tag.trim().trim_start_matches('v')).ok()
}

pub fn manifest_url(releases: &str, feed: &str) -> String {
    manifest_url_for(releases, feed, MANIFEST)
}

pub fn manifest_url_for(releases: &str, feed: &str, file: &str) -> String {
    format!("{}/{feed}/{file}", releases.trim_end_matches('/'))
}

pub fn is_offered(remote: &semver::Version, current: &semver::Version, track: Track) -> bool {
    remote > current && track.takes(remote)
}

pub fn offered_version(manifest: &Manifest, current: &semver::Version, track: Track) -> Option<semver::Version> {
    parse_version(&manifest.version).filter(|remote| is_offered(remote, current, track))
}

pub fn best_offer<'a>(feeds: &'a [(String, Manifest)], current: &semver::Version, track: Track, platform: &str) -> Option<(&'a str, semver::Version)> {
    feeds
        .iter()
        .filter(|(_, manifest)| manifest.serves(platform))
        .filter_map(|(url, manifest)| offered_version(manifest, current, track).map(|version| (url.as_str(), version)))
        .max_by(|a, b| a.1.cmp(&b.1))
}

fn install_blocker(handle: &AppHandle) -> Option<&'static str> {
    if cfg!(mobile) {
        return Some("store");
    }
    #[cfg(windows)]
    {
        let installed = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("uninstall.exe").exists()))
            .unwrap_or(false);
        if !installed {
            return Some("portable");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if crate::flatpak::inside() {
            return Some("flatpak");
        }
        if handle.env().appimage.is_none() {
            return Some("package");
        }
    }
    let _ = handle;
    None
}

pub(crate) fn current_version() -> String {
    VERSION.map(str::to_string).unwrap_or_else(|| format!("{}-dev", env!("CARGO_PKG_VERSION")))
}

pub fn init(handle: &AppHandle) {
    let reason = if VERSION.is_none() { Some("dev") } else { install_blocker(handle) };
    let updates = handle.state::<Updates>();
    let mut status = updates.status.lock_or_recover();
    status.current = current_version();
    status.build = BUILD.map(str::to_string);
    status.can_install = reason.is_none();
    status.can_choose_channel = cfg!(desktop);
    status.beta = crate::instance::TEST_BUILD;
    status.reason = reason.map(str::to_string);
}

fn chosen(handle: &AppHandle) -> (UpdateChannel, Option<UpdateHold>) {
    let app = handle.state::<crate::App>();
    let voice = app.voice.lock_or_recover();
    (voice.update_channel, voice.update_hold.clone())
}

pub fn policy_changed(handle: &AppHandle) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        drop_ready_update(&handle);
        let (auto, holding) = {
            let app = handle.state::<crate::App>();
            let voice = app.voice.lock_or_recover();
            (voice.auto_update, voice.update_hold.is_some())
        };
        let mode = if holding { Mode::Install } else { Mode::when_auto_update(auto) };
        run(&handle, mode).await;
    });
}

fn drop_ready_update(handle: &AppHandle) {
    let updates = handle.state::<Updates>();
    if updates.status.lock_or_recover().phase != Phase::Ready {
        return;
    }
    #[cfg(desktop)]
    updates.pending.lock_or_recover().take();
    set(handle, |s| {
        s.phase = Phase::Idle;
        s.version = None;
        s.rollback = false;
        s.pauses_auto_update = false;
    });
}

pub fn status(handle: &AppHandle) -> UpdateStatus {
    handle.state::<Updates>().status.lock_or_recover().clone()
}

fn set(handle: &AppHandle, change: impl FnOnce(&mut UpdateStatus)) {
    let status = {
        let updates = handle.state::<Updates>();
        let mut status = updates.status.lock_or_recover();
        change(&mut status);
        status.clone()
    };
    let _ = handle.emit("update-status", &status);
}

pub fn start(handle: &AppHandle) {
    if VERSION.is_none() {
        return;
    }
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            let auto = handle.state::<crate::App>().voice.lock_or_recover().auto_update;
            if check_due(&status(&handle), chrono::Utc::now().timestamp()) {
                run(&handle, Mode::when_auto_update(auto)).await;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

pub fn check_due(status: &UpdateStatus, now: i64) -> bool {
    let fresh_for = (CHECK_EVERY - FIRST_CHECK).as_secs() as i64;
    match status.phase {
        Phase::Checking | Phase::Downloading | Phase::Ready => false,
        Phase::Failed => true,
        _ => status.checked_at.is_none_or(|at| now - at >= fresh_for),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Install,
    LookOnly,
}

impl Mode {
    pub fn when_auto_update(auto: bool) -> Self {
        if auto {
            Mode::Install
        } else {
            Mode::LookOnly
        }
    }
}

pub async fn check(handle: &AppHandle) -> UpdateStatus {
    run(handle, Mode::Install).await
}

pub async fn look(handle: &AppHandle) -> UpdateStatus {
    run(handle, Mode::LookOnly).await
}

async fn run(handle: &AppHandle, mode: Mode) -> UpdateStatus {
    if VERSION.is_none() {
        return status(handle);
    }
    let updates = handle.state::<Updates>();
    let phase = updates.status.lock_or_recover().phase;
    if phase == Phase::Ready || updates.busy.swap(true, Ordering::SeqCst) {
        return status(handle);
    }
    set(handle, |s| {
        s.phase = Phase::Checking;
        s.error = None;
        s.progress = None;
    });
    let result = run_check(handle, mode).await;
    updates.busy.store(false, Ordering::SeqCst);
    let now = chrono::Utc::now().timestamp();
    match result {
        Ok(()) => set(handle, |s| {
            if s.phase == Phase::Checking {
                s.phase = Phase::UpToDate;
                s.version = None;
                s.page = None;
                s.rollback = false;
                s.pauses_auto_update = false;
            }
            s.checked_at = Some(now);
        }),
        Err(e) => {
            tracing::warn!("update check failed: {e}");
            set(handle, |s| {
                s.phase = Phase::Failed;
                s.error = Some(e);
                s.progress = None;
                s.checked_at = Some(now);
            });
        }
    }
    status(handle)
}

async fn run_check(handle: &AppHandle, mode: Mode) -> Result<(), String> {
    let Some(current) = VERSION.and_then(parse_version) else {
        return Err("This build does not update itself.".into());
    };
    let (channel, hold) = chosen(handle);
    let track = Track::pick(crate::instance::TEST_BUILD, channel);
    let beta = track == Track::Test;
    let releases = fetch_releases(beta).await;
    set(handle, |s| s.versions = releases.iter().map(|release| release.version.clone()).collect());
    let offer = match hold.filter(|hold| !beta || matches!(hold, UpdateHold::Pin(_))) {
        Some(hold) => held_offer(&hold, &releases, &current, beta).await?,
        None => {
            let feeds = fetch_feeds(track).await?;
            best_offer(&feeds, &current, track, &platform_key()).map(|(manifest, version)| (manifest.to_string(), Wanted::Newer(track), version))
        }
    };
    let Some((manifest, wanted, version)) = offer else {
        return Ok(());
    };
    let rollback = version < current;
    let pauses = matches!(wanted, Wanted::Exactly(_)) && !follows_holds(&version);
    let found = version.to_string();
    let page = DOWNLOAD_PAGE.to_string();
    let can_install = handle.state::<Updates>().status.lock_or_recover().can_install;
    if !can_install || mode == Mode::LookOnly {
        set(handle, |s| {
            s.phase = Phase::Available;
            s.version = Some(found);
            s.page = Some(page);
            s.rollback = rollback;
            s.pauses_auto_update = pauses;
        });
        return Ok(());
    }
    set(handle, |s| s.pauses_auto_update = pauses);
    install(handle, &manifest, current, wanted, found, page, rollback).await
}

async fn held_offer(hold: &UpdateHold, releases: &[Release], current: &semver::Version, beta: bool) -> Result<Option<(String, Wanted, semver::Version)>, String> {
    let Some(release) = held_release(hold, releases) else {
        return Ok(None);
    };
    let Some(target) = parse_version(&release.version).filter(|target| target != current && fits_build(target, beta)) else {
        return Ok(None);
    };
    let manifest = fetch_manifest(&release.manifest).await?;
    if !manifest.serves(&platform_key()) || parse_version(&manifest.version).as_ref() != Some(&target) {
        return Err(format!("Commy {target} is not available for this computer."));
    }
    Ok(Some((release.manifest.clone(), Wanted::Exactly(target.clone()), target)))
}

pub fn release_feed(beta: bool) -> &'static str {
    if beta {
        TEST_CHANNEL
    } else {
        STABLE_CHANNEL
    }
}

async fn fetch_releases(beta: bool) -> Vec<Release> {
    let feed = release_feed(beta);
    match fetch_json::<ReleaseList>(&manifest_url_for(RELEASES, feed, VERSIONS)).await {
        Ok(list) if !list.versions.is_empty() => return list.versions.into_iter().filter(|release| parse_version(&release.version).is_some_and(|v| fits_build(&v, beta))).collect(),
        Ok(_) => {}
        Err(e) => tracing::info!("release list unavailable: {e}"),
    }
    let latest = manifest_url(RELEASES, feed);
    match fetch_manifest(&latest).await {
        Ok(manifest) => vec![Release { version: manifest.version, manifest: latest }],
        Err(_) => Vec::new(),
    }
}

async fn fetch_feeds(track: Track) -> Result<Vec<(String, Manifest)>, String> {
    let mut feeds = Vec::new();
    let mut first_error = None;
    for feed in track.feeds() {
        let url = manifest_url(RELEASES, feed);
        match fetch_manifest(&url).await {
            Ok(manifest) => feeds.push((url, manifest)),
            Err(e) => {
                tracing::info!("update feed {feed} unavailable: {e}");
                first_error.get_or_insert(e);
            }
        }
    }
    match first_error {
        Some(e) if feeds.is_empty() => Err(e),
        _ => Ok(feeds),
    }
}

#[cfg(mobile)]
async fn install(_handle: &AppHandle, _manifest: &str, _current: semver::Version, _wanted: Wanted, _found: String, _page: String, _rollback: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(desktop)]
async fn install(handle: &AppHandle, manifest: &str, current: semver::Version, wanted: Wanted, found: String, page: String, rollback: bool) -> Result<(), String> {
    let url = manifest.parse().map_err(|e| format!("bad manifest link: {e}"))?;
    let leaving = handle.clone();
    let target = match &wanted {
        Wanted::Exactly(target) => Some(target.clone()),
        Wanted::Newer(_) => None,
    };
    let update = handle
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .timeout(FETCH_TIMEOUT)
        .on_before_exit(move || leave_for_installer(&leaving))
        .version_comparator(move |_, remote| wanted.accepts(&remote.version, &current))
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;
    let Some(update) = update else { return Ok(()) };
    set(handle, |s| {
        s.phase = Phase::Downloading;
        s.version = Some(found.clone());
        s.page = Some(page);
        s.progress = Some(0);
        s.rollback = rollback;
    });
    let mut received = 0usize;
    let mut shown = 0u8;
    let progress_handle = handle.clone();
    let bytes = update
        .download(
            move |chunk, total| {
                received += chunk;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let percent = ((received as u64 * 100) / total).min(100) as u8;
                    if percent != shown {
                        shown = percent;
                        set(&progress_handle, |s| s.progress = Some(percent));
                    }
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    if let Some(target) = target.filter(|target| !follows_holds(target)) {
        pause_auto_update_for(handle, &target);
    }
    if cfg!(windows) {
        *handle.state::<Updates>().pending.lock_or_recover() = Some((update, bytes));
    } else {
        update.install(&bytes).map_err(|e| e.to_string())?;
    }
    tracing::info!("update {found} ready");
    set(handle, |s| {
        s.phase = Phase::Ready;
        s.progress = None;
    });
    Ok(())
}

#[cfg(desktop)]
fn pause_auto_update_for(handle: &AppHandle, target: &semver::Version) {
    tracing::info!("turning automatic updates off so Commy {target} stays installed");
    handle.state::<crate::App>().update_voice(|voice| voice.auto_update = false);
}

#[cfg(desktop)]
fn leave_for_installer(handle: &AppHandle) {
    crate::leave_cleanly(handle);
    crate::invite_link::step_aside();
    handle.cleanup_before_exit();
}

async fn fetch_manifest(url: &str) -> Result<Manifest, String> {
    fetch_json(url).await
}

async fn fetch_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    let response = reqwest::Client::new()
        .get(url)
        .header("User-Agent", format!("Commy/{}", current_version()))
        .header("Cache-Control", "no-cache")
        .timeout(FETCH_TIMEOUT)
        .send()
        .await
        .map_err(|_| "Could not reach the update server.".to_string())?;
    if !response.status().is_success() {
        return Err(format!("The update server answered {}.", response.status().as_u16()));
    }
    response.json().await.map_err(|e| format!("unreadable update manifest: {e}"))
}

pub fn restart(handle: &AppHandle) -> Result<(), String> {
    let phase = handle.state::<Updates>().status.lock_or_recover().phase;
    if phase != Phase::Ready {
        return Err("No update is ready yet.".into());
    }
    #[cfg(desktop)]
    {
        let pending = handle.state::<Updates>().pending.lock_or_recover().take();
        if let Some((update, bytes)) = pending {
            update.install(&bytes).map_err(|e| e.to_string())?;
        }
    }
    crate::relaunch::restart(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(version: &str, platforms: &[&str]) -> Manifest {
        let platforms = platforms.iter().map(|key| (key.to_string(), IgnoredAny)).collect();
        Manifest { version: version.into(), platforms }
    }

    fn offered(remote: &str, current: &str, track: Track) -> Option<String> {
        offered_version(&manifest(remote, &[]), &parse_version(current).unwrap(), track).map(|v| v.to_string())
    }

    fn best(feeds: &[(&str, &str, &[&str])], current: &str, track: Track) -> Option<(String, String)> {
        let feeds: Vec<(String, Manifest)> = feeds.iter().map(|(url, version, platforms)| (url.to_string(), manifest(version, platforms))).collect();
        best_offer(&feeds, &parse_version(current).unwrap(), track, "windows-x86_64").map(|(url, version)| (url.to_string(), version.to_string()))
    }

    #[test]
    fn a_check_at_launch_stands_in_for_the_first_timed_check() {
        let now = 1_000_000;
        let checked = |phase, ago: i64| UpdateStatus { phase, checked_at: Some(now - ago), ..UpdateStatus::default() };
        assert!(check_due(&UpdateStatus::default(), now));
        assert!(!check_due(&checked(Phase::UpToDate, FIRST_CHECK.as_secs() as i64), now));
        assert!(check_due(&checked(Phase::UpToDate, CHECK_EVERY.as_secs() as i64), now));
        assert!(check_due(&checked(Phase::Failed, 1), now));
        assert!(!check_due(&checked(Phase::Ready, CHECK_EVERY.as_secs() as i64), now));
        assert!(!check_due(&UpdateStatus { phase: Phase::Downloading, ..UpdateStatus::default() }, now));
    }

    #[test]
    fn turning_auto_update_off_still_looks_for_new_versions() {
        assert_eq!(Mode::when_auto_update(true), Mode::Install);
        assert_eq!(Mode::when_auto_update(false), Mode::LookOnly);
    }

    #[test]
    fn updates_must_carry_the_version_they_were_signed_for() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["plugins"]["updater"]["requireSignedVersion"], serde_json::Value::Bool(true));
    }

    #[test]
    fn windows_updates_install_without_showing_the_installer() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["plugins"]["updater"]["windows"]["installMode"], "quiet");
    }

    #[test]
    fn versions_parse_with_or_without_v() {
        assert_eq!(parse_version("v0.2.0-rc.1").unwrap().to_string(), "0.2.0-rc.1");
        assert_eq!(parse_version("0.2.0").unwrap().to_string(), "0.2.0");
        assert!(parse_version("latest").is_none());
    }

    #[test]
    fn pre_releases_order_before_their_final() {
        let rc = parse_version("0.2.0-rc.9").unwrap();
        assert!(rc < parse_version("0.2.0").unwrap());
        assert!(parse_version("0.2.0-rc.10").unwrap() > rc);
    }

    #[test]
    fn each_build_reads_its_own_channel() {
        assert_eq!(Track::pick(false, UpdateChannel::Stable).feeds(), &["stable"]);
        assert_eq!(Track::pick(false, UpdateChannel::Preview).feeds(), &["nightly", "stable"]);
        assert_eq!(Track::pick(true, UpdateChannel::Preview).feeds(), &["rc"]);
        assert_eq!(manifest_url("https://releases.commy.chat", "nightly"), "https://releases.commy.chat/nightly/latest.json");
    }

    #[test]
    fn a_trailing_slash_on_the_releases_url_is_ignored() {
        assert_eq!(manifest_url("https://mirror.example/", "stable"), "https://mirror.example/stable/latest.json");
    }

    #[test]
    fn test_builds_take_newer_pre_releases_only() {
        assert_eq!(offered("0.2.0-rc.6", "0.2.0-rc.5", Track::Test).as_deref(), Some("0.2.0-rc.6"));
        assert_eq!(offered("0.3.0", "0.2.0-rc.5", Track::Test), None);
    }

    #[test]
    fn final_builds_take_newer_finals_only() {
        assert_eq!(offered("0.2.1", "0.2.0", Track::Stable).as_deref(), Some("0.2.1"));
        assert_eq!(offered("0.3.0-rc.1", "0.2.0", Track::Stable), None);
        assert_eq!(offered("1.0.1-nightly.20261118.42", "1.0.0", Track::Stable), None);
    }

    #[test]
    fn nothing_newer_means_no_update() {
        assert_eq!(offered("0.2.0", "0.2.0", Track::Stable), None);
        assert_eq!(offered("0.1.9", "0.2.0", Track::Stable), None);
    }

    #[test]
    fn an_unreadable_manifest_version_offers_nothing() {
        assert_eq!(offered("latest", "0.2.0", Track::Stable), None);
    }

    #[test]
    fn the_signed_manifest_parses_for_its_version() {
        let body = r#"{"version":"0.2.1","notes":"Commy 0.2.1","pub_date":"2026-11-06T20:00:00Z","platforms":{"windows-x86_64":{"url":"https://releases.commy.chat/v0.2.1/Commy_0.2.1_x64-setup.exe","signature":"sig"}}}"#;
        let manifest: Manifest = serde_json::from_str(body).unwrap();
        assert_eq!(offered_version(&manifest, &parse_version("0.2.0").unwrap(), Track::Stable).unwrap().to_string(), "0.2.1");
        assert!(manifest.serves("windows-x86_64"));
        assert!(!manifest.serves("darwin-aarch64"));
    }

    #[test]
    fn installer_specific_platform_keys_still_serve_their_platform() {
        assert!(manifest("1.0.0", &["linux-x86_64-appimage"]).serves("linux-x86_64"));
        assert!(!manifest("1.0.0", &["linux-x86_64-appimage"]).serves("linux-x86"));
    }

    #[test]
    fn preview_takes_nightlies_and_finals_but_not_release_candidates() {
        assert_eq!(offered("1.0.1-nightly.20261118.42", "1.0.0", Track::Preview).as_deref(), Some("1.0.1-nightly.20261118.42"));
        assert_eq!(offered("1.0.1-nightly.20261119.43", "1.0.1-nightly.20261118.42", Track::Preview).as_deref(), Some("1.0.1-nightly.20261119.43"));
        assert_eq!(offered("1.0.1", "1.0.1-nightly.20261118.42", Track::Preview).as_deref(), Some("1.0.1"));
        assert_eq!(offered("1.0.1-rc.1", "1.0.0", Track::Preview), None);
    }

    #[test]
    fn preview_picks_the_newer_of_the_nightly_and_stable_feeds() {
        let windows: &[&str] = &["windows-x86_64"];
        let nightly = ("nightly", "1.0.1-nightly.20261118.42", windows);
        assert_eq!(best(&[nightly, ("stable", "1.0.0", windows)], "1.0.0", Track::Preview), Some(("nightly".into(), "1.0.1-nightly.20261118.42".into())));
        assert_eq!(best(&[nightly, ("stable", "1.0.1", windows)], "1.0.0", Track::Preview), Some(("stable".into(), "1.0.1".into())));
    }

    #[test]
    fn a_nightly_without_this_platform_leaves_preview_on_stable() {
        let mac_only: &[&str] = &["darwin-aarch64"];
        let windows: &[&str] = &["windows-x86_64"];
        assert_eq!(best(&[("nightly", "1.0.1-nightly.20261118.42", mac_only), ("stable", "1.0.0", windows)], "0.2.4", Track::Preview), Some(("stable".into(), "1.0.0".into())));
    }

    #[test]
    fn switching_back_to_stable_waits_for_a_newer_stable_instead_of_going_back() {
        let windows: &[&str] = &["windows-x86_64"];
        let current = "1.0.1-nightly.20261118.42";
        assert_eq!(best(&[("stable", "1.0.0", windows)], current, Track::Stable), None);
        assert_eq!(best(&[("stable", "1.0.1", windows)], current, Track::Stable), Some(("stable".into(), "1.0.1".into())));
    }

    fn releases(versions: &[&str]) -> Vec<Release> {
        versions.iter().map(|version| Release { version: version.to_string(), manifest: format!("https://releases.commy.chat/v{version}/latest.json") }).collect()
    }

    fn held(hold: UpdateHold, versions: &[&str]) -> Option<String> {
        held_release(&hold, &releases(versions)).map(|release| release.version.clone())
    }

    #[test]
    fn lts_follows_the_release_before_the_latest() {
        assert_eq!(held(UpdateHold::Lts, &["1.3.0", "1.2.5", "1.2.0"]).as_deref(), Some("1.2.5"));
        assert_eq!(held(UpdateHold::Lts, &["1.3.0"]).as_deref(), Some("1.3.0"));
        assert_eq!(held(UpdateHold::Lts, &[]), None);
    }

    #[test]
    fn a_pinned_version_is_found_only_while_it_is_still_offered() {
        assert_eq!(held(UpdateHold::Pin("1.2.0".into()), &["1.3.0", "1.2.5", "1.2.0"]).as_deref(), Some("1.2.0"));
        assert_eq!(held(UpdateHold::Pin("v1.2.5".into()), &["1.3.0", "1.2.5"]).as_deref(), Some("1.2.5"));
        assert_eq!(held(UpdateHold::Pin("1.1.0".into()), &["1.3.0", "1.2.5", "1.2.0"]), None);
    }

    #[test]
    fn a_chosen_version_installs_whether_it_is_older_or_newer() {
        let v = |text: &str| parse_version(text).unwrap();
        let back = Wanted::Exactly(v("1.2.0"));
        assert!(back.accepts(&v("1.2.0"), &v("1.2.5")));
        assert!(back.accepts(&v("1.2.0"), &v("1.2.6-nightly.20261213.1")));
        assert!(!back.accepts(&v("1.2.5"), &v("1.3.0")));
        assert!(!back.accepts(&v("1.2.0"), &v("1.2.0")));
        assert!(Wanted::Newer(Track::Stable).accepts(&v("1.2.5"), &v("1.2.0")));
        assert!(!Wanted::Newer(Track::Stable).accepts(&v("1.2.0"), &v("1.2.5")));
    }

    #[test]
    fn each_policy_maps_to_settings_that_older_builds_still_read() {
        assert_eq!(UpdatePolicy::Nightly.settings(false), Ok((UpdateChannel::Preview, None)));
        assert_eq!(UpdatePolicy::Latest.settings(false), Ok((UpdateChannel::Stable, None)));
        assert_eq!(UpdatePolicy::Lts.settings(false), Ok((UpdateChannel::Stable, Some(UpdateHold::Lts))));
        assert_eq!(UpdatePolicy::Pin("v1.2.0".into()).settings(false), Ok((UpdateChannel::Stable, Some(UpdateHold::Pin("1.2.0".into())))));
        assert!(UpdatePolicy::Pin("1.3.0-rc.1".into()).settings(false).is_err());
        assert!(UpdatePolicy::Pin("latest".into()).settings(false).is_err());
    }

    #[test]
    fn the_policy_arrives_from_the_settings_page_as_plain_json() {
        assert_eq!(serde_json::from_str::<UpdatePolicy>(r#""lts""#).unwrap(), UpdatePolicy::Lts);
        assert_eq!(serde_json::from_str::<UpdatePolicy>(r#"{"pin":"1.2.0"}"#).unwrap(), UpdatePolicy::Pin("1.2.0".into()));
        assert_eq!(serde_json::to_string(&Some(UpdateHold::Pin("1.2.0".into()))).unwrap(), r#"{"pin":"1.2.0"}"#);
    }

    #[test]
    fn commy_beta_picks_only_betas_and_never_a_production_build() {
        assert_eq!(UpdatePolicy::Latest.settings(true), Ok((UpdateChannel::Stable, None)));
        assert_eq!(UpdatePolicy::Pin("1.3.0-rc.6".into()).settings(true), Ok((UpdateChannel::Stable, Some(UpdateHold::Pin("1.3.0-rc.6".into())))));
        assert!(UpdatePolicy::Pin("1.2.5".into()).settings(true).is_err());
        assert!(UpdatePolicy::Pin("1.2.6-nightly.20261213.1".into()).settings(true).is_err());
        assert!(UpdatePolicy::Nightly.settings(true).is_err());
        assert!(UpdatePolicy::Lts.settings(true).is_err());
        assert!(fits_build(&parse_version("1.3.0-rc.6").unwrap(), true));
        assert!(!fits_build(&parse_version("1.3.0").unwrap(), true));
        assert!(!fits_build(&parse_version("1.3.0-rc.6").unwrap(), false));
        assert_eq!(release_feed(true), "rc");
        assert_eq!(release_feed(false), "stable");
    }

    #[test]
    fn betas_from_before_rc_7_need_automatic_updates_off_to_stay_put() {
        assert!(!follows_holds(&parse_version("1.3.0-rc.6").unwrap()));
        assert!(follows_holds(&parse_version("1.3.0-rc.7").unwrap()));
        assert!(follows_holds(&parse_version("1.3.0-rc.8").unwrap()));
        assert!(follows_holds(&parse_version("1.3.0-rc.10").unwrap()));
        assert!(follows_holds(&parse_version("1.3.1-rc.1").unwrap()));
    }

    #[test]
    fn versions_from_before_holds_need_automatic_updates_off_to_stay_put() {
        assert!(!follows_holds(&parse_version("1.2.5").unwrap()));
        assert!(!follows_holds(&parse_version("1.2.0").unwrap()));
        assert!(follows_holds(&parse_version("1.2.6-nightly.20261213.1").unwrap()));
        assert!(follows_holds(&parse_version("1.3.0").unwrap()));
    }

    #[test]
    fn the_release_list_lives_beside_the_stable_feed() {
        assert_eq!(manifest_url_for("https://releases.commy.chat", "stable", "versions.json"), "https://releases.commy.chat/stable/versions.json");
        let list: ReleaseList = serde_json::from_str(r#"{"versions":[{"version":"1.2.5","pub_date":"2026-12-07T15:52:30Z","manifest":"https://releases.commy.chat/v1.2.5/latest.json"}]}"#).unwrap();
        assert_eq!(list.versions, releases(&["1.2.5"]));
    }

    #[test]
    fn the_channel_setting_reads_old_settings_as_stable() {
        assert_eq!(serde_json::from_str::<UpdateChannel>(r#""preview""#).unwrap(), UpdateChannel::Preview);
        assert_eq!(UpdateChannel::default(), UpdateChannel::Stable);
    }
}
