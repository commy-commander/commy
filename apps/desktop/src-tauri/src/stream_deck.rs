mod controls;
mod plugin_update;
mod protocol;
mod server;

use crate::lock_or_recover::LockOrRecover;
use std::sync::Arc;

use commy_core::{Permissions, ServerId, ServerState};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;

use crate::expressions::{DEFAULT_SOUNDS, DEFAULT_SOUND_PREFIX};
use crate::state::App;
use crate::CmdResult;
use plugin_update::PluginUpdate;
use protocol::{Control, DeckStatus, Directory, Settings, SoundChoice, SoundboardList, SoundboardServer};
use server::{Backend, PairingAsk, SoundUpload};

pub const RELEASE_PORT: u16 = 47615;
pub const TEST_BUILD_PORT: u16 = 47616;
const SETTINGS_FILE: &str = "stream-deck.json";

pub fn port() -> u16 {
    if crate::instance::TEST_BUILD {
        TEST_BUILD_PORT
    } else {
        RELEASE_PORT
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Off,
    Starting,
    Listening,
    Busy,
}

#[derive(Default)]
pub struct StreamDeck {
    settings: Settings,
    status: Status,
    listener: Option<tauri::async_runtime::JoinHandle<()>>,
    pending: Option<PendingPairing>,
    next_request: u64,
    holding_mute: bool,
    plugin: PluginUpdate,
}

struct PendingPairing {
    request: u64,
    answer: oneshot::Sender<bool>,
}

#[derive(Clone, Serialize)]
pub struct StreamDeckView {
    enabled: bool,
    status: Status,
    decks: Vec<PairedDeckView>,
    plugin: PluginUpdate,
}

#[derive(Clone, Serialize)]
struct PairedDeckView {
    id: String,
    name: String,
    paired_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Serialize)]
struct PairingPrompt {
    request: u64,
    name: String,
}

impl StreamDeck {
    fn view(&self) -> StreamDeckView {
        StreamDeckView {
            enabled: self.settings.enabled,
            status: self.status,
            decks: self
                .settings
                .decks
                .iter()
                .map(|d| PairedDeckView { id: d.id.clone(), name: d.name.clone(), paired_at: d.paired_at })
                .collect(),
            plugin: self.plugin.clone(),
        }
    }
}

pub fn load(app: &App, handle: &AppHandle) {
    let Some(dir) = app.data_dir() else { return };
    let Some(settings) = crate::persist::read_json::<Settings>(&dir.join(SETTINGS_FILE)) else { return };
    let enabled = settings.enabled;
    app.stream_deck.lock_or_recover().settings = settings;
    if enabled {
        start(handle);
    }
}

fn save(app: &App, settings: &Settings) {
    let Some(dir) = app.data_dir() else { return };
    if let Err(e) = crate::persist::write_secret_json(&dir.join(SETTINGS_FILE), settings) {
        tracing::warn!("could not save stream deck settings: {e}");
    }
}

fn notify_changed(handle: &AppHandle) {
    let view = handle.state::<App>().stream_deck.lock_or_recover().view();
    let _ = handle.emit("stream-deck-changed", view);
}

fn start(handle: &AppHandle) {
    {
        let app = handle.state::<App>();
        let mut deck = app.stream_deck.lock_or_recover();
        if deck.listener.is_some() || deck.status == Status::Starting {
            return;
        }
        deck.status = Status::Starting;
    }
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        let bound = server::bind(port()).await;
        let app = handle.state::<App>();
        {
            let mut deck = app.stream_deck.lock_or_recover();
            if !deck.settings.enabled {
                deck.status = Status::Off;
                return;
            }
            match bound {
                _ if deck.listener.is_some() => deck.status = Status::Listening,
                Ok(listener) => {
                    let backend = Arc::new(AppBackend { handle: handle.clone() });
                    deck.listener = Some(crate::account_session::spawn(server::listen(listener, backend)));
                    deck.status = Status::Listening;
                }
                Err(e) => {
                    tracing::warn!("stream deck control unavailable: {e}");
                    deck.status = Status::Busy;
                }
            }
        }
        notify_changed(&handle);
    });
}

fn stop(deck: &mut StreamDeck) -> Option<u64> {
    if let Some(listener) = deck.listener.take() {
        listener.abort();
    }
    deck.status = Status::Off;
    deck.pending.take().map(|p| p.request)
}

struct AppBackend {
    handle: AppHandle,
}

impl Backend for AppBackend {
    fn is_paired(&self, token: &str) -> bool {
        self.handle.state::<App>().stream_deck.lock_or_recover().settings.deck_for(token).is_some()
    }

    fn token_for_key(&self, key: &str) -> Option<String> {
        self.handle.state::<App>().stream_deck.lock_or_recover().settings.token_for_key(key).map(str::to_string)
    }

    fn ask_to_pair(&self, name: &str) -> Option<PairingAsk> {
        let request = {
            let app = self.handle.state::<App>();
            let mut deck = app.stream_deck.lock_or_recover();
            if deck.pending.is_some() {
                return None;
            }
            deck.next_request += 1;
            let request = deck.next_request;
            let (answer, rx) = oneshot::channel();
            deck.pending = Some(PendingPairing { request, answer });
            PairingAsk { request, answer: rx }
        };
        crate::tray::show_main_window(&self.handle);
        let _ = self.handle.emit("stream-deck-pair", PairingPrompt { request: request.request, name: name.to_string() });
        Some(request)
    }

    fn withdraw_pairing(&self, request: u64) {
        let app = self.handle.state::<App>();
        let mut deck = app.stream_deck.lock_or_recover();
        if deck.pending.as_ref().is_some_and(|p| p.request == request) {
            deck.pending = None;
        }
        drop(deck);
        let _ = self.handle.emit("stream-deck-pair-closed", request);
    }

    fn finish_pairing(&self, name: &str) -> String {
        let app = self.handle.state::<App>();
        let (token, settings) = {
            let mut deck = app.stream_deck.lock_or_recover();
            let token = deck.settings.pair(name, chrono::Utc::now()).token;
            (token, deck.settings.clone())
        };
        save(&app, &settings);
        notify_changed(&self.handle);
        token
    }

    fn deck_connected(&self, plugin: Option<String>) {
        plugin_connected(&self.handle, plugin.as_deref());
    }

    fn soundboards(&self) -> SoundboardList {
        soundboard_list(&self.handle.state::<App>())
    }

    async fn play(&self, server: Option<String>, sound: String) -> Result<(), String> {
        let app = self.handle.state::<App>();
        match play_route(&app, server, &sound)? {
            PlayRoute::Here(sid) => crate::play_sound_in_voice(&app, &self.handle, sid, sound).await,
            PlayRoute::Shared { voice, source } => crate::play_shared_in_voice(&app, &self.handle, voice, source, sound).await,
        }
    }

    async fn add_sound(&self, upload: SoundUpload) -> Result<SoundChoice, String> {
        let app = self.handle.state::<App>();
        let sid = upload.server.parse::<ServerId>().map_err(|_| "unknown server".to_string())?;
        let name = commy_view::expressions::name(&upload.name)?;
        if has_sound(&app, sid, &name) {
            return Err(format!("{name} is taken, pick another name"));
        }
        crate::upload_sound(&app, &self.handle, sid, &name, &upload.data, None, upload.emoji.as_deref()).await?;
        Ok(SoundChoice { emoji: key_emoji(upload.emoji.as_deref()), label: name.clone(), name })
    }

    fn status(&self) -> DeckStatus {
        controls::deck_status(&self.handle.state::<App>())
    }

    async fn directory(&self) -> Directory {
        let devices = tokio::task::spawn_blocking(|| (commy_media::list_device_names(true), commy_media::list_device_names(false)));
        let (inputs, outputs) = devices.await.unwrap_or_default();
        Directory { inputs, outputs, ..controls::directory(&self.handle.state::<App>()) }
    }

    async fn control(&self, control: Control) -> Result<(), String> {
        controls::run(&self.handle, control).await
    }
}

fn has_sound(app: &App, sid: ServerId, name: &str) -> bool {
    app.servers.lock_or_recover().get(&sid).is_some_and(|state| state.server.soundboard.iter().any(|s| s.name == name))
}

fn voice_server(app: &App) -> Option<ServerId> {
    app.voice_session.lock_or_recover().as_ref().map(|s| s.server)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayRoute {
    Here(ServerId),
    Shared { voice: ServerId, source: ServerId },
}

fn play_route(app: &App, server: Option<String>, sound: &str) -> Result<PlayRoute, String> {
    let voice = voice_server(app);
    let Some(id) = server.filter(|s| !s.is_empty()) else {
        return voice.map(PlayRoute::Here).ok_or_else(|| "join a voice channel first".to_string());
    };
    let chosen = id.parse::<ServerId>().map_err(|_| "unknown server".to_string())?;
    Ok(route_to_voice(chosen, voice, sound, shares_sounds(app, chosen)))
}

fn route_to_voice(chosen: ServerId, voice: Option<ServerId>, sound: &str, shared: bool) -> PlayRoute {
    match voice {
        Some(voice) if voice != chosen && commy_view::expressions::is_default_sound(sound) => PlayRoute::Here(voice),
        Some(voice) if voice != chosen && shared => PlayRoute::Shared { voice, source: chosen },
        _ => PlayRoute::Here(chosen),
    }
}

fn shares_sounds(app: &App, sid: ServerId) -> bool {
    app.servers.lock_or_recover().get(&sid).is_some_and(|state| state.server.sounds_shareable)
}

fn default_choices() -> Vec<SoundChoice> {
    DEFAULT_SOUNDS
        .iter()
        .map(|s| SoundChoice { name: format!("{DEFAULT_SOUND_PREFIX}{}", s.id), label: s.label.to_string(), emoji: None })
        .collect()
}

fn server_choices(state: &ServerState, can_play: bool, may_add: bool) -> SoundboardServer {
    SoundboardServer {
        id: state.server.id.to_string(),
        name: state.server.name.clone(),
        can_play,
        shared: state.server.sounds_shareable,
        can_add: may_add && state.server.soundboard.len() < commy_core::server::MAX_SOUNDS,
        sounds: state
            .server
            .soundboard
            .iter()
            .map(|s| SoundChoice { name: s.name.clone(), label: s.name.clone(), emoji: key_emoji(s.emoji.as_deref()) })
            .collect(),
    }
}

fn key_emoji(emoji: Option<&str>) -> Option<String> {
    emoji.filter(|e| commy_core::server::parse_emoji_token(e).is_none()).map(String::from)
}

fn soundboard_list(app: &App) -> SoundboardList {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let mut servers: Vec<SoundboardServer> = {
        let servers = app.servers.lock_or_recover();
        servers
            .values()
            .map(|state| {
                let perms = me.map(|me| (me, crate::our_permissions(app, state, me)));
                let can_play = perms.is_some_and(|(_, p)| p.allows(Permissions::USE_SOUNDBOARD));
                let may_add = perms.is_some_and(|(me, p)| commy_view::expressions::may_add_sound(state, p, me));
                server_choices(state, can_play, may_add)
            })
            .collect()
    };
    servers.sort_by_key(|s| s.name.to_lowercase());
    SoundboardList { voice_server: voice_server(app).map(|s| s.to_string()), defaults: default_choices(), servers }
}

fn wanted_plugin() -> Option<String> {
    crate::updater::VERSION.and_then(plugin_update::plugin_version_for)
}

#[derive(Debug, PartialEq, Eq)]
enum PluginStep {
    Nothing,
    Show,
    Install,
}

fn next_plugin_step(deck: &mut StreamDeck, installed: Option<&str>, wanted: Option<&str>) -> PluginStep {
    let Some(wanted) = wanted.filter(|w| plugin_update::is_outdated(installed, w)) else {
        let changed = deck.plugin != PluginUpdate::Current;
        deck.plugin = PluginUpdate::Current;
        return if changed { PluginStep::Show } else { PluginStep::Nothing };
    };
    if matches!(deck.plugin, PluginUpdate::Downloading | PluginUpdate::Opened) {
        return PluginStep::Nothing;
    }
    if deck.settings.plugin_offered.as_deref() == Some(wanted) {
        let changed = deck.plugin == PluginUpdate::Current;
        if changed {
            deck.plugin = PluginUpdate::Outdated;
        }
        return if changed { PluginStep::Show } else { PluginStep::Nothing };
    }
    deck.settings.plugin_offered = Some(wanted.to_string());
    deck.plugin = PluginUpdate::Downloading;
    PluginStep::Install
}

fn plugin_connected(handle: &AppHandle, installed: Option<&str>) {
    let app = handle.state::<App>();
    let (step, settings) = {
        let mut deck = app.stream_deck.lock_or_recover();
        let step = next_plugin_step(&mut deck, installed, wanted_plugin().as_deref());
        (step, deck.settings.clone())
    };
    match step {
        PluginStep::Nothing => {}
        PluginStep::Show => notify_changed(handle),
        PluginStep::Install => {
            save(&app, &settings);
            notify_changed(handle);
            install_plugin(handle.clone());
        }
    }
}

fn install_plugin(handle: AppHandle) {
    crate::account_session::spawn(async move {
        let outcome = fetch_and_open_plugin(&handle).await;
        if let Err(e) = &outcome {
            tracing::warn!("stream deck plugin update failed: {e}");
        }
        handle.state::<App>().stream_deck.lock_or_recover().plugin = match outcome {
            Ok(()) => PluginUpdate::Opened,
            Err(message) => PluginUpdate::Failed(message),
        };
        notify_changed(&handle);
    });
}

async fn fetch_and_open_plugin(handle: &AppHandle) -> Result<(), String> {
    let version = crate::updater::VERSION.ok_or("this build has no published plugin")?;
    let key = plugin_update::release_key(&handle.config()).ok_or("this build has no release key")?;
    let path = plugin_update::download(crate::updater::RELEASES, version, &key).await?;
    open_with_stream_deck(&path)
}

#[cfg(desktop)]
fn open_with_stream_deck(path: &std::path::Path) -> Result<(), String> {
    open::that_detached(path).map_err(|e| e.to_string())
}

#[cfg(mobile)]
fn open_with_stream_deck(_path: &std::path::Path) -> Result<(), String> {
    Err("Stream Deck plugins install on computers only".into())
}

#[tauri::command]
pub fn update_stream_deck_plugin(app: tauri::State<'_, App>, handle: AppHandle) -> StreamDeckView {
    let start = {
        let mut deck = app.stream_deck.lock_or_recover();
        let ready = wanted_plugin().is_some() && !matches!(deck.plugin, PluginUpdate::Current | PluginUpdate::Downloading);
        if ready {
            deck.plugin = PluginUpdate::Downloading;
        }
        ready
    };
    if start {
        install_plugin(handle);
    }
    app.stream_deck.lock_or_recover().view()
}

#[tauri::command]
pub fn get_stream_deck(app: tauri::State<'_, App>) -> StreamDeckView {
    app.stream_deck.lock_or_recover().view()
}

#[tauri::command]
pub fn set_stream_deck_enabled(app: tauri::State<'_, App>, handle: AppHandle, enabled: bool) -> StreamDeckView {
    let (settings, withdrawn) = {
        let mut deck = app.stream_deck.lock_or_recover();
        deck.settings.enabled = enabled;
        let withdrawn = if enabled { None } else { stop(&mut deck) };
        (deck.settings.clone(), withdrawn)
    };
    save(&app, &settings);
    if let Some(request) = withdrawn {
        let _ = handle.emit("stream-deck-pair-closed", request);
    }
    if enabled {
        start(&handle);
    }
    app.stream_deck.lock_or_recover().view()
}

#[tauri::command]
pub fn forget_stream_deck(app: tauri::State<'_, App>, id: String) -> CmdResult<StreamDeckView> {
    let settings = {
        let mut deck = app.stream_deck.lock_or_recover();
        if !deck.settings.forget(&id) {
            return Err("that Stream Deck is not connected".into());
        }
        deck.settings.clone()
    };
    save(&app, &settings);
    Ok(app.stream_deck.lock_or_recover().view())
}

#[tauri::command]
pub fn answer_stream_deck_pairing(app: tauri::State<'_, App>, request: u64, allow: bool) {
    let mut deck = app.stream_deck.lock_or_recover();
    if deck.pending.as_ref().is_some_and(|p| p.request == request) {
        if let Some(pending) = deck.pending.take() {
            let _ = pending.answer.send(allow);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::server::SoundboardSound;
    use commy_core::{Server, UserProfile};

    #[test]
    fn release_and_test_builds_use_their_own_ports() {
        assert_ne!(RELEASE_PORT, TEST_BUILD_PORT);
        assert!([RELEASE_PORT, TEST_BUILD_PORT].contains(&port()));
    }

    #[test]
    fn defaults_carry_the_prefixed_name_and_label() {
        let defaults = default_choices();
        assert_eq!(defaults.len(), DEFAULT_SOUNDS.len());
        assert_eq!(defaults[0].name, "default:airhorn");
        assert_eq!(defaults[0].label, "Airhorn");
        assert!(defaults.iter().all(|d| commy_view::expressions::is_default_sound(&d.name)));
    }

    #[test]
    fn server_sounds_keep_their_emoji() {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(Server::new("Friends", owner.id));
        state.server.soundboard.push(SoundboardSound { name: "boom".into(), blob: "b".into(), volume: 1.0, emoji: Some("💥".into()) });
        let choices = server_choices(&state, true, true);
        assert_eq!(choices.name, "Friends");
        assert!(choices.can_play);
        assert!(choices.can_add);
        assert_eq!(choices.sounds, vec![SoundChoice { name: "boom".into(), label: "boom".into(), emoji: Some("💥".into()) }]);
    }

    #[test]
    fn server_emoji_pictures_stay_off_keys_that_only_show_text() {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(Server::new("Friends", owner.id));
        let token = commy_core::server::emoji_token("party", &format!("{}@{}", "a1".repeat(32), "b2".repeat(32)));
        state.server.soundboard.push(SoundboardSound { name: "cheer".into(), blob: "b".into(), volume: 1.0, emoji: Some(token) });
        assert_eq!(server_choices(&state, true, true).sounds[0].emoji, None);
    }

    #[test]
    fn a_server_that_shares_its_sounds_says_so() {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(Server::new("Friends", owner.id));
        assert!(!server_choices(&state, true, true).shared);
        state.server.sounds_shareable = true;
        assert!(server_choices(&state, true, true).shared);
    }

    #[test]
    fn a_key_plays_in_its_own_server_while_in_voice_there() {
        let friends = ServerId::new();
        assert_eq!(route_to_voice(friends, Some(friends), "boom", true), PlayRoute::Here(friends));
        assert_eq!(route_to_voice(friends, Some(friends), "boom", false), PlayRoute::Here(friends));
    }

    #[test]
    fn a_shared_sound_plays_in_whichever_server_you_are_in_voice() {
        let (friends, work) = (ServerId::new(), ServerId::new());
        assert_eq!(route_to_voice(friends, Some(work), "boom", true), PlayRoute::Shared { voice: work, source: friends });
    }

    #[test]
    fn an_unshared_sound_still_needs_voice_in_its_own_server() {
        let (friends, work) = (ServerId::new(), ServerId::new());
        assert_eq!(route_to_voice(friends, Some(work), "boom", false), PlayRoute::Here(friends));
        assert_eq!(route_to_voice(friends, None, "boom", true), PlayRoute::Here(friends));
    }

    #[test]
    fn a_built_in_sound_plays_in_any_voice_channel() {
        let (friends, work) = (ServerId::new(), ServerId::new());
        assert_eq!(route_to_voice(friends, Some(work), "default:airhorn", false), PlayRoute::Here(work));
    }

    #[test]
    fn a_key_without_a_server_needs_voice() {
        let app = App::default();
        assert_eq!(play_route(&app, None, "default:airhorn"), Err("join a voice channel first".to_string()));
        assert_eq!(play_route(&app, Some(String::new()), "default:airhorn"), Err("join a voice channel first".to_string()));
        assert_eq!(play_route(&app, Some("nope".into()), "boom"), Err("unknown server".to_string()));
    }

    #[test]
    fn a_full_soundboard_takes_no_uploads() {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(Server::new("Friends", owner.id));
        assert!(!server_choices(&state, true, false).can_add);
        for i in 0..commy_core::server::MAX_SOUNDS {
            state.server.soundboard.push(SoundboardSound { name: format!("s{i}"), blob: "b".into(), volume: 1.0, emoji: None });
        }
        assert!(!server_choices(&state, true, true).can_add);
    }

    #[test]
    fn a_fresh_app_lists_only_the_defaults() {
        let app = App::default();
        let list = soundboard_list(&app);
        assert!(list.servers.is_empty());
        assert_eq!(list.voice_server, None);
        assert_eq!(list.defaults.len(), DEFAULT_SOUNDS.len());
    }

    #[test]
    fn an_outdated_plugin_installs_once_per_version() {
        let mut deck = StreamDeck::default();
        assert_eq!(next_plugin_step(&mut deck, None, Some("1.2.1.11")), PluginStep::Install);
        assert_eq!(deck.plugin, PluginUpdate::Downloading);
        assert_eq!(deck.settings.plugin_offered.as_deref(), Some("1.2.1.11"));
        assert_eq!(next_plugin_step(&mut deck, Some("1.2.1.10"), Some("1.2.1.11")), PluginStep::Nothing);
        deck.plugin = PluginUpdate::Failed("offline".into());
        assert_eq!(next_plugin_step(&mut deck, Some("1.2.1.10"), Some("1.2.1.11")), PluginStep::Nothing);
        assert_eq!(deck.plugin, PluginUpdate::Failed("offline".into()));
    }

    #[test]
    fn a_plugin_already_offered_after_a_restart_shows_the_update_button() {
        let mut deck = StreamDeck::default();
        deck.settings.plugin_offered = Some("1.2.1.11".into());
        assert_eq!(next_plugin_step(&mut deck, Some("1.2.1.10"), Some("1.2.1.11")), PluginStep::Show);
        assert_eq!(deck.plugin, PluginUpdate::Outdated);
        assert_eq!(next_plugin_step(&mut deck, Some("1.2.1.10"), Some("1.2.1.11")), PluginStep::Nothing);
    }

    #[test]
    fn the_next_release_offers_its_own_plugin() {
        let mut deck = StreamDeck::default();
        deck.settings.plugin_offered = Some("1.2.1.11".into());
        assert_eq!(next_plugin_step(&mut deck, Some("1.2.1.11"), Some("1.2.1.1000")), PluginStep::Install);
        assert_eq!(deck.settings.plugin_offered.as_deref(), Some("1.2.1.1000"));
    }

    #[test]
    fn an_up_to_date_plugin_or_a_dev_build_needs_nothing() {
        let mut deck = StreamDeck::default();
        assert_eq!(next_plugin_step(&mut deck, Some("1.2.1.11"), Some("1.2.1.11")), PluginStep::Nothing);
        assert_eq!(next_plugin_step(&mut deck, None, None), PluginStep::Nothing);
        deck.plugin = PluginUpdate::Opened;
        assert_eq!(next_plugin_step(&mut deck, Some("1.2.1.11"), Some("1.2.1.11")), PluginStep::Show);
        assert_eq!(deck.plugin, PluginUpdate::Current);
        assert!(deck.settings.plugin_offered.is_none());
    }

    #[test]
    fn turning_off_drops_a_waiting_prompt() {
        let mut deck = StreamDeck::default();
        let (answer, _rx) = oneshot::channel();
        deck.pending = Some(PendingPairing { request: 4, answer });
        deck.status = Status::Listening;
        assert_eq!(stop(&mut deck), Some(4));
        assert_eq!(deck.status, Status::Off);
        assert!(deck.pending.is_none());
    }

    #[test]
    fn the_view_never_shows_tokens() {
        let mut deck = StreamDeck::default();
        let paired = deck.settings.pair("Desk", chrono::Utc::now());
        let json = serde_json::to_string(&deck.view()).unwrap();
        assert!(json.contains("Desk"));
        assert!(!json.contains(&paired.token));
    }
}
