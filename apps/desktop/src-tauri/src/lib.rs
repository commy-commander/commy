mod account;
mod account_folder;
mod account_log;
mod account_move;
mod account_session;
mod bot_store;
mod compressed_lane;
mod away_homes;
#[cfg(desktop)]
mod beta_handover;
mod app_icon;
mod app_lock;
mod app_sign_in;
mod browser;
mod cloud_files;
mod activity;
mod afk;
mod call_service;
mod call_pip;
mod calls;
#[cfg(target_os = "linux")]
mod camera_fix;
mod entry_list;
#[cfg(target_os = "linux")]
mod flatpak;
#[cfg(target_os = "linux")]
mod media_permission;
#[cfg(target_os = "linux")]
mod open_files;
mod catchup;
mod channel_lock;
mod community_sync;
mod data_location;
mod debug_log;
mod deleted;
mod devices;
mod dm_sync;
mod directory;
mod device_out;
mod doorbell;
mod expressions;
mod image_save;
mod ipc_bytes;
mod frames;
mod media_engine;
mod ink_window;
mod mirror;
mod igdb;
mod instance;
mod invite_link;
mod key_handoff;
mod knock;
mod link_preview;
mod link_safety;
mod local_key;
mod lock_or_recover;
mod liveness;
mod outbox;
mod overlay;
mod panic_log;
mod stream_ink;
mod persist;
mod private_dms;
mod private_groups;
mod picker;
mod pictures;
mod pins;
mod plex;
mod drive;
mod profile_images;
mod notify_anyway;
mod official_check;
mod push_wake;
mod page_watch;
mod passes;
mod read_state;
mod relaunch;
mod relay_ping;
mod relay_ticket;
mod safety;
mod saved;
mod kept_files;
mod sent_files;
#[cfg(any(target_os = "android", test))]
mod screen_service;
use crate::lock_or_recover::LockOrRecover;
use commy_view::catalog;
use commy_view::search;
mod server_clock;
mod server_guard;
mod server_wake;
mod settle;
mod share_sheet;
mod sounds;
mod sound_route;
mod speech;
mod watch_sound;
#[cfg(desktop)]
mod single_instance;
mod startup;
mod state;
mod storage;
mod stream_deck;
mod sync_eraser;
mod sync_host;
mod sync_link;
#[cfg(windows)]
mod taskbar;
mod templates;
mod toast;
mod tray;
mod updater;
use commy_view as view;
use view::sync_host::RoomRelay;
mod voice_filter;
mod voice_gate;
mod voice_keys;
mod voice_message;
mod your_voice;
mod voice_pack;
mod voice_invite;
mod wake;

use media_engine::{should_dial, CameraSession, MicTest, ScreenShareSession, ScreenWatch, StreamAudioSink, VoiceSession};
use state::{App, VoiceSettings};
use tauri::{Emitter, Manager};
use view::{
    dm_message_view, dm_thread_views, DmMessageView, DmThreadView, MessageView, ServerSummary,
    ServerView,
};

use base64::Engine as _;
use commy_core::SignedEvent;
use commy_core::{
    Activity, Attachment, ChannelId, ChannelKind, DmAction, DmMessage, Identity, Message, MessageId, Permissions,
    Presence, RoleId, ServerEvent, ServerId, ServerState, StoreError, UserId,
    UserProfile,
};
use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_media::screen::{SourceKind, StreamQuality};
use commy_media::StreamGuards;
use commy_net::media::{MediaHello, MediaPacket};
use commy_net::node::blob_sources;
use commy_net::{CommyNode, DmEnvelope, MediaChannel, NetEvent, ServerTicket, WirePayload};

type CmdResult<T> = Result<T, String>;

fn err_to_string(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
fn is_mobile_app() -> bool {
    cfg!(mobile)
}

#[tauri::command]
fn can_share_screen() -> bool {
    !cfg!(target_os = "ios")
}

#[tauri::command]
fn ui_ready() {
    tracing::info!("webview connected over the tauri bridge");
}

#[tauri::command]
fn ui_booted() {
    page_watch::page_started();
}

#[tauri::command]
fn init_user(app: tauri::State<App>, handle: tauri::AppHandle, username: String) -> CmdResult<UserProfile> {
    let username = view::profile::username(&username)?;
    let mut profile = UserProfile::new(username);
    profile.node = app.node_hex.lock_or_recover().clone();
    profile.identity = app.identity().map(|i| i.public());
    *app.profile.lock_or_recover() = Some(profile.clone());
    app.persist_profile();
    entry_list::schedule(&handle);
    Ok(profile)
}

async fn host_unhosted(app: &App) {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let invited: std::collections::HashSet<ServerId> = app.invites.lock_or_recover().keys().copied().collect();
    let missing: Vec<(ServerId, String)> = app
        .servers
        .lock_or_recover()
        .values()
        .filter(|s| Some(s.server.owner) == me && !invited.contains(&s.server.id))
        .map(|s| (s.server.id, s.server.name.clone()))
        .collect();
    if missing.is_empty() {
        return;
    }
    let mut net = app.net.lock().await;
    let Some(node) = net.as_mut() else { return };
    for (id, name) in missing {
        match node.host_server(id, &name, app.own_key_for_tickets()).await {
            Ok(ticket) => {
                app.invites.lock_or_recover().entry(id).or_insert_with(|| ticket.encode());
            }
            Err(e) => tracing::warn!("hosting {name} failed: {e}"),
        }
    }
    drop(net);
    app.persist_invites();
}

#[tauri::command]
fn get_user(app: tauri::State<App>) -> Option<UserProfile> {
    app.profile.lock_or_recover().clone()
}

pub(crate) fn current_profile(app: &App) -> CmdResult<UserProfile> {
    let mut profile = app
        .profile
        .lock_or_recover()
        .clone()
        .ok_or("set a username first")?;
    if profile.node.is_none() {
        profile.node = app.node_hex.lock_or_recover().clone();
    }
    if profile.identity.is_none() {
        profile.identity = app.identity().map(|i| i.public());
    }
    Ok(profile)
}

pub(crate) fn signing_key(app: &App) -> CmdResult<Identity> {
    app.identity().ok_or_else(|| "your identity key is not ready yet".to_string())
}

fn sign_dm(app: &App, message: &mut DmMessage) -> CmdResult<()> {
    let node = app.node_hex.lock_or_recover().clone().unwrap_or_default();
    message.sign(&node, &signing_key(app)?);
    Ok(())
}

fn refuse_while_key_may_be_replaced(app: &App) -> CmdResult<()> {
    if app.key_settled() {
        Ok(())
    } else {
        Err("your identity is still being set up; try again in a minute".into())
    }
}

fn clean_message(content: &str) -> CmdResult<String> {
    let content = content.trim();
    if content.is_empty() || content.len() > 4000 {
        return Err("message must be 1 to 4000 characters".into());
    }
    Ok(content.to_string())
}

fn clean_server_name(name: &str) -> CmdResult<String> {
    view::manage::server_name(name)
}

pub(crate) fn managed<T>(app: &App, sid: ServerId, me: UserId, build: impl FnOnce(&ServerState, Permissions) -> view::act::Act<T>) -> CmdResult<T> {
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    build(state, our_permissions(app, state, me))
}

const KEY_SETTLE_MAX: std::time::Duration = std::time::Duration::from_secs(120);

async fn wait_for_identity(app: &App, handle: &tauri::AppHandle) {
    if app.key_settled() {
        return;
    }
    let _ = handle.emit("identity-settling", true);
    settle::wait_for_settled_key(app, KEY_SETTLE_MAX).await;
    let _ = handle.emit("identity-settling", false);
}

#[tauri::command]
async fn create_server(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    name: String,
    template: Option<String>,
) -> CmdResult<ServerView> {
    let name = clean_server_name(&name)?;
    let template = templates::resolve(template.as_deref())?;
    current_profile(&app)?;
    account::require_account(&app)?;

    let server_id = ServerId::new();
    let hosting = async {
        let mut net = app.net.lock().await;
        if let Some(node) = net.as_mut() {
            match node.host_server(server_id, &name, app.own_key_for_tickets()).await {
                Ok(ticket) => {
                    app.invites
                        .lock_or_recover()
                        .insert(server_id, ticket.encode());
                }
                Err(e) => tracing::warn!("hosting server offline: {e}"),
            }
        }
        Ok(())
    };
    let (state, _, signing) =
        own_server_state_from(&app, server_id, hosting, |owner| template.build(&name, owner)).await?;
    let view = ServerView::for_viewer(&state, Some(state.server.owner), &channel_lock::holder_of(&app));
    let founding = commy_core::template::ServerTemplate::founding_events(&state.server);
    app.servers.lock_or_recover().insert(server_id, state);
    drop(signing);
    app.persist_server(server_id);
    app.persist_invites();
    entry_list::record_join(&app, server_id);
    entry_list::schedule(&handle);
    community_sync::refresh_soon(&handle);
    for event in founding {
        apply_and_broadcast(&app, &handle, server_id, event).await?;
    }
    let _ = handle.emit("servers-changed", ());
    Ok(view)
}

#[tauri::command]
async fn join_server(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    ticket: String,
    note: Option<String>,
    link: Option<String>,
) -> CmdResult<knock::Joined> {
    account::require_account(&app)?;
    let ticket = match link.as_deref() {
        Some(link) if ticket.trim().is_empty() => invite_link::claim_pending(&app, link).await?,
        _ => ticket,
    };
    if let Some(link) = link.as_deref() {
        invite_link::confirm_join_from_link(&app, link, &ticket);
    }
    let (ticket, carried) = ServerTicket::decode_with_key(&ticket).map_err(err_to_string)?;
    let id = ticket.server_id;
    if let Some(summary) = already_in(&app, id) {
        return Ok(knock::Joined::Server(summary));
    }
    if let Some((key, secret)) = carried {
        community_sync::remember_invite_key(id, key, secret);
    }
    wait_for_identity(&app, &handle).await;
    let joined = knock::knock_then_join(&app, &handle, ticket, note.as_deref().unwrap_or("")).await.inspect_err(|e| tracing::warn!("could not join {id} from an invite: {e}"))?;
    if matches!(joined, knock::Joined::Server(_)) {
        entry_list::record_join(&app, id);
        entry_list::schedule(&handle);
        community_sync::refresh_soon(&handle);
    }
    Ok(joined)
}

fn already_in(app: &App, server: ServerId) -> Option<ServerSummary> {
    let me = app.profile.lock_or_recover().as_ref()?.id;
    if app.awaits_snapshot(server) {
        return None;
    }
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&server).filter(|s| s.server.is_current_member(me) && !s.is_deleted())?;
    Some(ServerSummary::from_state(state, Some(me)))
}

#[tauri::command]
fn list_join_waits(app: tauri::State<App>) -> Vec<knock::WaitingView> {
    knock::list(&app)
}

#[tauri::command]
fn cancel_join_request(app: tauri::State<App>, handle: tauri::AppHandle, server_id: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    knock::cancel(&app, &handle, sid);
    Ok(())
}

#[tauri::command]
async fn send_join_note(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, note: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    knock::send_note(&app, &handle, sid, &note).await
}

#[tauri::command]
async fn set_join_approval(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, enabled: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let at = chrono::Utc::now().timestamp_millis();
    let event = managed(&app, sid, me.id, |state, perms| view::join_requests::set_approval(state, perms, enabled, at))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    if enabled {
        channel_lock::tend_scope(&app, &handle, sid, commy_core::channel_key::KeyScope::Community).await;
    }
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_day_keys(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, on: bool, history_days: u32) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let at = chrono::Utc::now().timestamp_millis();
    let event = managed(&app, sid, me.id, |state, _| view::message_privacy::set_day_keys(state, me.id, on, history_days, at))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    channel_lock::tend_scope(&app, &handle, sid, commy_core::channel_key::KeyScope::Community).await;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_tip_jar(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, url: Option<String>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::tip_jar::set_tip_jar(state, perms, url.as_deref()))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_file_store(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, url: Option<String>, setup_code: Option<String>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::file_store::set_file_store(state, perms, url.as_deref()))?;
    if let ServerEvent::FileStoreSet { url: Some(base), .. } = &event {
        let info = cloud_files::ask(&app.http, base).await?;
        let code = setup_code.as_deref().map(str::trim).filter(|c| !c.is_empty());
        match code {
            Some(code) => {
                if !commy_core::file_store::setup_code_ok(code) {
                    return Err(cloud_files::WRONG_SETUP_CODE.into());
                }
                let identity = signing_key(&app)?;
                let roster = storage_roster(&app, sid).ok_or("the server owner's identity key is not known yet")?;
                cloud_files::pair(&app.http, base, code, &identity, &roster).await?;
                remember_roster(sid, base, &roster);
            }
            None if !info.paired => return Err(cloud_files::NEEDS_SETUP_CODE.into()),
            None => {}
        }
    }
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn test_file_store(app: tauri::State<'_, App>, url: String) -> CmdResult<serde_json::Value> {
    let base = commy_core::file_store::clean_file_store(&url).ok_or(view::file_store::FILE_STORE_INVALID)?;
    let info = cloud_files::ask(&app.http, &base).await?;
    Ok(serde_json::json!({ "max_bytes": info.max_bytes, "paired": info.paired }))
}

#[tauri::command]
async fn set_sync_host(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, host: Option<String>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    choose_sync_host(&app, &handle, sid, host).await
}

pub(crate) async fn choose_sync_host(app: &App, handle: &tauri::AppHandle, sid: ServerId, host: Option<String>) -> CmdResult<()> {
    let me = current_profile(app)?;
    if app.awaits_snapshot(sid) {
        return Err("wait until this server has finished loading".into());
    }
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::sync_host::set_sync_host(state, me.id, host.as_deref())?
    };
    let account_url = sync_link::url().ok_or(sync_host::NOT_CONNECTED)?;
    let target = sync_host::target(&event, &account_url, server_guard::blocks_origin)?;
    sync_host::claim_everything(app, sid, &target).await?;
    let forwarding_note = app.wire_for(sid, event.clone());
    if community_sync::publish_now(sid, &forwarding_note).await.is_empty() {
        tracing::warn!("the old sync host of {sid} did not take the move; members who are offline follow it through the owner's copy");
    }
    apply_and_broadcast(app, handle, sid, event).await?;
    community_sync::refresh_soon(handle);
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

pub(crate) async fn pin_in_place(app: &App, handle: &tauri::AppHandle, sid: ServerId) -> CmdResult<()> {
    let me = current_profile(app)?;
    let due = app.servers.lock_or_recover().get(&sid).is_some_and(|state| view::away::needs_pin(state, me.id)) && !app.awaits_snapshot(sid);
    if !due {
        return Ok(());
    }
    let Some(here) = sync_host::pin_origin(sync_link::url().as_deref(), server_guard::blocks_origin)? else {
        tracing::info!("{sid} follows its owner, because its sync server is on Commy's list of blocked servers");
        return Ok(());
    };
    choose_sync_host(app, handle, sid, Some(here)).await
}

pub(crate) async fn pin_owned_in_place(app: &App, handle: &tauri::AppHandle) -> CmdResult<()> {
    let sids: Vec<ServerId> = app.servers.lock_or_recover().keys().copied().collect();
    for sid in sids {
        if let Err(e) = pin_in_place(app, handle, sid).await {
            let name = app.servers.lock_or_recover().get(&sid).map(|s| s.server.name.clone()).unwrap_or_default();
            return Err(format!("Could not keep {name} where it is before the change ({e}). Try again in a moment."));
        }
    }
    Ok(())
}

#[tauri::command]
async fn test_sync_host(host: String) -> CmdResult<serde_json::Value> {
    let origin = commy_core::sync_host::clean_sync_host(&host).ok_or(view::sync_host::SYNC_HOST_INVALID)?;
    let greeting = sync_host::check(&origin).await?;
    let host = commy_core::sync_host::display_host(&origin).unwrap_or_default().to_string();
    Ok(serde_json::json!({ "host": host, "release": view::sync_host::host_release(&greeting) }))
}

#[tauri::command]
async fn sync_host_release(app: tauri::State<'_, App>, server_id: String) -> CmdResult<Option<view::sync_host::HostRelease>> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let chosen = app.servers.lock_or_recover().get(&sid).map(|state| state.server.sync_host.clone()).ok_or("unknown server")?;
    let Some(shown) = sync_link::url().and_then(|account| community_sync::community_url(chosen.as_deref(), &account)) else { return Ok(None) };
    let live = view::sync_host::greeting_if_at(community_sync::place_of(sid).as_deref(), &shown, community_sync::greeting_of(sid));
    let greeting = match live {
        Some(greeting) => Some(greeting),
        None => sync_host::greet(&shown).await,
    };
    Ok(greeting.as_ref().map(view::sync_host::host_release))
}

fn storage_roster(app: &App, sid: ServerId) -> Option<commy_core::file_store::Roster> {
    let servers = app.servers.lock_or_recover();
    commy_core::file_store::roster_of(servers.get(&sid)?, chrono::Utc::now().timestamp_millis())
}

type SentRosters = std::collections::HashMap<(ServerId, String), (commy_core::file_store::Roster, std::time::Instant)>;

static SENT_ROSTERS: std::sync::Mutex<Option<SentRosters>> = std::sync::Mutex::new(None);
const ROSTER_CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(120);
const ROSTER_RECHECK_AFTER: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn remember_roster(sid: ServerId, base: &str, roster: &commy_core::file_store::Roster) {
    SENT_ROSTERS.lock_or_recover().get_or_insert_with(Default::default).insert((sid, base.to_string()), (roster.clone(), std::time::Instant::now()));
}

fn roster_is_fresh(sid: ServerId, base: &str, roster: &commy_core::file_store::Roster) -> bool {
    SENT_ROSTERS.lock_or_recover().as_ref().and_then(|sent| sent.get(&(sid, base.to_string()))).is_some_and(|(sent, at)| {
        commy_core::file_store::same_people(sent, roster) && at.elapsed() < ROSTER_RECHECK_AFTER
    })
}

fn storage_to_tend(app: &App, me: UserId) -> Vec<(ServerId, String, commy_core::file_store::Roster)> {
    let now = chrono::Utc::now().timestamp_millis();
    let servers = app.servers.lock_or_recover();
    servers
        .values()
        .filter(|state| commy_core::file_store::can_manage_storage(our_permissions(app, state, me)))
        .filter_map(|state| Some((state.server.id, state.server.file_store.clone()?, commy_core::file_store::roster_of(state, now)?)))
        .filter(|(sid, base, roster)| !roster_is_fresh(*sid, base, roster))
        .collect()
}

async fn run_storage_roster(handle: tauri::AppHandle) {
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    loop {
        let app = handle.state::<App>();
        let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
        if let (Some(me), Some(identity)) = (me, app.identity()) {
            for (sid, base, roster) in storage_to_tend(&app, me) {
                match cloud_files::send_roster(&app.http, &base, &identity, &roster).await {
                    Ok(sent) => {
                        if sent {
                            tracing::info!("sent server {sid}'s member list to its file storage");
                        }
                        remember_roster(sid, &base, &roster);
                    }
                    Err(e) => tracing::debug!("could not update file storage for {sid}: {e}"),
                }
            }
        }
        tokio::time::sleep(ROSTER_CHECK_EVERY).await;
    }
}

#[tauri::command]
async fn set_upload_limit(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, megabytes: Option<u32>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let now = chrono::Utc::now();
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::upload_limit(state, perms, megabytes, now))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_blocked_homes(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, homes: Vec<String>, require_home: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::homes::set_blocked_homes(state, perms, me.id, &homes, require_home))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    channel_lock::tend_server(&app, &handle, sid).await;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_tts_allowed(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, enabled: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::tts_allowed(state, perms, enabled))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_pet(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, name: Option<String>, color: Option<String>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let event = managed(&app, sid, me.id, |state, perms| match name.as_deref() {
        Some(name) => view::pet::adopt(state, perms, name, color.as_deref().unwrap_or("white"), now),
        None => view::pet::release(state, perms),
    })?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    Ok(())
}

#[tauri::command]
async fn set_pet_look(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, look: commy_core::pet::PetLook) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::pet::set_look(state, perms, look))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn care_for_pet(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, kind: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let kind: commy_core::pet::Care = serde_json::from_value(serde_json::Value::String(kind)).map_err(|_| "unknown kind of care")?;
    let me = current_profile(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let event = managed(&app, sid, me.id, |state, _| view::pet::care(state, me.id, kind, now))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    Ok(())
}

#[tauri::command]
async fn answer_join_request(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, user_id: String, admit: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::join_requests::answer(state, perms, user, admit))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    if admit {
        channel_lock::tend_scope(&app, &handle, sid, commy_core::channel_key::KeyScope::Community).await;
    }
    Ok(())
}

pub(crate) async fn join_ticket(app: &App, handle: &impl catchup::AppAccess, ticket: ServerTicket) -> CmdResult<ServerSummary> {
    current_profile(app)?;
    refuse_while_key_may_be_replaced(app)?;
    if app.deleted.lock_or_recover().contains(ticket.server_id) {
        return Err("This server was deleted by its owner".into());
    }

    let joining = async {
        {
            let mut net = app.net.lock().await;
            let node = net.as_mut().ok_or("network is not ready yet")?;
            node.rejoin_server(&ticket).await.map_err(err_to_string)?;
        }
        app.invites
            .lock_or_recover()
            .insert(ticket.server_id, ticket.encode());
        app.persist_invites();
        Ok(())
    };

    let (mut state, profile, signing) = own_server_state(app, ticket.server_id, &ticket.server_name, joining).await?;
    state.server.sync_host = community_sync::invited_host(ticket.server_id);
    let _ = state.apply(ServerEvent::MemberJoin { server: ticket.server_id, profile: profile.clone() });
    let summary = ServerSummary::from_state(&state, Some(profile.id));
    app.servers.lock_or_recover().insert(ticket.server_id, state);
    for payload in catchup::await_snapshot(app, ticket.server_id, profile) {
        broadcast(app, ticket.server_id, payload).await;
    }
    drop(signing);

    app.persist_server(ticket.server_id);
    community_sync::keep_invite_key(app, ticket.server_id, ticket.owner);
    doorbell::record_join(app, ticket.server_id);
    handle.emit("servers-changed", serde_json::Value::Null);
    Ok(summary)
}

async fn own_server_state<'a>(
    app: &'a App,
    id: ServerId,
    name: &str,
    connect: impl std::future::Future<Output = CmdResult<()>>,
) -> CmdResult<(ServerState, UserProfile, tokio::sync::RwLockReadGuard<'a, ()>)> {
    own_server_state_from(app, id, connect, |owner| commy_core::Server::awaiting_copy(name, owner)).await
}

async fn own_server_state_from<'a>(
    app: &'a App,
    id: ServerId,
    connect: impl std::future::Future<Output = CmdResult<()>>,
    make: impl FnOnce(UserId) -> commy_core::Server,
) -> CmdResult<(ServerState, UserProfile, tokio::sync::RwLockReadGuard<'a, ()>)> {
    connect.await?;
    let signing = app.signing.read().await;
    let profile = current_profile(app)?;
    let mut server = make(profile.id);
    server.id = id;
    let mut state = ServerState::new(server);
    state.profiles.insert(profile.id, profile.clone());
    Ok((state, profile, signing))
}

#[tauri::command]
fn list_servers(app: tauri::State<App>) -> Vec<ServerSummary> {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let removed = community_sync::removed_by_host();
    let servers = app.servers.lock_or_recover();
    let mut list: Vec<ServerSummary> = servers
        .values()
        .map(|s| ServerSummary {
            host_removed: removed.contains(&s.server.id),
            host_blocked: view::sync_host::host_blocked(s, server_guard::blocks_origin),
            ..ServerSummary::from_state(s, me)
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

#[tauri::command]
fn get_server(app: tauri::State<App>, server_id: String) -> CmdResult<ServerView> {
    let id = server_id.parse().map_err(err_to_string)?;
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let keys = channel_lock::holder_of(&app);
    let friends = app.safety.lock_or_recover().friends.clone();
    let contacts = app.dms.lock_or_recover().contacts.clone();
    let host_removed = community_sync::host_removed(id);
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&id).ok_or("unknown server")?;
    let view = ServerView::for_viewer(state, me, &keys).with_friend_details(&friends, &contacts);
    let host_blocked = view::sync_host::host_blocked(state, server_guard::blocks_origin);
    Ok(ServerView { host_removed, host_blocked, ..view })
}

#[tauri::command]
async fn get_invite(app: tauri::State<'_, App>, server_id: String) -> CmdResult<String> {
    let id = server_id.parse().map_err(err_to_string)?;
    invite_code(&app, id).await
}

pub(crate) async fn invite_code(app: &App, id: ServerId) -> CmdResult<String> {
    require_invite_permission(app, id)?;
    ticket_code(app, id).await
}

pub(crate) async fn ticket_code(app: &App, id: ServerId) -> CmdResult<String> {
    let asks_to_join = app.servers.lock_or_recover().get(&id).is_some_and(|s| s.server.join_approval);
    ticket_code_keyed(app, id, !asks_to_join).await
}

pub(crate) async fn ticket_code_keyed(app: &App, id: ServerId, keyed: bool) -> CmdResult<String> {
    let ticket = owner_vouched_ticket(app, id)?;
    let community = keyed.then(|| community_sync::invite_key(app, id)).flatten();
    Ok(reachable_ticket(app, ticket).await.encode_with_key(community.as_ref().map(|(key, secret)| (*key, secret))))
}

pub(crate) fn owner_vouched_ticket(app: &App, server: ServerId) -> CmdResult<ServerTicket> {
    let ticket = app.vouched_ticket(server).ok_or("no invite available; you may be offline")?;
    if ticket.owner.is_none() {
        return Err("your account key is still being confirmed; try again in a moment".into());
    }
    Ok(ticket)
}

pub(crate) async fn reachable_ticket(app: &App, ticket: ServerTicket) -> ServerTicket {
    let widening = app.net.lock().await.as_ref().map(|node| node.invite_ticket(&ticket));
    match widening {
        Some(widening) => widening.await,
        None => ticket,
    }
}

#[tauri::command]
fn get_messages(
    app: tauri::State<App>,
    server_id: String,
    channel_id: String,
    around: Option<String>,
) -> CmdResult<Vec<MessageView>> {
    let sid = server_id.parse().map_err(err_to_string)?;
    let cid = channel_id.parse().map_err(err_to_string)?;
    let around: Option<MessageId> = around.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let pending = app.outbox.lock_or_recover().pending_ids(sid);
    let keys = channel_lock::holder_of(&app);
    let me = current_profile(&app)?.id;
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    if !state.server.can_view(cid, me) {
        return Ok(Vec::new());
    }
    let floor = {
        let opens = app.channel_opens.lock_or_recover();
        let none = view::ChannelOpens::new();
        view::history_floor(state, Some(me), opens.get(&sid).unwrap_or(&none), cid, chrono::Utc::now())
    };
    if let Some(id) = around {
        return view::message_views_around(state, cid, id, &pending, Some(me), &keys, floor).ok_or_else(|| {
            if floor.is_some() && state.message(id).is_some_and(|m| m.channel == cid) {
                HISTORY_HIDDEN.to_string()
            } else {
                "that message is no longer on this device".to_string()
            }
        });
    }
    Ok(view::message_views(state, cid, 100, &pending, Some(me), &keys, floor))
}

const HISTORY_HIDDEN: &str = "you can see only new messages in this channel";

#[tauri::command]
fn open_channel(app: tauri::State<App>, server_id: String, channel_id: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    app.channel_opens.lock_or_recover().entry(sid).or_default().insert(cid, chrono::Utc::now());
    community_sync::focus(sid);
    Ok(())
}

#[tauri::command]
fn search_messages(
    app: tauri::State<App>,
    server_id: String,
    terms: Vec<String>,
    from: Option<String>,
    mentions: Option<String>,
    channel_id: Option<String>,
    offset: Option<usize>,
) -> CmdResult<search::SearchResults> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let from: Option<UserId> = from.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let mentions: Option<UserId> = mentions.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let channel: Option<ChannelId> = channel_id.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let query = search::SearchQuery::new(&terms, from, mentions, channel);
    let keys = channel_lock::holder_of(&app);
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let opens = app.channel_opens.lock_or_recover().get(&sid).cloned().unwrap_or_default();
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    Ok(search::search(state, &query, me, offset.map_or(search::Page::newest(), search::Page::at), &keys, &opens, Some(chrono::Utc::now())))
}

#[tauri::command]
fn search_dms(
    app: tauri::State<App>,
    terms: Vec<String>,
    from: Option<String>,
    mentions: Option<String>,
    user_id: Option<String>,
    offset: Option<usize>,
) -> CmdResult<search::DmSearchResults> {
    let from: Option<UserId> = from.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let mentions: Option<UserId> = mentions.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let partner: Option<UserId> = user_id.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let query = search::SearchQuery::new(&terms, from, mentions, None);
    let keys = channel_lock::holder_of(&app);
    let me = current_profile(&app)?.id;
    let blocked = app.safety.lock_or_recover().blocked.clone();
    let servers = app.servers.lock_or_recover();
    let dms = app.dms.lock_or_recover();
    Ok(search::search_dms(&dms, &servers, &query, me, partner, &blocked, offset.map_or(search::Page::newest(), search::Page::at), &keys))
}

fn slow_mode_words(seconds: i64) -> String {
    match seconds {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, (s % 3600) / 60),
    }
}

async fn commit_message(
    app: &App,
    handle: &tauri::AppHandle,
    sid: ServerId,
    message: Message,
) -> CmdResult<MessageView> {
    let event = ServerEvent::MessageCreate {
        message: message.clone(),
    };
    let keys = channel_lock::holder_of(app);
    let view = {
        let mut servers = app.servers.lock_or_recover();
        let state = servers.get_mut(&sid).ok_or("unknown server")?;
        require_rules_accepted(state, message.author)?;
        require_can_post(app, state, message.author, message.channel)?;
        if let Some(wait) = state.slow_mode_wait(message.channel, message.author, message.created_at) {
            return Err(format!("slow mode is on here: you can send again in {}", slow_mode_words(wait)));
        }
        refuse_held(keys.hold(state, &message))?;
        state.apply(event.clone()).map_err(err_to_string)?;
        MessageView::build(&message, state, &keys)
    };
    let delivered = outbox::broadcast_local(app, sid, event).await;
    app.persist_server(sid);
    doorbell::ring(handle, sid, message.id, !delivered);
    wake::after_send(handle, sid, message.id);
    let _ = handle.emit("server-event", &sid.to_string());
    Ok(view.with_pending(!delivered))
}

fn command_marker(app: &App, sid: ServerId, used: commy_core::CommandUse) -> CmdResult<commy_core::Attachment> {
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    Ok(view::act::command_marker(state, used)?)
}

fn seal_labels(app: &App, sid: ServerId, event: ServerEvent) -> CmdResult<ServerEvent> {
    let keys = channel_lock::holder_of(app);
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    Ok(keys.seal_labels(state, event)?)
}

fn seal_and_sign(app: &App, sid: ServerId, message: &mut Message) -> CmdResult<()> {
    let keys = channel_lock::holder_of(app);
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        require_can_post(app, state, message.author, message.channel)?;
        keys.seal_outgoing(state, message)?;
    }
    message.sign(sid, &signing_key(app)?);
    Ok(())
}

#[tauri::command]
async fn send_typing(app: tauri::State<'_, App>, server_id: String, channel_id: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let channel: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?.id;
    let allowed = app.servers.lock_or_recover().get(&sid).is_some_and(|s| s.server.channel(channel).is_some());
    if !allowed {
        return Err("unknown channel".into());
    }
    let silenced = app.servers.lock_or_recover().get(&sid).is_some_and(|s| s.server.is_timed_out(me, chrono::Utc::now()));
    if silenced {
        return Ok(());
    }
    broadcast_event(&app, sid, ServerEvent::TypingStart { channel, user: me }).await;
    Ok(())
}

#[tauri::command]
async fn send_message(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    content: String,
    reply_to: Option<String>,
    preview_url: Option<String>,
    picture_urls: Option<Vec<String>>,
    tts: Option<bool>,
    command: Option<commy_core::CommandUse>,
) -> CmdResult<MessageView> {
    let content = clean_message(&content)?;
    let sid = server_id.parse().map_err(err_to_string)?;
    view::sync_host::refuse_when_removed(community_sync::host_removed(sid))?;
    view::sync_host::refuse_when_blocked(sync_host_blocked(&app, sid))?;
    let cid = channel_id.parse().map_err(err_to_string)?;
    let profile = current_profile(&app)?;
    let content = expressions_for_server(&app, sid, profile.id, content).await?;
    let mut message = Message::new(cid, profile.id, content);
    if tts.unwrap_or(false) {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::mark_tts(state, our_permissions(&app, state, profile.id), &mut message)?;
    }
    if let Some(used) = command {
        message.attachments.push(command_marker(&app, sid, used)?);
    }
    if let Some(raw) = reply_to {
        let target: MessageId = raw.parse().map_err(err_to_string)?;
        let exists = {
            let servers = app.servers.lock_or_recover();
            servers
                .get(&sid)
                .is_some_and(|s| s.messages(cid).iter().any(|m| m.id == target))
        };
        if !exists {
            return Err("the message you replied to no longer exists".into());
        }
        message.reply_to = Some(target);
    }
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::forum::inside_post(state, cid, message.reply_to)?;
    }
    let cards = match private_groups::is_private(&app, sid) {
        true => Vec::new(),
        false => link_cards(&app, sid, &message, preview_url, picture_urls.unwrap_or_default()).await,
    };
    let mut droppable = cards.len();
    let mut draft = message;
    draft.attachments.extend(cards);
    private_groups::ready(&app, sid).await?;
    let _signing = app.signing.read().await;
    let message = loop {
        let mut signed = draft.clone();
        seal_and_sign(&app, sid, &mut signed)?;
        if droppable == 0 || signed_fits_one_gossip_frame(&signed) {
            break signed;
        }
        draft.attachments.pop();
        droppable -= 1;
    };
    if !signed_fits_one_gossip_frame(&message) {
        return Err("that message is too long to send; try splitting it up".into());
    }
    commit_message(&app, &handle, sid, message).await
}

#[tauri::command]
async fn send_poll(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    question: String,
    options: Vec<String>,
    multi: bool,
    hours: Option<u32>,
) -> CmdResult<MessageView> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid = channel_id.parse().map_err(err_to_string)?;
    let profile = current_profile(&app)?;
    let poll = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::poll(our_permissions(&app, state, profile.id), question, options, multi, hours, chrono::Utc::now())?
    };
    let mut message = Message::new(cid, profile.id, "");
    message.attachments.push(poll.into_attachment());
    private_groups::ready(&app, sid).await?;
    let _signing = app.signing.read().await;
    seal_and_sign(&app, sid, &mut message)?;
    if !signed_fits_one_gossip_frame(&message) {
        return Err("that poll is too long to send; shorten the question or the answers".into());
    }
    commit_message(&app, &handle, sid, message).await
}


#[tauri::command]
async fn vote_poll(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    message_id: String,
    choices: Vec<u8>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let mid: MessageId = message_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::poll_vote(state, &acting(&app, state, me.id), mid, &choices)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn close_poll(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    message_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let mid: MessageId = message_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::poll_close(state, &acting(&app, state, me.id), mid)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

async fn link_cards(app: &App, sid: ServerId, message: &Message, page: Option<String>, pictures: Vec<String>) -> Vec<Attachment> {
    let mut cards = Vec::new();
    for url in page.iter().chain(pictures.iter().take(commy_core::link_preview::MAX_PICTURE_LINKS)) {
        cards.extend(preview_card(app, sid, message, Some(url)).await);
    }
    cards
}

async fn preview_card(app: &App, sid: ServerId, message: &Message, url: Option<&str>) -> Option<Attachment> {
    let url = url.filter(|u| message.content.contains(u))?;
    let may_share_pictures = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid)?;
        let perms = our_permissions(app, state, message.author);
        if !perms.can_embed_links() {
            return None;
        }
        perms.allows(Permissions::ATTACH_FILES)
    };
    let prepared = link_preview::prepared(url)?;
    let picture = match prepared.picture {
        Some(bytes) if may_share_pictures => {
            let size_bytes = bytes.len() as u64;
            let net = app.net.lock().await;
            let node = net.as_ref()?;
            let picture = node.add_blob(bytes.clone()).await.ok().map(|blob| commy_core::PreviewPicture {
                blob,
                size_bytes,
                provider: Some(node.node_id_hex()),
            });
            if let Some(picture) = &picture {
                pictures::offer(&app.http, &picture.blob, &bytes);
            }
            picture
        }
        _ => None,
    };
    let card = prepared.preview.into_attachment(picture);
    card.link_preview().is_some().then_some(card)
}

#[tauri::command]
async fn set_reaction(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    message_id: String,
    emoji: String,
    active: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let mid: MessageId = message_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::reaction(state, &acting(&app, state, me.id), cid, mid, &emoji, active)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

fn server_images(state: &ServerState) -> std::collections::HashSet<String> {
    let images = state.server.emojis.iter().map(|e| &e.blob).chain(state.server.stickers.iter().map(|s| &s.blob));
    images.filter_map(|r| commy_core::server::ImageRef::parse(r)).map(|r| r.blob).collect()
}

async fn expressions_for_server(app: &App, sid: ServerId, me: UserId, content: String) -> CmdResult<String> {
    let local = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::expressions::outside_images(state, our_permissions(app, state, me), &content)?;
        server_images(state)
    };
    Ok(carry_expressions(app, content, &local).await)
}

async fn carry_expressions(app: &App, content: String, local: &std::collections::HashSet<String>) -> String {
    let tokens = commy_core::server::image_tokens(&content);
    if tokens.iter().all(|(_, _, image)| local.contains(&image.blob)) {
        return content;
    }
    let ours = app.net.lock().await.as_ref().map(|n| n.node_id_hex());
    let mut out = String::with_capacity(content.len());
    let mut last = 0;
    for (start, end, image) in tokens {
        out.push_str(&content[last..start]);
        let token = &content[start..end];
        let carried = if local.contains(&image.blob) || ours.as_deref() == Some(image.provider.as_str()) {
            None
        } else {
            match expression_bytes(app, &image.encode()).await {
                Ok(bytes) => store_shared_blob(app, bytes).await.ok(),
                Err(e) => {
                    tracing::debug!("kept the original source for an image we could not load: {e}");
                    None
                }
            }
        };
        match carried {
            Some(ours) => out.push_str(&token.replacen(&image.encode(), &ours, 1)),
            None => out.push_str(token),
        }
        last = end;
    }
    out.push_str(&content[last..]);
    out
}

async fn carry_profile_emojis(app: &App, text: String) -> String {
    carry_expressions(app, text, &std::collections::HashSet::new()).await
}

fn signed_fits_one_gossip_frame(signed: &Message) -> bool {
    let wire = WirePayload::Event(ServerEvent::MessageCreate { message: signed.clone() });
    commy_net::protocol::gossip_size(&wire) <= commy_net::protocol::MAX_GOSSIP_BYTES
}

fn acting(app: &App, state: &ServerState, me: UserId) -> view::act::Me {
    view::act::Me { user: me, perms: our_permissions(app, state, me), now: chrono::Utc::now() }
}

#[tauri::command]
async fn edit_message(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    message_id: String,
    content: String,
) -> CmdResult<()> {
    let content = clean_message(&content)?;
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let mid: MessageId = message_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let content = expressions_for_server(&app, sid, me.id, content).await?;
    private_groups::ready(&app, sid).await?;
    let keys = channel_lock::holder_of(&app);
    let _signing = app.signing.read().await;
    let identity = signing_key(&app)?;
    let edit = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::edit(state, &acting(&app, state, me.id), &identity, &keys, cid, mid, content)?
    };
    apply_and_broadcast(&app, &handle, sid, edit).await
}

#[tauri::command]
async fn delete_message(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    message_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let mid: MessageId = message_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let _signing = app.signing.read().await;
    let identity = signing_key(&app)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::delete(state, &acting(&app, state, me.id), &identity, cid, mid)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

const MAX_ATTACHMENT_BYTES: u64 = commy_net::node::MAX_IN_MEMORY_FILE_BYTES;
const ATTACHMENT_TOO_LARGE: &str = "files larger than 512 MB are not supported yet";
#[cfg(desktop)]
const MAX_PICKED_ATTACHMENT_BYTES: u64 = 4 * 1024 * 1024 * 1024;
#[cfg(desktop)]
const PICKED_ATTACHMENT_TOO_LARGE: &str = "files larger than 4 GB are not supported yet";
#[cfg(mobile)]
const MAX_PICKED_ATTACHMENT_BYTES: u64 = MAX_ATTACHMENT_BYTES;
#[cfg(mobile)]
const PICKED_ATTACHMENT_TOO_LARGE: &str = ATTACHMENT_TOO_LARGE;

async fn pick_attachment(handle: &tauri::AppHandle, title: &str, filter: Option<picker::Filter<'_>>) -> CmdResult<Option<picker::PickedFile>> {
    let keep_on_disk_over = commy_net::node::BIG_FILE_BYTES;
    picker::pick_attachment(handle, title, filter, keep_on_disk_over, MAX_PICKED_ATTACHMENT_BYTES, PICKED_ATTACHMENT_TOO_LARGE).await
}

async fn store_file(app: &App, contents: picker::Contents) -> CmdResult<(String, Option<String>, u64)> {
    match contents {
        picker::Contents::Bytes(bytes) => store_sent(app, bytes, None).await,
        picker::Contents::Picked { bytes, path } => store_sent(app, bytes, Some(&path)).await,
        picker::Contents::OnDisk { path, size } => {
            if size > MAX_PICKED_ATTACHMENT_BYTES {
                return Err(PICKED_ATTACHMENT_TOO_LARGE.into());
            }
            share_from_disk(app, &path).await
        }
    }
}

#[cfg(desktop)]
async fn share_from_disk(app: &App, path: &std::path::Path) -> CmdResult<(String, Option<String>, u64)> {
    let net = app.net.lock().await;
    let node = net.as_ref().ok_or("network is not ready yet")?;
    let (blob, size) = node.share_file(path).await.map_err(err_to_string)?;
    Ok((blob, Some(node.node_id_hex()), size))
}

#[cfg(mobile)]
async fn share_from_disk(_app: &App, _path: &std::path::Path) -> CmdResult<(String, Option<String>, u64)> {
    Err(ATTACHMENT_TOO_LARGE.into())
}

async fn send_attachment(
    app: &tauri::State<'_, App>,
    handle: &tauri::AppHandle,
    sid: ServerId,
    cid: ChannelId,
    filename: String,
    contents: picker::Contents,
    poster: Option<Vec<u8>>,
) -> CmdResult<MessageView> {
    let profile = current_profile(app)?;
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        require_permission(app, state, profile.id, Permissions::ATTACH_FILES, "send files or images here")?;
        view::moderate::upload_fits(state, contents.size())?;
    }
    let shared = contents.in_memory().filter(|b| commy_sync::file::fits_plain(b.len())).map(<[u8]>::to_vec);
    let (blob, provider, size_bytes) = store_file(app, contents).await?;
    offer_to_file_store(app, sid, &blob, shared.as_deref());

    let mime_type = mime_guess::from_path(&filename)
        .first_raw()
        .unwrap_or("application/octet-stream")
        .to_string();

    let mut message = Message::new(cid, profile.id, String::new());
    message.attachments.push(Attachment {
        blob,
        filename,
        size_bytes,
        mime_type,
        provider,
    });
    add_video_poster(app, &mut message.attachments, poster).await;
    private_groups::ready(app, sid).await?;
    let _signing = app.signing.read().await;
    seal_and_sign(app, sid, &mut message)?;
    commit_message(app, handle, sid, message).await
}

async fn add_video_poster(app: &App, attachments: &mut Vec<Attachment>, poster: Option<Vec<u8>>) {
    let Some(bytes) = poster.filter(|b| commy_core::video_poster::is_poster_picture(b)) else { return };
    let Some(video) = attachments.first().filter(|a| a.is_video()).cloned() else { return };
    let size_bytes = bytes.len() as u64;
    let Ok((blob, provider)) = store_blob(app, bytes.clone(), None).await else { return };
    pictures::offer(&app.http, &blob, &bytes);
    attachments.push(Attachment::video_poster(&video, blob, size_bytes, provider));
}

fn poster_bytes(poster: Option<String>) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(poster?).ok()
}

async fn store_sent(app: &App, bytes: Vec<u8>, picked_from: Option<&std::path::Path>) -> CmdResult<(String, Option<String>, u64)> {
    if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
        return Err(ATTACHMENT_TOO_LARGE.into());
    }
    let size = bytes.len() as u64;
    let (blob, provider) = store_blob(app, bytes, picked_from).await?;
    Ok((blob, provider, size))
}

async fn store_blob(app: &App, bytes: Vec<u8>, picked_from: Option<&std::path::Path>) -> CmdResult<(String, Option<String>)> {
    let (stored, provider, shelf) = {
        let net = app.net.lock().await;
        let node = net.as_ref().ok_or("network is not ready yet")?;
        let picked_from = picked_from.filter(|_| !kept_files::ROLLING);
        let kept = picked_from.is_none().then(|| bytes.clone());
        let hash = node.add_blob(bytes).await.map_err(err_to_string)?;
        (kept, (hash, Some(node.node_id_hex())), node.shelf())
    };
    if let Some(shelf) = shelf {
        sent_files::keep(&shelf, stored, picked_from).await;
    }
    Ok(provider)
}

#[tauri::command]
async fn start_voice_recording(app: tauri::State<'_, App>) -> CmdResult<()> {
    let stale = app.voice_recorder.lock_or_recover().take();
    if let Some(stale) = stale {
        stale.discard().await;
    }
    let voice = app.voice.lock_or_recover().clone();
    let recorder = voice_message::VoiceRecorder::start(&voice).map_err(|e| format!("could not start recording: {e}"))?;
    *app.voice_recorder.lock_or_recover() = Some(recorder);
    Ok(())
}

#[tauri::command]
fn your_voice_status(app: tauri::State<App>) -> your_voice::YourVoiceStatus {
    your_voice::status(&app)
}

#[tauri::command]
async fn start_voice_print(app: tauri::State<'_, App>) -> CmdResult<()> {
    let stale = app.print_recorder.lock_or_recover().take();
    if let Some(stale) = stale {
        let _ = stale.stop().await;
    }
    let voice = app.voice.lock_or_recover().clone();
    let recorder = your_voice::PrintRecorder::start(&voice).map_err(|e| format!("could not start the microphone: {e}"))?;
    *app.print_recorder.lock_or_recover() = Some(recorder);
    Ok(())
}

#[tauri::command]
fn voice_print_speech_seconds(app: tauri::State<App>) -> f32 {
    app.print_recorder.lock_or_recover().as_ref().map_or(0.0, |recorder| recorder.speech_seconds())
}

#[tauri::command]
async fn cancel_voice_print(app: tauri::State<'_, App>) -> CmdResult<()> {
    let recorder = app.print_recorder.lock_or_recover().take();
    if let Some(recorder) = recorder {
        let _ = recorder.stop().await;
    }
    Ok(())
}

#[tauri::command]
async fn finish_voice_print(app: tauri::State<'_, App>) -> CmdResult<your_voice::YourVoiceStatus> {
    let recorder = app.print_recorder.lock_or_recover().take().ok_or("your voice is not being recorded")?;
    let heard = recorder.stop().await.map_err(|e| format!("recording failed: {e}"))?;
    let print = tokio::task::spawn_blocking(move || your_voice::learn(&heard)).await.map_err(|e| e.to_string())??;
    let dir = app.data_dir().ok_or("sign in first")?.clone();
    your_voice::save(&dir, &print).map_err(|e| format!("could not keep your voice print: {e}"))?;
    app.update_voice(|voice| voice.your_voice_only = true);
    your_voice::apply(&app);
    tracing::info!("voice print learned on this device; only my voice on");
    Ok(your_voice::status(&app))
}

#[tauri::command]
fn set_your_voice_only(app: tauri::State<App>, enabled: bool) -> CmdResult<your_voice::YourVoiceStatus> {
    if enabled && !your_voice::status(&app).learned {
        return Err("learn your voice first".into());
    }
    app.update_voice(|voice| voice.your_voice_only = enabled);
    your_voice::apply(&app);
    Ok(your_voice::status(&app))
}

#[tauri::command]
fn delete_voice_print(app: tauri::State<App>) -> CmdResult<your_voice::YourVoiceStatus> {
    if let Some(dir) = app.data_dir() {
        your_voice::delete(dir).map_err(|e| format!("could not delete your voice print: {e}"))?;
    }
    app.update_voice(|voice| voice.your_voice_only = false);
    your_voice::apply(&app);
    tracing::info!("voice print deleted from this device");
    Ok(your_voice::status(&app))
}

#[tauri::command]
async fn cancel_voice_recording(app: tauri::State<'_, App>) -> CmdResult<()> {
    let recorder = app.voice_recorder.lock_or_recover().take();
    if let Some(recorder) = recorder {
        recorder.discard().await;
    }
    Ok(())
}

async fn take_recording(app: &App) -> CmdResult<voice_message::Recording> {
    let recorder = app.voice_recorder.lock_or_recover().take().ok_or("no voice message is being recorded")?;
    let clip = recorder.stop().await.map_err(|e| format!("recording failed: {e}"))?;
    if clip.duration_ms < voice_message::MIN_VOICE_MESSAGE_MS {
        return Err("that voice message is too short to send".into());
    }
    if clip.bytes.len() as u64 > voice_message::MAX_VOICE_MESSAGE_BYTES {
        return Err("that voice message is too long to send".into());
    }
    Ok(clip)
}

#[tauri::command]
async fn send_voice_message(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
) -> CmdResult<MessageView> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let clip = take_recording(&app).await?;
    let profile = current_profile(&app)?;
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        require_permission(&app, state, profile.id, Permissions::SEND_VOICE_MESSAGES, "send voice messages here")?;
    }
    let size_bytes = clip.bytes.len() as u64;
    let shared = clip.bytes.clone();
    let (blob, provider) = store_blob(&app, clip.bytes, None).await?;
    offer_to_file_store(&app, sid, &blob, Some(&shared));
    let mut message = Message::new(cid, profile.id, String::new());
    message.attachments.push(Attachment::voice_message(blob, size_bytes, provider));
    private_groups::ready(&app, sid).await?;
    let _signing = app.signing.read().await;
    seal_and_sign(&app, sid, &mut message)?;
    commit_message(&app, &handle, sid, message).await
}

#[tauri::command]
async fn send_dm_voice_message(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
) -> CmdResult<DmMessageView> {
    let (me, partner) = dm_recipient(&app, &user_id)?;
    let clip = take_recording(&app).await?;
    let size_bytes = clip.bytes.len() as u64;
    let (blob, provider) = store_blob(&app, clip.bytes, None).await?;
    let mut message = DmMessage::new(me.id, partner, String::new());
    message.attachments.push(Attachment::voice_message(blob, size_bytes, provider));
    let view = post_dm(&app, &handle, &me, partner, message).await?;
    view.ok_or_else(|| "voice message not sent".to_string())
}

#[tauri::command]
async fn get_voice_message(
    app: tauri::State<'_, App>,
    blob: String,
    provider: Option<String>,
    size_bytes: Option<u64>,
    server_id: Option<String>,
) -> CmdResult<tauri::ipc::Response> {
    let max = voice_message::MAX_VOICE_MESSAGE_BYTES;
    if size_bytes.is_some_and(|size| size > max) {
        return Err("voice message too large to play here".into());
    }
    let bytes = fetch_blob(&app, &blob, provider.as_deref(), server_id.as_deref(), max).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn attach_file(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    kind: Option<String>,
) -> CmdResult<Option<MessageView>> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;

    let (title, filter) = match kind.as_deref() {
        Some("video") => ("Post a video", Some(picker::Filter { label: "Videos", extensions: INLINE_VIDEO_EXTENSIONS })),
        _ => ("Share a file", None),
    };
    let Some(picked) = pick_attachment(&handle, title, filter).await? else {
        return Ok(None);
    };
    send_attachment(&app, &handle, sid, cid, picked.name, picked.contents, None)
        .await
        .map(Some)
}

#[derive(serde::Serialize)]
struct PickedUpload {
    token: String,
    name: String,
    size_bytes: u64,
    video: bool,
}

#[tauri::command]
async fn pick_upload(app: tauri::State<'_, App>, handle: tauri::AppHandle, kind: Option<String>) -> CmdResult<Option<PickedUpload>> {
    let (title, filter) = match kind.as_deref() {
        Some("video") => ("Post a video", Some(picker::Filter { label: "Videos", extensions: INLINE_VIDEO_EXTENSIONS })),
        _ => ("Share a file", None),
    };
    let Some(picked) = pick_attachment(&handle, title, filter).await? else {
        return Ok(None);
    };
    let video = picked.contents.in_memory().is_some_and(|b| b.len() <= MAX_INLINE_VIDEO_BYTES) && is_inline_video_name(&picked.name);
    let upload = PickedUpload { token: format!("{:016x}", rand::random::<u64>()), name: picked.name.clone(), size_bytes: picked.contents.size(), video };
    *app.picked_upload.lock_or_recover() = Some((upload.token.clone(), picked));
    Ok(Some(upload))
}

fn is_inline_video_name(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| INLINE_VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

fn take_picked_upload(app: &App, token: &str) -> CmdResult<picker::PickedFile> {
    let mut slot = app.picked_upload.lock_or_recover();
    match slot.take() {
        Some((held, picked)) if held == token => Ok(picked),
        other => {
            *slot = other;
            Err("pick the file again".into())
        }
    }
}

#[tauri::command]
fn picked_upload_bytes(app: tauri::State<'_, App>, token: String) -> CmdResult<tauri::ipc::Response> {
    let slot = app.picked_upload.lock_or_recover();
    let bytes = match slot.as_ref() {
        Some((held, picked)) if *held == token => picked.contents.in_memory().ok_or("that file is too large to read here")?.to_vec(),
        _ => return Err("pick the file again".into()),
    };
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn send_picked_upload(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    token: String,
    server_id: String,
    channel_id: String,
    poster: Option<String>,
) -> CmdResult<MessageView> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let picked = take_picked_upload(&app, &token)?;
    send_attachment(&app, &handle, sid, cid, picked.name, picked.contents, poster_bytes(poster)).await
}

#[tauri::command]
async fn send_picked_dm_upload(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    token: String,
    user_id: String,
    poster: Option<String>,
) -> CmdResult<DmMessageView> {
    dm_partner(&app, &user_id)?;
    let picked = take_picked_upload(&app, &token)?;
    send_dm_attachment(&app, &handle, &user_id, picked.name, picked.contents, poster_bytes(poster)).await
}

const INLINE_VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "webm"];
const MAX_INLINE_VIDEO_BYTES: usize = 100 * 1024 * 1024;

#[tauri::command]
async fn get_attachment_video(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    blob: String,
    provider: Option<String>,
    size_bytes: Option<u64>,
    server_id: Option<String>,
    name: Option<String>,
) -> CmdResult<tauri::ipc::Response> {
    let max = MAX_INLINE_VIDEO_BYTES as u64;
    if size_bytes.is_some_and(|size| size > max) {
        return Err("video too large to play here".into());
    }
    let named = sent_name(name.as_deref(), size_bytes);
    let bytes = fetch_attachment(&app, &handle, &blob, provider.as_deref(), server_id.as_deref(), max, named).await?;
    if bytes.len() > MAX_INLINE_VIDEO_BYTES {
        return Err("video too large to play here".into());
    }
    Ok(tauri::ipc::Response::new(bytes))
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

const MAX_PICKED_AVATAR_BYTES: u64 = 64 * 1024 * 1024;

#[tauri::command]
async fn pick_avatar_model(handle: tauri::AppHandle) -> CmdResult<tauri::ipc::Response> {
    let filter = picker::Filter { label: "VRM avatars", extensions: &["vrm"] };
    let picked = picker::pick_file(&handle, "Choose an avatar", Some(filter), MAX_PICKED_AVATAR_BYTES, "that avatar is larger than 64 MB").await?;
    Ok(tauri::ipc::Response::new(picked.map(|p| p.bytes).unwrap_or_default()))
}

const MAX_PICKED_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const IMAGE_TOO_LARGE: &str = "that image is larger than 25 MB";

#[tauri::command]
async fn pick_image(handle: tauri::AppHandle, title: Option<String>) -> CmdResult<Option<String>> {
    let filter = picker::Filter { label: "Images", extensions: &["png", "jpg", "jpeg", "gif", "webp"] };
    let title = title.as_deref().unwrap_or("Choose an image");
    let Some(picked) = picker::pick_file(&handle, title, Some(filter), MAX_PICKED_IMAGE_BYTES, IMAGE_TOO_LARGE).await? else {
        return Ok(None);
    };
    let bytes = picked.bytes;
    let mime = match std::path::Path::new(&picked.name).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    Ok(Some(data_url(mime, &bytes)))
}

#[tauri::command]
async fn attach_bytes(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    filename: String,
    data: String,
    poster: Option<String>,
) -> CmdResult<MessageView> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let filename = filename.trim().to_string();
    if filename.is_empty() || filename.len() > 255 {
        return Err("bad filename".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "bad file data".to_string())?;
    if bytes.is_empty() {
        return Err("empty file".into());
    }
    send_attachment(&app, &handle, sid, cid, filename, picker::Contents::Bytes(bytes), poster_bytes(poster)).await
}

#[tauri::command]
async fn note_user_activity(app: tauri::State<'_, App>, handle: tauri::AppHandle) -> CmdResult<()> {
    app.last_user_activity.store(
        chrono::Utc::now().timestamp(),
        std::sync::atomic::Ordering::Relaxed,
    );
    if app.auto_idle.load(std::sync::atomic::Ordering::Relaxed) {
        set_auto_presence(&app, &handle, Presence::Online, false).await;
    }
    Ok(())
}

#[tauri::command]
fn open_url(handle: tauri::AppHandle, url: String) -> CmdResult<()> {
    let target = web_url(&url).ok_or("only http and https links can be opened")?;
    browser::open(&handle, &target)
}

fn web_url(raw: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(raw.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(parsed.to_string())
}

const MAX_FILE_NAME_CHARS: usize = 120;

fn safe_file_name(name: &str) -> String {
    let last_segment = name.rsplit(['/', '\\']).find(|part| !part.trim().is_empty()).unwrap_or("");
    let mut cleaned: String = last_segment
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    cleaned = cleaned.trim().trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']).to_string();
    if cleaned.chars().count() > MAX_FILE_NAME_CHARS {
        let (stem, ext) = match cleaned.rsplit_once('.') {
            Some((stem, ext)) if ext.len() <= 10 && !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
            _ => (cleaned.clone(), String::new()),
        };
        let keep = MAX_FILE_NAME_CHARS.saturating_sub(ext.chars().count()).max(1);
        cleaned = format!("{}{ext}", stem.chars().take(keep).collect::<String>());
    }
    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if reserved {
        cleaned = format!("_{cleaned}");
    }
    if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned
    }
}

#[tauri::command]
async fn download_attachment(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    blob: String,
    filename: String,
    provider: Option<String>,
    size_bytes: Option<u64>,
    server_id: Option<String>,
) -> CmdResult<Option<String>> {
    #[cfg(desktop)]
    if size_bytes.is_some_and(commy_net::node::is_big_file) {
        return download_to_disk(&app, &handle, &blob, &filename, provider.as_deref(), server_id.as_deref()).await;
    }
    if let Some(size) = size_bytes {
        commy_net::node::check_blob_size(size, MAX_ATTACHMENT_BYTES).map_err(err_to_string)?;
    }
    let named = sent_name(Some(&filename), size_bytes);
    let bytes = fetch_attachment(&app, &handle, &blob, provider.as_deref(), server_id.as_deref(), MAX_ATTACHMENT_BYTES, named).await?;
    picker::save_file(&handle, &safe_file_name(&filename), bytes).await
}

#[derive(Clone, serde::Serialize)]
struct FileProgress<'a> {
    blob: &'a str,
    done: u64,
    total: u64,
}

#[cfg(desktop)]
async fn download_to_disk(
    app: &App,
    handle: &tauri::AppHandle,
    blob: &str,
    filename: &str,
    provider: Option<&str>,
    server: Option<&str>,
) -> CmdResult<Option<String>> {
    let Some(target) = picker::save_path(handle, &safe_file_name(filename)).await else {
        return Ok(None);
    };
    let server = server.and_then(|s| s.parse::<ServerId>().ok());
    let members = server.map(|s| member_nodes(app, s)).unwrap_or_default();
    let (fetcher, sources) = {
        let net = app.net.lock().await;
        let node = net.as_ref().ok_or("network is not ready yet")?;
        let neighbors = server.map(|s| node.neighbors(s)).unwrap_or_default();
        (node.blob_fetcher(), blob_sources(provider.unwrap_or_default(), neighbors))
    };
    let report = |done, total| {
        let _ = handle.emit("file-progress", FileProgress { blob, done, total });
    };
    fetcher
        .download_among(blob, sources.iter().map(String::as_str), &members, MAX_PICKED_ATTACHMENT_BYTES, &target, commy_net::node::ShareOn::OpenedAt(kept_files::now_secs()), report)
        .await
        .map_err(err_to_string)?;
    Ok(Some(target.display().to_string()))
}

#[tauri::command]
async fn set_voice_channel(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: Option<ChannelId> = channel_id.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let profile = current_profile(&app)?;
    let voice = app.voice.lock_or_recover().clone();

    match cid {
        Some(channel) => {
            {
                let servers = app.servers.lock_or_recover();
                let state = servers.get(&sid).ok_or("unknown server")?;
                view::act::join_voice(state, our_permissions(&app, state, profile.id), profile.id, channel)?;
            }
            let joining_this_server = app.voice_session.lock_or_recover().as_ref().is_none_or(|s| s.server != sid);
            if joining_this_server {
                let switch = app.net.lock().await.as_ref().map(|net| net.relay_switch());
                let wanted = community_sync::room_relay_of(sid);
                if let Some(text) = wanted.and_then(|wanted| wanted.refusal_before_joining(|url| switch.as_ref().is_some_and(|s| s.failed_recently(url)))) {
                    return Err(text.to_string());
                }
                if let Some(wait) = voice_gate::check(&app, sid).await {
                    return Err(wait.refusal());
                }
            }
            calls::end(&app, &handle, true, "hung_up").await;
            let previous = app.voice_session.lock_or_recover().as_ref().map(|s| s.server).filter(|s| *s != sid);
            if let Some(previous) = previous {
                leave_voice(&app, &handle, previous, &profile, &voice).await;
            }
            start_voice_session(&app, &handle, sid, channel, &voice, profile.id);
            apply_personal_volumes(&app);
            refresh_forced_voice(&app, &handle);
            refresh_priority_speakers(&app);
            devices::announce(&app, sid).await;
            follow_room_relay(&handle);
            dial_voice_members(&app, &handle, sid, channel, &profile);
            set_own_voice_state(&app, &handle, sid, &profile, &voice, Some(channel)).await?;
            tauri::async_runtime::spawn(say_seat_again(handle.clone(), sid, channel));
            devices::claim_profile_node(&app, sid).await;
            overlay::refresh(&handle);
            Ok(())
        }
        None => {
            leave_voice(&app, &handle, sid, &profile, &voice).await;
            overlay::refresh(&handle);
            Ok(())
        }
    }
}

async fn leave_voice(
    app: &App,
    handle: &tauri::AppHandle,
    sid: ServerId,
    profile: &UserProfile,
    voice: &VoiceSettings,
) {
    stop_voice_here(app, sid, profile).await;
    follow_room_relay(handle);
    if let Err(e) = set_own_voice_state(app, handle, sid, profile, voice, None).await {
        tracing::warn!("leaving voice: {e}");
    }
    devices::announce(app, sid).await;
}

pub(crate) async fn leave_calls_for_account_close(app: &App, handle: &tauri::AppHandle) {
    if app.dm_call.lock_or_recover().is_some() {
        calls::end(app, handle, true, "hung_up").await;
    }
    let sid = app.voice_session.lock_or_recover().as_ref().map(|s| s.server);
    if let (Some(sid), Ok(profile)) = (sid, current_profile(app)) {
        let voice = app.voice.lock_or_recover().clone();
        leave_voice(app, handle, sid, &profile, &voice).await;
    }
    app.watches.lock_or_recover().clear();
    ink_window::hide(handle);
    overlay::refresh(handle);
}

pub(crate) fn forget_account_statics() {
    *SENT_ROSTERS.lock_or_recover() = None;
    away_homes::forget();
    calls::forget();
    cloud_files::forget();
    pictures::forget();
    invite_link::forget_created();
    notify_anyway::forget();
    official_check::forget();
    server_wake::forget();
    entry_list::forget();
    read_state::forget();
    account_log::forget();
    community_sync::forget();
    private_dms::forget();
    private_groups::forget();
}

async fn stop_voice_here(app: &App, sid: ServerId, profile: &UserProfile) {
    let testing = pause_mic_test(app);
    *app.voice_session.lock_or_recover() = None;
    if app.afk_parked.swap(false, std::sync::atomic::Ordering::Relaxed) {
        apply_voice_gates(app);
    }
    voice_filter::apply(app);
    resume_mic_test(app, testing);
    *app.camera.lock_or_recover() = None;
    app.camera_watches.lock_or_recover().clear();
    app.own_preview.lock_or_recover().take();
    let share = app.screen_share.lock_or_recover().take();
    if let Some(share) = share {
        broadcast_event(
            app,
            sid,
            ServerEvent::ScreenShare {
                user: profile.id,
                channel: share.channel,
                active: false,
            },
        )
        .await;
    }
}

async fn set_own_voice_state(
    app: &App,
    handle: &tauri::AppHandle,
    sid: ServerId,
    profile: &UserProfile,
    voice: &VoiceSettings,
    channel: Option<ChannelId>,
) -> CmdResult<()> {
    let event = ServerEvent::VoiceState {
        user: profile.id,
        channel,
        muted: voice.muted,
        deafened: voice.deafened,
        since: channel.map(|_| chrono::Utc::now().timestamp()),
    };
    {
        let mut servers = app.servers.lock_or_recover();
        let state = servers.get_mut(&sid).ok_or("unknown server")?;
        state.apply(event.clone()).map_err(err_to_string)?;
    }
    broadcast_event(app, sid, event).await;
    let _ = handle.emit("server-event", &sid.to_string());
    Ok(())
}

fn active_voice_channel(app: &App) -> Option<ChannelId> {
    app.voice_session.lock_or_recover().as_ref().map(|s| s.channel)
}

fn start_voice_session(
    app: &tauri::State<'_, App>,
    handle: &tauri::AppHandle,
    sid: ServerId,
    channel: ChannelId,
    voice: &VoiceSettings,
    me: UserId,
) {
    let testing = pause_mic_test(app);
    announce_voice_filter(app, handle, Some(sid), true);
    let emitter = handle.clone();
    let on_speaking: media_engine::SpeakingSink = std::sync::Arc::new(move |user: UserId, speaking: bool| {
        let _ = emitter.emit(
            "voice-speaking",
            serde_json::json!({ "user": user.to_string(), "speaking": speaking }),
        );
    });
    sound_route::prepare(handle, voice);
    let (mic_tx, mic_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut session = VoiceSession::start(
        sid,
        channel,
        StreamGuards { mic: None, speaker: None },
        mic_rx,
        mic_tx,
        voice.deafened,
        me,
        on_speaking,
    );
    let now_ms = chrono::Utc::now().timestamp_millis();
    let joined_ms = app.servers.lock_or_recover().get(&sid).map_or(now_ms, |s| s.voice_join_stamp(me, now_ms));
    session.mixer.lock_or_recover().set_master(voice.output_volume);
    session.joined_ms = joined_ms;
    let emitter = handle.clone();
    session.on_pet_line = std::sync::Arc::new(move |line| {
        let _ = emitter.emit("pet-line", line);
    });
    *app.voice_session.lock_or_recover() = Some(session);
    resume_mic_test(app, testing);
    tend_voice_devices(app);
}

fn tend_voice_devices(app: &App) {
    let need = view::calls::DeviceNeed::in_call(
        app.processor.lock_or_recover().muted(),
        app.afk_parked.load(std::sync::atomic::Ordering::Relaxed),
        app.mic_test.lock_or_recover().is_some(),
    );
    let (input, output) = {
        let voice = app.voice.lock_or_recover();
        (voice.input_device.clone(), voice.output_device.clone())
    };
    if let Some(session) = app.voice_session.lock_or_recover().as_mut() {
        session.hold_devices(need, app.processor.clone(), input, output);
    }
}

fn open_mic_test(app: &App) -> anyhow::Result<MicTest> {
    if let Some(session) = app.voice_session.lock_or_recover().as_ref() {
        return Ok(MicTest::within_call(session));
    }
    let voice = app.voice.lock_or_recover().clone();
    MicTest::start(app.processor.clone(), voice.input_device, voice.output_device)
}

fn pause_mic_test(app: &App) -> bool {
    app.mic_test.lock_or_recover().take().is_some()
}

fn resume_mic_test(app: &App, was_running: bool) {
    if !was_running {
        return;
    }
    match open_mic_test(app) {
        Ok(test) => *app.mic_test.lock_or_recover() = Some(test),
        Err(e) => tracing::warn!("mic test stopped: {e}"),
    }
    tend_voice_devices(app);
}

fn afk_env_override() -> Option<i64> {
    std::env::var("COMMY_AFK_SECS").ok().and_then(|v| v.parse().ok())
}

fn afk_timeout_secs(app: &App, env_override: Option<i64>) -> i64 {
    env_override.unwrap_or_else(|| app.voice.lock_or_recover().afk_timeout_minutes as i64 * 60)
}

fn parked_in_afk(app: &App) -> bool {
    let Some((server, channel)) = app.voice_session.lock_or_recover().as_ref().map(|s| (s.server, s.channel)) else {
        return false;
    };
    app.servers.lock_or_recover().get(&server).is_some_and(|state| view::afk::parked_in_afk(state, channel))
}

fn idle_secs(app: &App) -> i64 {
    let parked = parked_in_afk(app);
    let last_voice = app
        .voice_session
        .lock_or_recover()
        .as_ref()
        .filter(|_| !parked)
        .map(|s| s.last_activity.load(std::sync::atomic::Ordering::Relaxed));
    let last_ui = app.last_user_activity.load(std::sync::atomic::Ordering::Relaxed);
    let sharing = app.screen_share.lock_or_recover().is_some() || watching_on_a_screen(app);
    view::afk::idle_secs(chrono::Utc::now().timestamp(), last_ui, last_voice, sharing)
}

fn watching_on_a_screen(app: &App) -> bool {
    let Some(server) = app.voice_session.lock_or_recover().as_ref().map(|s| s.server) else {
        return false;
    };
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else {
        return false;
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    app.servers.lock_or_recover().get(&server).is_some_and(|state| state.screen_device(me, now_ms).is_some())
}

async fn run_seat_beats(handle: tauri::AppHandle) {
    let env_override = afk_env_override();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(commy_sync::wake::SEAT_BEAT_SECS)).await;
        let app = handle.state::<App>();
        if afk::beats_seat(idle_secs(&app), afk_timeout_secs(&app, env_override), parked_in_afk(&app)) {
            push_wake::beat_seat(&app).await;
        }
    }
}

async fn run_afk_watchdog(handle: tauri::AppHandle) {
    let env_override = afk_env_override();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let app = handle.state::<App>();
        let timeout_secs = afk_timeout_secs(&app, env_override);
        let voice = app.voice_session.lock_or_recover().as_ref().map(|s| (s.server, s.channel));
        let idle_for = idle_secs(&app);
        let Some(presence) = app.profile.lock_or_recover().as_ref().map(|p| p.presence) else {
            continue;
        };
        let auto_idle = app.auto_idle.load(std::sync::atomic::Ordering::Relaxed);
        match afk::decide(idle_for, timeout_secs, presence, auto_idle) {
            afk::AfkAction::GoIdle => {
                tracing::info!("idle for {idle_for}s, marking AFK");
                set_auto_presence(&app, &handle, Presence::Idle, true).await;
            }
            afk::AfkAction::Restore => {
                set_auto_presence(&app, &handle, Presence::Online, false).await;
            }
            afk::AfkAction::None => {}
        }

        let Some((sid, current)) = voice else { continue };
        let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
        let ours = app.node_hex.lock_or_recover().clone().unwrap_or_default();
        let step = {
            let servers = app.servers.lock_or_recover();
            match (servers.get(&sid), me) {
                (Some(state), Some(me)) => {
                    let voice_timeout = if env_override.is_some() {
                        timeout_secs
                    } else {
                        view::afk::voice_timeout_secs(timeout_secs, state.server.afk_timeout_minutes)
                    };
                    let perms = our_permissions(&app, state, me);
                    view::afk::idle_voice_step(state, perms, me, &ours, current, idle_for, voice_timeout)
                }
                _ => view::afk::IdleVoice::Stay,
            }
        };
        match step {
            view::afk::IdleVoice::Stay => {}
            view::afk::IdleVoice::Leave => {
                tracing::info!("idle for {idle_for}s past the server limit, leaving voice");
                if set_voice_channel(handle.state::<App>(), handle.clone(), sid.to_string(), None).await.is_ok() {
                    let _ = handle.emit("afk-disconnected", ());
                }
            }
            view::afk::IdleVoice::MoveTo(afk) => {
                tracing::info!("idle for {idle_for}s, moving to AFK channel");
                match set_voice_channel(handle.state::<App>(), handle.clone(), sid.to_string(), Some(afk.to_string())).await {
                    Ok(()) => {
                        let _ = handle.emit("afk-moved", afk_moved_payload(&app, sid, afk));
                    }
                    Err(e) => tracing::warn!("could not move to the AFK channel: {e}"),
                }
            }
        }
    }
}

fn afk_moved_payload(app: &App, sid: ServerId, afk: ChannelId) -> serde_json::Value {
    let name = app
        .servers
        .lock_or_recover()
        .get(&sid)
        .and_then(|state| state.server.channel(afk))
        .map(|channel| channel.name.clone());
    serde_json::json!({ "server": sid.to_string(), "channel": afk.to_string(), "name": name })
}

fn dial_voice_members(
    app: &tauri::State<'_, App>,
    handle: &tauri::AppHandle,
    sid: ServerId,
    channel: ChannelId,
    me: &UserProfile,
) {
    let Some(our_hex) = me.node.clone() else {
        tracing::warn!("no node identity yet; voice runs local only");
        return;
    };
    let targets: Vec<(UserId, String)> = {
        let servers = app.servers.lock_or_recover();
        let Some(state) = servers.get(&sid) else { return };
        state
            .voice_states
            .iter()
            .filter(|(user, ch)| **ch == channel && **user != me.id)
            .filter_map(|(user, _)| state.voice_node(*user).map(|hex| (*user, hex)))
            .collect()
    };
    for (user, their_hex) in targets {
        if claim_voice_dial_to(app, channel, user, &our_hex, &their_hex) {
            dial_voice_peer(handle, sid, user, their_hex, channel, me.id);
        }
    }
}

fn claim_voice_dial_to(app: &App, channel: ChannelId, user: UserId, our_hex: &str, their_hex: &str) -> bool {
    let now_ms = chrono::Utc::now().timestamp_millis();
    app.voice_session
        .lock_or_recover()
        .as_mut()
        .is_some_and(|session| session.channel == channel && session.claim_dial_to(user, our_hex, their_hex, now_ms))
}

fn drop_links_outside(app: &App, sid: ServerId, channel: ChannelId) {
    let seated: std::collections::HashSet<UserId> = match app.servers.lock_or_recover().get(&sid) {
        Some(state) => state.voice_states.iter().filter(|(_, ch)| **ch == channel).map(|(user, _)| *user).collect(),
        None => return,
    };
    let mut session = app.voice_session.lock_or_recover();
    let Some(session) = session.as_mut().filter(|s| s.server == sid && s.channel == channel) else { return };
    session.keep_unanswered(|user| seated.contains(user));
    for user in session.linked_users().into_iter().filter(|user| !seated.contains(user)) {
        session.detach_peer(user);
    }
}

fn claim_voice_dial(app: &App, channel: ChannelId, user: UserId) -> bool {
    app.voice_session
        .lock_or_recover()
        .as_mut()
        .is_some_and(|session| session.channel == channel && session.claim_dial(user))
}

const VOICE_REDIAL_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

fn follow_room_relay(handle: &tauri::AppHandle) {
    let handle = handle.clone();
    account_session::spawn(async move {
        let app = handle.state::<App>();
        let switch = match app.net.lock().await.as_ref() {
            Some(net) => net.relay_switch(),
            None => return,
        };
        let server = app.voice_session.lock_or_recover().as_ref().map(|s| s.server);
        let Some(wanted) = server.map_or(Some(RoomRelay::Ours), community_sync::room_relay_of) else { return };
        let refusal = match wanted {
            RoomRelay::Ours => {
                if let Err(e) = switch.use_room(None).await {
                    tracing::warn!("moving back to our relay: {e:#}");
                }
                None
            }
            RoomRelay::Theirs { url, public_fallback } => match switch.use_room(Some(&url)).await {
                Ok(_) => None,
                Err(e) if public_fallback => {
                    tracing::warn!("the server's relay is out of reach, using the public relays it allows: {e:#}");
                    switch.use_public().await.err().map(|e| {
                        tracing::warn!("leaving voice, the public relays are out of reach too: {e:#}");
                        view::sync_host::ROOM_RELAY_DOWN
                    })
                }
                Err(e) => {
                    tracing::warn!("leaving voice, the server's relay is out of reach: {e:#}");
                    Some(view::sync_host::ROOM_RELAY_DOWN)
                }
            },
            RoomRelay::Public => switch.use_public().await.err().map(|e| {
                tracing::warn!("leaving voice, the public relays are out of reach: {e:#}");
                view::sync_host::ROOM_RELAY_DOWN
            }),
            RoomRelay::Unavailable(text) => Some(text),
        };
        if let (Some(sid), Some(text)) = (server, refusal) {
            leave_voice_without_a_relay(&handle, sid, text).await;
        }
    });
}

async fn leave_voice_without_a_relay(handle: &tauri::AppHandle, sid: ServerId, text: &str) {
    let still_here = handle.state::<App>().voice_session.lock_or_recover().as_ref().is_some_and(|s| s.server == sid);
    if !still_here {
        return;
    }
    if set_voice_channel(handle.state::<App>(), handle.clone(), sid.to_string(), None).await.is_ok() {
        let _ = handle.emit("voice-relay-down", serde_json::json!({ "server": sid.to_string(), "text": text }));
    }
}

async fn run_voice_redialer(handle: tauri::AppHandle) {
    loop {
        tokio::time::sleep(VOICE_REDIAL_EVERY).await;
        let app = handle.state::<App>();
        if app.voice_session.lock_or_recover().is_some() {
            follow_room_relay(&handle);
        }
        let call = app.voice_session.lock_or_recover().as_ref().map(|s| (s.server, s.channel));
        let Some((sid, channel)) = call else { continue };
        let Some(me) = app.profile.lock_or_recover().clone() else { continue };
        if sid == commy_core::ids::CALL_SERVER {
            calls::dial_partner(&app, &handle, &me);
        } else {
            drop_links_outside(&app, sid, channel);
            dial_voice_members(&app, &handle, sid, channel, &me);
        }
    }
}

fn dial_voice_peer(
    handle: &tauri::AppHandle,
    server: ServerId,
    user: UserId,
    their_hex: String,
    channel: ChannelId,
    our_user: UserId,
) {
    let handle = handle.clone();
    account_session::spawn(async move {
        let app = handle.state::<App>();
        let hello = MediaHello::Voice {
            user: our_user,
            channel,
        };
        let dialed = dial_media(&app, &their_hex, hello).await;
        let caller = caller_of(&app, server, user);
        let mut session = app.voice_session.lock_or_recover();
        let Some(session) = session.as_mut().filter(|s| s.channel == channel) else { return };
        match dialed {
            Ok(media) => session.attach_peer(user, media, caller),
            Err(e) => {
                tracing::warn!("voice dial failed, retrying shortly: {e}");
                session.dial_failed(user);
            }
        }
    });
}

fn caller_of(app: &App, server: ServerId, user: UserId) -> view::pet::Caller {
    app.servers.lock_or_recover().get(&server).map(|state| view::pet::Caller::of(state, user)).unwrap_or_default()
}

fn servers_using_image(app: &App, image: &str) -> Vec<ServerId> {
    let servers = app.servers.lock_or_recover();
    servers
        .values()
        .filter(|state| {
            let server = &state.server;
            server.emojis.iter().any(|e| e.blob == image)
                || server.stickers.iter().any(|s| s.blob == image)
                || server.soundboard.iter().any(|s| s.blob == image)
                || server.icon.as_deref() == Some(image)
                || server.banner.as_deref() == Some(image)
                || state.invite_background() == Some(image)
        })
        .map(|state| state.server.id)
        .collect()
}

async fn fetch_shared_image(app: &App, image: &commy_core::server::ImageRef, max: u64) -> CmdResult<Vec<u8>> {
    if let Some(bytes) = pictures::fetch(&app.http, &image.blob, max).await {
        return Ok(bytes);
    }
    let (fetcher, sources) = {
        let net = app.net.lock().await;
        let node = net.as_ref().ok_or("network is not ready yet")?;
        let neighbors = servers_using_image(app, &image.encode()).into_iter().flat_map(|s| node.neighbors(s)).collect();
        (node.blob_fetcher(), blob_sources(&image.provider, neighbors))
    };
    let mut failure = String::from("nobody who has it is online");
    for source in sources {
        match fetcher.fetch(&image.blob, Some(&source), max).await {
            Ok(bytes) => {
                pictures::offer(&app.http, &image.blob, &bytes);
                return Ok(bytes);
            }
            Err(e) => failure = err_to_string(e),
        }
    }
    Err(failure)
}

fn cache_shared_image(app: &App, blob: &str, bytes: &[u8]) {
    if let Some(path) = server_image_path(app, blob) {
        let _ = write_blob_cache(&path, bytes);
    }
}

async fn expression_bytes(app: &App, blob: &str) -> CmdResult<Vec<u8>> {
    let image = commy_core::server::ImageRef::parse(blob).ok_or("bad reference")?;
    if let Some(bytes) = server_image_path(app, &image.blob).and_then(|p| commy_core::at_rest::read(&p).ok()) {
        return Ok(bytes);
    }
    let bytes = fetch_shared_image(app, &image, expressions::MAX_SOUND_BYTES as u64).await?;
    if expressions::expression_mime(&bytes).is_none() {
        return Err("not a valid emoji or sound".into());
    }
    cache_shared_image(app, &image.blob, &bytes);
    Ok(bytes)
}

fn prefetch_emoji<A: catchup::AppAccess + Clone>(access: &A, event: &ServerEvent) {
    let blob = match event {
        ServerEvent::EmojiAdd { emoji, .. } => emoji.blob.clone(),
        ServerEvent::StickerAdd { sticker, .. } => sticker.blob.clone(),
        _ => return,
    };
    let access = access.clone();
    doorbell::spawn(async move {
        if let Err(e) = expression_bytes(access.app(), &blob).await {
            tracing::debug!("emoji image not fetched yet: {e}");
        }
    });
}

fn neighbor_announcements(app: &App, sid: ServerId, me: UserId) -> Vec<WirePayload> {
    let relayed: Vec<SignedEvent> = {
        let servers = app.servers.lock_or_recover();
        servers.get(&sid).map(|s| s.signed_actions().into_iter().cloned().collect()).unwrap_or_default()
    };
    let held: std::collections::HashSet<String> = relayed.iter().filter_map(|s| commy_core::action::subject(&s.event)).collect();
    let ours = structure_announcements(app, sid, me)
        .into_iter()
        .filter(|event| commy_core::action::subject(event).is_none_or(|subject| !held.contains(&subject)))
        .map(|event| app.wire_for(sid, event));
    relayed.into_iter().map(WirePayload::Signed).chain(ours).collect()
}

fn file_store_of(app: &App, server: Option<ServerId>) -> Option<String> {
    let server = server?;
    app.servers.lock_or_recover().get(&server).and_then(|state| state.server.file_store.clone())
}

fn offer_to_file_store(app: &App, server: ServerId, blob: &str, bytes: Option<&[u8]>) {
    let Some(bytes) = bytes.filter(|b| cloud_files::worth_offering(blob, b)) else { return };
    cloud_files::offer(&app.http, file_store_of(app, Some(server)), app.identity(), blob, bytes.to_vec());
}

async fn fetch_blob(app: &App, blob: &str, provider: Option<&str>, server: Option<&str>, max: u64) -> CmdResult<Vec<u8>> {
    let store = file_store_of(app, server.and_then(|s| s.parse::<ServerId>().ok()));
    let identity = app.identity();
    let kept = cloud_files::fetch(&app.http, store.as_deref(), identity.as_ref(), blob, max).await;
    if let cloud_files::Fetched::Found(bytes) = kept {
        let shelf = app.net.lock().await.as_ref().and_then(|node| node.shelf());
        kept_files::keep_opened(shelf, blob, &bytes);
        return Ok(bytes);
    }
    let bytes = fetch_blob_from_members(app, blob, provider, server, max).await?;
    if matches!(kept, cloud_files::Fetched::NotKept) {
        cloud_files::offer(&app.http, store, identity, blob, bytes.clone());
    }
    Ok(bytes)
}

async fn fetch_blob_from_members(app: &App, blob: &str, provider: Option<&str>, server: Option<&str>, max: u64) -> CmdResult<Vec<u8>> {
    let server = server.and_then(|s| s.parse::<ServerId>().ok());
    let members = server.map(|s| member_nodes(app, s)).unwrap_or_default();
    let (fetcher, sources, shelf) = {
        let net = app.net.lock().await;
        let node = net.as_ref().ok_or("network is not ready yet")?;
        let neighbors = server.map(|s| node.neighbors(s)).unwrap_or_default();
        (node.blob_fetcher(), blob_sources(provider.unwrap_or_default(), neighbors), node.shelf())
    };
    let bytes = fetcher.fetch_among(blob, sources.iter().map(String::as_str), &members, max).await.map_err(err_to_string)?;
    kept_files::keep_opened(shelf, blob, &bytes);
    Ok(bytes)
}

struct SentName<'a> {
    name: &'a str,
    size: u64,
}

fn sent_name(name: Option<&str>, size: Option<u64>) -> Option<SentName<'_>> {
    Some(SentName { name: name.filter(|n| !n.trim().is_empty())?, size: size.filter(|s| *s > 0)? })
}

async fn fetch_attachment(
    app: &App,
    handle: &tauri::AppHandle,
    blob: &str,
    provider: Option<&str>,
    server: Option<&str>,
    max: u64,
    named: Option<SentName<'_>>,
) -> CmdResult<Vec<u8>> {
    let error = match fetch_blob(app, blob, provider, server, max).await {
        Ok(bytes) => return Ok(bytes),
        Err(e) => e,
    };
    if !error.contains(commy_net::node::BLOB_UNAVAILABLE) {
        return Err(error);
    }
    let Some(shelf) = shelf_if_sent_here(app, provider).await else { return Err(error) };
    let found = match named {
        Some(sent) => {
            let places = sent_files::places_to_look(&sent_files::usual_folders(handle), &safe_file_name(sent.name));
            sent_files::find_again(&shelf, blob, sent.size, places).await
        }
        None => false,
    };
    if !found {
        return Err(sent_files::SENT_FILE_GONE.into());
    }
    fetch_blob(app, blob, provider, server, max).await
}

async fn shelf_if_sent_here(app: &App, provider: Option<&str>) -> Option<commy_net::shelf::Shelf> {
    let net = app.net.lock().await;
    let node = net.as_ref()?;
    if provider != Some(node.node_id_hex().as_str()) {
        return None;
    }
    node.shelf()
}

#[tauri::command]
async fn find_sent_file(app: tauri::State<'_, App>, handle: tauri::AppHandle, blob: String, size_bytes: Option<u64>) -> CmdResult<bool> {
    let shelf = {
        let net = app.net.lock().await;
        net.as_ref().ok_or("network is not ready yet")?.shelf()
    };
    let shelf = shelf.ok_or("only the desktop app keeps the files you send")?;
    let Some(path) = picker::pick_path(&handle, "Find the file you sent").await else {
        return Ok(false);
    };
    let size = tokio::fs::metadata(&path).await.map_err(err_to_string)?.len();
    if size_bytes.is_some_and(|sent| sent != size) {
        return Err(sent_files::NOT_THE_SENT_FILE.into());
    }
    match sent_files::keep_again(&shelf, &path, &blob).await.map_err(err_to_string)? {
        true => Ok(true),
        false => Err(sent_files::NOT_THE_SENT_FILE.into()),
    }
}

pub(crate) fn member_nodes(app: &App, server: ServerId) -> Vec<String> {
    app.servers.lock_or_recover().get(&server).map(ServerState::member_nodes).unwrap_or_default()
}

pub const SHARED_FILES_DIR: &str = "shared-files";

async fn open_shelf(app: &App, node: &commy_net::CommyNode) {
    let Some(dir) = app.data_dir().map(|d| d.join(SHARED_FILES_DIR)) else { return };
    match commy_net::shelf::Shelf::open(&dir).await {
        Ok(shelf) => {
            account_session::spawn(sent_files::sweep(shelf.clone()));
            if kept_files::ROLLING {
                account_session::spawn(kept_files::roll(shelf.clone()));
            }
            node.set_shelf(shelf);
        }
        Err(e) => tracing::warn!("big files cannot be shared from this device: {e:#}"),
    }
}

fn blob_gate(handle: &tauri::AppHandle) -> commy_net::node::BlobGate {
    let handle = handle.clone();
    std::sync::Arc::new(move |peer, blob| {
        let app = handle.state::<App>();
        let node = data_encoding::HEXLOWER.encode(&peer);
        let servers = app.servers.lock_or_recover();
        ServerState::drive_blob_allowed(servers.values(), blob, &node)
    })
}

fn gossip_keys(handle: &tauri::AppHandle) -> commy_net::gossip_seal::GossipKeys {
    let handle = handle.clone();
    std::sync::Arc::new(move |server| {
        let app = handle.state::<App>();
        let given = community_sync::given_key(&app, server);
        let holder = channel_lock::holder_of(&app);
        let servers = app.servers.lock_or_recover();
        match servers.get(&server) {
            Some(state) => {
                let keys = commy_net::gossip_seal::server_keys_with_days(state, &holder.community_ring(state, given.clone())?, &holder.day_ring(state));
                Some(commy_net::gossip_seal::with_given(keys, given))
            }
            None => given.map(|key| commy_net::gossip_seal::ServerKeys { sealing: None, held: vec![key], ..Default::default() }),
        }
    })
}

fn media_gate(handle: &tauri::AppHandle) -> commy_net::node::MediaGate {
    let handle = handle.clone();
    std::sync::Arc::new(move |peer, hello| {
        let app = handle.state::<App>();
        let node_hex = data_encoding::HEXLOWER.encode(&peer);
        let watching = matches!(*hello, MediaHello::CameraSubscribe { .. } | MediaHello::ScreenSubscribe { .. });
        let (user, channel, voice, server) = match *hello {
            MediaHello::Voice { user, channel } => {
                let session = app.voice_session.lock_or_recover();
                (user, channel, true, session.as_ref().filter(|s| s.channel == channel).map(|s| s.server))
            }
            MediaHello::ScreenSubscribe { user, channel, .. } => {
                let share = app.screen_share.lock_or_recover();
                (user, channel, false, share.as_ref().filter(|s| s.channel == channel).map(|s| s.server))
            }
            MediaHello::CameraSubscribe { user, channel } => {
                let camera = app.camera.lock_or_recover();
                (user, channel, false, camera.as_ref().filter(|c| c.channel == channel).map(|c| c.server))
            }
        };
        let Some(server) = server else { return false };
        if server == commy_core::ids::CALL_SERVER {
            return (voice || watching) && calls::peer_ok(&app, user, &node_hex, channel);
        }
        let servers = app.servers.lock_or_recover();
        servers.get(&server).is_some_and(|state| state.media_peer_ok(user, &node_hex, channel, voice))
    })
}

async fn dial_media(app: &App, their_hex: &str, hello: MediaHello) -> CmdResult<MediaChannel> {
    let dialer = {
        let net = app.net.lock().await;
        net.as_ref().ok_or("network is not ready yet")?.media_dialer()
    };
    dialer.connect(their_hex, hello).await.map_err(err_to_string)
}

#[derive(serde::Serialize)]
struct ShareSourceView {
    kind: String,
    id: u32,
    name: String,
    is_primary: bool,
    game: Option<String>,
}

#[tauri::command]
async fn list_share_sources(app: tauri::State<'_, App>) -> CmdResult<Vec<ShareSourceView>> {
    let sources = tokio::task::spawn_blocking(commy_media::screen::list_sources)
        .await
        .map_err(err_to_string)?
        .map_err(err_to_string)?;
    let game = app.last_game.lock_or_recover().clone();
    let game_pid = game.as_ref().map(|(pid, _)| *pid);
    let mut views: Vec<ShareSourceView> = sources
        .into_iter()
        .filter(|s| !s.minimized || (s.pid.is_some() && s.pid == game_pid))
        .map(|s| ShareSourceView {
            kind: match s.kind {
                SourceKind::Monitor => "monitor".to_string(),
                SourceKind::Window => "window".to_string(),
            },
            id: s.id,
            game: game.as_ref().filter(|(pid, _)| s.pid == Some(*pid)).map(|(_, name)| name.clone()),
            name: s.name,
            is_primary: s.is_primary,
        })
        .collect();
    views.sort_by_key(|v| v.game.is_none());
    Ok(views)
}

fn parse_source(kind: Option<&str>, id: Option<u32>) -> Option<(SourceKind, u32)> {
    match (kind, id) {
        (Some("monitor"), Some(id)) => Some((SourceKind::Monitor, id)),
        (Some("window"), Some(id)) => Some((SourceKind::Window, id)),
        _ => None,
    }
}

#[tauri::command]
async fn share_source_preview(source_kind: String, source_id: u32) -> CmdResult<String> {
    let (kind, id) =
        parse_source(Some(source_kind.as_str()), Some(source_id)).ok_or("unknown source kind")?;
    let frame = tokio::task::spawn_blocking(move || {
        commy_media::screen::capture_source(kind, id, 360, 55)
    })
    .await
    .map_err(err_to_string)?
    .map_err(err_to_string)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&frame.jpeg))
}

#[derive(serde::Serialize)]
struct OwnShareView {
    width: u32,
    height: u32,
    jpeg: Option<String>,
    viewers: usize,
    frames: u64,
    lane_frames: Vec<u64>,
    capture_width: u32,
    capture_height: u32,
    audio: bool,
    ink: bool,
    drawers: Vec<StreamDrawerView>,
}

#[derive(serde::Serialize)]
struct StreamDrawerView {
    id: String,
    name: String,
}

#[tauri::command]
fn own_share_frame(app: tauri::State<App>) -> CmdResult<OwnShareView> {
    let share = app.screen_share.lock_or_recover();
    let session = share.as_ref().ok_or("not sharing")?;
    let frame = session.latest_frame();
    let (capture_width, capture_height) = session.capture_size();
    Ok(OwnShareView {
        width: frame.as_ref().map_or(0, |f| f.width),
        height: frame.as_ref().map_or(0, |f| f.height),
        jpeg: frame.map(|f| base64::engine::general_purpose::STANDARD.encode(&f.jpeg)),
        viewers: session.viewer_count(),
        frames: session.frames_encoded(),
        lane_frames: session.lane_frames(),
        capture_width,
        capture_height,
        audio: session.shares_audio(),
        ink: session.ink.allowed(),
        drawers: session
            .ink
            .drawers()
            .into_iter()
            .map(|id| StreamDrawerView { id: id.to_string(), name: known_name(&app, id) })
            .collect(),
    })
}

#[tauri::command]
async fn start_screen_share(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    source_kind: Option<String>,
    source_id: Option<u32>,
    quality: Option<String>,
    audio: Option<bool>,
    ink: Option<bool>,
    ink_on_screen: Option<bool>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let profile = current_profile(&app)?;
    let channel = active_voice_channel(&app).ok_or("join a voice channel first")?;
    let ink = ink.unwrap_or(false);

    let source = parse_source(source_kind.as_deref(), source_id);
    let quality = StreamQuality::from_name(quality.as_deref().unwrap_or(""));
    let share_audio = audio.unwrap_or(true) && commy_media::system_audio_supported();
    #[cfg(target_os = "android")]
    let session = {
        let _ = (source, share_audio);
        let fps = quality.fps().min(screen_service::MAX_FPS);
        let width = quality.max_width().min(screen_service::MAX_WIDTH);
        tokio::task::spawn_blocking(move || screen_service::ask(width, fps)).await.map_err(err_to_string)??;
        ScreenShareSession::start_with(sid, channel, media_engine::ShareShape::jpeg_only(fps, width), screen_service::opener(), None, None)
    };
    #[cfg(not(target_os = "android"))]
    let session = ScreenShareSession::start(sid, channel, media_engine::ShareShape::of(quality), source, share_audio);
    let session = session.with_ink(profile.id, ink);
    session.ink.set_local(ink_sink(&handle, profile.id, true));
    let blocked: Vec<UserId> = app.safety.lock_or_recover().blocked.iter().copied().collect();
    for user in blocked {
        session.ink.block(user);
    }
    let (preview_tx, preview_rx) = tokio::sync::mpsc::unbounded_channel();
    session.add_subscriber(preview_tx);
    let emitter = handle.clone();
    let frames = app.frames.clone();
    let preview = ScreenWatch::from_frames(profile.id, preview_rx, None, None, move |user, seq, width, height, jpeg| {
        let key = frames::screen_key(user);
        frames.put(key.clone(), jpeg);
        let _ = emitter.emit("video-frame", frames::ready_payload(user, &key, Some(seq), width, height));
    }, None, None);
    *app.own_preview.lock_or_recover() = Some(preview);
    *app.screen_share.lock_or_recover() = Some(session);
    *app.share_source.lock_or_recover() = source;
    if ink && ink_on_screen.unwrap_or(true) {
        ink_window::show(&handle, source);
    } else {
        ink_window::hide(&handle);
    }

    announce_screen_share(&app, &handle, sid, profile.id, channel, true).await
}

async fn announce_screen_share(app: &App, handle: &tauri::AppHandle, sid: ServerId, user: UserId, channel: ChannelId, active: bool) -> CmdResult<()> {
    if sid == commy_core::ids::CALL_SERVER {
        calls::tell_screen(app, active).await;
        return Ok(());
    }
    let event = ServerEvent::ScreenShare { user, channel, active };
    {
        let mut servers = app.servers.lock_or_recover();
        if let Some(state) = servers.get_mut(&sid) {
            let applied = state.apply(event.clone()).map_err(err_to_string);
            if active {
                applied?;
            }
        }
    }
    broadcast_event(app, sid, event).await;
    let _ = handle.emit("server-event", &sid.to_string());
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn switch_screen_share(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    source_kind: Option<String>,
    source_id: Option<u32>,
    quality: Option<String>,
    audio: Option<bool>,
    ink: Option<bool>,
    ink_on_screen: Option<bool>,
) -> CmdResult<bool> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let source = parse_source(source_kind.as_deref(), source_id);
    let shape = media_engine::ShareShape::of(StreamQuality::from_name(quality.as_deref().unwrap_or("")));
    let share_audio = audio.unwrap_or(true) && commy_media::system_audio_supported();
    let ink = ink.unwrap_or(false);
    let channel = active_voice_channel(&app);
    {
        let mut share = app.screen_share.lock_or_recover();
        let Some(session) = share.as_mut().filter(|s| switchable_in_place(s, sid, channel, share_audio)) else {
            return Ok(false);
        };
        session.switch_source(shape, source);
        session.ink.set_allowed(ink);
    }
    *app.share_source.lock_or_recover() = source;
    if ink && ink_on_screen.unwrap_or(true) {
        ink_window::show(&handle, source);
    } else {
        ink_window::hide(&handle);
    }
    Ok(true)
}

fn switchable_in_place(session: &ScreenShareSession, server: ServerId, channel: Option<ChannelId>, share_audio: bool) -> bool {
    !cfg!(target_os = "android") && session.server == server && Some(session.channel) == channel && session.shares_audio() == share_audio
}

#[tauri::command]
async fn stop_screen_share(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let profile = current_profile(&app)?;
    app.own_preview.lock_or_recover().take();
    ink_window::hide(&handle);
    let Some(session) = app.screen_share.lock_or_recover().take() else {
        return Ok(());
    };
    announce_screen_share(&app, &handle, sid, profile.id, session.channel, false).await
}

#[tauri::command]
async fn watch_screen(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
    plain_video: Option<bool>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let profile = current_profile(&app)?;

    let (their_hex, channel) = if sid == commy_core::ids::CALL_SERVER {
        calls::screen_peer(&app, user).ok_or("that user is not sharing")?
    } else {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        let channel = *state
            .screen_shares
            .get(&user)
            .ok_or("that user is not sharing")?;
        let hex = state.voice_node(user).ok_or("sharer has no reachable identity")?;
        (hex, channel)
    };

    let decoders = match plain_video {
        Some(true) => Vec::new(),
        _ => app.video_decoders.lock_or_recover().clone(),
    };
    let media = dial_media(&app, &their_hex, MediaHello::screen(profile.id, channel, decoders)).await?;

    let emitter = handle.clone();
    let frames = app.frames.clone();
    let audio = stream_audio_sink(&app, user);
    let encoded = encoded_frame_sink(&handle, app.frames.clone(), media.outgoing.clone());
    let watch = ScreenWatch::start(user, media, audio, move |user, seq, width, height, jpeg| {
        let key = frames::screen_key(user);
        frames.put(key.clone(), jpeg);
        let _ = emitter.emit("video-frame", frames::ready_payload(user, &key, Some(seq), width, height));
    }, Some(ink_sink(&handle, user, false)), Some(encoded));
    app.watches.lock_or_recover().insert(user, watch);
    Ok(())
}

fn encoded_frame_sink(
    handle: &tauri::AppHandle,
    frames: std::sync::Arc<frames::FrameStore>,
    asks: tokio::sync::mpsc::UnboundedSender<MediaPacket>,
) -> media_engine::EncodedSink {
    let emitter = handle.clone();
    Box::new(move |user, frame| {
        let key = frames::screen_key(user);
        let ready = frames::encoded_ready_payload(user, &key, &frame);
        match frames.push_chunk(key, frame) {
            commy_net::video_chunks::ChunkPush::Queued => {
                let _ = emitter.emit("video-frame", ready);
            }
            commy_net::video_chunks::ChunkPush::Overflowed => {
                let _ = asks.send(MediaPacket::KeyframeWanted);
            }
            commy_net::video_chunks::ChunkPush::WaitingForKeyframe => {}
        }
    })
}

#[tauri::command]
fn take_video_chunks(app: tauri::State<App>, key: String) -> tauri::ipc::Response {
    tauri::ipc::Response::new(app.frames.take_chunks(&key))
}

#[tauri::command]
fn ask_keyframe(app: tauri::State<App>, user_id: String) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let watches = app.watches.lock_or_recover();
    watches.get(&user).ok_or("not watching")?.ask_keyframe().map_err(str::to_string)
}

#[tauri::command]
fn set_video_decoders(app: tauri::State<App>, codecs: Vec<String>) -> Vec<String> {
    let known = commy_net::video_chunks::codecs_named(&codecs);
    let names = known.iter().map(|codec| commy_net::video_chunks::codec_name(*codec).to_string()).collect();
    *app.video_decoders.lock_or_recover() = known;
    names
}

fn stream_audio_sink(app: &App, sharer: UserId) -> Option<StreamAudioSink> {
    let voice = app.voice.lock_or_recover().clone();
    let gain = voice.stream_gain(deafened_by_room_or_moderator(app));
    if let Some(session) = app.voice_session.lock_or_recover().as_ref() {
        return Some(StreamAudioSink::in_call(session.mixer.clone(), sharer, gain));
    }
    match StreamAudioSink::standalone(sharer, gain, voice.output_volume, voice.output_device.clone()) {
        Ok(sink) => Some(sink),
        Err(e) => {
            tracing::warn!("watching without stream audio: {e}");
            None
        }
    }
}

fn deafened_by_room_or_moderator(app: &App) -> bool {
    app.forced_deaf.load(std::sync::atomic::Ordering::Relaxed) || app.afk_parked.load(std::sync::atomic::Ordering::Relaxed)
}

fn apply_stream_volume(app: &App) {
    let voice = app.voice.lock_or_recover().clone();
    let gain = voice.stream_gain(deafened_by_room_or_moderator(app));
    for watch in app.watches.lock_or_recover().values() {
        watch.set_stream_volume(gain);
        watch.set_master_volume(voice.output_volume);
    }
}

#[tauri::command]
fn share_audio_supported() -> bool {
    commy_media::system_audio_supported()
}

static VIDEO_ENCODER_READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

#[tauri::command]
async fn video_encoder_ready() -> bool {
    if let Some(ready) = VIDEO_ENCODER_READY.get() {
        return *ready;
    }
    let probe = commy_media::video_encode::EncoderSettings::for_size(1280, 720, 60);
    let ready = tokio::task::spawn_blocking(move || commy_media::video_encode::open_h264(probe).is_ok()).await.unwrap_or(false);
    *VIDEO_ENCODER_READY.get_or_init(|| ready)
}

#[tauri::command]
fn set_stream_volume(app: tauri::State<App>, volume: f32) -> VoiceSettings {
    let snapshot = app.update_voice(|voice| voice.stream_volume = volume.clamp(0.0, 2.0));
    apply_stream_volume(&app);
    snapshot
}

#[tauri::command]
fn take_video_frame(app: tauri::State<App>, key: String) -> tauri::ipc::Response {
    tauri::ipc::Response::new(app.frames.take(&key).unwrap_or_default())
}

const MAX_CAMERA_FRAME_BYTES: usize = 400 * 1024;

#[tauri::command]
async fn start_camera(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    if sid == commy_core::ids::CALL_SERVER {
        return calls::start_camera(&app).await;
    }
    let profile = current_profile(&app)?;
    let channel = active_voice_channel(&app).ok_or("join a voice channel first")?;
    app.servers.lock_or_recover().get(&sid).map_or(Ok(()), |state| view::afk::camera_allowed(state, channel))?;
    *app.camera.lock_or_recover() = Some(CameraSession::new(sid, channel));
    apply_and_broadcast(
        &app,
        &handle,
        sid,
        ServerEvent::CameraState { user: profile.id, channel, active: true },
    ).await
}

#[tauri::command]
async fn stop_camera(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    if sid == commy_core::ids::CALL_SERVER {
        return calls::stop_camera(&app).await;
    }
    let profile = current_profile(&app)?;
    let Some(session) = app.camera.lock_or_recover().take() else {
        return Ok(());
    };
    apply_and_broadcast(
        &app,
        &handle,
        sid,
        ServerEvent::CameraState { user: profile.id, channel: session.channel, active: false },
    ).await
}

#[tauri::command]
fn push_camera_frame(app: tauri::State<App>, jpeg: String, width: u32, height: u32) -> CmdResult<usize> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(jpeg)
        .map_err(|_| "camera frame is not valid base64".to_string())?;
    if bytes.len() > MAX_CAMERA_FRAME_BYTES || !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Err("camera frame must be a JPEG under 400 KB".into());
    }
    let mut camera = app.camera.lock_or_recover();
    let session = camera.as_mut().ok_or("camera is off")?;
    Ok(session.push(width.min(4096), height.min(4096), bytes))
}

#[tauri::command]
async fn watch_camera(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let profile = current_profile(&app)?;
    if app.camera_watches.lock_or_recover().contains_key(&user) {
        return Ok(());
    }
    let (their_hex, channel) = if sid == commy_core::ids::CALL_SERVER {
        calls::camera_peer(&app, user).ok_or("that camera is off")?
    } else {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        let channel = *state.cameras.get(&user).ok_or("that camera is off")?;
        let hex = state.voice_node(user).ok_or("that member has no reachable identity")?;
        (hex, channel)
    };
    let media = dial_media(&app, &their_hex, MediaHello::CameraSubscribe { user: profile.id, channel }).await?;
    let emitter = handle.clone();
    let frames = app.frames.clone();
    let watch = ScreenWatch::start(user, media, None, move |user, _seq, width, height, jpeg| {
        call_pip::partner_frame(user, &jpeg);
        let key = frames::camera_key(user);
        frames.put(key.clone(), jpeg);
        let _ = emitter.emit("camera-frame", frames::ready_payload(user, &key, None, width, height));
    }, None, None);
    app.camera_watches.lock_or_recover().insert(user, watch);
    Ok(())
}

#[tauri::command]
fn stop_watching_camera(app: tauri::State<App>, user_id: String) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    app.camera_watches.lock_or_recover().remove(&user);
    app.frames.forget(&frames::camera_key(user));
    Ok(())
}

#[derive(Clone, serde::Serialize)]
struct StreamInkView {
    sharer: String,
    own: bool,
    from: String,
    name: String,
    mark: stream_ink::InkMarkView,
}

#[derive(Clone, serde::Serialize)]
struct StreamInkAllowedView {
    sharer: String,
    on: bool,
}

fn ink_sink(handle: &tauri::AppHandle, sharer: UserId, own: bool) -> stream_ink::InkSink {
    let handle = handle.clone();
    std::sync::Arc::new(move |news| match news {
        stream_ink::InkNews::Allowed(on) => {
            let _ = handle.emit("stream-ink-allowed", StreamInkAllowedView { sharer: sharer.to_string(), on });
        }
        stream_ink::InkNews::Mark { from, mark } => {
            let app = handle.state::<App>();
            if app.safety.lock_or_recover().blocked.contains(&from) {
                return;
            }
            let view = StreamInkView {
                sharer: sharer.to_string(),
                own,
                from: from.to_string(),
                name: known_name(&app, from),
                mark: stream_ink::mark_view(&mark),
            };
            let _ = handle.emit("stream-ink", view);
        }
    })
}

#[tauri::command]
fn send_stream_ink(app: tauri::State<App>, user_id: String, mark: stream_ink::InkMarkInput) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let mark = stream_ink::mark_from(&mark).ok_or("that drawing could not be sent")?;
    let watches = app.watches.lock_or_recover();
    let watch = watches.get(&user).ok_or("you are not watching that stream")?;
    watch.send_ink(mark).map_err(err_to_string)
}

#[tauri::command]
fn set_stream_ink(app: tauri::State<App>, handle: tauri::AppHandle, on: bool, on_screen: Option<bool>) -> CmdResult<()> {
    let share = app.screen_share.lock_or_recover();
    let session = share.as_ref().ok_or("not sharing")?;
    session.ink.set_allowed(on);
    if on && on_screen.unwrap_or(true) {
        ink_window::show(&handle, *app.share_source.lock_or_recover());
    } else {
        ink_window::hide(&handle);
    }
    Ok(())
}

#[tauri::command]
fn clear_stream_ink(app: tauri::State<App>) -> CmdResult<()> {
    let share = app.screen_share.lock_or_recover();
    share.as_ref().ok_or("not sharing")?.ink.clear_all();
    Ok(())
}

#[tauri::command]
fn block_stream_ink(app: tauri::State<App>, user_id: String) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let share = app.screen_share.lock_or_recover();
    share.as_ref().ok_or("not sharing")?.ink.block(user);
    Ok(())
}

#[tauri::command]
fn stop_watching(app: tauri::State<App>, user_id: String) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    app.watches.lock_or_recover().remove(&user);
    app.frames.forget(&frames::screen_key(user));
    Ok(())
}

pub(crate) fn node_hex_for_user(app: &App, user: UserId) -> Option<String> {
    known_profile_field(app, user, |p| p.node.clone())
}

fn known_profile_field<T>(app: &App, user: UserId, field: impl Fn(&UserProfile) -> Option<T>) -> Option<T> {
    if let Some(found) = app.dms.lock_or_recover().contacts.get(&user).and_then(&field) {
        return Some(found);
    }
    app.servers.lock_or_recover().values().find_map(|s| s.profiles.get(&user).and_then(&field))
}

async fn join_group(app: &App, handle: &tauri::AppHandle, from: UserId, ticket: &str, key: Option<(KeyId, ChannelSecret)>) {
    let Ok(ticket) = ServerTicket::decode(ticket) else {
        tracing::debug!("ignored a group invite from {from} with a bad ticket");
        return;
    };
    if app.servers.lock_or_recover().contains_key(&ticket.server_id) {
        return;
    }
    if let Some((id, secret)) = key {
        community_sync::remember_invite_key(ticket.server_id, id, secret);
    }
    match join_ticket(app, handle, ticket.clone()).await {
        Ok(_) => {
            entry_list::record_join(app, ticket.server_id);
            entry_list::schedule(handle);
            community_sync::refresh_soon(handle);
        }
        Err(e) => tracing::warn!("could not join a group from {from}: {e}"),
    }
}

async fn invite_to_group(app: &App, handle: &tauri::AppHandle, me: &UserProfile, sid: ServerId, user_ids: Vec<String>) -> CmdResult<()> {
    let ticket = app.vouched_ticket(sid).ok_or("no invite available; you may be offline")?;
    let ticket = reachable_ticket(app, ticket).await.encode();
    let key = community_sync::invite_key(app, sid);
    for raw in user_ids {
        let (_, user) = dm_partner(app, &raw)?;
        let already = app.servers.lock_or_recover().get(&sid).is_some_and(|s| s.server.is_current_member(user));
        if already {
            continue;
        }
        let invite = commy_view::dms::group_invite(me.id, user, ticket.clone(), key.as_ref().map(|(id, secret)| (*id, secret)));
        post_dm(app, handle, me, user, invite).await?;
    }
    Ok(())
}

#[tauri::command]
async fn create_group_dm(app: tauri::State<'_, App>, handle: tauri::AppHandle, user_ids: Vec<String>) -> CmdResult<ServerSummary> {
    account::require_account(&app)?;
    let me = current_profile(&app)?;
    if user_ids.is_empty() {
        return Err("pick at least one person".into());
    }
    let server_id = ServerId::new();
    let hosting = async {
        let mut net = app.net.lock().await;
        let node = net.as_mut().ok_or("network is not ready yet")?;
        let ticket = node.host_server(server_id, "", app.own_key_for_tickets()).await.map_err(err_to_string)?;
        app.invites.lock_or_recover().insert(server_id, ticket.encode());
        Ok(())
    };
    let (state, _, signing) = own_server_state_from(&app, server_id, hosting, commy_core::Server::group).await?;
    let summary = ServerSummary::from_state(&state, Some(me.id));
    app.servers.lock_or_recover().insert(server_id, state);
    drop(signing);
    app.persist_server(server_id);
    app.persist_invites();
    entry_list::record_join(&app, server_id);
    entry_list::schedule(&handle);
    let _ = handle.emit("servers-changed", ());
    invite_to_group(&app, &handle, &me, server_id, user_ids).await?;
    Ok(summary)
}

#[tauri::command]
async fn add_group_members(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, user_ids: Vec<String>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let group = app.servers.lock_or_recover().get(&sid).is_some_and(|s| s.server.group && s.server.is_current_member(me.id));
    if !group {
        return Err("that is not a group you are in".into());
    }
    invite_to_group(&app, &handle, &me, sid, user_ids).await
}

fn group_thread_views(app: &App, me: UserId) -> Vec<DmThreadView> {
    commy_view::dms::group_threads(app.servers.lock_or_recover().values(), me)
}

#[tauri::command]
fn list_dm_threads(app: tauri::State<App>) -> Vec<DmThreadView> {
    let me = match app.profile.lock_or_recover().as_ref() {
        Some(p) => p.id,
        None => return Vec::new(),
    };
    let groups = group_thread_views(&app, me);
    let dms = app.dms.lock_or_recover();
    let safety = app.safety.lock_or_recover();
    let mut views = dm_thread_views(&dms, me);
    views.extend(groups);
    commy_view::dms::sort_threads(&mut views, &dms, &safety, me);
    views
}

async fn send_friend_signal(app: &App, to: UserId, signal: safety::FriendSignal, note: Option<String>) -> CmdResult<()> {
    let _signing = app.signing.read().await;
    let me = current_profile(app)?;
    refuse_while_key_may_be_replaced(app)?;
    let hex = node_hex_for_user(app, to);
    let message = DmMessage::new(me.id, to, signal.encode());
    let me = match signal {
        safety::FriendSignal::Remove | safety::FriendSignal::Decline => me.without_details(),
        safety::FriendSignal::Request | safety::FriendSignal::Accept => me,
    };
    let dm = start_direct_dm(app, &me, hex.as_deref(), message, note, || {}).await?;
    if dm.inboxed {
        if let PeerSend::Dialing(send) = dm.peer {
            tauri::async_runtime::spawn(async move {
                let _ = send.await;
            });
        }
        return Ok(());
    }
    finish_direct_dm(dm, "they are offline right now; try again later").await
}

async fn send_signed_dm(
    app: &App,
    me: &UserProfile,
    to: UserId,
    hex: Option<&str>,
    content: String,
    offline: &str,
) -> CmdResult<()> {
    send_direct_dm(app, me, hex, DmMessage::new(me.id, to, content), offline, None).await
}

async fn send_direct_dm(
    app: &App,
    me: &UserProfile,
    hex: Option<&str>,
    message: DmMessage,
    offline: &str,
    note: Option<String>,
) -> CmdResult<()> {
    send_direct_dm_then(app, me, hex, message, offline, note, || {}).await
}

async fn send_direct_dm_then(
    app: &App,
    me: &UserProfile,
    hex: Option<&str>,
    message: DmMessage,
    offline: &str,
    note: Option<String>,
    stored: impl FnOnce(),
) -> CmdResult<()> {
    let dm = start_direct_dm(app, me, hex, message, note, stored).await?;
    finish_direct_dm(dm, offline).await
}

enum PeerSend {
    UnknownDevice,
    NoNetwork,
    Dialing(std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>),
}

struct StartedDm {
    inboxed: bool,
    peer: PeerSend,
}

async fn start_direct_dm(
    app: &App,
    me: &UserProfile,
    hex: Option<&str>,
    mut message: DmMessage,
    note: Option<String>,
    stored: impl FnOnce(),
) -> CmdResult<StartedDm> {
    sign_dm(app, &mut message)?;
    let sender = app.profile_for(me, message.to);
    let to = message.to;
    let envelope = DmEnvelope::new(message, sender).with_note(note);
    let inboxed = dm_sync::post_inbox(app, to, &envelope).await;
    stored();
    let Some(hex) = hex else {
        return Ok(StartedDm { inboxed, peer: PeerSend::UnknownDevice });
    };
    let net = app.net.lock().await;
    let peer = match net.as_ref() {
        Some(node) => PeerSend::Dialing(Box::pin(node.send_dm(hex, &envelope))),
        None => PeerSend::NoNetwork,
    };
    Ok(StartedDm { inboxed, peer })
}

async fn finish_direct_dm(dm: StartedDm, offline: &str) -> CmdResult<()> {
    match dm.peer {
        PeerSend::Dialing(send) => match send.await {
            Ok(()) => Ok(()),
            Err(_) if dm.inboxed => Ok(()),
            Err(_) => Err(offline.to_string()),
        },
        _ if dm.inboxed => Ok(()),
        PeerSend::UnknownDevice => Err("that person's device is unknown".into()),
        PeerSend::NoNetwork => Err("network is not ready yet".into()),
    }
}

#[derive(serde::Serialize)]
struct FriendRequestView {
    id: String,
    name: String,
    note: Option<String>,
}

#[derive(serde::Serialize)]
struct FriendsView {
    friends: Vec<BlockedUserView>,
    incoming: Vec<FriendRequestView>,
    outgoing: Vec<BlockedUserView>,
}

#[tauri::command]
fn list_friends(app: tauri::State<'_, App>) -> FriendsView {
    let (friends, incoming, outgoing, notes) = {
        let s = app.safety.lock_or_recover();
        (s.friends.clone(), s.friend_in.clone(), s.friend_out.clone(), s.friend_notes.clone())
    };
    let view = |set: std::collections::HashSet<UserId>| {
        let mut list: Vec<BlockedUserView> =
            set.into_iter().map(|id| BlockedUserView { id: id.to_string(), name: known_name(&app, id) }).collect();
        list.sort_by_key(|v| v.name.to_lowercase());
        list
    };
    let incoming = view(incoming)
        .into_iter()
        .map(|v| FriendRequestView { note: v.id.parse().ok().and_then(|id| notes.get(&id).cloned()), id: v.id, name: v.name })
        .collect();
    FriendsView { friends: view(friends), incoming, outgoing: view(outgoing) }
}

#[tauri::command]
async fn friend_action(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
    action: String,
    note: Option<String>,
) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    if Some(user) == app.profile.lock_or_recover().as_ref().map(|p| p.id) {
        return Err("you cannot friend yourself".into());
    }
    let signal = match action.as_str() {
        "request" => safety::FriendSignal::Request,
        "accept" => safety::FriendSignal::Accept,
        "decline" => safety::FriendSignal::Decline,
        "remove" => safety::FriendSignal::Remove,
        _ => return Err("unknown friend action".into()),
    };
    if signal == safety::FriendSignal::Request && app.safety.lock_or_recover().is_blocked(user) {
        return Err("unblock them first".into());
    }
    let note = match (signal, note.as_deref()) {
        (safety::FriendSignal::Request, Some(raw)) => {
            if raw.trim().is_empty() {
                None
            } else {
                Some(safety::clean_friend_note(raw).ok_or_else(|| {
                    format!("a note can be up to {} characters", safety::MAX_FRIEND_NOTE_CHARS)
                })?)
            }
        }
        _ => None,
    };
    send_friend_signal(&app, user, signal, note).await?;
    {
        let mut s = app.safety.lock_or_recover();
        s.friend_notes.remove(&user);
        match signal {
            safety::FriendSignal::Request => {
                if s.friend_in.remove(&user) {
                    s.friends.insert(user);
                } else {
                    s.friend_out.insert(user);
                }
            }
            safety::FriendSignal::Accept => {
                if s.friend_in.remove(&user) {
                    s.friends.insert(user);
                }
            }
            safety::FriendSignal::Decline => {
                s.friend_in.remove(&user);
            }
            safety::FriendSignal::Remove => {
                s.friends.remove(&user);
                s.friend_out.remove(&user);
            }
        }
    }
    app.persist_safety();
    account_log::note_relation(&app, user);
    let _ = handle.emit("friends-changed", serde_json::json!({ "user": user.to_string() }));
    Ok(())
}

#[derive(serde::Serialize)]
struct BlockedUserView {
    id: String,
    name: String,
}

#[derive(serde::Serialize)]
struct SafetyView {
    blocked: Vec<BlockedUserView>,
    dm_policy: safety::DmPolicy,
    spam_filter: bool,
    profile_policy: safety::ProfilePolicy,
}

fn known_name(app: &App, user: UserId) -> String {
    let dms = app.dms.lock_or_recover();
    let servers = app.servers.lock_or_recover();
    commy_view::dms::freshest_profile(&dms.contacts, &servers, user)
        .map_or_else(|| view::UNKNOWN_USER.to_string(), |p| p.visible_name().to_string())
}

#[tauri::command]
fn get_safety(app: tauri::State<'_, App>) -> SafetyView {
    let (blocked, dm_policy, spam_filter, profile_policy) = {
        let s = app.safety.lock_or_recover();
        (s.blocked.clone(), s.dm_policy, s.spam_filter, s.profile_policy)
    };
    SafetyView {
        blocked: blocked
            .into_iter()
            .map(|id| BlockedUserView { id: id.to_string(), name: known_name(&app, id) })
            .collect(),
        dm_policy,
        spam_filter,
        profile_policy,
    }
}

#[tauri::command]
fn set_blocked(app: tauri::State<'_, App>, handle: tauri::AppHandle, user_id: String, blocked: bool) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    if Some(user) == app.profile.lock_or_recover().as_ref().map(|p| p.id) {
        return Err("you cannot block yourself".into());
    }
    if app.safety.lock_or_recover().set_blocked(user, blocked) {
        app.persist_safety();
        account_log::note_relation(&app, user);
        let _ = handle.emit("safety-changed", ());
    }
    Ok(())
}

#[tauri::command]
fn set_dm_settings(app: tauri::State<'_, App>, policy: String, spam_filter: bool) -> CmdResult<()> {
    let policy = safety::DmPolicy::parse(&policy).ok_or("unknown DM setting")?;
    {
        let mut s = app.safety.lock_or_recover();
        s.dm_policy = policy;
        s.spam_filter = spam_filter;
    }
    app.persist_safety();
    Ok(())
}

#[tauri::command]
async fn set_profile_privacy(app: tauri::State<'_, App>, handle: tauri::AppHandle, policy: String) -> CmdResult<()> {
    let policy = safety::ProfilePolicy::parse(&policy).ok_or("unknown profile setting")?;
    let changed = {
        let mut s = app.safety.lock_or_recover();
        let changed = s.profile_policy != policy;
        s.profile_policy = policy;
        changed
    };
    if !changed {
        return Ok(());
    }
    app.persist_safety();
    let me = current_profile(&app)?;
    announce_profile(&app, &handle, &me).await;
    let pronouns = app.voice.lock_or_recover().pronouns.clone().filter(|_| policy.shows_details_to_servers());
    let server_ids: Vec<ServerId> = app.servers.lock_or_recover().keys().copied().collect();
    for sid in server_ids {
        let event = ServerEvent::PronounsSet { server: sid, user: me.id, pronouns: pronouns.clone() };
        let _ = apply_and_broadcast(&app, &handle, sid, event).await;
    }
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
fn accept_dm_request(app: tauri::State<'_, App>, handle: tauri::AppHandle, user_id: String) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    {
        let mut s = app.safety.lock_or_recover();
        s.accepted.insert(user);
        s.spam.remove(&user);
    }
    app.persist_safety();
    let _ = handle.emit("dm-changed", user.to_string());
    Ok(())
}

#[tauri::command]
fn decline_dm_request(app: tauri::State<'_, App>, handle: tauri::AppHandle, user_id: String) -> CmdResult<()> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    app.dms.lock_or_recover().remove_conversation(user);
    app.safety.lock_or_recover().spam.remove(&user);
    app.persist_dms();
    app.persist_safety();
    let _ = handle.emit("dm-changed", user.to_string());
    Ok(())
}

#[derive(serde::Serialize)]
struct ReportSent {
    owner: bool,
    host: Option<commy_sync::report::Receipt>,
    host_problem: Option<String>,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn report_user(
    app: tauri::State<'_, App>,
    server_id: String,
    user_id: String,
    channel_id: Option<String>,
    message_id: Option<String>,
    message_ids: Option<Vec<String>>,
    reason: String,
    note: String,
) -> CmdResult<ReportSent> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let reported: UserId = user_id.parse().map_err(err_to_string)?;
    let channel: Option<ChannelId> = channel_id.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let picked: Vec<String> = message_ids.unwrap_or_default().into_iter().chain(message_id).collect();
    let messages: Vec<MessageId> = picked.iter().map(|m| m.parse()).collect::<Result<_, _>>().map_err(err_to_string)?;
    let _signing = app.signing.read().await;
    let me = current_profile(&app)?;
    refuse_while_key_may_be_replaced(&app)?;
    let keys = channel_lock::holder_of(&app);
    let form = view::safety::ReportForm { reported, channel, messages, reason, note };
    let reported_name = known_name(&app, reported);
    let plan = sync_eraser::plan(&app, sid);
    let streams = plan.as_ref().map(sync_eraser::Plan::stream_ids).unwrap_or_default();
    let socket = sync_link::url().and_then(|account| plan.as_ref().and_then(|p| p.socket(&account)));
    let outgoing = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::safety::report(state, &keys, &me, form, reported_name, streams, chrono::Utc::now())?
    };
    let to_host = async {
        let socket = socket.ok_or_else(|| "this community has no sync server yet".to_string())?;
        commy_sync::reporting::send(&socket, outgoing.host).await.map_err(|e| e.to_string())
    };
    let to_team = async {
        let report = outgoing.to_team?.encode();
        let sends = outgoing.team.iter().map(|taker| {
            let hex = node_hex_for_user(&app, *taker);
            let (me, report) = (&me, report.clone());
            let app = &app;
            async move { send_signed_dm(app, me, *taker, hex.as_deref(), report, view::safety::TEAM_OFFLINE).await }
        });
        view::safety::team_reach(n0_future::join_all(sends).await)
    };
    let (host, team) = tokio::join!(to_host, to_team);
    reach_of_report(team, host)
}

fn reach_of_report(owner: Option<CmdResult<()>>, host: Result<commy_sync::report::Receipt, String>) -> CmdResult<ReportSent> {
    let owner_reached = matches!(owner, Some(Ok(())));
    match (owner, host) {
        (_, Ok(receipt)) => Ok(ReportSent { owner: owner_reached, host: Some(receipt), host_problem: None }),
        (Some(Ok(())), Err(problem)) => Ok(ReportSent { owner: true, host: None, host_problem: Some(problem) }),
        (Some(Err(owner_problem)), Err(_)) => Err(owner_problem),
        (None, Err(problem)) => Err(format!("the report was not sent: {problem}")),
    }
}

#[cfg(test)]
mod direct_dm_tests {
    use super::*;

    fn dialing(answer: anyhow::Result<()>) -> PeerSend {
        PeerSend::Dialing(Box::pin(async move { answer }))
    }

    #[tokio::test]
    async fn a_message_in_their_inbox_counts_as_sent_whatever_the_direct_send_did() {
        assert!(finish_direct_dm(StartedDm { inboxed: true, peer: dialing(Err(anyhow::anyhow!("unreachable"))) }, "offline").await.is_ok());
        assert!(finish_direct_dm(StartedDm { inboxed: true, peer: PeerSend::UnknownDevice }, "offline").await.is_ok());
        assert!(finish_direct_dm(StartedDm { inboxed: true, peer: PeerSend::NoNetwork }, "offline").await.is_ok());
    }

    #[tokio::test]
    async fn without_the_inbox_only_a_confirmed_direct_send_counts() {
        assert!(finish_direct_dm(StartedDm { inboxed: false, peer: dialing(Ok(())) }, "offline").await.is_ok());
        assert_eq!(finish_direct_dm(StartedDm { inboxed: false, peer: dialing(Err(anyhow::anyhow!("unreachable"))) }, "offline").await.unwrap_err(), "offline");
        assert_eq!(finish_direct_dm(StartedDm { inboxed: false, peer: PeerSend::UnknownDevice }, "offline").await.unwrap_err(), "that person's device is unknown");
        assert_eq!(finish_direct_dm(StartedDm { inboxed: false, peer: PeerSend::NoNetwork }, "offline").await.unwrap_err(), "network is not ready yet");
    }
}

#[cfg(test)]
mod report_reach_tests {
    use super::*;
    use commy_sync::report::Receipt;

    fn receipt() -> Receipt {
        Receipt { id: "r1".into(), operator: "Example Chat".into(), contact: None }
    }

    #[test]
    fn a_report_counts_as_sent_when_anyone_took_it() {
        let both = reach_of_report(Some(Ok(())), Ok(receipt())).unwrap();
        assert!(both.owner && both.host.is_some());
        let host_only = reach_of_report(Some(Err("offline".into())), Ok(receipt())).unwrap();
        assert!(!host_only.owner && host_only.host.is_some());
        let owner_only = reach_of_report(Some(Ok(())), Err("too old".into())).unwrap();
        assert_eq!((owner_only.owner, owner_only.host_problem.as_deref()), (true, Some("too old")));
        assert_eq!(reach_of_report(Some(Err("offline".into())), Err("down".into())).err().as_deref(), Some("offline"));
        assert_eq!(reach_of_report(None, Err("down".into())).err().as_deref(), Some("the report was not sent: down"));
    }
}

fn receive_report(app: &App, handle: &tauri::AppHandle, sender: UserId, content: &str) {
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return };
    let Some(report) = view::safety::received_report(&app.servers.lock_or_recover(), me, sender, content) else { return };
    if app.safety.lock_or_recover().is_blocked(sender) {
        return;
    }
    let notice = serde_json::json!({
        "server": report.server,
        "reported_name": report.reported_name,
        "reporter_name": report.reporter_name,
        "reason": report.reason,
    });
    if app.safety.lock_or_recover().add_report(report) {
        app.persist_safety();
        let _ = handle.emit("report-received", notice);
    }
}

#[tauri::command]
fn list_reports(app: tauri::State<'_, App>, server_id: String) -> CmdResult<Vec<safety::Report>> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let takes = app.servers.lock_or_recover().get(&sid).map(|s| view::safety::takes_reports(s, me.id)).ok_or("unknown server")?;
    if !takes {
        return Err(view::safety::ONLY_THE_TEAM.into());
    }
    Ok(app
        .safety
        .lock_or_recover()
        .reports
        .iter()
        .filter(|r| r.server == server_id)
        .cloned()
        .collect())
}

#[tauri::command]
fn dismiss_report(app: tauri::State<'_, App>, report_id: String) {
    app.safety.lock_or_recover().reports.retain(|r| r.id != report_id);
    app.persist_safety();
}

#[tauri::command]
fn get_dm_messages(app: tauri::State<App>, user_id: String) -> CmdResult<Vec<DmMessageView>> {
    let partner: UserId = user_id.parse().map_err(err_to_string)?;
    let me = app
        .profile
        .lock_or_recover()
        .as_ref()
        .map(|p| p.id)
        .ok_or("set a username first")?;
    let pending = dm_sync::waiting_dms(&app, partner);
    let dms = app.dms.lock_or_recover();
    Ok(dms
        .posts(partner)
        .map(|m| dm_message_view(m, me, &dms, pending.contains(&m.id)))
        .collect())
}

#[tauri::command]
fn open_dm(app: tauri::State<App>, user_id: String) -> CmdResult<DmThreadView> {
    let partner: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    if partner == me.id {
        return Err("you cannot message yourself".into());
    }
    let profile = commy_view::dms::reachable_profile(&app.servers.lock_or_recover(), me.id, partner);
    let mut dms = app.dms.lock_or_recover();
    if let Some(profile) = profile {
        dms.remember_contact(profile);
    }
    let name = dms
        .contacts
        .get(&partner)
        .map(|p| p.visible_name().to_string())
        .ok_or("unknown user")?;
    drop(dms);
    app.persist_dms();
    Ok(DmThreadView {
        user: partner.to_string(),
        name,
        last_message: String::new(),
        last_at: String::new(),
        kind: "inbox".to_string(),
    })
}

fn dm_partner(app: &App, user_id: &str) -> CmdResult<(UserProfile, UserId)> {
    let partner: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(app)?;
    if partner == me.id {
        return Err("you cannot message yourself".into());
    }
    if app.safety.lock_or_recover().is_blocked(partner) {
        return Err("you blocked this person; unblock them to send a message".into());
    }
    Ok((me, partner))
}

fn known_user(app: &App, user: UserId) -> bool {
    known_profile_field(app, user, |_| Some(())).is_some()
        || app.servers.lock_or_recover().values().any(|s| s.server.is_current_member(user))
}

fn dm_recipient(app: &App, user_id: &str) -> CmdResult<(UserProfile, UserId)> {
    let (me, partner) = dm_partner(app, user_id)?;
    if !known_user(app, partner) {
        return Err("you can only message people you share a server with or who have messaged you".into());
    }
    Ok((me, partner))
}

async fn post_dm(
    app: &App,
    handle: &tauri::AppHandle,
    me: &UserProfile,
    partner: UserId,
    message: DmMessage,
) -> CmdResult<Option<DmMessageView>> {
    post_dm_with(handle, me, partner, message, |envelope| async move {
        let inboxed = dm_sync::post_inbox(app, partner, &envelope).await;
        outbox::try_send_dm(app, partner, &envelope).await || inboxed
    })
    .await
}

async fn post_dm_with<A, F, Fut>(
    access: &A,
    me: &UserProfile,
    partner: UserId,
    mut message: DmMessage,
    send: F,
) -> CmdResult<Option<DmMessageView>>
where
    A: catchup::AppAccess,
    F: FnOnce(DmEnvelope) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let app = access.app();
    let _signing = app.signing.read().await;
    sign_dm(app, &mut message)?;
    if !app.dms.lock_or_recover().apply(partner, message.clone()) {
        return Err(if message.is_post() { "message not sent" } else { "nothing to change" }.into());
    }
    let envelope = DmEnvelope::new(message.clone(), app.profile_for(me, partner));
    let waiting = app.outbox.lock_or_recover().has_dms(partner);
    outbox::queue_dm(app, partner, message.id);
    app.persist_dms();
    access.emit("dm-sending", partner.to_string().into());
    let envelope = private_dms::outgoing(app, partner, envelope).await;
    let stored = match &envelope {
        Some(envelope) => dm_sync::publish(app, partner, envelope).await,
        None => false,
    };
    if stored {
        outbox::dm_held(app, partner, message.id);
    }
    let held = stored && dm_sync::partner_follows(app, partner);
    let jumps = !commy_view::dms::syncable(&message);
    let delivered = match envelope {
        Some(envelope) => !held && (!waiting || jumps) && send(envelope).await,
        None => false,
    };
    if delivered {
        outbox::dm_delivered(app, partner, message.id);
    } else if waiting || held {
        outbox::wake_dm(app, partner);
    }

    let view = {
        let dms = app.dms.lock_or_recover();
        message.is_post().then(|| dm_message_view(&message, me.id, &dms, !delivered && !held))
    };
    if app.safety.lock_or_recover().accepted.insert(partner) {
        app.persist_safety();
    }
    app.persist_dms();
    access.emit("dm-changed", partner.to_string().into());
    Ok(view)
}

#[tauri::command]
async fn send_dm(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
    content: String,
    reply_to: Option<String>,
) -> CmdResult<DmMessageView> {
    let content = clean_message(&content)?;
    let (me, partner) = dm_recipient(&app, &user_id)?;
    let content = carry_expressions(&app, content, &std::collections::HashSet::new()).await;
    let mut message = DmMessage::new(me.id, partner, content);
    if let Some(raw) = reply_to {
        let target: MessageId = raw.parse().map_err(err_to_string)?;
        if app.dms.lock_or_recover().post(partner, target).is_none() {
            return Err("the message you replied to no longer exists".into());
        }
        message.reply_to = Some(target);
    }
    let view = post_dm(&app, &handle, &me, partner, message).await?;
    view.ok_or_else(|| "message not sent".to_string())
}

#[tauri::command]
async fn edit_dm(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
    message_id: String,
    content: String,
) -> CmdResult<()> {
    let content = clean_message(&content)?;
    let (me, partner) = dm_partner(&app, &user_id)?;
    let target: MessageId = message_id.parse().map_err(err_to_string)?;
    {
        let dms = app.dms.lock_or_recover();
        let original = dms.post(partner, target).ok_or("that message no longer exists")?;
        if original.from != me.id {
            return Err("you can only edit your own messages".into());
        }
    }
    let content = carry_expressions(&app, content, &std::collections::HashSet::new()).await;
    let message = DmMessage::acting(me.id, partner, DmAction::Edit { target }, content);
    post_dm(&app, &handle, &me, partner, message).await.map(|_| ())
}

#[tauri::command]
async fn delete_dm(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
    message_id: String,
) -> CmdResult<()> {
    let (me, partner) = dm_partner(&app, &user_id)?;
    let target: MessageId = message_id.parse().map_err(err_to_string)?;
    {
        let dms = app.dms.lock_or_recover();
        let original = dms.post(partner, target).ok_or("that message no longer exists")?;
        if original.from != me.id {
            return Err("you can only delete your own messages".into());
        }
    }
    let message = DmMessage::acting(me.id, partner, DmAction::Delete { target }, "");
    post_dm(&app, &handle, &me, partner, message).await.map(|_| ())
}

#[tauri::command]
async fn set_dm_reaction(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
    message_id: String,
    emoji: String,
    active: bool,
) -> CmdResult<()> {
    let emoji = emoji.trim().to_string();
    if !commy_core::server::valid_reaction(&emoji) {
        return Err("reactions must be a single emoji".into());
    }
    let (me, partner) = dm_partner(&app, &user_id)?;
    let target: MessageId = message_id.parse().map_err(err_to_string)?;
    let message = DmMessage::acting(me.id, partner, DmAction::React { target, emoji, active }, "");
    post_dm(&app, &handle, &me, partner, message).await.map(|_| ())
}

async fn send_dm_attachment(
    app: &App,
    handle: &tauri::AppHandle,
    user_id: &str,
    filename: String,
    contents: picker::Contents,
    poster: Option<Vec<u8>>,
) -> CmdResult<DmMessageView> {
    let (me, partner) = dm_partner(app, user_id)?;
    let (blob, provider, size_bytes) = store_file(app, contents).await?;
    let mime_type = mime_guess::from_path(&filename)
        .first_raw()
        .unwrap_or("application/octet-stream")
        .to_string();
    let mut message = DmMessage::new(me.id, partner, String::new());
    message.attachments.push(Attachment { blob, filename, size_bytes, mime_type, provider });
    add_video_poster(app, &mut message.attachments, poster).await;
    let view = post_dm(app, handle, &me, partner, message).await?;
    view.ok_or_else(|| "file not sent".to_string())
}

#[tauri::command]
async fn attach_dm_file(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
    kind: Option<String>,
) -> CmdResult<Option<DmMessageView>> {
    dm_partner(&app, &user_id)?;
    let (title, filter) = match kind.as_deref() {
        Some("video") => ("Send a video", Some(picker::Filter { label: "Videos", extensions: INLINE_VIDEO_EXTENSIONS })),
        _ => ("Send a file", None),
    };
    let Some(picked) = pick_attachment(&handle, title, filter).await? else {
        return Ok(None);
    };
    send_dm_attachment(&app, &handle, &user_id, picked.name, picked.contents, None).await.map(Some)
}

#[tauri::command]
async fn attach_dm_bytes(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    user_id: String,
    filename: String,
    data: String,
    poster: Option<String>,
) -> CmdResult<DmMessageView> {
    let filename = filename.trim().to_string();
    if filename.is_empty() || filename.len() > 255 {
        return Err("bad filename".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "bad file data".to_string())?;
    if bytes.is_empty() {
        return Err("empty file".into());
    }
    send_dm_attachment(&app, &handle, &user_id, filename, picker::Contents::Bytes(bytes), poster_bytes(poster)).await
}

fn our_permissions(app: &App, state: &ServerState, me: UserId) -> Permissions {
    let perms = state.server.permissions_for(me);
    if app.awaits_snapshot(state.server.id) && !invite_names_me_owner(app, state.server.id, me) {
        perms & Permissions::default_member()
    } else {
        perms
    }
}

fn invite_names_me_owner(app: &App, sid: ServerId, me: UserId) -> bool {
    let ours = app.identity().map(|identity| (me, identity.public()));
    ours.is_some() && app.ticket_owner(sid) == ours
}

pub(crate) fn require_invite_permission(app: &App, sid: ServerId) -> CmdResult<()> {
    let me = current_profile(app)?;
    manage_check(app, sid, me.id, Permissions::CREATE_INVITES, "invite people")
}

pub(crate) fn require_add_bots(app: &App, sid: ServerId) -> CmdResult<()> {
    let me = current_profile(app)?;
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    commy_view::manage::need_add_bots(our_permissions(app, state, me.id))
}

pub(crate) fn require_manage_server(app: &App, sid: ServerId, action: &str) -> CmdResult<()> {
    let me = current_profile(app)?;
    manage_check(app, sid, me.id, Permissions::MANAGE_SERVER, action)
}

fn require_permission(
    app: &App,
    state: &ServerState,
    me: UserId,
    needed: Permissions,
    action: &str,
) -> CmdResult<()> {
    if our_permissions(app, state, me).allows(needed) {
        Ok(())
    } else {
        Err(format!("you do not have permission to {action}"))
    }
}

async fn apply_and_broadcast(
    app: &App,
    handle: &tauri::AppHandle,
    sid: ServerId,
    event: ServerEvent,
) -> CmdResult<()> {
    {
        let mut servers = app.servers.lock_or_recover();
        let state = servers.get_mut(&sid).ok_or("unknown server")?;
        match app.sign_event(sid, event.clone()) {
            Some(signed) => state.apply_own(&signed).map_err(err_to_string)?,
            None => state.apply(event.clone()).map_err(err_to_string)?,
        };
    }
    let changes_roles = changes_who_may_do_what(&event);
    if matches!(event, ServerEvent::ChannelCreate { .. }) {
        sync_eraser::claim_before_sharing(app, sid).await;
    }
    outbox::broadcast_local(app, sid, event).await;
    app.persist_server(sid);
    directory::server_changed(app, sid);
    if changes_roles {
        refresh_forced_voice(app, handle);
    }
    let _ = handle.emit("server-event", &sid.to_string());
    Ok(())
}

fn changes_who_may_do_what(event: &ServerEvent) -> bool {
    matches!(
        event,
        ServerEvent::RoleAssign { .. }
            | ServerEvent::RoleUnassign { .. }
            | ServerEvent::RoleUpdate { .. }
            | ServerEvent::RoleDelete { .. }
            | ServerEvent::OwnerTransfer { .. }
    )
}

#[tauri::command]
async fn rename_server(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::manage::rename(state, perms, &name))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

fn structure_announcements(app: &App, sid: ServerId, me: UserId) -> Vec<ServerEvent> {
    let shows_pronouns = app.safety.lock_or_recover().profile_policy.shows_details_to_servers();
    let pronouns = app.voice.lock_or_recover().pronouns.clone().filter(|_| shows_pronouns);
    if app.awaits_snapshot(sid) {
        return Vec::new();
    }
    let servers = app.servers.lock_or_recover();
    let Some(state) = servers.get(&sid) else { return Vec::new() };
    let perms = our_permissions(app, state, me);
    let mut events = Vec::new();
    if perms.allows(Permissions::MANAGE_CHANNELS) {
        for channel in &state.server.channels {
            events.push(ServerEvent::ChannelCreate { server: sid, channel: channel.clone() });
            events.push(ServerEvent::ChannelUpdate {
                server: sid,
                channel: channel.id,
                name: channel.name.clone(),
                retention_days: channel.retention_days,
            });
        }
        for &channel in &state.server.deleted_channels {
            events.push(ServerEvent::ChannelDelete { server: sid, channel });
        }
    }
    if (state.server.icon.is_some() || state.server.banner.is_some()) && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::ServerImages {
            server: sid,
            icon: state.server.icon.clone(),
            banner: state.server.banner.clone(),
        });
    }
    for emoji in &state.server.emojis {
        events.push(ServerEvent::EmojiAdd { server: sid, emoji: emoji.clone() });
    }
    for sticker in &state.server.stickers {
        events.push(ServerEvent::StickerAdd { server: sid, sticker: sticker.clone() });
    }
    for emoticon in &state.server.emoticons {
        events.push(ServerEvent::EmoticonAdd { server: sid, emoticon: emoticon.clone() });
    }
    for sound in &state.server.soundboard {
        events.push(ServerEvent::SoundAdd { server: sid, sound: sound.clone() });
    }
    if perms.allows(Permissions::MANAGE_SERVER) {
        if !state.server.game_tags.is_empty() {
            events.push(ServerEvent::GameTagsSet {
                server: sid,
                tags: state.server.game_tags.clone(),
                meta: state.server.game_tag_meta.clone(),
            });
        }
        if state.server.rules.is_some() {
            events.push(ServerEvent::RulesSet { server: sid, rules: state.server.rules.clone() });
        }
        if state.server.onboarding.is_some() {
            events.push(ServerEvent::OnboardingSet { server: sid, onboarding: state.server.onboarding.clone() });
        }
        if state.server.afk_timeout_minutes.is_some() {
            events.push(ServerEvent::AfkTimeoutSet { server: sid, minutes: state.server.afk_timeout_minutes });
        }
        if state.server.tip_jar.is_some() {
            events.push(ServerEvent::TipJarSet { server: sid, url: state.server.tip_jar.clone() });
        }
        if state.server.file_store.is_some() {
            events.push(ServerEvent::FileStoreSet { server: sid, url: state.server.file_store.clone() });
        }
        if state.server.gif_key.is_some() {
            events.push(ServerEvent::GifKeySet { server: sid, gifs: state.server.gif_key.clone() });
        }
        if state.server.game_db.is_some() {
            events.push(ServerEvent::GameDbSet { server: sid, games: state.server.game_db.clone() });
        }
        if state.server.pet.is_some() {
            events.push(ServerEvent::PetSet { server: sid, pet: state.server.pet.clone() });
        }
        if state.server.pet_look != Default::default() {
            events.push(ServerEvent::PetLookSet { server: sid, look: state.server.pet_look });
        }
        if state.server.pet_voice.is_some() {
            events.push(ServerEvent::PetVoiceSet { server: sid, bot: state.server.pet_voice });
        }
    }
    if state.server.rules_accepted.contains(&me) {
        events.push(ServerEvent::RulesAccept { server: sid, user: me });
    }
    if let Some(pronouns) = pronouns {
        events.push(ServerEvent::PronounsSet { server: sid, user: me, pronouns: Some(pronouns) });
    }
    if let Some(sound) = state.server.join_sounds.get(&me) {
        events.push(ServerEvent::JoinSoundSet { server: sid, user: me, sound: Some(sound.clone()) });
    }
    for event in &state.server.events {
        events.push(ServerEvent::EventUpsert { server: sid, event: event.clone() });
        for (user, rsvp) in &event.rsvps {
            events.push(ServerEvent::EventRsvp { server: sid, event: event.id.clone(), user: *user, rsvp: Some(*rsvp) });
        }
    }
    for id in &state.server.deleted_events {
        events.push(ServerEvent::EventDelete { server: sid, event: id.clone() });
    }
    if perms.allows(Permissions::MANAGE_CHANNELS) {
        for channel in &state.server.channels {
            events.push(ServerEvent::ChannelLayout {
                server: sid,
                channel: channel.id,
                parent: channel.parent,
                position: channel.position,
            });
            if channel.user_limit > 0 {
                events.push(ServerEvent::ChannelLimit { server: sid, channel: channel.id, user_limit: channel.user_limit });
            }
            if channel.banner.is_some() {
                events.push(ServerEvent::ChannelBanner { server: sid, channel: channel.id, banner: channel.banner.clone() });
            }
            if channel.color.is_some() {
                events.push(ServerEvent::ChannelColor { server: sid, channel: channel.id, color: channel.color.clone() });
            }
            if channel.kind == ChannelKind::Announcement {
                events.push(ServerEvent::ChannelKindSet { server: sid, channel: channel.id, kind: channel.kind });
            }
            if channel.sensitive {
                events.push(ServerEvent::ChannelSensitiveSet { server: sid, channel: channel.id, sensitive: true });
            }
            if channel.is_restricted() {
                events.push(ServerEvent::ChannelAccessSet {
                    server: sid,
                    channel: channel.id,
                    view: channel.view_roles.clone(),
                    send: channel.send_roles.clone(),
                });
            }
        }
    }
    if perms.can_pin() {
        for pin in &state.server.pins {
            events.push(ServerEvent::MessagePin {
                server: sid,
                channel: pin.channel,
                message: pin.message,
                by: pin.by,
                at: pin.at,
                pinned: true,
            });
        }
    }
    if perms.allows(Permissions::MUTE_MEMBERS) {
        let moderated = state.server.server_muted.iter().chain(&state.server.server_deafened);
        let mut seen = std::collections::HashSet::new();
        for user in moderated {
            if !seen.insert(*user) {
                continue;
            }
            events.push(ServerEvent::VoiceModerate {
                server: sid,
                user: *user,
                muted: state.server.server_muted.contains(user),
                deafened: state.server.server_deafened.contains(user),
            });
        }
    }
    if perms.allows(Permissions::BAN_MEMBERS) {
        for user in &state.server.banned {
            events.push(match state.server.bans.get(user).filter(|b| b.until.is_some()) {
                Some(record) => ServerEvent::MemberBanUntil { server: sid, user: *user, at: record.at, until: record.until },
                None => ServerEvent::MemberBan { server: sid, user: *user },
            });
        }
    }
    if perms.allows(Permissions::MANAGE_ROLES) {
        for role in state.server.roles.iter().filter(|r| r.self_assignable || r.tag.is_some() || r.banner.is_some()) {
            events.push(ServerEvent::RoleUpdate { server: sid, role: role.clone() });
        }
    }
    let custom = state.server.emojis_shareable || state.server.soundboard_open;
    if custom && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::ExpressionSettings {
            server: sid,
            emojis_shareable: state.server.emojis_shareable,
            soundboard_open: state.server.soundboard_open,
        });
    }
    if state.server.sounds_shareable && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::SoundSharingSet { server: sid, shareable: true });
    }
    if state.server.activities_enabled && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::ActivitiesSet { server: sid, enabled: true });
    }
    if state.server.join_sounds_off && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::JoinSoundsAllowed { server: sid, allowed: false });
    }
    if state.server.tts_off && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::TtsAllowed { server: sid, allowed: false });
    }
    if state.server.upload_limit_mb.is_some() && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::UploadLimitSet { server: sid, megabytes: state.server.upload_limit_mb, at: state.server.upload_limit_since });
    }
    if state.server.tag.is_some() && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::ServerTagSet { server: sid, tag: state.server.tag.clone() });
    }
    let sharing = state.server.stickers_shareable || state.server.emoticons_shareable;
    if sharing && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::ExpressionSharingSet {
            server: sid,
            stickers: state.server.stickers_shareable,
            emoticons: state.server.emoticons_shareable,
        });
    }
    if state.server.public && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::PublicSet { server: sid, public: true });
    }
    let explicit = state.server.afk_disabled || state.server.afk_channel_id.is_some();
    if explicit && perms.allows(Permissions::MANAGE_SERVER) {
        events.push(ServerEvent::AfkChannelSet {
            server: sid,
            channel: state.server.afk_channel(),
        });
    }
    events.retain(|event| commy_core::action::authorized(&state.server, me, event));
    events
}


#[tauri::command]
async fn update_channel(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    name: String,
    retention_days: Option<u32>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::manage::update_channel(state, perms, cid, &name, retention_days))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

const MESH_HEAL_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

async fn run_mesh_healer(handle: tauri::AppHandle) {
    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    loop {
        let app = handle.state::<App>();
        if wake::is_resting(&app) {
            tokio::time::sleep(MESH_HEAL_EVERY).await;
            continue;
        }
        let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
        let targets: Vec<(ServerId, Vec<String>)> = {
            let servers = app.servers.lock_or_recover();
            servers
                .values()
                .map(|s| {
                    let peers = s
                        .profiles
                        .values()
                        .filter(|p| Some(p.id) != me)
                        .filter_map(|p| p.node.clone())
                        .collect();
                    (s.server.id, peers)
                })
                .collect()
        };
        let dials: Vec<_> = match app.net.lock().await.as_ref() {
            Some(node) => targets
                .into_iter()
                .filter(|(sid, peers)| !peers.is_empty() && node.neighbor_count(*sid) == 0)
                .map(|(sid, peers)| (sid, node.join_peers(sid, &peers)))
                .collect(),
            None => Vec::new(),
        };
        for (sid, dial) in dials {
            match tokio::time::timeout(std::time::Duration::from_secs(2), dial).await {
                Ok(Ok(n)) if n > 0 => tracing::info!("server {sid} has no neighbors, re-dialing {n} members"),
                Ok(Ok(_)) => {}
                Ok(Err(e)) => tracing::debug!("re-dial for {sid} failed: {e}"),
                Err(_) => tracing::debug!("re-dial for {sid} is still in progress"),
            }
        }
        tokio::time::sleep(MESH_HEAL_EVERY).await;
    }
}

const RETENTION_PRUNE_EVERY: std::time::Duration = std::time::Duration::from_secs(600);

async fn run_retention_pruner(handle: tauri::AppHandle) {
    loop {
        trim_history(&handle);
        tokio::time::sleep(RETENTION_PRUNE_EVERY).await;
    }
}

fn trim_history(handle: &tauri::AppHandle) {
    let app = handle.state::<App>();
    let storage = app.storage.lock_or_recover().clone();
    let pruned: Vec<ServerId> = {
        let mut servers = app.servers.lock_or_recover();
        let now = chrono::Utc::now();
        servers
            .values_mut()
            .filter_map(|s| {
                let floor = storage.floor(s.server.id, now);
                let removed = s.prune_expired(now) + s.roll_off(floor);
                (removed > 0).then_some(s.server.id)
            })
            .collect()
    };
    for sid in pruned {
        app.persist_server(sid);
        let _ = handle.emit("server-event", &sid.to_string());
    }
}

#[tauri::command]
fn get_storage_settings(app: tauri::State<'_, App>) -> storage::StorageSettings {
    app.storage.lock_or_recover().clone()
}

#[tauri::command]
fn set_history_window(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: Option<String>,
    keep: Option<String>,
) -> CmdResult<storage::StorageSettings> {
    let server: Option<ServerId> = server_id.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let window = keep
        .as_deref()
        .map(|raw| storage::KeepWindow::parse(raw).ok_or("unknown history window"))
        .transpose()?;
    let settings = {
        let mut storage = app.storage.lock_or_recover();
        storage.set(server, window)?;
        storage.clone()
    };
    app.persist_storage();
    trim_history(&handle);
    Ok(settings)
}

#[tauri::command]
fn set_store_for_others(app: tauri::State<'_, App>, mb: u32) -> CmdResult<storage::StorageSettings> {
    let settings = {
        let mut storage = app.storage.lock_or_recover();
        storage.set_store_for_others(mb)?;
        storage.clone()
    };
    app.persist_storage();
    Ok(settings)
}

fn forget_history_window(app: &App, sid: ServerId) {
    if app.storage.lock_or_recover().forget(sid) {
        app.persist_storage();
    }
}

#[tauri::command]
async fn set_afk_channel(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let channel: Option<ChannelId> =
        channel_id.as_deref().filter(|c| !c.is_empty()).map(str::parse).transpose().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::afk_channel(state, perms, channel))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    refresh_forced_voice(&app, &handle);
    Ok(())
}

#[tauri::command]
async fn create_channel(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
    kind: String,
    parent_id: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let parent = parent_id.and_then(|p| p.parse::<ChannelId>().ok());
    let event = managed(&app, sid, me.id, |state, perms| view::manage::create_channel(state, perms, &name, &kind, parent))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn delete_channel(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::manage::delete_channel(state, perms, cid))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn kick_member(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let target: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::kick(state, perms, target))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn leave_server(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;

    broadcast_event(&app, sid, ServerEvent::MemberLeave { server: sid, user: me.id })
    .await;
    leave_server_topic(&app, sid).await;
    forget_server_locally(&app, sid);
    drop_worn_tag_of(&app, &handle, sid, Sharing::Shared).await;
    entry_list::record_leave(&app, sid);
    entry_list::schedule(&handle);
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

pub(crate) async fn leave_without_trace(app: &App, handle: &tauri::AppHandle, sid: ServerId) {
    end_voice_in(app, sid);
    leave_server_topic(app, sid).await;
    forget_server_locally(app, sid);
    entry_list::record_leave(app, sid);
    entry_list::schedule(handle);
    let _ = handle.emit("servers-changed", ());
}

pub(crate) async fn leave_from_another_device(app: &App, handle: &tauri::AppHandle, sid: ServerId) {
    end_voice_in(app, sid);
    leave_server_topic(app, sid).await;
    forget_server_locally(app, sid);
    drop_worn_tag_of(app, handle, sid, Sharing::ThisDevice).await;
}

fn own_leave_elsewhere(event: &ServerEvent, action: Option<&commy_core::Action>, me: Option<UserId>) -> Option<i64> {
    let me = me?;
    let action = action.filter(|a| a.by == me)?;
    matches!(event, ServerEvent::MemberLeave { user, .. } if *user == me).then_some(action.at)
}

async fn follow_own_leave(app: &App, handle: &tauri::AppHandle, sid: ServerId, at: i64) {
    if !entry_list::joined_here_before(app, sid, at) {
        return;
    }
    leave_from_another_device(app, handle, sid).await;
    entry_list::record_removal(app, sid, Some(at));
    entry_list::schedule(handle);
    community_sync::refresh_soon(handle);
    let _ = handle.emit("servers-changed", ());
}

async fn leave_server_topic(app: &App, sid: ServerId) {
    let mut net = app.net.lock().await;
    if let Some(node) = net.as_mut() {
        node.leave_server(sid);
    }
}

fn forget_server_locally(app: &App, sid: ServerId) -> Option<ServerState> {
    let removed = app.servers.lock_or_recover().remove(&sid);
    app.invites.lock_or_recover().remove(&sid);
    forget_server_outbox(app, sid);
    forget_history_window(app, sid);
    if let Some(dir) = app.data_dir() {
        let _ = persist::delete_server(dir, sid);
    }
    removed
}

fn forget_server_outbox(app: &App, sid: ServerId) {
    app.catchup.lock_or_recover().forget_server(sid);
    app.set_awaiting_snapshot(sid, false);
    if app.outbox.lock_or_recover().forget_server(sid) {
        app.persist_outbox();
    }
}

#[tauri::command]
async fn update_profile(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    username: Option<String>,
    display_name: Option<String>,
    custom_status: Option<String>,
    presence: String,
    status_emoji: Option<String>,
) -> CmdResult<UserProfile> {
    let username = view::profile::new_username(username)?;
    let presence = view::profile::presence(&presence)?;
    let status_emoji = match view::profile::status_emoji(status_emoji)? {
        Some(Some(emoji)) => Some(Some(carry_profile_emojis(&app, emoji).await)),
        other => other,
    };
    let custom_status = match view::profile::status_text(custom_status) {
        Some(status) => Some(carry_profile_emojis(&app, status).await),
        None => None,
    };
    let edit = view::profile::ProfileEdit { username, display_name: view::profile::display_name(display_name), custom_status, presence, status_emoji };
    let still_away = app.auto_idle.load(std::sync::atomic::Ordering::Relaxed) && presence == Presence::Idle;
    let profile = edit_profile(&app, |profile| view::profile::apply_edit(profile, edit))?;
    app.auto_idle.store(still_away, std::sync::atomic::Ordering::Relaxed);
    publish_shared_profile(&app, &handle, &profile).await;
    Ok(profile)
}

#[tauri::command]
async fn set_pronouns(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    pronouns: Option<String>,
) -> CmdResult<VoiceSettings> {
    let me = current_profile(&app)?;
    let cleaned = view::profile::pronouns(pronouns.as_deref())?;
    let settings = app.update_voice(|voice| voice.pronouns = cleaned.clone());
    if !app.safety.lock_or_recover().profile_policy.shows_details_to_servers() {
        return Ok(settings);
    }
    let server_ids: Vec<ServerId> = app.servers.lock_or_recover().keys().copied().collect();
    for sid in server_ids {
        let event = ServerEvent::PronounsSet { server: sid, user: me.id, pronouns: cleaned.clone() };
        let _ = apply_and_broadcast(&app, &handle, sid, event).await;
    }
    let _ = handle.emit("servers-changed", ());
    Ok(settings)
}

#[tauri::command]
fn set_icons(
    app: tauri::State<App>,
    handle: tauri::AppHandle,
    app_icon: String,
    tray_icon: String,
) -> CmdResult<VoiceSettings> {
    if !app_icon::valid_choice("app", &app_icon) || !app_icon::valid_choice("tray", &tray_icon) {
        return Err("unknown icon".into());
    }
    let settings = app.update_voice(|voice| {
        voice.app_icon = app_icon.clone();
        voice.tray_icon = tray_icon.clone();
    });
    app_icon::apply(&handle, app.data_dir().map(|d| d.as_path()), &app_icon, &tray_icon);
    Ok(settings)
}

#[tauri::command]
async fn choose_custom_icon(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    target: String,
) -> CmdResult<Option<VoiceSettings>> {
    if !app_icon::TARGETS.contains(&target.as_str()) {
        return Err("unknown icon".into());
    }
    let filter = picker::Filter { label: "PNG image", extensions: &["png"] };
    let Some(picked) = picker::pick_file(&handle, "Choose an icon", Some(filter), MAX_PICKED_IMAGE_BYTES, IMAGE_TOO_LARGE).await? else {
        return Ok(None);
    };
    let bytes = picked.bytes;
    let dir = app.data_dir().cloned().ok_or("storage is not ready yet")?;
    app_icon::save_custom(&dir, &target, &bytes)?;
    let settings = app.update_voice(|voice| {
        if target == "app" {
            voice.app_icon = app_icon::CUSTOM.to_string();
        } else {
            voice.tray_icon = app_icon::CUSTOM.to_string();
        }
    });
    app_icon::apply(&handle, Some(dir.as_path()), &settings.app_icon, &settings.tray_icon);
    Ok(Some(settings))
}

#[tauri::command]
fn get_custom_icon(app: tauri::State<App>, target: String) -> Option<String> {
    let dir = app.data_dir()?;
    if !app_icon::TARGETS.contains(&target.as_str()) {
        return None;
    }
    let bytes = std::fs::read(app_icon::custom_path(dir, &target)).ok()?;
    Some(data_url("image/png", &bytes))
}

#[tauri::command]
fn set_window_title(handle: tauri::AppHandle, server: Option<String>) {
    let label = std::env::var("COMMY_INSTANCE_LABEL").ok();
    let base = instance::window_title(instance::TEST_BUILD, label.as_deref()).unwrap_or_else(|| "Commy".to_string());
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.set_title(&instance::server_window_title(&base, server.as_deref()));
    }
}

#[tauri::command]
fn has_custom_titlebar() -> bool {
    cfg!(windows)
}

#[cfg(desktop)]
#[tauri::command]
fn window_action(window: tauri::WebviewWindow, action: String) {
    match action.as_str() {
        "minimize" => {
            let _ = window.minimize();
        }
        "toggle-maximize" => {
            if window.is_maximized().unwrap_or(false) {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
        }
        "close" => {
            let _ = window.close();
        }
        "drag" => {
            let _ = window.start_dragging();
        }
        _ => {}
    }
}

#[cfg(mobile)]
#[tauri::command]
fn window_action(_action: String) {}

#[tauri::command]
async fn set_status_expiry(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    presence_until: Option<i64>,
    status_until: Option<i64>,
) -> CmdResult<VoiceSettings> {
    let now = chrono::Utc::now().timestamp();
    let settings = app.update_voice(|voice| {
        voice.presence_until = view::profile::future(presence_until, now);
        voice.status_until = view::profile::future(status_until, now);
    });
    let profile = {
        let mut guard = app.profile.lock_or_recover();
        match guard.as_mut() {
            Some(profile) if profile.presence_until != settings.presence_until => {
                profile.presence_until = settings.presence_until;
                Some(profile.clone())
            }
            _ => None,
        }
    };
    if let Some(profile) = profile {
        publish_profile(&app, &handle, &profile).await;
    }
    Ok(settings)
}

fn expired_status(voice: &VoiceSettings, now: i64) -> (bool, bool) {
    view::profile::expired(voice.presence_until, voice.status_until, now)
}

async fn run_status_expiry(handle: tauri::AppHandle) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        let app = handle.state::<App>();
        let now = chrono::Utc::now().timestamp();
        let (presence, status) = expired_status(&app.voice.lock_or_recover(), now);
        if !presence && !status {
            continue;
        }
        app.update_voice(|voice| {
            if presence {
                voice.presence_until = None;
            }
            if status {
                voice.status_until = None;
            }
        });
        let profile = {
            let mut guard = app.profile.lock_or_recover();
            let Some(profile) = guard.as_mut() else { continue };
            view::profile::expire(profile, presence, status);
            profile.clone()
        };
        publish_profile(&app, &handle, &profile).await;
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;
    use view::act::{edit_time_after_last_edit, sign_edit};

    #[test]
    fn only_known_people_can_be_messaged() {
        let app = App::default();
        let stranger = UserProfile::new("stranger");
        assert!(!known_user(&app, stranger.id), "an id nobody has seen is refused");
        app.dms.lock().unwrap().contacts.insert(stranger.id, stranger.clone());
        assert!(known_user(&app, stranger.id), "someone who has messaged you is known");
    }

    #[test]
    fn an_edit_is_dated_after_the_last_one_so_peers_take_it() {
        let identity = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(identity.public());
        let server = commy_core::Server::new("s", me.id);
        let (sid, channel) = (server.id, server.channels[0].id);
        let mut state = ServerState::new(server);
        state.profiles.insert(me.id, me.clone());
        let mut message = Message::new(channel, me.id, "first");
        message.sign(sid, &identity);
        state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
        let now = chrono::Utc::now();
        assert_eq!(edit_time_after_last_edit(&message, now), now, "never edited");

        let ahead = now + chrono::Duration::seconds(30);
        state.apply(message.edit_event(sid, "from the other device", ahead, &identity)).unwrap();
        let stored = state.message(message.id).unwrap().clone();
        let at = edit_time_after_last_edit(&stored, now);
        assert!(at > ahead);
        assert_eq!(state.apply(stored.edit_event(sid, "from here", at, &identity)), Ok(true));
        assert_eq!(state.message(message.id).unwrap().content, "from here");

        let last = state.message(message.id).unwrap().clone();
        let same = last.edited_at.unwrap();
        let again = last.edit_event(sid, "again", edit_time_after_last_edit(&last, same), &identity);
        assert_eq!(state.apply(again), Ok(true));
        assert_eq!(state.message(message.id).unwrap().content, "again");

        let later = same + chrono::Duration::seconds(1);
        assert_eq!(edit_time_after_last_edit(&last, later), later);
    }

    #[test]
    fn an_edit_is_refused_by_us_exactly_where_the_store_refuses_it() {
        let identity = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(identity.public());
        let server = commy_core::Server::new("s", me.id);
        let (sid, channel) = (server.id, server.channels[0].id);
        let mut state = ServerState::new(server);
        state.profiles.insert(me.id, me.clone());
        let mut message = Message::new(channel, me.id, "short");
        message.sign(sid, &identity);
        state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();

        let now = chrono::Utc::now();
        let edit = |len: usize| sign_edit(sid, &message, "x".repeat(len), now, &identity);
        let longest = (0..4000).collect::<Vec<_>>().partition_point(|&len| edit(len).is_ok()) - 1;
        let fits = edit(longest).unwrap();
        let gossip = |event: &ServerEvent| commy_net::protocol::gossip_size(&WirePayload::Event(event.clone()));
        assert!(gossip(&fits) <= commy_net::protocol::MAX_GOSSIP_BYTES);
        assert_eq!(state.clone().apply(fits), Ok(true));

        assert_eq!(edit(longest + 1), Err("that edit is too long; try shortening it".to_string()));
        let over = message.edit_event(sid, "x".repeat(longest + 1), now, &identity);
        assert!(gossip(&over) <= commy_net::protocol::MAX_GOSSIP_BYTES);
        assert_eq!(state.apply(over), Err(StoreError::TooLarge));
    }
}

#[cfg(test)]
mod dm_send_tests {
    use super::*;
    use crate::catchup::TestHandle;
    use std::sync::Arc;
    use std::time::Instant;

    fn signed_in() -> (Arc<App>, UserProfile) {
        let app = Arc::new(App::default());
        let identity = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(identity.public());
        *app.profile.lock().unwrap() = Some(me.clone());
        *app.identity.lock().unwrap() = Some(identity);
        (app, me)
    }

    fn event_names(handle: &TestHandle) -> Vec<String> {
        handle.take_events().into_iter().map(|(name, _)| name).collect()
    }

    #[tokio::test]
    async fn a_dm_shows_as_waiting_while_the_friend_is_still_being_reached() {
        let (app, me) = signed_in();
        let handle = TestHandle::new(app.clone());
        let partner = UserId::new();
        let message = DmMessage::new(me.id, partner, "are you there?");
        let id = message.id;

        let view = post_dm_with(&handle, &me, partner, message, |envelope: DmEnvelope| {
            assert_eq!(envelope.message.id, id);
            assert!(app.outbox.lock().unwrap().pending_dms(partner).contains(&id));
            assert!(app.dms.lock().unwrap().post(partner, id).is_some());
            assert_eq!(event_names(&handle), vec!["dm-sending"]);
            async { true }
        })
        .await
        .unwrap()
        .unwrap();

        assert!(!view.pending);
        assert!(!app.outbox.lock().unwrap().has_dms(partner));
        assert!(app.dm_backoff.lock().unwrap().due(partner, Instant::now()));
        assert_eq!(event_names(&handle), vec!["dm-changed"]);
    }

    #[tokio::test]
    async fn a_dm_to_an_offline_friend_stays_waiting_in_the_outbox() {
        let (app, me) = signed_in();
        let handle = TestHandle::new(app.clone());
        let partner = UserId::new();
        let message = DmMessage::new(me.id, partner, "see you later");
        let id = message.id;

        let view = post_dm_with(&handle, &me, partner, message, |_| async { false }).await.unwrap().unwrap();

        assert!(view.pending);
        assert_eq!(app.outbox.lock().unwrap().dm_queue(partner), vec![id]);
        assert!(!app.dm_backoff.lock().unwrap().due(partner, Instant::now()));
        assert_eq!(event_names(&handle), vec!["dm-sending", "dm-changed"]);
    }

    #[tokio::test]
    async fn a_dm_behind_waiting_ones_queues_without_jumping_ahead() {
        let (app, me) = signed_in();
        let handle = TestHandle::new(app.clone());
        let partner = UserId::new();
        let first = DmMessage::new(me.id, partner, "first");
        let first_id = first.id;
        post_dm_with(&handle, &me, partner, first, |_| async { false }).await.unwrap();
        handle.take_events();

        let second = DmMessage::new(me.id, partner, "second");
        let second_id = second.id;
        let view = post_dm_with(&handle, &me, partner, second, |_| async { panic!("sent ahead of the queue") })
            .await
            .unwrap()
            .unwrap();

        assert!(view.pending);
        assert_eq!(app.outbox.lock().unwrap().dm_queue(partner), vec![first_id, second_id]);
        assert_eq!(event_names(&handle), vec!["dm-sending", "dm-changed"]);
    }

    #[tokio::test]
    async fn a_group_invite_goes_out_at_once_even_behind_waiting_dms() {
        let (app, me) = signed_in();
        let handle = TestHandle::new(app.clone());
        let partner = UserId::new();
        let first = DmMessage::new(me.id, partner, "first");
        let first_id = first.id;
        post_dm_with(&handle, &me, partner, first, |_| async { false }).await.unwrap();

        let invite = commy_view::dms::group_invite(me.id, partner, "ticket".into(), None);
        let sent = std::sync::Mutex::new(Vec::new());
        post_dm_with(&handle, &me, partner, invite.clone(), |envelope: DmEnvelope| {
            sent.lock().unwrap().push(envelope.message.id);
            async { true }
        })
        .await
        .unwrap();

        assert_eq!(*sent.lock().unwrap(), vec![invite.id]);
        assert_eq!(app.outbox.lock().unwrap().dm_queue(partner), vec![first_id]);
    }
}

#[cfg(test)]
mod own_server_tests {
    use super::*;

    #[tokio::test]
    async fn our_entry_and_announcement_take_a_key_settled_while_connecting() {
        let nanos = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join("commy-own-server-tests").join(format!("{nanos:x}"));
        std::fs::create_dir_all(&dir).unwrap();
        let write_key = |identity: &Identity| {
            let hex = data_encoding::HEXLOWER.encode(&identity.to_bytes());
            std::fs::write(dir.join(commy_core::identity::IDENTITY_FILE), hex).unwrap();
        };
        let held = Identity::generate();
        write_key(&held);
        let app = App::default();
        app.data_dir.set(dir.clone()).unwrap();
        *app.profile.lock().unwrap() = Some(UserProfile::new("me"));
        app.reload_identity().unwrap();
        app.mark_key_unsettled();
        app.hold_key(std::time::Instant::now() + KEY_SETTLE_MAX);
        assert_eq!(app.announced(current_profile(&app).unwrap()).identity, None);

        let account = Identity::generate();
        let joining = async {
            write_key(&account);
            let swap = app.signing.write().await;
            settle::settle_loaded_key(&app, &swap).unwrap();
            Ok(())
        };
        let sid = ServerId::new();
        let (state, profile, signing) = own_server_state(&app, sid, "s", joining).await.unwrap();
        assert_eq!(state.server.id, sid);
        assert_eq!(state.identity_of(profile.id), Some(account.public()));
        assert_eq!(app.announced(profile).identity, Some(account.public()));
        assert!(app.signing.try_write().is_err());
        drop(signing);
        assert!(app.signing.try_write().is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod join_tests {
    use super::*;
    use crate::catchup::TestHandle;
    use std::sync::Arc;

    #[tokio::test]
    async fn joining_while_nobody_is_online_does_not_wait_for_peers() {
        let (mut host, _, _, _) = CommyNode::spawn(None).await.unwrap();
        let sid = ServerId::new();
        let ticket = tokio::time::timeout(std::time::Duration::from_secs(30), host.host_server(sid, "s", None)).await.unwrap().unwrap();
        host.shutdown().await.ok();
        let (node, _, _, _) = CommyNode::spawn(None).await.unwrap();
        let app = Arc::new(App::default());
        let identity = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(identity.public());
        *app.profile.lock().unwrap() = Some(me);
        *app.identity.lock().unwrap() = Some(identity);
        *app.net.lock().await = Some(node);
        let started = std::time::Instant::now();
        let joined = join_ticket(&app, &TestHandle::new(app.clone()), ticket).await;
        assert!(joined.is_ok(), "{joined:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "took {:?}", started.elapsed());
        assert!(app.awaits_snapshot(sid));
        assert!(app.net.try_lock().is_ok(), "the network is free for other work");
    }
}

#[cfg(test)]
mod removal_tests {
    use super::*;

    #[test]
    fn only_a_ban_or_someone_elses_removal_of_me_counts_as_being_put_out() {
        let (sid, me, owner, friend) = (ServerId::new(), UserId::new(), UserId::new(), UserId::new());
        let by = |who: UserId| commy_core::Action { by: who, at: 0, sig: Identity::generate().sign(b"x") };
        let leave = |user| ServerEvent::MemberLeave { server: sid, user };
        let ban = |user| ServerEvent::MemberBan { server: sid, user };
        assert_eq!(removal_of_me(&leave(me), Some(&by(owner)), Some(me)), Some("kicked"));
        assert_eq!(removal_of_me(&ban(me), Some(&by(owner)), Some(me)), Some("banned"));
        assert_eq!(removal_of_me(&leave(me), Some(&by(me)), Some(me)), None, "we left from another device");
        assert_eq!(removal_of_me(&leave(me), None, Some(me)), None);
        assert_eq!(removal_of_me(&leave(friend), Some(&by(owner)), Some(me)), None);
        assert_eq!(removal_of_me(&ban(friend), Some(&by(owner)), Some(me)), None);
        assert_eq!(removal_of_me(&leave(me), Some(&by(owner)), None), None);
    }

    #[test]
    fn a_leave_signed_by_me_on_another_device_is_followed_here() {
        let (sid, me, owner, friend) = (ServerId::new(), UserId::new(), UserId::new(), UserId::new());
        let by = |who: UserId| commy_core::Action { by: who, at: 1_700_000_000_000, sig: Identity::generate().sign(b"x") };
        let leave = |user| ServerEvent::MemberLeave { server: sid, user };
        assert_eq!(own_leave_elsewhere(&leave(me), Some(&by(me)), Some(me)), Some(1_700_000_000_000));
        assert_eq!(own_leave_elsewhere(&leave(me), Some(&by(owner)), Some(me)), None, "a kick has its own notice");
        assert_eq!(own_leave_elsewhere(&leave(me), None, Some(me)), None, "unsigned leaves prove nothing");
        assert_eq!(own_leave_elsewhere(&leave(friend), Some(&by(friend)), Some(me)), None);
        assert_eq!(own_leave_elsewhere(&leave(me), Some(&by(me)), None), None);
    }
}

#[cfg(test)]
mod placeholder_tests {
    use super::*;

    #[test]
    fn a_copy_waiting_for_its_snapshot_announces_no_channels_even_for_its_owner() {
        let identity = Identity::generate();
        let mut me = UserProfile::new("me");
        me.identity = Some(identity.public());
        let server = commy_core::Server::new("s", me.id);
        let sid = server.id;
        let mut state = ServerState::new(server);
        state.profiles.insert(me.id, me.clone());
        let app = App::default();
        *app.profile.lock().unwrap() = Some(me.clone());
        *app.identity.lock().unwrap() = Some(identity.clone());
        app.servers.lock().unwrap().insert(sid, state);
        let mut ticket = ServerTicket::new(sid, "s", [7; 32], vec![]);
        ticket.owner = Some((me.id, identity.public()));
        app.invites.lock().unwrap().insert(sid, ticket.encode());

        app.set_awaiting_snapshot(sid, true);
        assert!(invite_names_me_owner(&app, sid, me.id));
        assert!(structure_announcements(&app, sid, me.id).is_empty());
        let relayed_only = neighbor_announcements(&app, sid, me.id);
        assert!(relayed_only.is_empty(), "{relayed_only:?}");

        app.set_awaiting_snapshot(sid, false);
        let settled = structure_announcements(&app, sid, me.id);
        assert!(settled.iter().any(|e| matches!(e, ServerEvent::ChannelCreate { .. })));
    }

    #[tokio::test]
    async fn joining_holds_no_made_up_channels_while_the_snapshot_is_on_its_way() {
        let app = App::default();
        *app.profile.lock().unwrap() = Some(UserProfile::new("me"));
        let (state, _, signing) = own_server_state(&app, ServerId::new(), "Joined", async { Ok(()) }).await.unwrap();
        drop(signing);
        assert!(state.server.channels.is_empty());
        assert_eq!(state.server.afk_channel(), None);
        assert_eq!(state.server.name, "Joined");
    }

    #[test]
    fn a_placeholder_naming_us_owner_grants_nothing_over_others() {
        let member = |name: &str| {
            let identity = Identity::generate();
            let mut profile = UserProfile::new(name);
            profile.identity = Some(identity.public());
            (profile, identity)
        };
        let ((me, my_key), (other, other_key)) = (member("me"), member("other"));
        let server = commy_core::Server::new("s", me.id);
        let (sid, channel) = (server.id, server.channels[0].id);
        let mut state = ServerState::new(server);
        state.profiles.insert(me.id, me.clone());
        state.apply(ServerEvent::MemberJoin { server: sid, profile: other.clone() }).unwrap();
        let post = |author: &UserProfile, key: &Identity| {
            let mut message = Message::new(channel, author.id, "hi");
            message.sign(sid, key);
            message
        };
        let (ours, theirs) = (post(&me, &my_key), post(&other, &other_key));
        for message in [&ours, &theirs] {
            state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
        }
        let app = App::default();
        app.servers.lock().unwrap().insert(sid, state.clone());
        app.set_awaiting_snapshot(sid, true);

        assert_eq!(view::act::may_delete(&state, our_permissions(&app, &state, me.id), me.id, channel, ours.id), Ok(()));
        let refused = Err("you do not have permission to delete other people's messages".to_string());
        assert_eq!(view::act::may_delete(&state, our_permissions(&app, &state, me.id), me.id, channel, theirs.id), refused);
        let moderation = [
            Permissions::MANAGE_SERVER,
            Permissions::MANAGE_CHANNELS,
            Permissions::KICK_MEMBERS,
            Permissions::BAN_MEMBERS,
            Permissions::MUTE_MEMBERS,
            Permissions::MOVE_MEMBERS,
            Permissions::MANAGE_ROLES,
            Permissions::MANAGE_EXPRESSIONS,
            Permissions::MANAGE_EVENTS,
        ];
        for needed in moderation {
            assert!(require_permission(&app, &state, me.id, needed, "moderate").is_err(), "{needed:?}");
        }
        assert!(require_permission(&app, &state, me.id, Permissions::USE_SOUNDBOARD, "play").is_ok());
        let boop = view::expressions::NewSound { name: "boop", blob: String::new(), volume: None, emoji: None };
        assert!(view::expressions::add_sound(&state, our_permissions(&app, &state, me.id), me.id, boop).is_err());
        let structural = |events: Vec<ServerEvent>| {
            events.iter().any(|e| matches!(e, ServerEvent::ChannelCreate { .. } | ServerEvent::AfkChannelSet { .. }))
        };
        assert!(!structural(structure_announcements(&app, sid, me.id)));

        app.set_awaiting_snapshot(sid, false);
        assert_eq!(view::act::may_delete(&state, our_permissions(&app, &state, me.id), me.id, channel, theirs.id), Ok(()));
        for needed in moderation {
            assert!(require_permission(&app, &state, me.id, needed, "moderate").is_ok(), "{needed:?}");
        }
        assert!(structural(structure_announcements(&app, sid, me.id)));
    }

    #[test]
    fn a_plain_member_re_announces_only_what_it_may_change() {
        let owner = UserProfile::new("owner");
        let mut server = commy_core::Server::new("s", owner.id);
        server.emojis.push(commy_core::server::CustomEmoji { name: "wave".into(), blob: format!("{}@{}", "a1".repeat(32), "b2".repeat(32)) });
        server.events.push(commy_core::server::ScheduledEvent {
            id: "night".into(),
            title: "Game night".into(),
            description: String::new(),
            start: chrono::Utc::now(),
            end: None,
            channel: None,
            creator: owner.id,
            rsvps: vec![(owner.id, commy_core::server::Rsvp::Going)],
        });
        let sid = server.id;
        let mut state = ServerState::new(server);
        state.profiles.insert(owner.id, owner.clone());
        let me = UserProfile::new("me");
        state.apply(ServerEvent::MemberJoin { server: sid, profile: me.clone() }).unwrap();
        state.apply(ServerEvent::EventRsvp { server: sid, event: "night".into(), user: me.id, rsvp: Some(commy_core::server::Rsvp::Interested) }).unwrap();
        let app = App::default();
        app.servers.lock().unwrap().insert(sid, state.clone());
        app.set_awaiting_snapshot(sid, false);

        let mine = structure_announcements(&app, sid, me.id);
        assert!(mine.iter().all(|e| commy_core::action::authorized(&state.server, me.id, e)), "{mine:?}");
        assert!(mine.iter().any(|e| matches!(e, ServerEvent::EventRsvp { user, .. } if *user == me.id)));
        assert!(!mine.iter().any(|e| matches!(e, ServerEvent::EmojiAdd { .. } | ServerEvent::EventUpsert { .. })));
        assert!(!mine.iter().any(|e| matches!(e, ServerEvent::EventRsvp { user, .. } if *user == owner.id)));

        let theirs = structure_announcements(&app, sid, owner.id);
        assert!(theirs.iter().all(|e| commy_core::action::authorized(&state.server, owner.id, e)), "{theirs:?}");
        assert!(theirs.iter().any(|e| matches!(e, ServerEvent::EmojiAdd { .. })));
        assert!(theirs.iter().any(|e| matches!(e, ServerEvent::EventUpsert { .. })));
    }
}

#[cfg(test)]
mod shared_image_tests {
    use super::*;

    #[test]
    fn members_pass_on_signed_changes_as_their_authors_signed_them() {
        let owner_key = Identity::generate();
        let mut owner = UserProfile::new("owner");
        owner.identity = Some(owner_key.public());
        let member_key = Identity::generate();
        let mut member = UserProfile::new("member");
        member.identity = Some(member_key.public());
        let server = commy_core::Server::new("s", owner.id);
        let sid = server.id;
        let mut state = ServerState::new(server);
        state.profiles.insert(owner.id, owner.clone());
        state.apply(ServerEvent::MemberJoin { server: sid, profile: member.clone() }).unwrap();
        let emoji = commy_core::server::CustomEmoji { name: "wave".into(), blob: format!("{}@{}", "b".repeat(52), "0".repeat(64)) };
        let add = SignedEvent::sign(sid, owner.id, 1_000, ServerEvent::EmojiAdd { server: sid, emoji }, &owner_key);
        state.apply_signed(&add).unwrap();

        let app = App::default();
        app.servers.lock().unwrap().insert(sid, state);
        *app.profile.lock().unwrap() = Some(member.clone());
        *app.identity.lock().unwrap() = Some(member_key);
        let relayed: Vec<SignedEvent> = neighbor_announcements(&app, sid, member.id)
            .into_iter()
            .filter_map(|p| match p {
                WirePayload::Signed(signed) if matches!(signed.event, ServerEvent::EmojiAdd { .. }) => Some(signed),
                _ => None,
            })
            .collect();
        assert_eq!(relayed, vec![add.clone()], "the owner's own signature, once");

        *app.profile.lock().unwrap() = Some(owner.clone());
        *app.identity.lock().unwrap() = Some(owner_key);
        let emojis = neighbor_announcements(&app, sid, owner.id)
            .into_iter()
            .filter(|p| matches!(p, WirePayload::Signed(s) if matches!(s.event, ServerEvent::EmojiAdd { .. })))
            .count();
        assert_eq!(emojis, 1, "what we hold signed is not signed again");
    }
}

#[cfg(test)]
mod status_expiry_tests {
    use super::*;

    #[test]
    fn only_past_deadlines_expire() {
        let mut voice = VoiceSettings::default();
        assert_eq!(expired_status(&voice, 100), (false, false));
        voice.presence_until = Some(100);
        voice.status_until = Some(200);
        assert_eq!(expired_status(&voice, 150), (true, false));
        assert_eq!(expired_status(&voice, 200), (true, true));
    }
}

#[cfg(mobile)]
fn register_hotkeys(_handle: &tauri::AppHandle, _voice: &VoiceSettings) {}

#[cfg(desktop)]
fn register_hotkeys(handle: &tauri::AppHandle, voice: &VoiceSettings) {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let shortcuts = handle.global_shortcut();
    let _ = shortcuts.unregister_all();
    let mut taken = Vec::new();
    let overlay = &voice.overlay;
    let mut wanted: Vec<&str> = Vec::new();
    if overlay.enabled {
        wanted.extend([overlay.toggle_hotkey.as_str(), overlay.chat_hotkey.as_str()]);
    }
    let keys = voice.voice_keys();
    wanted.extend(keys.registered());
    for key in wanted {
        if let Err(e) = shortcuts.register(key) {
            tracing::warn!("could not register hotkey {key}: {e}");
            taken.push(key.to_string());
        }
    }
    *handle.state::<App>().overlay_hotkeys_taken.lock_or_recover() = taken;
}

fn taken_hotkeys(app: &App, keys: &[&str]) -> Vec<String> {
    let taken = app.overlay_hotkeys_taken.lock_or_recover();
    keys.iter().filter(|k| taken.iter().any(|t| t.eq_ignore_ascii_case(k))).map(|k| k.to_string()).collect()
}

#[tauri::command]
fn overlay_hotkey_problems(app: tauri::State<'_, App>) -> Vec<String> {
    let overlay = app.voice.lock_or_recover().overlay.clone();
    taken_hotkeys(&app, &[&overlay.toggle_hotkey, &overlay.chat_hotkey])
}

#[tauri::command]
fn voice_hotkey_problems(app: tauri::State<'_, App>) -> Vec<String> {
    let keys = app.voice.lock_or_recover().voice_keys();
    taken_hotkeys(&app, &keys.registered())
}

#[cfg(desktop)]
fn hotkey_id(key: &str) -> Option<u32> {
    key.parse::<tauri_plugin_global_shortcut::Shortcut>().ok().map(|s| s.id())
}

#[cfg(desktop)]
fn on_hotkey(handle: &tauri::AppHandle, id: u32, pressed: bool) {
    let app = handle.state::<App>();
    let voice = app.voice.lock_or_recover().clone();
    let keys = voice.voice_keys();
    if keys.talk.as_deref().and_then(hotkey_id) == Some(id) {
        set_talk_key(handle, pressed, voice.talk_release_ms);
    } else if !pressed {
    } else if keys.mute.as_deref().and_then(hotkey_id) == Some(id) {
        let handle = handle.clone();
        account_session::spawn(async move {
            let app = handle.state::<App>();
            let muted = !app.voice.lock_or_recover().muted;
            match set_muted(app, handle.clone(), muted).await {
                Ok(snapshot) => emit_voice_settings(&handle, &snapshot),
                Err(e) => tracing::warn!("mute hotkey: {e}"),
            }
        });
    } else if keys.deafen.as_deref().and_then(hotkey_id) == Some(id) {
        let handle = handle.clone();
        account_session::spawn(async move {
            let app = handle.state::<App>();
            let deafened = !app.voice.lock_or_recover().deafened;
            match set_deafened(app, handle.clone(), deafened).await {
                Ok(snapshot) => emit_voice_settings(&handle, &snapshot),
                Err(e) => tracing::warn!("deafen hotkey: {e}"),
            }
        });
    } else {
        on_overlay_hotkey(handle, id);
    }
}

#[cfg(desktop)]
fn emit_voice_settings(handle: &tauri::AppHandle, voice: &VoiceSettings) {
    let _ = handle.emit("voice-settings-changed", voice);
}

fn set_talk_key(handle: &tauri::AppHandle, pressed: bool, release_ms: u32) {
    let app = handle.state::<App>();
    let press = app.talk_press.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    if pressed {
        app.processor.lock_or_recover().set_talk_key_down(true);
        let _ = handle.emit("talk-key", true);
        return;
    }
    let handle = handle.clone();
    account_session::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(release_ms as u64)).await;
        let app = handle.state::<App>();
        if app.talk_press.load(std::sync::atomic::Ordering::SeqCst) != press {
            return;
        }
        app.processor.lock_or_recover().set_talk_key_down(false);
        let _ = handle.emit("talk-key", false);
    });
}

#[tauri::command]
fn press_talk(handle: tauri::AppHandle, pressed: bool) {
    let voice = handle.state::<App>().voice.lock_or_recover().clone();
    if voice.input_mode == voice_keys::InputMode::PushToTalk || !pressed {
        set_talk_key(&handle, pressed, voice.talk_release_ms);
    }
}

#[tauri::command]
fn set_input_mode(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    mode: String,
    talk_key: String,
    release_ms: u32,
) -> CmdResult<VoiceSettings> {
    let mode = voice_keys::InputMode::parse(&mode).ok_or("unknown input mode")?;
    let talk_key = talk_key.trim().to_string();
    if cfg!(desktop) && !overlay::valid_hotkey(&talk_key) {
        return Err(format!("{talk_key} is not a key Commy can use for push to talk"));
    }
    let snapshot = app.update_voice(|voice| {
        voice.input_mode = mode;
        voice.talk_key = talk_key;
        voice.talk_release_ms = voice_keys::clamp_release_ms(release_ms);
    });
    if let Some(clash) = voice_keys::clashing(&all_hotkeys(&snapshot)) {
        return Err(format!("{clash} is already used by another Commy hotkey"));
    }
    let _ = app.talk_press.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    app.processor.lock_or_recover().set_push_to_talk(mode == voice_keys::InputMode::PushToTalk);
    register_hotkeys(&handle, &snapshot);
    Ok(snapshot)
}

fn all_hotkeys(voice: &VoiceSettings) -> Vec<String> {
    let mut keys: Vec<String> = voice.voice_keys().registered().into_iter().map(str::to_string).collect();
    if voice.overlay.enabled {
        keys.extend([voice.overlay.toggle_hotkey.clone(), voice.overlay.chat_hotkey.clone()]);
    }
    keys
}

#[tauri::command]
fn set_voice_hotkeys(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    mute: String,
    deafen: String,
) -> CmdResult<VoiceSettings> {
    let mute = voice_keys::validate_optional_hotkey(&mute, "mute")?;
    let deafen = voice_keys::validate_optional_hotkey(&deafen, "deafen")?;
    let snapshot = app.update_voice(|voice| {
        voice.mute_hotkey = mute;
        voice.deafen_hotkey = deafen;
    });
    if let Some(clash) = voice_keys::clashing(&all_hotkeys(&snapshot)) {
        return Err(format!("{clash} is already used by another Commy hotkey"));
    }
    register_hotkeys(&handle, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
fn set_sensitivity(app: tauri::State<'_, App>, auto: bool, threshold_db: f32) -> VoiceSettings {
    let snapshot = app.update_voice(|voice| {
        voice.auto_sensitivity = auto;
        voice.sensitivity_db = voice_keys::clamp_sensitivity_db(threshold_db);
    });
    app.processor.lock_or_recover().set_sensitivity(snapshot.sensitivity());
    snapshot
}

#[tauri::command]
fn mic_level(app: tauri::State<'_, App>) -> f32 {
    let call_mic = app.voice_session.lock_or_recover().as_ref().map(VoiceSession::mic_open);
    let listening = call_mic.unwrap_or_else(|| app.mic_test.lock_or_recover().is_some());
    if listening {
        app.processor.lock_or_recover().last_level_db()
    } else {
        commy_audio::SILENCE_DB
    }
}

#[cfg(desktop)]
fn on_overlay_hotkey(handle: &tauri::AppHandle, id: u32) {
    let app = handle.state::<App>();
    let settings = app.voice.lock_or_recover().overlay.clone();
    if hotkey_id(&settings.toggle_hotkey) == Some(id) {
        let visible = !app.overlay_visible.load(std::sync::atomic::Ordering::Relaxed);
        tracing::info!("overlay hotkey: {}", if visible { "show" } else { "hide" });
        app.overlay_visible.store(visible, std::sync::atomic::Ordering::Relaxed);
        overlay::refresh(handle);
    } else if hotkey_id(&settings.chat_hotkey) == Some(id) {
        let settings = app.update_voice(|voice| voice.overlay.show_chat = !voice.overlay.show_chat).overlay;
        overlay::refresh(handle);
        let _ = handle.emit("overlay-settings-changed", &settings);
    }
}

#[tauri::command]
fn get_overlay_settings(app: tauri::State<'_, App>) -> overlay::OverlaySettings {
    app.voice.lock_or_recover().overlay.clone()
}

#[tauri::command]
async fn set_overlay_settings(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    settings: overlay::OverlaySettings,
) -> CmdResult<overlay::OverlaySettings> {
    let settings = settings.sanitized();
    for key in [&settings.toggle_hotkey, &settings.chat_hotkey] {
        if !overlay::valid_hotkey(key) {
            return Err(format!("{key} is not a hotkey Commy can use"));
        }
    }
    if settings.toggle_hotkey.eq_ignore_ascii_case(&settings.chat_hotkey) {
        return Err("the two overlay hotkeys must be different".into());
    }
    let voice = app.update_voice(|voice| voice.overlay = settings.clone());
    if let Some(clash) = voice_keys::clashing(&all_hotkeys(&voice)) {
        return Err(format!("{clash} is already used by another Commy hotkey"));
    }
    if settings.enabled {
        app.overlay_visible.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    register_hotkeys(&handle, &voice);
    overlay::refresh(&handle);
    Ok(settings)
}

#[tauri::command]
fn preview_overlay(app: tauri::State<'_, App>, handle: tauri::AppHandle) {
    use std::sync::atomic::Ordering::Relaxed;
    if !app.voice.lock_or_recover().overlay.enabled {
        return;
    }
    app.overlay_preview.store(true, Relaxed);
    overlay::refresh(&handle);
    account_session::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        handle.state::<App>().overlay_preview.store(false, Relaxed);
        overlay::refresh(&handle);
    });
}

#[tauri::command]
async fn set_profile_look(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    avatar_border: Option<String>,
    card_effect: Option<String>,
) -> CmdResult<UserProfile> {
    let look = view::profile::look(avatar_border.as_deref(), card_effect.as_deref())?;
    let profile = edit_profile(&app, |profile| view::profile::apply_look(profile, look))?;
    publish_shared_profile(&app, &handle, &profile).await;
    Ok(profile)
}

#[tauri::command]
async fn set_about(app: tauri::State<'_, App>, handle: tauri::AppHandle, about: String) -> CmdResult<UserProfile> {
    let about = carry_profile_emojis(&app, view::profile::about(&about)?).await;
    let profile = edit_profile(&app, |profile| profile.about = (!about.is_empty()).then_some(about))?;
    publish_shared_profile(&app, &handle, &profile).await;
    Ok(profile)
}

const SERVER_IMAGE_DIR: &str = "server-images";
const MAX_SERVER_IMAGE_BYTES: usize = view::pictures::MAX_SERVER_IMAGE_BYTES;

fn server_image_path(app: &App, blob: &str) -> Option<std::path::PathBuf> {
    app.data_dir().map(|d| d.join(SERVER_IMAGE_DIR).join(format!("{blob}.img")))
}

#[tauri::command]
async fn set_server_image(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    which: String,
    data: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::manage::server_images(state, our_permissions(&app, state, me.id), &which, None)?;
    }
    let bytes = data.map(|b64| view::profile::server_picture_bytes(&which, &b64)).transpose()?;
    if which == "invite" && bytes.as_ref().is_some_and(|b| b.len() > invite_link::MAX_INVITE_BACKGROUND_BYTES) {
        return Err("invite backgrounds must be under 400 KB".into());
    }
    let image = match bytes {
        None => None,
        Some(bytes) => Some(store_shared_blob(&app, bytes).await?),
    };
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::manage::server_images(state, our_permissions(&app, state, me.id), &which, image)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

fn pictures_only_used_by(gone: &ServerState, app: &App) -> Vec<String> {
    let mut blobs = gone.own_picture_blobs();
    for state in app.servers.lock_or_recover().values() {
        let used = state.picture_blobs_in_use();
        blobs.retain(|blob| !used.contains(blob));
    }
    let profile = app.profile.lock_or_recover().as_ref().and_then(|p| serde_json::to_string(p).ok()).unwrap_or_default();
    let dms = serde_json::to_string(&*app.dms.lock_or_recover()).unwrap_or_default();
    blobs.retain(|blob| !profile.contains(blob.as_str()) && !dms.contains(blob.as_str()));
    blobs.into_iter().collect()
}

fn drop_pictures_of_deleted(app: &App, gone: &ServerState) {
    for blob in pictures_only_used_by(gone, app) {
        if let Some(path) = server_image_path(app, &blob) {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[tauri::command]
async fn fetch_server_image(app: tauri::State<'_, App>, image: String) -> CmdResult<String> {
    let bytes = server_image_bytes(&app, &image).await?;
    Ok(picture_data_url(&bytes))
}

pub(crate) fn picture_data_url(bytes: &[u8]) -> String {
    data_url(view::pictures::picture_mime(bytes), bytes)
}

pub(crate) async fn server_image_bytes(app: &App, image: &str) -> CmdResult<Vec<u8>> {
    let image = commy_core::server::ImageRef::parse(image).ok_or("bad image reference")?;
    let path = server_image_path(app, &image.blob);
    if let Some(bytes) = path.as_ref().and_then(|p| commy_core::at_rest::read(p).ok()) {
        return Ok(bytes);
    }
    let bytes = fetch_shared_image(app, &image, MAX_SERVER_IMAGE_BYTES as u64).await?;
    if bytes.len() > MAX_SERVER_IMAGE_BYTES || !view::pictures::is_server_picture(&bytes) {
        return Err("server image is not a valid picture".into());
    }
    if let Some(path) = &path {
        let _ = write_blob_cache(path, &bytes);
    }
    Ok(bytes)
}

fn manage_check(app: &App, sid: ServerId, user: UserId, needed: Permissions, action: &str) -> CmdResult<()> {
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    require_permission(app, state, user, needed, action)
}

#[tauri::command]
async fn set_server_afk_timeout(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    minutes: Option<u32>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::afk_timeout(state, perms, minutes))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_game_tags(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    tags: Vec<String>,
    meta: Option<Vec<commy_core::server::GameTagMeta>>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let meta = meta.unwrap_or_default();
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::game_tags(state, perms, &tags, &meta))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_rules(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, rules: Option<String>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::rules(state, perms, rules.as_deref()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_onboarding(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    onboarding: Option<commy_core::Onboarding>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::onboarding(state, perms, onboarding))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn answer_onboarding(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    grant: Vec<String>,
    revoke: Vec<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let parse = |ids: Vec<String>| ids.iter().map(|id| id.parse::<RoleId>().map_err(err_to_string)).collect::<CmdResult<Vec<RoleId>>>();
    let (grant, revoke) = (parse(grant)?, parse(revoke)?);
    for event in managed(&app, sid, me.id, |state, _| view::moderate::answer_onboarding(state, me.id, grant, revoke))? {
        apply_and_broadcast(&app, &handle, sid, event).await?;
    }
    Ok(())
}

#[tauri::command]
async fn accept_rules(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, _| view::moderate::accept_rules(state, me.id))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

fn require_can_view(state: &ServerState, user: UserId, channel: ChannelId) -> CmdResult<()> {
    view::act::can_view(state, user, channel)
}

fn require_not_timed_out(state: &ServerState, user: UserId) -> CmdResult<()> {
    view::act::not_timed_out(state, user, chrono::Utc::now())
}

fn require_can_post(app: &App, state: &ServerState, user: UserId, channel: ChannelId) -> CmdResult<()> {
    view::act::can_post(state, our_permissions(app, state, user), user, channel, chrono::Utc::now())
}

fn refuse_held(hold: Option<commy_core::Hold>) -> CmdResult<()> {
    hold.map_or(Ok(()), |hold| Err(hold.refusal().into()))
}

#[tauri::command]
async fn set_automod(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    rules: commy_core::AutoMod,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::automod(state, perms, rules))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

fn require_rules_accepted(state: &ServerState, user: UserId) -> CmdResult<()> {
    let exempt = user == state.server.owner || state.server.permissions_for(user).allows(Permissions::MANAGE_SERVER);
    if state.server.rules.is_some() && !exempt && !state.server.rules_accepted.contains(&user) {
        return Err("read and accept the server rules before posting".into());
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn save_event(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    event_id: Option<String>,
    title: String,
    description: String,
    start: String,
    end: Option<String>,
    channel_id: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let channel: Option<ChannelId> =
        channel_id.as_deref().filter(|c| !c.is_empty()).map(str::parse).transpose().map_err(err_to_string)?;
    let form = view::events::EventForm { id: event_id, title, description, start, end, channel };
    let event = managed(&app, sid, me.id, |state, perms| view::events::save(state, perms, me.id, form, || MessageId::new().to_string()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn delete_event(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, event_id: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::events::delete(state, perms, me.id, event_id))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_rsvp(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, event_id: String, rsvp: Option<String>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, _| view::events::rsvp(state, me.id, event_id, rsvp.as_deref()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[derive(serde::Deserialize)]
struct ChannelMove {
    channel: String,
    parent: Option<String>,
    position: u32,
}

#[tauri::command]
async fn move_channels(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, moves: Vec<ChannelMove>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let mut parsed = Vec::new();
    for m in moves.into_iter().take(view::manage::MAX_CHANNEL_MOVES) {
        let channel: ChannelId = m.channel.parse().map_err(err_to_string)?;
        let parent: Option<ChannelId> = m.parent.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
        parsed.push(view::manage::ChannelMove { channel, parent, position: m.position });
    }
    for event in managed(&app, sid, me.id, |state, perms| view::manage::move_channels(state, perms, parsed))? {
        let _ = apply_and_broadcast(&app, &handle, sid, event).await;
    }
    Ok(())
}

#[tauri::command]
async fn create_category(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, name: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::manage::create_category(state, perms, &name))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_limit(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, channel_id: String, limit: u32) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::channel_limit(state, perms, cid, limit))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_slow_mode(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, channel_id: String, seconds: u32) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::slow_mode(state, perms, cid, seconds))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_voice_status(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, channel_id: String, text: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::voice_status(state, perms, me.id, cid, text))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

fn refresh_priority_speakers(app: &App) {
    let Some((sid, channel, me)) = app.voice_session.lock_or_recover().as_ref().map(|s| (s.server, s.channel, s.me())) else {
        return;
    };
    if sid == commy_core::ids::CALL_SERVER {
        return;
    }
    let flags: Vec<(UserId, bool)> = {
        let servers = app.servers.lock_or_recover();
        let Some(state) = servers.get(&sid) else { return };
        let holders: std::collections::HashSet<UserId> = state.priority_speakers(channel).into_iter().collect();
        state
            .voice_members(channel)
            .into_iter()
            .chain(std::iter::once(me))
            .map(|user| (user, holders.contains(&user) || (user == me && our_permissions(app, state, me).is_priority_speaker())))
            .collect()
    };
    if let Some(session) = app.voice_session.lock_or_recover().as_ref() {
        let mut mixer = session.mixer.lock_or_recover();
        for (user, priority) in flags {
            mixer.set_priority(media_engine::mixer_key(user), priority);
        }
    }
}

#[tauri::command]
async fn set_forum_tags(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    tags: Vec<view::forum::TagInput>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::forum::set_tags(state, perms, me.id, cid, tags))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn post_forum(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    title: String,
    content: String,
    tags: Vec<String>,
) -> CmdResult<MessageView> {
    let title = view::forum::title(&title)?;
    let content = clean_message(&content)?;
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let tags = view::forum::tag_picks(&tags)?;
    let profile = current_profile(&app)?;
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::forum::can_post(state, cid, &tags)?;
        require_can_post(&app, state, profile.id, cid)?;
    }
    let content = expressions_for_server(&app, sid, profile.id, content).await?;
    let mut message = Message::new(cid, profile.id, content);
    private_groups::ready(&app, sid).await?;
    let _signing = app.signing.read().await;
    seal_and_sign(&app, sid, &mut message)?;
    if !signed_fits_one_gossip_frame(&message) {
        return Err("that post is too long to send; try splitting it up".into());
    }
    let root = message.id;
    let view = commit_message(&app, &handle, sid, message).await?;
    let post = managed(&app, sid, profile.id, |state, _| Ok(view::forum::post(state, cid, root, title, tags, profile.id)))?;
    let post = seal_labels(&app, sid, post)?;
    apply_and_broadcast(&app, &handle, sid, post).await?;
    Ok(view)
}

#[tauri::command]
async fn edit_forum_post(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    message_id: String,
    title: String,
    tags: Vec<String>,
) -> CmdResult<()> {
    let title = view::forum::title(&title)?;
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let mid: MessageId = message_id.parse().map_err(err_to_string)?;
    let tags = view::forum::tag_picks(&tags)?;
    let me = current_profile(&app)?;
    let post = managed(&app, sid, me.id, |state, perms| view::forum::edit_post(state, perms, me.id, cid, mid, title, tags))?;
    let post = seal_labels(&app, sid, post)?;
    apply_and_broadcast(&app, &handle, sid, post).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn update_role(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    role_id: String,
    name: String,
    color: Option<String>,
    self_assignable: bool,
    hoist: Option<bool>,
    tag: Option<String>,
    permissions: Option<Vec<String>>,
    mentionable: Option<bool>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let rid: RoleId = role_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let form = view::roles::RoleForm { name, color, permissions, tag, self_assignable: Some(self_assignable), hoist, mentionable };
    let event = managed(&app, sid, me.id, |state, perms| view::roles::update_role(state, me.id, perms, rid, form))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_role_banner(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    role_id: String,
    data: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let rid: RoleId = role_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::manage::role_banner(state, our_permissions(&app, state, me.id), rid, None)?;
    }
    let banner = match data {
        None => None,
        Some(b64) => {
            let bytes = view::profile::image_bytes(&b64, MAX_SERVER_IMAGE_BYTES, view::manage::ROLE_BANNER_INVALID, view::manage::ROLE_BANNER_INVALID)?;
            Some(store_shared_blob(&app, bytes).await?)
        }
    };
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::manage::role_banner(state, our_permissions(&app, state, me.id), rid, banner)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_banner(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    data: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::manage::channel_banner(state, our_permissions(&app, state, me.id), cid, None)?;
    }
    let banner = match data {
        None => None,
        Some(b64) => {
            let bytes = view::profile::image_bytes(&b64, MAX_SERVER_IMAGE_BYTES, view::manage::CHANNEL_BANNER_INVALID, view::manage::CHANNEL_BANNER_INVALID)?;
            Some(store_shared_blob(&app, bytes).await?)
        }
    };
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::manage::channel_banner(state, our_permissions(&app, state, me.id), cid, banner)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_color(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    color: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::channel_color(state, perms, cid, color.as_deref()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_activity(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    kind: Option<String>,
    plex_server: Option<String>,
    plex_library: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let plex = plex_server.zip(plex_library).map(|(server, library)| commy_core::PlexPlace { server, library });
    let event = managed(&app, sid, me.id, |state, perms| view::manage::channel_activity_set(state, perms, cid, kind.as_deref(), plex.clone()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_autoplay(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, on: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let channel = my_voice_channel(&app, sid)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::activities::autoplay_set(state, me.id, channel, on, chrono::Utc::now())?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn take_picture_back(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    if !devices::take_picture_back(&app, sid).await {
        return Err("join a voice channel in this server first".into());
    }
    let _ = handle.emit("server-event", sid.to_string());
    Ok(())
}

#[tauri::command]
async fn set_channel_kind(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    kind: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::manage::channel_kind_set(state, perms, cid, &kind))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_sensitive(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    sensitive: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::sensitive(state, perms, cid, sensitive))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_channel_access(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    view_roles: Vec<String>,
    send_roles: Vec<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let parse = |raw: Vec<String>| raw.iter().map(|r| r.parse::<RoleId>()).collect::<Result<Vec<_>, _>>();
    let seen = parse(view_roles).map_err(err_to_string)?;
    let send = parse(send_roles).map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::channel_access(state, perms, cid, seen, send))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    leave_unseen_voice(&app, &handle, sid).await;
    channel_lock::tend_channel(&app, &handle, sid, cid).await;
    Ok(())
}

async fn leave_unseen_voice(app: &App, handle: &tauri::AppHandle, sid: ServerId) {
    let Some(channel) = app.voice_session.lock_or_recover().as_ref().filter(|s| s.server == sid).map(|s| s.channel) else {
        return;
    };
    let Ok(profile) = current_profile(app) else { return };
    let sees = app.servers.lock_or_recover().get(&sid).is_some_and(|s| s.server.can_view(channel, profile.id));
    if !sees {
        let voice = app.voice.lock_or_recover().clone();
        leave_voice(app, handle, sid, &profile, &voice).await;
        let _ = handle.emit("voice-left", &sid.to_string());
    }
}

#[tauri::command]
async fn pin_message(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    message_id: String,
    pinned: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let mid: MessageId = message_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::pin(state, &acting(&app, state, me.id), cid, mid, pinned)?
    };
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_thread(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    root_id: String,
    name: Option<String>,
    archived: bool,
    locked: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let root: MessageId = root_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::act::thread(state, &acting(&app, state, me.id), cid, root, name.as_deref(), archived, locked)?
    };
    let event = seal_labels(&app, sid, event)?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
fn get_pins(app: tauri::State<App>, server_id: String, channel_id: Option<String>) -> CmdResult<Vec<view::PinView>> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let cid: Option<ChannelId> = channel_id.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let keys = channel_lock::holder_of(&app);
    let me = current_profile(&app)?.id;
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid).ok_or("unknown server")?;
    Ok(view::pin_views(state, cid, me, &keys))
}

#[derive(serde::Serialize)]
struct LinkView {
    user: String,
    name: String,
    rtt_ms: f32,
    loss_pct: f32,
    lost_packets: u64,
    sent_packets: u64,
    jitter_ms: f32,
    path: String,
    relay: Option<String>,
    addr: Option<String>,
    tx_bytes: u64,
    rx_bytes: u64,
    linked_ms: Option<u64>,
}

#[derive(serde::Serialize)]
struct OwnLinkView {
    user: String,
    name: String,
    #[serde(flatten)]
    check: commy_net::ConnectionCheck,
}

#[derive(serde::Serialize)]
struct VoiceStatsView {
    me: Option<OwnLinkView>,
    links: Vec<LinkView>,
    codec: String,
    bitrate_kbps: u32,
}

#[tauri::command]
async fn voice_stats(app: tauri::State<'_, App>) -> CmdResult<VoiceStatsView> {
    let (stats, sid) = {
        let session = app.voice_session.lock_or_recover();
        let session = session.as_ref().ok_or("not in voice")?;
        (session.link_stats(), session.server)
    };
    let checker = app.net.lock().await.as_ref().map(CommyNode::connection_checker);
    let me = current_profile(&app).ok().zip(checker).map(|(profile, checker)| {
        let name = app.servers.lock_or_recover().get(&sid).map(|st| view::display_name(st, profile.id));
        OwnLinkView {
            user: profile.id.to_string(),
            name: name.unwrap_or_else(|| profile.visible_name().to_string()),
            check: checker.now(),
        }
    });
    let server_names: Vec<Option<String>> = {
        let servers = app.servers.lock_or_recover();
        stats.iter().map(|s| servers.get(&sid).map(|st| view::display_name(st, s.user))).collect()
    };
    let names: Vec<String> = stats
        .iter()
        .zip(server_names)
        .map(|(s, name)| name.unwrap_or_else(|| known_name(&app, s.user)))
        .collect();
    let links = stats
        .into_iter()
        .zip(names)
        .map(|(s, name)| {
            LinkView {
                user: s.user.to_string(),
                name,
                rtt_ms: s.rtt_ms,
                loss_pct: s.loss_pct,
                lost_packets: s.lost_packets,
                sent_packets: s.sent_packets,
                jitter_ms: s.jitter_ms,
                path: s.path.kind.into(),
                relay: s.path.relay,
                addr: s.path.addr,
                tx_bytes: s.tx_bytes,
                rx_bytes: s.rx_bytes,
                linked_ms: s.linked_for.map(|age| u64::try_from(age.as_millis()).unwrap_or(u64::MAX)),
            }
        })
        .collect();
    Ok(VoiceStatsView {
        me,
        links,
        codec: "Opus, 48 kHz mono, 10 ms frames".into(),
        bitrate_kbps: (commy_audio::codec::VOICE_BITRATE / 1000) as u32,
    })
}

#[tauri::command]
async fn moderate_voice(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
    muted: bool,
    deafened: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::voice_moderate(state, perms, user, muted, deafened))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    refresh_forced_voice(&app, &handle);
    Ok(())
}

#[tauri::command]
async fn set_stage_speaker(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    channel_id: String,
    user_id: String,
    speaker: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let channel: ChannelId = channel_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::stage_speaker(state, perms, me.id, channel, user, speaker))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    refresh_forced_voice(&app, &handle);
    Ok(())
}

#[tauri::command]
async fn raise_hand(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, raised: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let channel = app
        .voice_session
        .lock_or_recover()
        .as_ref()
        .filter(|s| s.server == sid)
        .map(|s| s.channel)
        .ok_or("you are not in a stage channel here")?;
    let event = managed(&app, sid, me.id, |state, _| view::moderate::raise_hand(state, me.id, channel, raised))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_nickname(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
    nickname: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::nickname(state, perms, me.id, user, nickname.as_deref()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn move_voice_member(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
    channel_id: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let channel: Option<ChannelId> = channel_id.as_deref().map(str::parse).transpose().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::move_voice(state, perms, me.id, user, channel))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn ban_member(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, user_id: String, hours: Option<u32>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let now = chrono::Utc::now();
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::ban(state, perms, me.id, user, hours, now))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    channel_lock::tend_server(&app, &handle, sid).await;
    Ok(())
}

async fn set_member_timeout(app: &App, handle: &tauri::AppHandle, server_id: String, user_id: String, seconds: Option<u32>) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(app)?;
    let event = managed(app, sid, me.id, |state, perms| view::moderate::timeout(state, perms, me.id, user, seconds, chrono::Utc::now()))?;
    apply_and_broadcast(app, handle, sid, event).await?;
    refresh_forced_voice(app, handle);
    Ok(())
}

#[tauri::command]
async fn time_out_member(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, user_id: String, seconds: u32) -> CmdResult<()> {
    set_member_timeout(&app, &handle, server_id, user_id, Some(seconds)).await
}

#[tauri::command]
async fn clear_timeout(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, user_id: String) -> CmdResult<()> {
    set_member_timeout(&app, &handle, server_id, user_id, None).await
}

#[tauri::command]
async fn unban_member(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, user_id: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::unban(state, perms, user))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

fn end_voice_in(app: &App, sid: ServerId) {
    let in_voice_there = app.voice_session.lock_or_recover().as_ref().is_some_and(|s| s.server == sid);
    if in_voice_there {
        let testing = pause_mic_test(app);
        *app.voice_session.lock_or_recover() = None;
        voice_filter::apply(app);
        resume_mic_test(app, testing);
        app.own_preview.lock_or_recover().take();
        *app.screen_share.lock_or_recover() = None;
    }
}

const HOME_BLOCKED: &str = "home-blocked";

fn sync_host_blocked(app: &App, sid: ServerId) -> bool {
    app.servers.lock_or_recover().get(&sid).is_some_and(|state| view::sync_host::host_blocked(state, server_guard::blocks_origin))
}

fn removal_of_me(event: &ServerEvent, action: Option<&commy_core::Action>, me: Option<UserId>) -> Option<&'static str> {
    let me = me?;
    match event {
        ServerEvent::MemberBan { user, .. } | ServerEvent::MemberBanUntil { user, .. } if *user == me => Some("banned"),
        ServerEvent::MemberLeave { user, .. } if *user == me && action.is_some_and(|a| a.by != me) => Some("kicked"),
        _ => None,
    }
}

async fn on_removed(app: &App, handle: &tauri::AppHandle, sid: ServerId, notice: &str, at: Option<i64>) {
    let name = forget_server_locally(app, sid).map(|s| s.server.name);
    end_voice_in(app, sid);
    drop_worn_tag_of(app, handle, sid, Sharing::ThisDevice).await;
    leave_server_topic(app, sid).await;
    entry_list::record_removal(app, sid, at);
    entry_list::schedule(handle);
    community_sync::refresh_soon(handle);
    let _ = handle.emit(notice, serde_json::json!({ "server": sid.to_string(), "name": name }));
    let _ = handle.emit("servers-changed", ());
}

fn retire_deleted_server(app: &App, handle: &tauri::AppHandle, sid: ServerId, notice: SignedEvent, owned: bool) -> String {
    let ticket = (!owned).then(|| app.invites.lock_or_recover().get(&sid).cloned()).flatten();
    let gone = forget_server_locally(app, sid);
    let name = gone.as_ref().map(|s| s.server.name.clone()).unwrap_or_default();
    if let Some(gone) = &gone {
        drop_pictures_of_deleted(app, gone);
        kept_files::drop_files_of_deleted(handle, kept_files::only_used_by(gone, app));
    }
    end_voice_in(app, sid);
    let later = handle.clone();
    account_session::spawn(async move { drop_worn_tag_of(&later.state::<App>(), &later, sid, Sharing::ThisDevice).await });
    let kept = deleted::DeletedServer { name: name.clone(), notice, ticket };
    app.deleted.lock_or_recover().insert(sid, kept);
    app.persist_deleted();
    directory::server_changed(app, sid);
    entry_list::record_leave(app, sid);
    entry_list::schedule(handle);
    let _ = handle.emit("servers-changed", ());
    name
}

fn on_server_deleted(app: &App, handle: &tauri::AppHandle, sid: ServerId, notice: SignedEvent) {
    let name = retire_deleted_server(app, handle, sid, notice, false);
    community_sync::refresh_soon(handle);
    let _ = handle.emit("server-deleted", serde_json::json!({ "server": sid.to_string(), "name": name }));
}

#[tauri::command]
async fn transfer_ownership(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
    confirm_name: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    managed(&app, sid, me.id, |state, _| view::moderate::transfer(state, me.id, user, &confirm_name))?;
    pin_in_place(&app, &handle, sid).await?;
    let event = managed(&app, sid, me.id, |state, _| view::moderate::transfer(state, me.id, user, &confirm_name))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    app.follow_owner(sid);
    community_sync::refresh_soon(&handle);
    Ok(())
}

#[tauri::command]
async fn delete_server(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    confirm_name: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let (notice, invites) = {
        let mut servers = app.servers.lock_or_recover();
        let state = servers.get_mut(&sid).ok_or("unknown server")?;
        let event = view::moderate::delete(state, me.id, &confirm_name)?;
        let notice = app
            .sign_event(sid, event)
            .ok_or("your account key is still being confirmed; try again in a moment")?;
        state.apply_own(&notice).map_err(err_to_string)?;
        let invites = state.tracked_invites(chrono::Utc::now().timestamp_millis()).into_iter().cloned().collect::<Vec<_>>();
        (notice, invites)
    };
    let payload = WirePayload::Signed(notice.clone());
    let erasing = sync_eraser::plan(&app, sid);
    let notices = community_sync::publish_now(sid, &payload).await;
    if notices.is_empty() {
        tracing::warn!("the sync service did not take the deletion notice; members hear it from each other");
    }
    broadcast(&app, sid, payload).await;
    retire_deleted_server(&app, &handle, sid, notice, true);
    if let Some(plan) = erasing {
        sync_eraser::erase_deleted(plan, sid, notices);
    }
    let later = handle.clone();
    account_session::spawn(async move { invite_link::revoke_all(&later.state::<App>(), invites).await });
    Ok(())
}

#[tauri::command]
fn audit_log(app: tauri::State<App>, server_id: String) -> CmdResult<Vec<view::roles::AuditEntryView>> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    managed(&app, sid, me.id, view::roles::audit_log)
}

fn effective_volume(voice: &VoiceSettings, user: &str) -> f32 {
    if voice.muted_users.iter().any(|u| u == user) {
        0.0
    } else {
        voice.user_volumes.get(user).copied().unwrap_or(1.0)
    }
}

fn apply_personal_volumes(app: &App) {
    let voice = app.voice.lock_or_recover().clone();
    if let Some(session) = app.voice_session.lock_or_recover().as_ref() {
        let mut mixer = session.mixer.lock_or_recover();
        let users = voice.user_volumes.keys().chain(voice.muted_users.iter());
        for user in users {
            if let Ok(id) = user.parse::<UserId>() {
                mixer.set_peer_gain(media_engine::mixer_key(id), effective_volume(&voice, user));
            }
        }
    }
}

#[tauri::command]
fn set_user_voice(app: tauri::State<'_, App>, user_id: String, volume: Option<f32>, muted: Option<bool>) -> CmdResult<VoiceSettings> {
    let user: UserId = user_id.parse().map_err(err_to_string)?;
    let key = user.to_string();
    let settings = app.update_voice(|voice| {
        if let Some(volume) = volume {
            let volume = volume.clamp(0.0, 2.0);
            if (volume - 1.0).abs() < f32::EPSILON {
                voice.user_volumes.remove(&key);
            } else {
                voice.user_volumes.insert(key.clone(), volume);
            }
        }
        if let Some(muted) = muted {
            voice.muted_users.retain(|u| u != &key);
            if muted {
                voice.muted_users.push(key.clone());
            }
        }
    });
    if let Some(session) = app.voice_session.lock_or_recover().as_ref() {
        session.mixer.lock_or_recover().set_peer_gain(media_engine::mixer_key(user), effective_volume(&settings, &key));
    }
    Ok(settings)
}

async fn run_share_heartbeat(handle: tauri::AppHandle) {
    const BEAT: std::time::Duration = std::time::Duration::from_secs(8);
    const EXPIRE: std::time::Duration = std::time::Duration::from_secs(25);
    loop {
        tokio::time::sleep(BEAT).await;
        let app = handle.state::<App>();
        let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { continue };
        let ours = app.screen_share.lock_or_recover().as_ref().map(|s| (s.server, s.channel));
        if let Some((sid, channel)) = ours {
            broadcast_event(&app, sid, ServerEvent::ScreenShare { user: me, channel, active: true }).await;
        }
        let now = std::time::Instant::now();
        let mut expired = Vec::new();
        {
            let servers = app.servers.lock_or_recover();
            let mut seen = app.share_seen.lock_or_recover();
            for (sid, state) in servers.iter() {
                for user in state.screen_shares.keys().filter(|u| **u != me) {
                    let last = *seen.entry((*sid, *user)).or_insert(now);
                    if now.duration_since(last) > EXPIRE {
                        expired.push((*sid, *user));
                    }
                }
            }
        }
        for (sid, user) in expired {
            let changed = {
                let mut servers = app.servers.lock_or_recover();
                servers.get_mut(&sid).map(|state| {
                    let channel = state.screen_shares.get(&user).copied();
                    channel.is_some_and(|channel| {
                        state.apply(ServerEvent::ScreenShare { user, channel, active: false }) == Ok(true)
                    })
                })
            };
            app.share_seen.lock_or_recover().remove(&(sid, user));
            if changed == Some(true) {
                tracing::info!("expired a screen share nobody has announced recently");
                let _ = handle.emit("server-event", &sid.to_string());
            }
        }
    }
}

#[tauri::command]
async fn set_own_role(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, role_id: String, held: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let rid: RoleId = role_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, _| view::roles::own_role(state, me.id, rid, held))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

async fn run_event_reminders(handle: tauri::AppHandle) {
    const LEAD_MINUTES: i64 = 15;
    let mut reminded: std::collections::HashSet<String> = std::collections::HashSet::new();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        let app = handle.state::<App>();
        let Some(profile) = app.profile.lock_or_recover().clone() else { continue };
        if profile.presence == Presence::DoNotDisturb {
            continue;
        }
        let now = chrono::Utc::now();
        let due: Vec<(ServerId, String, String, String, i64)> = app
            .servers
            .lock_or_recover()
            .values()
            .flat_map(|s| {
                s.server.events.iter().filter_map(|e| {
                    let mins = (e.start - now).num_minutes();
                    let answered = e.rsvps.iter().any(|(u, _)| *u == profile.id);
                    (answered && (0..=LEAD_MINUTES).contains(&mins)).then(|| {
                        (s.server.id, commy_core::server::shown_server_name(&s.server.name), e.id.clone(), e.title.clone(), mins)
                    })
                })
            })
            .collect();
        for (sid, server_name, id, title, mins) in due {
            if !reminded.insert(format!("{sid}:{id}")) {
                continue;
            }
            let when = if mins <= 0 { "now".to_string() } else { format!("in {mins} min") };
            let _ = toast::show(&handle, &format!("{title} starts {when}"), &server_name, None);
            let _ = handle.emit("event-reminder", serde_json::json!({ "server": sid.to_string(), "event": id }));
        }
    }
}

async fn store_shared_blob(app: &App, bytes: Vec<u8>) -> CmdResult<String> {
    let (blob, provider) = {
        let net = app.net.lock().await;
        let node = net.as_ref().ok_or("network is not ready yet")?;
        (node.add_blob(bytes.clone()).await.map_err(err_to_string)?, node.node_id_hex())
    };
    pictures::offer(&app.http, &blob, &bytes);
    if let Some(path) = server_image_path(app, &blob) {
        write_blob_cache(&path, &bytes).map_err(err_to_string)?;
    }
    Ok(commy_core::server::ImageRef { blob, provider }.encode())
}

fn write_blob_cache(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    commy_core::at_rest::write(path, bytes)
}

fn decode_upload(data: &str) -> CmdResult<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "file data is not valid base64".to_string())
}

#[tauri::command]
async fn add_emoji(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
    data: String,
) -> CmdResult<()> {
    add_picture(&app, &handle, &server_id, view::expressions::Picture::Emoji, &name, &data).await
}

async fn add_picture(
    app: &App,
    handle: &tauri::AppHandle,
    server_id: &str,
    kind: view::expressions::Picture,
    name: &str,
    data: &str,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(app)?;
    managed(app, sid, me.id, |state, perms| view::expressions::add_picture(state, perms, me.id, kind, name, String::new()))?;
    let bytes = decode_upload(data)?;
    kind.check(&bytes)?;
    let blob = store_shared_blob(app, bytes).await?;
    let event = managed(app, sid, me.id, |state, perms| view::expressions::add_picture(state, perms, me.id, kind, name, blob))?;
    apply_and_broadcast(app, handle, sid, event).await
}

async fn remove_expression(app: &App, handle: &tauri::AppHandle, server_id: &str, kind: &str, name: String) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(app)?;
    let event = managed(app, sid, me.id, |state, perms| view::expressions::remove(state, perms, kind, name))?;
    apply_and_broadcast(app, handle, sid, event).await
}

#[tauri::command]
async fn remove_emoji(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
) -> CmdResult<()> {
    remove_expression(&app, &handle, &server_id, "emoji", name).await
}

#[tauri::command]
async fn add_sticker(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
    data: String,
) -> CmdResult<()> {
    add_picture(&app, &handle, &server_id, view::expressions::Picture::Sticker, &name, &data).await
}

#[tauri::command]
async fn remove_sticker(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
) -> CmdResult<()> {
    remove_expression(&app, &handle, &server_id, "sticker", name).await
}

#[tauri::command]
async fn add_emoticon(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
    text: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::add_emoticon(state, perms, me.id, &name, &text))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn remove_emoticon(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
) -> CmdResult<()> {
    remove_expression(&app, &handle, &server_id, "emoticon", name).await
}

#[tauri::command]
async fn set_expression_sharing(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    stickers: bool,
    emoticons: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::sharing(state, perms, stickers, emoticons))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

const MAX_CATALOG_IMAGE_BYTES: usize = 4 * 1024 * 1024;

#[tauri::command]
async fn search_emoji_catalog(
    app: tauri::State<'_, App>,
    query: String,
    category: Option<u32>,
    page: Option<u32>,
) -> CmdResult<catalog::EmojiPage> {
    let params = catalog::emoji_params(&query, category, page);
    let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let found: Option<catalog::EmojiPage> = account::server_search_with(&app, "emojis", &params).await?;
    Ok(catalog::safe_emojis(found.ok_or("Sign in to an account server that offers emoji search")?))
}

#[tauri::command]
async fn fetch_catalog_image(app: tauri::State<'_, App>, url: String) -> CmdResult<String> {
    let source = catalog::source(&url).ok_or("only emoji.gg and KLIPY images can be added")?;
    let (_, bytes) = account::fetch_media(&app, &url)
        .await
        .map_err(|status| catalog::image_failure(source, status))?;
    if bytes.len() > MAX_CATALOG_IMAGE_BYTES {
        return Err("that image is too large".into());
    }
    let mime = expressions::image_mime(&bytes).ok_or_else(|| format!("{source} sent something that is not an image"))?;
    Ok(data_url(mime, &bytes))
}

#[tauri::command]
async fn sticker_search(
    app: tauri::State<'_, App>,
    query: String,
    from: Option<String>,
    page: Option<u32>,
) -> CmdResult<Option<catalog::StickerPage>> {
    let params = catalog::sticker_params(&query, from.as_deref(), page);
    let params: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let found: Option<catalog::StickerPage> = account::server_search_with(&app, "stickers", &params).await?;
    Ok(found.map(catalog::safe_stickers))
}

#[tauri::command]
async fn store_catalog_emoji(app: tauri::State<'_, App>, name: String, data: String) -> CmdResult<String> {
    store_catalog_picture(&app, view::expressions::Picture::Emoji, &name, &data).await
}

#[tauri::command]
async fn store_catalog_sticker(app: tauri::State<'_, App>, name: String, data: String) -> CmdResult<String> {
    store_catalog_picture(&app, view::expressions::Picture::Sticker, &name, &data).await
}

async fn store_catalog_picture(app: &App, kind: view::expressions::Picture, name: &str, data: &str) -> CmdResult<String> {
    let name = view::expressions::name(name)?;
    let bytes = decode_upload(data)?;
    kind.check(&bytes)?;
    let image = store_shared_blob(app, bytes).await?;
    Ok(kind.token(&name, &image))
}

#[tauri::command]
async fn add_sound(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
    data: String,
    volume: Option<f32>,
    emoji: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    upload_sound(&app, &handle, sid, &name, &data, volume, emoji.as_deref()).await
}

async fn upload_sound(
    app: &App,
    handle: &tauri::AppHandle,
    sid: ServerId,
    name: &str,
    data: &str,
    volume: Option<f32>,
    emoji: Option<&str>,
) -> CmdResult<()> {
    let me = current_profile(app)?;
    let sound = |blob: String| view::expressions::NewSound { name, blob, volume, emoji };
    managed(app, sid, me.id, |state, perms| view::expressions::add_sound(state, perms, me.id, sound(String::new())))?;
    let bytes = decode_upload(data)?;
    view::expressions::check_sound(&bytes)?;
    let blob = store_shared_blob(app, bytes).await?;
    let event = managed(app, sid, me.id, |state, perms| view::expressions::add_sound(state, perms, me.id, sound(blob)))?;
    apply_and_broadcast(app, handle, sid, event).await
}

#[tauri::command]
async fn set_sound_emoji(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
    emoji: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::set_sound_emoji(state, perms, &name, emoji.as_deref()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn remove_sound(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
) -> CmdResult<()> {
    remove_expression(&app, &handle, &server_id, "sound", name).await
}

#[tauri::command]
async fn set_expression_settings(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    emojis_shareable: bool,
    soundboard_open: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::settings(state, perms, emojis_shareable, soundboard_open))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_sound_sharing(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    shareable: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::sound_sharing(state, perms, shareable))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_expression_switch(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    switch: String,
    on: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::switch(state, perms, &switch, on))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_join_sounds_allowed(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    enabled: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::join_sounds_allowed(state, perms, enabled))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_join_sound(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::expressions::join_sound(state, perms, me.id, name.as_deref()))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_server_tag(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    letters: Option<String>,
    emoji: Option<String>,
    color: String,
    effect: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let emoji = match emoji {
        Some(emoji) => Some(carry_profile_emojis(&app, emoji).await),
        None => None,
    };
    let event = managed(&app, sid, me.id, |state, perms| {
        view::server_tags::set_tag(state, perms, letters.as_deref(), emoji.as_deref(), &color, &effect)
    })?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    refresh_worn_tag(&app, &handle).await;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn wear_server_tag(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: Option<String>) -> CmdResult<UserProfile> {
    let me = current_profile(&app)?;
    let worn = match server_id {
        None => None,
        Some(id) => {
            let sid: ServerId = id.parse().map_err(err_to_string)?;
            let servers = app.servers.lock_or_recover();
            let state = servers.get(&sid).ok_or("unknown server")?;
            Some(view::server_tags::wear(state, me.id)?)
        }
    };
    let profile = edit_profile(&app, |profile| profile.server_tag = worn)?;
    publish_shared_profile(&app, &handle, &profile).await;
    Ok(profile)
}

#[derive(Clone, Copy, PartialEq)]
enum Sharing {
    Shared,
    ThisDevice,
}

async fn refresh_worn_tag(app: &App, handle: &tauri::AppHandle) {
    update_worn_tag(app, handle, Sharing::ThisDevice, |worn, servers, me| {
        worn.refreshed_where_known(servers.get(&worn.server).map(|s| &s.server), me)
    })
    .await;
}

async fn drop_worn_tag_of(app: &App, handle: &tauri::AppHandle, left: ServerId, sharing: Sharing) {
    update_worn_tag(app, handle, sharing, |worn, _, _| worn.kept_after_leaving(left)).await;
}

async fn update_worn_tag(
    app: &App,
    handle: &tauri::AppHandle,
    sharing: Sharing,
    next: impl FnOnce(&commy_core::server_tag::WornTag, &std::collections::HashMap<ServerId, ServerState>, UserId) -> Option<commy_core::server_tag::WornTag>,
) {
    let Some((me, worn)) = app.profile.lock_or_recover().as_ref().and_then(|p| p.server_tag.clone().map(|w| (p.id, w))) else {
        return;
    };
    let fresh = next(&worn, &app.servers.lock_or_recover(), me);
    if fresh.as_ref() == Some(&worn) {
        return;
    }
    let Ok(profile) = edit_profile(app, |profile| profile.server_tag = fresh) else { return };
    match sharing {
        Sharing::Shared => publish_shared_profile(app, handle, &profile).await,
        Sharing::ThisDevice => publish_profile(app, handle, &profile).await,
    }
}

#[tauri::command]
async fn set_activities_enabled(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    enabled: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::activities(state, perms, enabled))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_role_access(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    access: String,
    restricted: bool,
    role_ids: Vec<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let allowed = role_ids
        .iter()
        .map(|r| r.parse::<RoleId>())
        .collect::<Result<Vec<RoleId>, _>>()
        .map_err(err_to_string)?;
    let updates = managed(&app, sid, me.id, |state, perms| view::roles::role_access(state, perms, &access, restricted, &allowed))?;
    for event in updates {
        apply_and_broadcast(&app, &handle, sid, event).await?;
    }
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn set_server_public(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    public: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::moderate::public(state, perms, public))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    if !public {
        directory::take_down_now(&app).await;
    }
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

#[tauri::command]
async fn play_soundboard(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    play_sound_in_voice(&app, &handle, sid, name).await
}

async fn play_sound_in_voice(app: &App, handle: &tauri::AppHandle, sid: ServerId, name: String) -> CmdResult<()> {
    let me = current_profile(app)?;
    let channel = voice_channel_in(app, sid)?;
    let (event, view) = managed(app, sid, me.id, |state, perms| view::expressions::play(state, perms, me.id, channel, name, chrono::Utc::now()))?;
    broadcast_event(app, sid, event).await;
    let _ = handle.emit("soundboard-play", view);
    Ok(())
}

fn voice_channel_in(app: &App, sid: ServerId) -> CmdResult<ChannelId> {
    let session = app.voice_session.lock_or_recover();
    let s = session.as_ref().ok_or("join a voice channel first")?;
    if s.server != sid {
        return Err("join a voice channel in this server first".into());
    }
    Ok(s.channel)
}

#[tauri::command]
fn list_shareable_sounds(app: tauri::State<'_, App>) -> Vec<view::expressions::SharedSound> {
    view::expressions::shareable_sounds(app.servers.lock_or_recover().values())
}

#[tauri::command]
async fn play_shared_sound(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    source_server_id: String,
    name: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let source: ServerId = source_server_id.parse().map_err(err_to_string)?;
    play_shared_in_voice(&app, &handle, sid, source, name).await
}

async fn play_shared_in_voice(app: &App, handle: &tauri::AppHandle, sid: ServerId, source: ServerId, name: String) -> CmdResult<()> {
    let me = current_profile(app)?;
    let channel = voice_channel_in(app, sid)?;
    let (event, view) = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        let from = servers.get(&source).ok_or("unknown server")?;
        view::expressions::play_shared(state, our_permissions(app, state, me.id), me.id, channel, &from.server, name)?
    };
    broadcast_event(app, sid, event).await;
    let _ = handle.emit("soundboard-play", view);
    Ok(())
}

fn on_remote_sound(app: &App, handle: &tauri::AppHandle, sid: ServerId, event: &ServerEvent) {
    let mine = app.voice_session.lock_or_recover().as_ref().map(|s| (s.server, s.channel));
    let Some((_, channel)) = mine.filter(|(server, _)| *server == sid) else { return };
    let view = app.servers.lock_or_recover().get(&sid).and_then(|state| view::expressions::heard(state, channel, event));
    if let Some(view) = view {
        let _ = handle.emit("soundboard-play", view);
    }
}

#[derive(Clone, serde::Serialize)]
struct ActivitySetView {
    server: String,
    channel: String,
    activity: Option<Activity>,
    by: String,
}

fn activity_set_view(sid: ServerId, channel: ChannelId, activity: &Option<Activity>, by: UserId) -> ActivitySetView {
    ActivitySetView { server: sid.to_string(), channel: channel.to_string(), activity: activity.clone(), by: by.to_string() }
}

#[derive(Clone, serde::Serialize)]
struct MediaWatchSetView {
    server: String,
    channel: String,
    watch: Option<commy_core::MediaWatch>,
    by: String,
}

fn media_watch_set_view(sid: ServerId, channel: ChannelId, watch: &Option<commy_core::MediaWatch>, by: UserId) -> MediaWatchSetView {
    MediaWatchSetView { server: sid.to_string(), channel: channel.to_string(), watch: watch.clone(), by: by.to_string() }
}

fn my_voice_channel(app: &App, sid: ServerId) -> CmdResult<ChannelId> {
    let session = app.voice_session.lock_or_recover();
    let s = session.as_ref().ok_or("join a voice channel first")?;
    if s.server != sid {
        return Err("join a voice channel in this server first".into());
    }
    Ok(s.channel)
}

#[tauri::command]
async fn set_activity(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    activity: Option<Activity>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    if sid == commy_core::ids::CALL_SERVER {
        return calls::activity(&app, &handle, commy_core::CallActivity::Set { activity }).await;
    }
    let me = current_profile(&app)?;
    let channel = my_voice_channel(&app, sid)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::activities::set(state, me.id, channel, activity.clone(), chrono::Utc::now())?
    };
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("activity-set", activity_set_view(sid, channel, &activity, me.id));
    Ok(())
}

#[tauri::command]
async fn set_media_watch(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    watch: Option<commy_core::MediaWatch>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    if sid == commy_core::ids::CALL_SERVER {
        return Err(view::activities::NOT_IN_A_CALL.into());
    }
    let me = current_profile(&app)?;
    let channel = my_voice_channel(&app, sid)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::activities::set_media(state, me.id, channel, watch.clone(), chrono::Utc::now())?
    };
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("media-watch-set", media_watch_set_view(sid, channel, &watch, me.id));
    Ok(())
}

#[tauri::command]
async fn send_activity_input(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    seq: u64,
    input: commy_core::AnyInput,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    if sid == commy_core::ids::CALL_SERVER {
        return calls::activity(&app, &handle, commy_core::CallActivity::input(seq, input)).await;
    }
    let me = current_profile(&app)?;
    let channel = my_voice_channel(&app, sid)?;
    let event = {
        let mut servers = app.servers.lock_or_recover();
        let state = servers.get_mut(&sid).ok_or("unknown server")?;
        let event = view::activities::input(state, me.id, channel, seq, input, chrono::Utc::now())?;
        state.hear_activity_step(&event);
        event
    };
    broadcast_event(&app, sid, event).await;
    Ok(())
}

#[tauri::command]
async fn send_activity_queue(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    seq: u64,
    change: commy_core::QueueChange,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    if sid == commy_core::ids::CALL_SERVER {
        return calls::activity(&app, &handle, commy_core::CallActivity::Queue { seq, change }).await;
    }
    let me = current_profile(&app)?;
    let channel = my_voice_channel(&app, sid)?;
    let event = {
        let servers = app.servers.lock_or_recover();
        let state = servers.get(&sid).ok_or("unknown server")?;
        view::activities::queue(state, me.id, channel, seq, change, chrono::Utc::now())?
    };
    broadcast_event(&app, sid, event).await;
    Ok(())
}

fn on_remote_activity_step(app: &tauri::State<'_, App>, handle: &tauri::AppHandle, sid: ServerId, event: &ServerEvent) {
    let Some(mine) = app.voice_session.lock_or_recover().as_ref().filter(|s| s.server == sid).map(|s| s.channel) else { return };
    let heard = {
        let mut servers = app.servers.lock_or_recover();
        servers.get_mut(&sid).and_then(|state| {
            state.hear_activity_step(event);
            view::activities::heard_input(state, mine, event)
        })
    };
    if let Some(view) = heard {
        let _ = handle.emit("activity-input", view);
    }
}

#[tauri::command]
fn list_shareable_expressions(app: tauri::State<'_, App>) -> view::expressions::Shared {
    view::expressions::shareable(app.servers.lock_or_recover().values())
}

#[tauri::command]
async fn fetch_expression(app: tauri::State<'_, App>, blob: String) -> CmdResult<String> {
    let bytes = expression_bytes(&app, &blob).await?;
    let mime = expressions::expression_mime(&bytes).ok_or("not a valid emoji or sound")?;
    Ok(data_url(mime, &bytes))
}

#[tauri::command]
async fn pick_sound(handle: tauri::AppHandle) -> CmdResult<Option<(String, String)>> {
    let filter = picker::Filter { label: "Audio", extensions: &["mp3", "ogg", "wav", "m4a", "aac", "flac", "opus"] };
    let max = expressions::MAX_SOUND_SOURCE_BYTES as u64;
    let Some(picked) = picker::pick_file(&handle, "Choose a sound", Some(filter), max, "pick an audio file under 8 MB").await? else {
        return Ok(None);
    };
    let bytes = picked.bytes;
    let mime = expressions::audio_mime(&bytes).unwrap_or("application/octet-stream");
    Ok(Some((
        picked.name.rsplit_once('.').map(|(stem, _)| stem.to_string()).unwrap_or_default(),
        data_url(mime, &bytes),
    )))
}

const IROH_STARTUP_BEFORE_BLOB_RESTORE: std::time::Duration = std::time::Duration::from_secs(8);

async fn run_blob_restore(handle: tauri::AppHandle) {
    tokio::time::sleep(IROH_STARTUP_BEFORE_BLOB_RESTORE).await;
    let app = handle.state::<App>();
    let net = app.net.lock().await;
    if let Some(node) = net.as_ref() {
        restore_avatar_blob(&app, node).await;
        restore_server_images(&app, node).await;
    }
    drop(net);
    profile_images::prune(&app);
}

async fn restore_server_images(app: &tauri::State<'_, App>, node: &CommyNode) {
    let Some(dir) = app.data_dir().map(|d| d.join(SERVER_IMAGE_DIR)) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if let Ok(bytes) = commy_core::at_rest::read(&entry.path()) {
            let _ = node.add_blob(bytes).await;
        }
    }
}

const MAX_AVATAR_BYTES: usize = 512 * 1024;

#[tauri::command]
async fn set_avatar(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    kind: String,
    data: Option<String>,
) -> CmdResult<UserProfile> {
    let avatar = match kind.as_str() {
        "none" => None,
        "emoji" => Some(view::profile::emoji_avatar(data)?),
        "image" => {
            let bytes = view::profile::avatar_bytes(&data.unwrap_or_default(), MAX_AVATAR_BYTES)?;
            let blob = store_profile_image(&app, bytes, AVATAR_FILE).await?;
            Some(commy_core::Avatar::Image { blob })
        }
        _ => return Err("unknown avatar kind".into()),
    };
    let profile = edit_profile(&app, |profile| profile.avatar = avatar.map(|a| a.encode()))?;
    publish_shared_profile(&app, &handle, &profile).await;
    Ok(profile)
}

const AVATAR_FILE: &str = "avatar.img";
const BANNER_FILE: &str = "profile-banner.img";
const MAX_BANNER_BYTES: usize = 512 * 1024;

#[tauri::command]
async fn set_profile_banner(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    data: Option<String>,
) -> CmdResult<UserProfile> {
    let banner = match data {
        None => None,
        Some(data) => {
            let bytes = view::profile::image_bytes(&data, MAX_BANNER_BYTES, "banner image is too large", "banner must be a JPEG or PNG image")?;
            let blob = store_profile_image(&app, bytes, BANNER_FILE).await?;
            Some(commy_core::Avatar::Image { blob }.encode())
        }
    };
    if banner.is_none() {
        if let Some(dir) = app.data_dir() {
            let _ = std::fs::remove_file(dir.join(BANNER_FILE));
        }
    }
    let profile = edit_profile(&app, |profile| profile.banner = banner)?;
    publish_shared_profile(&app, &handle, &profile).await;
    Ok(profile)
}

pub(crate) fn is_jpeg_or_png(bytes: &[u8]) -> bool {
    view::pictures::is_jpeg_or_png(bytes)
}

async fn store_profile_image(app: &App, bytes: Vec<u8>, file: &str) -> CmdResult<String> {
    if let Some(dir) = app.data_dir() {
        commy_core::at_rest::write(&dir.join(file), &bytes).map_err(err_to_string)?;
    }
    let blob = {
        let net = app.net.lock().await;
        let node = net.as_ref().ok_or("network is not ready yet")?;
        node.add_blob(bytes.clone()).await.map_err(err_to_string)?
    };
    pictures::offer(&app.http, &blob, &bytes);
    Ok(blob)
}

async fn restore_avatar_blob(app: &tauri::State<'_, App>, node: &CommyNode) {
    let (wants_avatar, wants_banner) = {
        let guard = app.profile.lock_or_recover();
        let profile = guard.as_ref();
        let avatar = profile
            .and_then(|p| p.avatar.as_deref().and_then(commy_core::Avatar::parse))
            .is_some_and(|a| matches!(a, commy_core::Avatar::Image { .. }));
        let banner = profile.is_some_and(|p| p.banner.as_deref().is_some_and(commy_core::user::valid_banner));
        (avatar, banner)
    };
    for (wanted, file, what) in [(wants_avatar, AVATAR_FILE, "avatar"), (wants_banner, BANNER_FILE, "banner")] {
        if !wanted {
            continue;
        }
        let Some(path) = app.data_dir().map(|d| d.join(file)) else { continue };
        match commy_core::at_rest::read(&path) {
            Ok(bytes) => {
                if let Err(e) = node.add_blob(bytes).await {
                    tracing::warn!("could not restore {what} blob: {e}");
                }
            }
            Err(e) => tracing::warn!("{what} image missing: {e}"),
        }
    }
}

async fn announce_profile(app: &App, handle: &tauri::AppHandle, profile: &UserProfile) {
    let server_ids: Vec<ServerId> = {
        let mut servers = app.servers.lock_or_recover();
        for state in servers.values_mut() {
            let _ = state.apply(ServerEvent::ProfileUpdate { profile: profile.clone() });
        }
        servers.keys().copied().collect()
    };
    let announced = app.announced(profile.clone());
    for sid in server_ids {
        outbox::broadcast_local(app, sid, ServerEvent::ProfileUpdate { profile: announced.clone() }).await;
        app.persist_server(sid);
        let _ = handle.emit("server-event", &sid.to_string());
    }
}

fn edit_profile(app: &App, edit: impl FnOnce(&mut UserProfile)) -> CmdResult<UserProfile> {
    let mut guard = app.profile.lock_or_recover();
    let profile = guard.as_mut().ok_or("set a username first")?;
    edit(profile);
    Ok(profile.clone())
}

async fn publish_profile(app: &App, handle: &tauri::AppHandle, profile: &UserProfile) {
    app.persist_profile();
    announce_profile(app, handle, profile).await;
    let _ = handle.emit("profile-changed", profile);
}

async fn publish_shared_profile(app: &App, handle: &tauri::AppHandle, profile: &UserProfile) {
    publish_profile(app, handle, profile).await;
    entry_list::record_profile_edit(app);
    entry_list::schedule(handle);
}

pub(crate) async fn set_home_card(app: &App, handle: &tauri::AppHandle, card: commy_core::home::HomeCard) {
    let Ok(profile) = edit_profile(app, |p| p.home = Some(card)) else { return };
    publish_profile(app, handle, &profile).await;
}

pub(crate) async fn note_phone_reachable(app: &App, handle: &tauri::AppHandle) {
    let now = chrono::Utc::now().timestamp_millis();
    let due = app.profile.lock_or_recover().as_ref().is_some_and(|p| commy_core::user::phone_mark_due(p.phone_until, now));
    if !due {
        return;
    }
    let Ok(profile) = edit_profile(app, |p| p.phone_until = Some(now + commy_core::user::PHONE_REACH_MS)) else { return };
    publish_profile(app, handle, &profile).await;
}

async fn set_auto_presence(app: &App, handle: &tauri::AppHandle, presence: Presence, auto_idle: bool) {
    let profile = {
        let mut guard = app.profile.lock_or_recover();
        let Some(profile) = guard.as_mut() else { return };
        profile.presence = presence;
        profile.clone()
    };
    app.auto_idle.store(auto_idle, std::sync::atomic::Ordering::Relaxed);
    announce_profile(app, handle, &profile).await;
    let _ = handle.emit("profile-changed", &profile);
}

fn start_away(app: &App) {
    let (me, presence) = {
        let mut guard = app.profile.lock_or_recover();
        let Some(profile) = guard.as_mut() else { return };
        if let Some(away) = afk::at_launch(profile.presence) {
            profile.presence = away;
            app.auto_idle.store(true, std::sync::atomic::Ordering::Relaxed);
            app.last_user_activity.store(0, std::sync::atomic::Ordering::Relaxed);
        }
        (profile.id, profile.presence)
    };
    for state in app.servers.lock_or_recover().values_mut() {
        let _ = state.apply(ServerEvent::PresenceUpdate { user: me, presence });
    }
}

const ACTIVITY_POLL: std::time::Duration = std::time::Duration::from_secs(2);

async fn run_activity_watcher(handle: tauri::AppHandle) {
    let mut seen_last_poll: Option<String> = None;
    let mut was_in_voice = false;
    loop {
        tokio::time::sleep(ACTIVITY_POLL).await;
        let app = handle.state::<App>();
        let (enabled, games_only) = {
            let voice = app.voice.lock_or_recover();
            (voice.share_activity, voice.activity_games_only)
        };
        let held = app.last_game.lock_or_recover().clone();
        let (seen, pid, held_running) = tokio::task::spawn_blocking(move || {
            let pid = activity::foreground_pid();
            let seen = activity::foreground_app().and_then(|(path, desc)| activity::describe(&path, desc.as_deref()));
            let held_running = held.is_some_and(|(held_pid, _)| activity::process_running(held_pid));
            (seen, pid, held_running)
        })
        .await
        .unwrap_or((None, None, false));
        let held_game = remember_game(&app, seen.as_deref(), pid, held_running);
        let in_game = seen.as_deref().and_then(activity::game_name).is_some();
        let game_changed = app.game_in_front.swap(in_game, std::sync::atomic::Ordering::Relaxed) != in_game;
        let in_voice = app.voice_session.lock_or_recover().is_some();
        let voice_changed = std::mem::replace(&mut was_in_voice, in_voice) != in_voice;
        if game_changed || voice_changed {
            overlay::refresh(&handle);
        } else {
            overlay::hold_corner(&handle);
        }
        let seen = if enabled {
            activity::shared_activity(activity::shown_activity(seen, held_game.as_deref()), games_only)
        } else {
            None
        };
        let stable = if !enabled || seen_last_poll == seen {
            seen.clone()
        } else {
            seen_last_poll = seen;
            continue;
        };
        seen_last_poll = stable.clone();
        let (stable, cover) = enrich_activity(&app, stable).await;
        let current = app.profile.lock_or_recover().as_ref().map(|p| (p.activity.clone(), p.activity_cover.clone()));
        let Some(current) = current else { continue };
        if current == (stable.clone(), cover.clone()) {
            continue;
        }
        let profile = {
            let mut guard = app.profile.lock_or_recover();
            let Some(profile) = guard.as_mut() else { continue };
            if profile.activity != stable {
                profile.activity_since = stable.as_ref().map(|_| chrono::Utc::now().timestamp());
            }
            profile.activity = stable;
            profile.activity_cover = cover;
            profile.clone()
        };
        if profile.presence != Presence::Invisible {
            announce_profile(&app, &handle, &profile).await;
        }
        let _ = handle.emit("profile-changed", &profile);
    }
}

fn remember_game(app: &App, front: Option<&str>, pid: Option<u32>, held_running: bool) -> Option<String> {
    let mut last = app.last_game.lock_or_recover();
    match (front.and_then(activity::game_name), pid) {
        (Some(game), Some(pid)) => *last = Some((pid, game.to_string())),
        _ if !held_running => *last = None,
        _ => {}
    }
    last.as_ref().map(|(_, game)| game.clone())
}

async fn enrich_activity(app: &tauri::State<'_, App>, activity: Option<String>) -> (Option<String>, Option<String>) {
    let Some(text) = activity else { return (None, None) };
    let Some(name) = text.strip_prefix("Playing ") else { return (Some(text), None) };
    match resolve_game(app, name).await {
        Some(game) => (Some(format!("Playing {}", game.name)), game.cover),
        None => (Some(text), None),
    }
}

async fn resolve_game(app: &tauri::State<'_, App>, name: &str) -> Option<igdb::GameHit> {
    resolve_game_via_account(app, name).await
}

const MAX_GAME_NAME_CHARS: usize = 128;

#[tauri::command]
async fn game_details(app: tauri::State<'_, App>, name: String) -> CmdResult<Option<igdb::GameHit>> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_GAME_NAME_CHARS {
        return Ok(None);
    }
    Ok(resolve_game(&app, name).await)
}

async fn resolve_game_via_account(app: &tauri::State<'_, App>, name: &str) -> Option<igdb::GameHit> {
    let key = igdb::normalize(name);
    if let Some(hit) = app.igdb.lock().await.resolved.get(&key) {
        return hit.clone();
    }
    let hit = match account::server_search::<igdb::GameHit>(app, "games", name).await {
        Ok(Some(hits)) => igdb::best_match(name, &igdb::safe_games(hits)).cloned(),
        Ok(None) => None,
        Err(_) => return None,
    };
    app.igdb.lock().await.resolved.insert(key, hit.clone());
    hit
}

#[tauri::command]
async fn set_game_db(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> CmdResult<Vec<igdb::GameHit>> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let keys = channel_lock::holder_of(&app);
    let login = managed(&app, sid, me.id, |state, perms| {
        view::search_keys::set_game_db(state, perms, None)?;
        view::search_keys::game_db_login(state, &keys, client_id.as_deref(), client_secret.as_deref())
    })?;
    let sample = match &login {
        Some(login) => igdb::IgdbClient::default().search(&app.http, &igdb::IgdbCredentials::of(login), "Portal 2").await?,
        None => Vec::new(),
    };
    let event = managed(&app, sid, me.id, |state, perms| Ok(keys.seal_search_keys(state, view::search_keys::set_game_db(state, perms, login)?)))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(sample)
}

#[tauri::command]
async fn set_gif_key(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    provider: Option<String>,
    key: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let keys = channel_lock::holder_of(&app);
    let event = managed(&app, sid, me.id, |state, perms| Ok(keys.seal_search_keys(state, view::search_keys::set_gif_key(state, perms, provider.as_deref(), key.as_deref())?)))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    let _ = handle.emit("servers-changed", ());
    Ok(())
}

fn game_db_of(app: &App, server: Option<&str>) -> Option<igdb::IgdbCredentials> {
    let sid: ServerId = server?.parse().ok()?;
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&sid)?;
    channel_lock::holder_of(app).opened_search_keys(state).1.as_ref().map(igdb::IgdbCredentials::of)
}

#[tauri::command]
async fn search_games(app: tauri::State<'_, App>, query: String, server_id: Option<String>) -> CmdResult<Vec<igdb::GameHit>> {
    if let Some(creds) = game_db_of(&app, server_id.as_deref()) {
        return app.igdb.lock().await.search(&app.http, &creds, &query).await;
    }
    if query.trim().chars().count() < 2 {
        return Ok(Vec::new());
    }
    let hits = account::server_search::<igdb::GameHit>(&app, "games", query.trim()).await?;
    Ok(igdb::safe_games(hits.unwrap_or_default()))
}

#[tauri::command]
async fn gif_search(app: tauri::State<'_, App>, query: String) -> CmdResult<Option<Vec<catalog::GifHit>>> {
    let hits = account::server_search::<catalog::GifHit>(&app, "gifs", &catalog::gif_query(&query)).await?;
    Ok(hits.map(catalog::safe_gifs))
}

#[tauri::command]
async fn set_share_activity(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    enabled: bool,
) -> CmdResult<VoiceSettings> {
    let settings = app.update_voice(|voice| voice.share_activity = enabled);
    if !enabled {
        clear_activity_unless(&app, &handle, |_| false).await;
    }
    Ok(settings)
}

#[tauri::command]
async fn set_activity_games_only(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    enabled: bool,
) -> CmdResult<VoiceSettings> {
    let settings = app.update_voice(|voice| voice.activity_games_only = enabled);
    if enabled {
        clear_activity_unless(&app, &handle, |text| activity::game_name(text).is_some()).await;
    }
    Ok(settings)
}

async fn clear_activity_unless(app: &App, handle: &tauri::AppHandle, keep: impl Fn(&str) -> bool) {
    let profile = {
        let mut guard = app.profile.lock_or_recover();
        guard.as_mut().filter(|p| p.activity.as_deref().is_some_and(|text| !keep(text))).map(|p| {
            p.activity = None;
            p.activity_cover = None;
            p.activity_since = None;
            p.clone()
        })
    };
    if let Some(profile) = profile {
        announce_profile(app, handle, &profile).await;
        let _ = handle.emit("profile-changed", &profile);
    }
}

#[derive(serde::Serialize)]
struct AudioDevices {
    inputs: Vec<String>,
    outputs: Vec<String>,
}

#[tauri::command]
async fn list_audio_devices() -> CmdResult<AudioDevices> {
    tokio::task::spawn_blocking(|| AudioDevices {
        inputs: commy_media::list_device_names(true),
        outputs: commy_media::list_device_names(false),
    })
    .await
    .map_err(err_to_string)
}

#[tauri::command]
async fn set_audio_devices(
    app: tauri::State<'_, App>,
    input: Option<String>,
    output: Option<String>,
) -> CmdResult<VoiceSettings> {
    let clean = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let settings = app.update_voice(|voice| {
        voice.input_device = clean(input);
        voice.output_device = clean(output);
    });
    let testing = pause_mic_test(&app);
    if let Some(session) = app.voice_session.lock_or_recover().as_mut() {
        session.switch_devices(
            app.processor.clone(),
            settings.input_device.clone(),
            settings.output_device.clone(),
        );
    }
    if testing {
        let test = open_mic_test(&app).map_err(err_to_string)?;
        *app.mic_test.lock_or_recover() = Some(test);
    }
    Ok(settings)
}

#[tauri::command]
fn set_afk_timeout(app: tauri::State<App>, minutes: u32) -> VoiceSettings {
    app.update_voice(|voice| voice.afk_timeout_minutes = afk::clamp_timeout_minutes(minutes))
}

#[tauri::command]
fn set_volumes(app: tauri::State<App>, output_volume: f32, input_gain: f32) -> VoiceSettings {
    let snapshot = app.update_voice(|voice| {
        voice.output_volume = output_volume.clamp(0.0, 2.0);
        voice.input_gain = input_gain.clamp(0.0, 2.0);
    });
    app.processor
        .lock_or_recover()
        .set_input_gain(snapshot.input_gain);
    if let Some(session) = app.voice_session.lock_or_recover().as_ref() {
        session
            .mixer
            .lock_or_recover()
            .set_master(snapshot.output_volume);
    }
    apply_stream_volume(&app);
    snapshot
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn create_role(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    name: String,
    color: Option<String>,
    permissions: Vec<String>,
    tag: Option<String>,
    self_assignable: Option<bool>,
    hoist: Option<bool>,
    mentionable: Option<bool>,
) -> CmdResult<String> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let form = view::roles::RoleForm { name, color, permissions: Some(permissions), tag, self_assignable, hoist, mentionable };
    let (id, event) = managed(&app, sid, me.id, |state, perms| view::roles::create_role(state, me.id, perms, form))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    Ok(id.to_string())
}

#[tauri::command]
async fn delete_role(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    role_id: String,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let rid: RoleId = role_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::roles::delete_role(state, me.id, perms, rid))?;
    apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
async fn set_member_role(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    user_id: String,
    role_id: String,
    grant: bool,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(err_to_string)?;
    let uid: UserId = user_id.parse().map_err(err_to_string)?;
    let rid: RoleId = role_id.parse().map_err(err_to_string)?;
    let me = current_profile(&app)?;
    let event = managed(&app, sid, me.id, |state, perms| view::roles::member_role(state, me.id, perms, uid, rid, grant))?;
    apply_and_broadcast(&app, &handle, sid, event).await?;
    channel_lock::tend_server(&app, &handle, sid).await;
    Ok(())
}

#[tauri::command]
async fn start_mic_test(app: tauri::State<'_, App>) -> CmdResult<()> {
    if app.mic_test.lock_or_recover().is_some() {
        return Ok(());
    }
    let test = open_mic_test(&app).map_err(err_to_string)?;
    *app.mic_test.lock_or_recover() = Some(test);
    tend_voice_devices(&app);
    Ok(())
}

#[tauri::command]
async fn ask_for_microphone() -> Option<bool> {
    call_service::ask_for_microphone().await
}

#[tauri::command]
async fn stop_mic_test(app: tauri::State<'_, App>) -> CmdResult<()> {
    *app.mic_test.lock_or_recover() = None;
    tend_voice_devices(&app);
    Ok(())
}

fn is_data_url_safe_image_mime(peer_supplied: &str) -> bool {
    let subtype = peer_supplied.strip_prefix("image/").unwrap_or("");
    !subtype.is_empty() && subtype.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-'))
}

const AUTO_PREVIEW_BYTES: u64 = 5 * 1024 * 1024;

fn preview_limit(clicked: bool) -> u64 {
    if clicked {
        commy_net::node::MAX_BLOB_BYTES
    } else {
        AUTO_PREVIEW_BYTES
    }
}

#[tauri::command]
async fn get_attachment_preview(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    blob: String,
    provider: Option<String>,
    mime: String,
    size_bytes: Option<u64>,
    clicked: Option<bool>,
    shared: Option<bool>,
    server_id: Option<String>,
    name: Option<String>,
) -> CmdResult<String> {
    if !is_data_url_safe_image_mime(&mime) {
        return Err("not an image".into());
    }
    let max = preview_limit(clicked.unwrap_or(false));
    if size_bytes.is_some_and(|size| size > max) {
        return Err("image too large to preview".into());
    }
    let shared = shared.unwrap_or(false);
    let held = match shared {
        true => pictures::fetch(&app.http, &blob, max).await,
        false => None,
    };
    let bytes = match held {
        Some(bytes) => bytes,
        None => {
            let named = sent_name(name.as_deref(), size_bytes);
            let bytes = fetch_attachment(&app, &handle, &blob, provider.as_deref(), server_id.as_deref(), max, named).await?;
            if shared {
                pictures::offer(&app.http, &blob, &bytes);
            }
            bytes
        }
    };
    if bytes.len() as u64 > max {
        return Err("image too large to preview".into());
    }
    Ok(data_url(&mime, &bytes))
}

fn servers_showing_profile_image(app: &App, blob: &str) -> Vec<ServerId> {
    let servers = app.servers.lock_or_recover();
    servers
        .values()
        .filter(|state| state.profiles.values().any(|p| profile_images::image_blobs(p).iter().any(|b| b == blob)))
        .map(|state| state.server.id)
        .collect()
}

fn owners_home_of_picture(app: &App, blob: &str) -> Option<String> {
    let mine = away_homes::own_home(app)?;
    let home = {
        let servers = app.servers.lock_or_recover();
        let dms = app.dms.lock_or_recover();
        let profiles = servers.values().flat_map(|state| state.profiles.values()).chain(dms.contacts.values());
        view::away::picture_home(profiles, &mine, blob)
    }?;
    (!server_guard::blocks_origin(&home)).then_some(home)
}

async fn picture_from_owners_home(app: &App, blob: &str, max: u64) -> Option<Vec<u8>> {
    let home = owners_home_of_picture(app, blob)?;
    let sync = away_homes::sync_now(app, &home).await?;
    pictures::fetch_on(&app.http, &sync, blob, max).await.filter(|bytes| view::pictures::is_profile_picture(bytes))
}

pub(crate) async fn profile_image_bytes(app: &App, blob: &str, provider: Option<&str>) -> CmdResult<Vec<u8>> {
    if let Some(bytes) = profile_images::cached(app, blob) {
        return Ok(bytes);
    }
    let max = profile_images::MAX_PROFILE_IMAGE_BYTES as u64;
    if let Some(bytes) = pictures::fetch(&app.http, blob, max).await.filter(|bytes| view::pictures::is_profile_picture(bytes)) {
        profile_images::keep_if_wanted(app, blob, &bytes);
        return Ok(bytes);
    }
    if let Some(bytes) = picture_from_owners_home(app, blob, max).await {
        profile_images::keep_if_wanted(app, blob, &bytes);
        pictures::offer(&app.http, blob, &bytes);
        return Ok(bytes);
    }
    let (fetcher, sources) = {
        let net = app.net.lock().await;
        let node = net.as_ref().ok_or("network is not ready yet")?;
        let neighbors = servers_showing_profile_image(app, blob).into_iter().flat_map(|s| node.neighbors(s)).collect();
        (node.blob_fetcher(), blob_sources(provider.unwrap_or_default(), neighbors))
    };
    let mut attempts: Vec<Option<&str>> = sources.iter().filter(|s| !s.is_empty()).map(|s| Some(s.as_str())).collect();
    if attempts.is_empty() {
        attempts.push(None);
    }
    let mut failure = String::from("nobody who has it is online");
    for source in attempts {
        match fetcher.fetch(blob, source, max).await {
            Ok(bytes) if view::pictures::is_profile_picture(&bytes) => {
                profile_images::keep_if_wanted(app, blob, &bytes);
                pictures::offer(&app.http, blob, &bytes);
                return Ok(bytes);
            }
            Ok(_) => failure = "not a profile picture".to_string(),
            Err(e) => failure = err_to_string(e),
        }
    }
    Err(failure)
}

#[tauri::command]
async fn get_profile_image(app: tauri::State<'_, App>, blob: String, provider: Option<String>) -> CmdResult<String> {
    let bytes = profile_image_bytes(&app, &blob, provider.as_deref()).await?;
    Ok(picture_data_url(&bytes))
}

#[tauri::command]
fn get_voice_settings(app: tauri::State<App>) -> VoiceSettings {
    let voice = app.voice.lock_or_recover().clone();
    if voice.pronouns.is_some() {
        return voice;
    }
    match pronouns_shared_in_servers(&app) {
        Some(found) => app.update_voice(|voice| voice.pronouns = Some(found)),
        None => voice,
    }
}

fn pronouns_shared_in_servers(app: &App) -> Option<String> {
    if !app.safety.lock_or_recover().profile_policy.shows_details_to_servers() {
        return None;
    }
    let me = app.profile.lock_or_recover().as_ref()?.id;
    let servers = app.servers.lock_or_recover();
    view::profile::own_pronouns(servers.values().map(|state| &state.server), me)
}

#[tauri::command]
fn set_noise_cancellation(app: tauri::State<App>, enabled: bool) -> VoiceSettings {
    app.update_voice(|voice| {
        voice.noise_cancellation = enabled;
        app.processor
            .lock_or_recover()
            .set_noise_cancellation(enabled);
    })
}

#[tauri::command]
fn set_noise_engine(app: tauri::State<App>, engine: String) -> CmdResult<VoiceSettings> {
    let chosen = commy_audio::NoiseEngine::from_label(&engine).ok_or("unknown noise engine")?;
    Ok(app.update_voice(|voice| {
        voice.noise_engine = chosen.label().to_string();
        let mut processor = app.processor.lock_or_recover();
        processor.set_noise_engine(chosen);
        tracing::info!("microphone noise engine {} chosen, {} running", chosen.label(), processor.noise_engine().label());
    }))
}

#[tauri::command]
fn set_echo_cancellation(app: tauri::State<App>, enabled: bool) -> VoiceSettings {
    app.update_voice(|voice| {
        voice.echo_cancellation = enabled;
        app.processor.lock_or_recover().set_echo_cancellation(enabled);
    })
}

#[tauri::command]
fn set_voice_filter(app: tauri::State<App>, handle: tauri::AppHandle, filter: String) -> CmdResult<VoiceSettings> {
    let chosen = commy_audio::filters::VoiceFilter::from_name(&filter).ok_or("unknown voice filter")?;
    let snapshot = app.update_voice(|voice| voice.voice_filter = chosen.name().to_string());
    let server = app.voice_session.lock_or_recover().as_ref().map(|s| s.server);
    announce_voice_filter(&app, &handle, server, false);
    Ok(snapshot)
}

fn announce_voice_filter(app: &App, handle: &tauri::AppHandle, server: Option<ServerId>, joining: bool) {
    let changed = voice_filter::apply_for(app, server).is_some();
    if changed || joining {
        let held = app.voice_filter_held_back.load(std::sync::atomic::Ordering::Relaxed);
        let _ = handle.emit("voice-filter-held", serde_json::json!({ "held": held, "server": server.map(|s| s.to_string()), "news": changed }));
    }
}

#[tauri::command]
fn set_auto_level(app: tauri::State<App>, enabled: bool) -> VoiceSettings {
    app.update_voice(|voice| {
        voice.auto_level = enabled;
        app.processor.lock_or_recover().set_auto_level(enabled);
    })
}

#[tauri::command]
async fn set_muted(app: tauri::State<'_, App>, handle: tauri::AppHandle, muted: bool) -> CmdResult<VoiceSettings> {
    let snapshot = app.update_voice(|voice| voice.muted = muted);
    apply_voice_gates(&app);
    announce_voice_state(&app, &handle).await;
    Ok(snapshot)
}

async fn say_seat_again(handle: tauri::AppHandle, sid: ServerId, channel: ChannelId) {
    tokio::time::sleep(std::time::Duration::from_secs(view::activities::SAY_SEAT_AGAIN_SECS)).await;
    let app = handle.state::<App>();
    let still_here = app.voice_session.lock_or_recover().as_ref().is_some_and(|s| s.server == sid && s.channel == channel);
    if still_here {
        announce_voice_state(&app, &handle).await;
    }
}

async fn announce_voice_state(app: &tauri::State<'_, App>, handle: &tauri::AppHandle) {
    let Some((sid, channel)) = app.voice_session.lock_or_recover().as_ref().map(|s| (s.server, s.channel)) else { return };
    let Ok(profile) = current_profile(app) else { return };
    let (muted, deafened) = {
        let voice = app.voice.lock_or_recover();
        (voice.muted, voice.deafened)
    };
    let (event, hand) = {
        let mut servers = app.servers.lock_or_recover();
        let Some(state) = servers.get_mut(&sid) else { return };
        let since = state.voice_since(profile.id).unwrap_or_else(|| chrono::Utc::now().timestamp());
        let event = ServerEvent::VoiceState {
            user: profile.id,
            channel: Some(channel),
            muted,
            deafened,
            since: Some(since),
        };
        let _ = state.apply(event.clone());
        let hand = (state.hand_of(profile.id) == Some(channel))
            .then(|| ServerEvent::HandRaise { server: sid, channel, user: profile.id, raised: true });
        (event, hand)
    };
    broadcast_event(app, sid, event).await;
    if let Some(hand) = hand {
        broadcast_event(app, sid, hand).await;
    }
    let _ = handle.emit("server-event", &sid.to_string());
}

fn apply_voice_gates(app: &App) {
    let (muted, deafened) = {
        let voice = app.voice.lock_or_recover();
        (voice.muted, voice.deafened)
    };
    let forced_mute = app.forced_mute.load(std::sync::atomic::Ordering::Relaxed);
    let audience = app.audience.load(std::sync::atomic::Ordering::Relaxed);
    let deaf = deafened || deafened_by_room_or_moderator(app);
    app.processor.lock_or_recover().set_muted(muted || deaf || forced_mute || audience);
    if let Some(session) = app.voice_session.lock_or_recover().as_ref() {
        session.deafened.store(deaf, std::sync::atomic::Ordering::Relaxed);
    }
    apply_stream_volume(app);
    tend_voice_devices(app);
}

fn announce_new_owner(app: &App, handle: &tauri::AppHandle, sid: ServerId, user: UserId) {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let (name, who) = {
        let servers = app.servers.lock_or_recover();
        let Some(state) = servers.get(&sid) else { return };
        (state.server.name.clone(), view::display_name(state, user))
    };
    let _ = handle.emit(
        "owner-changed",
        serde_json::json!({ "server": sid.to_string(), "name": name, "user": user.to_string(), "who": who, "mine": me == Some(user) }),
    );
}

async fn follow_voice_move(handle: &tauri::AppHandle, sid: ServerId, channel: Option<ChannelId>) {
    let app = handle.state::<App>();
    let in_voice_here = app.voice_session.lock_or_recover().as_ref().is_some_and(|s| s.server == sid);
    if !in_voice_here {
        return;
    }
    let name = channel.and_then(|c| {
        let servers = app.servers.lock_or_recover();
        servers.get(&sid).and_then(|s| s.server.channel(c)).map(|c| c.name.clone())
    });
    if channel.is_some() && name.is_none() {
        return;
    }
    tracing::info!("a moderator moved us to {name:?}");
    let moved = set_voice_channel(handle.state::<App>(), handle.clone(), sid.to_string(), channel.map(|c| c.to_string())).await;
    if moved.is_ok() {
        let _ = handle.emit(
            "voice-moved",
            serde_json::json!({ "server": sid.to_string(), "channel": channel.map(|c| c.to_string()), "name": name }),
        );
    }
}

fn refresh_forced_voice(app: &App, handle: &tauri::AppHandle) {
    let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
    let session = app.voice_session.lock_or_recover().as_ref().map(|s| (s.server, s.channel));
    let gates = match (me, session) {
        (Some(me), Some((sid, channel))) => app.servers.lock_or_recover().get(&sid).map(|s| view::calls::VoiceGates::of(s, channel, me, chrono::Utc::now())),
        _ => None,
    };
    let (muted, deafened, audience) = gates.as_ref().map_or((false, false, false), |g| (g.muted, g.deafened, g.audience));
    let afk = gates.as_ref().is_some_and(|g| g.afk);
    if let (Some(session), Some(gates)) = (app.voice_session.lock_or_recover().as_mut(), gates) {
        session.set_timeouts(gates.timeouts);
    }
    let was = (
        app.forced_mute.swap(muted, std::sync::atomic::Ordering::Relaxed),
        app.forced_deaf.swap(deafened, std::sync::atomic::Ordering::Relaxed),
    );
    let was_audience = app.audience.swap(audience, std::sync::atomic::Ordering::Relaxed);
    let was_afk = app.afk_parked.swap(afk, std::sync::atomic::Ordering::Relaxed);
    apply_voice_gates(app);
    announce_voice_filter(app, handle, session.map(|(sid, _)| sid), false);
    if was != (muted, deafened) {
        let _ = handle.emit("voice-moderated", serde_json::json!({ "muted": muted, "deafened": deafened }));
    }
    if was_audience != audience {
        let _ = handle.emit("stage-role", serde_json::json!({ "audience": audience }));
    }
    if was_afk != afk {
        let _ = handle.emit("voice-afk", afk_payload(session, afk));
    }
    if afk && app.camera.lock_or_recover().is_some() {
        let handle = handle.clone();
        account_session::spawn(async move { stop_camera_for_afk(&handle).await });
    }
}

async fn stop_camera_for_afk(handle: &tauri::AppHandle) {
    let app = handle.state::<App>();
    let Some(session) = app.camera.lock_or_recover().take() else { return };
    let Ok(profile) = current_profile(&app) else { return };
    let off = ServerEvent::CameraState { user: profile.id, channel: session.channel, active: false };
    if let Err(e) = apply_and_broadcast(&app, handle, session.server, off).await {
        tracing::warn!("turning the camera off for AFK: {e}");
    }
    let _ = handle.emit("camera-off-afk", ());
}

fn afk_payload(session: Option<(ServerId, ChannelId)>, afk: bool) -> serde_json::Value {
    serde_json::json!({
        "server": session.map(|(sid, _)| sid.to_string()),
        "channel": session.map(|(_, channel)| channel.to_string()),
        "afk": afk,
    })
}

#[tauri::command]
async fn set_deafened(app: tauri::State<'_, App>, handle: tauri::AppHandle, deafened: bool) -> CmdResult<VoiceSettings> {
    let snapshot = app.update_voice(|voice| {
        voice.deafened = deafened;
        if deafened {
            voice.muted = true;
        }
    });
    apply_voice_gates(&app);
    announce_voice_state(&app, &handle).await;
    Ok(snapshot)
}

async fn broadcast_event(app: &App, server: ServerId, event: ServerEvent) {
    let payload = app.wire_for(server, event);
    match &payload {
        WirePayload::Event(ServerEvent::MemberJoin { profile, .. }) => community_sync::announce_profile(server, profile, &payload),
        WirePayload::Signed(signed) => match &signed.event {
            ServerEvent::MemberJoin { profile, .. } => community_sync::announce_profile(server, profile, &payload),
            _ => community_sync::publish(server, &payload),
        },
        _ => community_sync::publish(server, &payload),
    }
    broadcast(app, server, payload).await;
}

fn remote_action_ok(app: &App, server: ServerId, event: &ServerEvent, action: Option<commy_core::Action>) -> bool {
    let servers = app.servers.lock_or_recover();
    let Some(state) = servers.get(&server) else { return false };
    match action {
        Some(action) => state.admits_signed(&SignedEvent { action, event: event.clone() }).is_ok(),
        None => state.admits_unsigned(event).is_ok(),
    }
}

pub(crate) async fn broadcast(app: &App, server: ServerId, payload: WirePayload) {
    let Some(sending) = app.net.lock().await.as_ref().map(|node| node.broadcast(server, payload)) else { return };
    if let Err(e) = sending.await {
        tracing::warn!("broadcast failed: {e}");
    }
}

fn settle_placeholders(app: &App, invites: &std::collections::HashMap<ServerId, String>, node: [u8; 32]) {
    catchup::mark_joined_placeholders(app, invites, node);
    catchup::release_own_servers(app, invites);
}

fn start_server_sync(handle: &tauri::AppHandle, events: tokio::sync::mpsc::UnboundedSender<NetEvent>, node: [u8; 32]) -> bool {
    let app = handle.state::<App>();
    let invites = app.data_dir().map(|dir| persist::load_invites(dir)).unwrap_or_default();
    settle_placeholders(&app, &invites, node);
    *app.sync_feed.lock_or_recover() = Some(state::SyncFeed { events, node });
    account_session::spawn(community_sync::run(handle.clone()));
    true
}

async fn forward_net_events(mut from: tokio::sync::mpsc::UnboundedReceiver<NetEvent>, to: tokio::sync::mpsc::UnboundedSender<NetEvent>) {
    while let Some(event) = from.recv().await {
        if to.send(event).is_err() {
            return;
        }
    }
}

async fn run_net_loop(
    handle: tauri::AppHandle,
    mut events: tokio::sync::mpsc::UnboundedReceiver<NetEvent>,
) {
    while let Some(event) = events.recv().await {
        let app = handle.state::<App>();
        match event {
            NetEvent::Event { server, sender, event, action } => {
                if let ServerEvent::TypingStart { channel, user } = &event {
                    if remote_action_ok(&app, server, &event, action) {
                        liveness::heard(&app, server, *user, std::time::Instant::now());
                        let _ = handle.emit(
                            "typing",
                            serde_json::json!({ "server": server.to_string(), "channel": channel.to_string(), "user": user.to_string() }),
                        );
                    }
                    continue;
                }
                if matches!(event, ServerEvent::SoundboardPlay { .. } | ServerEvent::SharedSoundPlay { .. }) {
                    if remote_action_ok(&app, server, &event, action) {
                        on_remote_sound(&app, &handle, server, &event);
                    }
                    continue;
                }
                if matches!(event, ServerEvent::ActivityInput { .. } | ServerEvent::ActivityQueue { .. }) {
                    if remote_action_ok(&app, server, &event, action) {
                        on_remote_activity_step(&app, &handle, server, &event);
                    }
                    continue;
                }
                let activity_set = match &event {
                    ServerEvent::ActivitySet { channel, activity, by, .. } => Some(activity_set_view(server, *channel, activity, *by)),
                    _ => None,
                };
                let media_watch_set = match &event {
                    ServerEvent::MediaWatchSet { channel, watch, by, .. } => Some(media_watch_set_view(server, *channel, watch, *by)),
                    _ => None,
                };
                if matches!(event, ServerEvent::DoorbellSet { .. }) {
                    doorbell::on_announce(&app, server, &event);
                    continue;
                }
                if let ServerEvent::ScreenShare { user, active: true, .. } = &event {
                    app.share_seen.lock_or_recover().insert((server, *user), std::time::Instant::now());
                }
                let moderation = changes_who_may_do_what(&event)
                    || matches!(event, ServerEvent::VoiceModerate { .. } | ServerEvent::MemberTimeout { .. } | ServerEvent::StageSet { .. } | ServerEvent::AfkChannelSet { .. });
                let priority = matches!(
                    event,
                    ServerEvent::VoiceState { .. }
                        | ServerEvent::VoiceMove { .. }
                        | ServerEvent::RoleAssign { .. }
                        | ServerEvent::RoleUnassign { .. }
                        | ServerEvent::RoleUpdate { .. }
                        | ServerEvent::RoleDelete { .. }
                        | ServerEvent::OwnerTransfer { .. }
                );
                let my_timeout = match &event {
                    ServerEvent::MemberTimeout { user, until, .. }
                        if app.profile.lock_or_recover().as_ref().is_some_and(|p| p.id == *user) =>
                    {
                        Some(until.map(|t| t.timestamp_millis()))
                    }
                    _ => None,
                };
                let access = matches!(
                    event,
                    ServerEvent::ChannelAccessSet { .. }
                        | ServerEvent::RoleUnassign { .. }
                        | ServerEvent::RoleDelete { .. }
                        | ServerEvent::RoleUpdate { .. }
                );
                let my_id = app.profile.lock_or_recover().as_ref().map(|p| p.id);
                let removal = removal_of_me(&event, action.as_ref(), my_id);
                let own_leave = own_leave_elsewhere(&event, action.as_ref(), my_id);
                let blocks_homes = matches!(event, ServerEvent::HomesBlocked { .. });
                let home_put_me_out: bool;
                let new_owner = match &event {
                    ServerEvent::OwnerTransfer { user, .. } => Some(*user),
                    _ => None,
                };
                let moved_me = match &event {
                    ServerEvent::VoiceMove { user, channel, .. }
                        if app.profile.lock_or_recover().as_ref().is_some_and(|p| p.id == *user) =>
                    {
                        Some(*channel)
                    }
                    _ => None,
                };
                let voice_update = match &event {
                    ServerEvent::VoiceState { user, channel, .. } => Some((*user, *channel)),
                    _ => None,
                };
                let voice_heard = view::activities::voice_subject(&event).map(|user| (user, event.clone()));
                let deletion = deleted::is_notice(&event)
                    .then(|| action.map(|action| SignedEvent { action, event: event.clone() }))
                    .flatten();
                let holdable = catchup::holdable(&event);
                let about = commy_core::action::subject(&event);
                let early = app.awaits_snapshot(server);
                let kept = (holdable || action.is_some()).then(|| event.clone());
                let new_emoji = matches!(event, ServerEvent::EmojiAdd { .. }).then(|| event.clone());
                let tag_news = matches!(event, ServerEvent::ServerTagSet { .. } | ServerEvent::ServerRename { .. });
                let profile_changed = match &event {
                    ServerEvent::ProfileUpdate { profile } | ServerEvent::MemberJoin { profile, .. } => Some(profile.id),
                    _ => None,
                };
                let replayed = sender == commy_net::community_streams::SERVICE_SENDER;
                let presence = outbox::online_user(&event).filter(|_| !replayed);
                let device_presence = match &event {
                    ServerEvent::PresenceUpdate { user, presence } => Some((*user, *presence)),
                    _ => None,
                };
                let device_news = matches!(event, ServerEvent::DeviceAnnounce { .. }).then(|| event.clone());
                let joiner = match &event {
                    ServerEvent::MemberJoin { profile, .. } => Some(profile.id),
                    _ => None,
                };
                let before_join = action.as_ref().is_some_and(|action| {
                    app.servers.lock_or_recover().get(&server).is_some_and(|state| catchup::waits_for_membership(state, action.by, &event))
                });
                let seat_news = liveness::seat_news(&event);
                let lanes_changed = commy_net::community_streams::changes_lanes(&event);
                let speaker = liveness::speaker(&event, action.as_ref()).filter(|_| !replayed);
                let mut runs_to_hand_over = Vec::new();
                let (applied, was_online, new_message, pinned) = {
                    let mut servers = app.servers.lock_or_recover();
                    match servers.get_mut(&server) {
                        Some(state) => {
                            let voice_before = voice_heard.as_ref().map(|(user, _)| view::activities::voice_seen(state, *user));
                            let was_online = presence.map(|(user, _)| {
                                state.profiles.get(&user).is_some_and(|p| p.presence.is_visible_online())
                            });
                            let shown = profile_changed
                                .filter(|_| replayed)
                                .map(|user| state.profiles.get(&user).map_or(Presence::Offline, |p| p.presence));
                            let fresh_presence = device_presence.is_some() && state.signed_recently(&event, action.as_ref(), chrono::Utc::now().timestamp_millis());
                            let was_member = my_id.is_some_and(|me| state.server.is_member(me));
                            let (mut applied, new_message, pinned) = catchup::apply_live(state, event, action);
                            if let (Ok(_), Some(me), Some(before), Some((_, heard))) = (&applied, my_id, voice_before, &voice_heard) {
                                runs_to_hand_over = view::activities::runs_to_hand_over(state, me, before, heard);
                            }
                            home_put_me_out = blocks_homes && was_member && my_id.is_some_and(|me| state.put_out_by_home(me));
                            if applied.is_ok() {
                                liveness::heard_seat_news(&app, state, seat_news, std::time::Instant::now());
                            }
                            if let (Some(user), Some(shown)) = (profile_changed, shown) {
                                if let Some(profile) = state.profiles.get_mut(&user) {
                                    profile.presence = shown;
                                }
                            }
                            if let (true, Ok(_), Some((user, said))) = (fresh_presence, &applied, device_presence) {
                                let now = std::time::Instant::now();
                                if liveness::settle_device_presence(&app, state, user, &sender, said, now, action.map(|a| a.at)) {
                                    applied = Ok(true);
                                }
                            }
                            (applied, was_online, new_message, pinned)
                        }
                        None => continue,
                    }
                };
                if let (Ok(_), Some(news)) = (&applied, &device_news) {
                    devices::on_announce(&handle, server, news).await;
                }
                for run in std::mem::take(&mut runs_to_hand_over) {
                    outbox::broadcast_local(&app, server, run).await;
                }
                if applied.is_ok() {
                    if let Some(user) = speaker {
                        let now = std::time::Instant::now();
                        liveness::heard(&app, server, user, now);
                        liveness::heard_device(&app, server, user, &view::liveness::node_hex(&sender), now);
                    }
                    if let Some(user) = pinned.or(joiner) {
                        catchup::release_held(&handle, server, &[user]);
                    }
                    if let (Some((user, now)), Some(false)) = (presence, was_online) {
                        if now.is_visible_online() {
                            outbox::wake_dm(&app, user);
                        }
                    }
                }
                match applied {
                    Ok(true) => {
                        if let Some(notice) = removal.or(home_put_me_out.then_some(HOME_BLOCKED)) {
                            on_removed(&app, &handle, server, notice, removal.and(action.as_ref()).map(|a| a.at)).await;
                            continue;
                        }
                        if let Some(at) = own_leave {
                            follow_own_leave(&app, &handle, server, at).await;
                            continue;
                        }
                        if let Some(notice) = deletion {
                            on_server_deleted(&app, &handle, server, notice);
                            continue;
                        }
                        app.persist_server(server);
                        directory::server_changed(&app, server);
                        if tag_news {
                            refresh_worn_tag(&app, &handle).await;
                        }
                        if let Some(user) = new_owner {
                            app.follow_owner(server);
                            announce_new_owner(&app, &handle, server, user);
                        }
                        if let Some(event) = &new_emoji {
                            prefetch_emoji(&handle, event);
                        }
                        if let Some(user) = profile_changed {
                            let stored = app.servers.lock_or_recover().get(&server).and_then(|s| s.profiles.get(&user).cloned());
                            if let Some(profile) = stored {
                                profile_images::prefetch(&handle, &profile);
                            }
                            if app.safety.lock_or_recover().in_friends_list(user) {
                                let _ = handle.emit("friends-changed", serde_json::json!({ "user": user.to_string() }));
                            }
                        }
                        if lanes_changed {
                            community_sync::refresh_soon(&handle);
                        }
                        if moderation {
                            refresh_forced_voice(&app, &handle);
                        }
                        if priority {
                            refresh_priority_speakers(&app);
                        }
                        if let Some(until) = my_timeout {
                            let _ = handle.emit("timed-out", serde_json::json!({ "server": server.to_string(), "until": until }));
                        }
                        if let Some(channel) = moved_me {
                            follow_voice_move(&handle, server, channel).await;
                        }
                        if let Some(view) = activity_set {
                            let _ = handle.emit("activity-set", view);
                        }
                        if let Some(view) = media_watch_set {
                            let _ = handle.emit("media-watch-set", view);
                        }
                        if access {
                            leave_unseen_voice(&app, &handle, server).await;
                        }
                        if let Some((user, channel)) = voice_update {
                            react_to_voice_change(&app, &handle, server, user, channel);
                        }
                        if let Some(message) = new_message {
                            doorbell::arrived(&handle, server, message.id);
                            notify_new_message(&app, &handle, server, &message);
                            kept_files::store_new(&handle, server, &message);
                        }
                        let _ = handle.emit("server-event", &server.to_string());
                    }
                    Ok(false) => {}
                    Err(e) => match (e, kept, action) {
                        (_, Some(event), Some(action)) if early => {
                            app.catchup.lock_or_recover().hold_early(server, SignedEvent { action, event }, std::time::Instant::now())
                        }
                        (StoreError::UnknownAuthorKey(signer), Some(event), _) if holdable => {
                            catchup::hold(&app, server, signer, event)
                        }
                        (refused @ (StoreError::UnknownAuthorKey(_) | StoreError::NotAllowed), Some(event), Some(action))
                            if before_join || !matches!(refused, StoreError::NotAllowed) =>
                        {
                            let signed = SignedEvent { action, event };
                            app.catchup.lock_or_recover().hold_action(server, signed, std::time::Instant::now())
                        }
                        (e, _, _) => tracing::warn!("rejected remote event about {}: {e}", about.as_deref().unwrap_or("something")),
                    },
                }
            }
            NetEvent::SyncRequested { server, .. } => {
                for payload in catchup::sync_replies(&app, server) {
                    broadcast(&app, server, payload).await;
                }
            }
            NetEvent::SyncReceived { server, payload } => {
                if catchup::apply_snapshot(&handle, server, payload) {
                    community_sync::refresh_soon(&handle);
                    knock::wait_outside(&app, &handle, server).await;
                }
            }
            NetEvent::VoiceDial { .. } => {}
            NetEvent::NeighborUp { server, peer } => {
                let notice = app.deleted.lock_or_recover().notice(server);
                if let Some(notice) = notice {
                    broadcast(&app, server, WirePayload::Signed(notice)).await;
                    continue;
                }
                let me = app.profile.lock_or_recover().clone();
                let Some(me) = me else { continue };
                let my_id = me.id;
                let needs_sync = app.awaits_snapshot(server);
                let mut profile = app.announced(me);
                let member = match app.servers.lock_or_recover().get(&server) {
                    Some(state) => {
                        devices::point_at_voice(state, &mut profile);
                        state.server.is_current_member(my_id)
                    }
                    None => false,
                };
                if member || needs_sync {
                    broadcast_event(&app, server, ServerEvent::MemberJoin { server, profile }).await;
                }
                if needs_sync {
                    broadcast(&app, server, WirePayload::SyncRequest).await;
                }
                for payload in neighbor_announcements(&app, server, my_id) {
                    broadcast(&app, server, payload).await;
                }
                devices::announce(&app, server).await;
                if app.voice_session.lock_or_recover().as_ref().is_some_and(|s| s.server == server) {
                    announce_voice_state(&app, &handle).await;
                }
                outbox::flush_queued(&app, server).await;
                outbox::wake_dms_for_node(&app, peer);
                catchup::on_neighbor_up(&handle, server, peer);
                doorbell::announce(&handle, server);
            }
            NetEvent::CaughtUp { server, peer, report } => {
                catchup::on_caught_up(&handle, server, peer, &report);
            }
            NetEvent::Wake { from } => wake::handle_wake(&handle, from),
        }
    }
}

fn react_to_voice_change(
    app: &tauri::State<'_, App>,
    handle: &tauri::AppHandle,
    server: ServerId,
    user: UserId,
    channel: Option<ChannelId>,
) {
    let session_channel = {
        let session = app.voice_session.lock_or_recover();
        match session.as_ref() {
            Some(s) if s.server == server => Some(s.channel),
            _ => None,
        }
    };
    let Some(our_channel) = session_channel else { return };
    if app.profile.lock_or_recover().as_ref().is_some_and(|p| p.id == user) {
        return;
    }

    match channel {
        Some(ch) if ch == our_channel => {
            let (me, our_hex) = {
                let profile = app.profile.lock_or_recover().clone();
                let hex = app.node_hex.lock_or_recover().clone();
                match (profile, hex) {
                    (Some(p), Some(h)) => (p, h),
                    _ => return,
                }
            };
            let their_hex = app.servers.lock_or_recover().get(&server).and_then(|s| s.voice_node(user));
            let Some(their_hex) = their_hex else { return };
            if should_dial(&our_hex, &their_hex) && claim_voice_dial(app, our_channel, user) {
                dial_voice_peer(handle, server, user, their_hex, our_channel, me.id);
            }
        }
        _ => {
            if let Some(session) = app.voice_session.lock_or_recover().as_mut() {
                session.detach_peer(user);
            }
        }
    }
}

fn notify_new_message(app: &tauri::State<'_, App>, handle: &tauri::AppHandle, sid: ServerId, message: &Message) {
    let keys = channel_lock::holder_of(app);
    let Some(me) = app.profile.lock_or_recover().as_ref().map(|p| p.id) else { return };
    let payload = {
        let servers = app.servers.lock_or_recover();
        let Some(state) = servers.get(&sid) else { return };
        if !state.server.can_view(message.channel, me) {
            return;
        }
        if keys.hold(state, message).is_some() {
            return;
        }
        if state.profiles.get(&message.author).is_some_and(server_guard::blocks_profile) {
            return;
        }
        let Some(message) = keys.open(state, message) else { return };
        let names = app.profile.lock_or_recover().as_ref().map(|profile| state.server.names_that_mention(profile)).unwrap_or_default();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mentions = state.server.mentions_of(message.author, &message.content, me, &names);
        serde_json::json!({
            "server": sid.to_string(),
            "server_name": state.server.name,
            "channel": message.channel.to_string(),
            "channel_name": state.server.channel(message.channel).map(|c| c.name.clone()).unwrap_or_default(),
            "announcement": state.server.channel(message.channel).is_some_and(|c| c.kind == ChannelKind::Announcement),
            "sensitive": state.server.channel(message.channel).is_some_and(|c| c.sensitive),
            "author": message.author.to_string(),
            "author_name": view::known_name_of(state, message.author).unwrap_or_else(|| "Someone".into()),
            "mentioned": mentions.any(),
            "mentions": mentions.kinds(),
            "content": message.content,
            "at": message.created_at.timestamp(),
            "has_attachments": message.files().next().is_some(),
            "voice_message": commy_core::message::only_a_voice_message(&message.content, message.attachments.iter()),
            "tts": message.speaks_for(state.server.permissions_for(message.author)),
            "id": message.id.to_string(),
            "at_ms": message.created_at.timestamp_millis(),
        })
    };
    let _ = handle.emit("message-created", payload);
}

#[tauri::command]
fn notify(handle: tauri::AppHandle, title: String, body: String, target: Option<String>) -> CmdResult<()> {
    let target = target.filter(|t| toast::valid_target(t));
    toast::show(&handle, &safety::truncate(&title, 80), &safety::truncate(&body, 240), target)
}

#[tauri::command]
fn set_unread(handle: tauri::AppHandle, count: u32) {
    tray::set_unread(&handle, count);
}

#[tauri::command]
fn debug_log_status() -> debug_log::LogStatus {
    debug_log::status()
}

#[tauri::command]
fn set_verbose_logging(enabled: bool) -> CmdResult<debug_log::LogStatus> {
    debug_log::set_verbose(enabled)
}

#[tauri::command]
fn open_log_folder() -> CmdResult<()> {
    let folder = debug_log::folder().ok_or("Logs are not being saved on this device")?;
    #[cfg(desktop)]
    return open::that_detached(folder).map_err(err_to_string);
    #[cfg(mobile)]
    {
        let _ = folder;
        Err("Save the log file instead".into())
    }
}

#[tauri::command]
async fn save_log_bundle(handle: tauri::AppHandle) -> CmdResult<Option<String>> {
    let now = chrono::Local::now();
    let header = format!(
        "Commy {} on {} {}
Saved {}
Detailed logging {}
This file stays on your device until you share it. It has no messages, keys or passwords.
",
        updater::current_version(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        if debug_log::status().verbose { "on" } else { "off" },
    );
    let text = debug_log::bundle(&header)?;
    picker::save_file(&handle, &debug_log::bundle_name(now), text.into_bytes()).await
}

#[tauri::command]
async fn run_connection_check(app: tauri::State<'_, App>) -> CmdResult<commy_net::ConnectionCheck> {
    let checker = app.net.lock().await.as_ref().map(CommyNode::connection_checker).ok_or("Commy is still starting its connection")?;
    let warm = match checker.relay_probe_url() {
        Some(probe) => relay_ping::warm_round_trip(probe).await,
        None => None,
    };
    let check = checker.run_with_warm_relay_rtt(warm).await;
    tracing::info!(
        "connection check: quality {:?}, direct {:?}, relay reachable {}, relay round trip {:?} ms (warm {:?} ms), ipv6 {}, sign-in page {}",
        check.quality,
        check.direct,
        check.relay_reachable,
        check.relay_rtt_ms,
        warm.map(|rtt| rtt.as_millis()),
        check.ipv6,
        check.sign_in_page
    );
    Ok(check)
}

#[tauri::command]
async fn voice_gate(app: tauri::State<'_, App>) -> CmdResult<commy_net::voice_gate::GateView> {
    Ok(voice_gate::current(&app).await)
}

#[tauri::command]
fn set_wait_for_connection(app: tauri::State<App>, enabled: bool) -> VoiceSettings {
    app.update_voice(|voice| voice.wait_for_connection = enabled)
}

#[tauri::command]
fn set_close_to_tray(app: tauri::State<App>, enabled: bool) -> VoiceSettings {
    app.update_voice(|voice| voice.close_to_tray = enabled)
}

#[tauri::command]
fn tray_prompt_due(app: tauri::State<App>) -> bool {
    cfg!(desktop) && !app.voice.lock_or_recover().tray_prompt_seen
}

#[tauri::command]
fn autostart_allowed() -> bool {
    cfg!(desktop) && instance::autostart_allowed_here()
}

#[tauri::command]
fn finish_tray_prompt(
    app: tauri::State<App>,
    handle: tauri::AppHandle,
    autostart: bool,
    close_to_tray: bool,
) -> VoiceSettings {
    #[cfg(desktop)]
    if instance::autostart_allowed_here() {
        let _ = set_autostart(handle, autostart);
    }
    #[cfg(mobile)]
    let _ = (&handle, autostart);
    app.update_voice(|voice| {
        voice.tray_prompt_seen = true;
        voice.close_to_tray = close_to_tray;
    })
}

#[cfg(mobile)]
#[tauri::command]
fn get_autostart() -> bool {
    false
}

#[cfg(mobile)]
#[tauri::command]
fn set_autostart(_enabled: bool) -> CmdResult<bool> {
    Ok(false)
}

#[cfg(desktop)]
#[tauri::command]
fn get_autostart(handle: tauri::AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    handle.autolaunch().is_enabled().unwrap_or(false)
}

#[cfg(desktop)]
#[tauri::command]
fn set_autostart(handle: tauri::AppHandle, enabled: bool) -> CmdResult<bool> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = handle.autolaunch();
    if enabled && !instance::autostart_allowed_here() {
        return Ok(false);
    }
    if enabled {
        launcher.enable().map_err(|e| e.to_string())?;
    } else {
        launcher.disable().map_err(|e| e.to_string())?;
    }
    handle.state::<App>().update_voice(|voice| voice.autostart_decided = true);
    Ok(launcher.is_enabled().unwrap_or(enabled))
}

#[cfg(desktop)]
fn autostart_default_due(voice: &VoiceSettings, allowed: bool) -> bool {
    allowed && !voice.autostart_decided && !voice.tray_prompt_seen
}

#[cfg(desktop)]
const AUTOSTART_ARG: &str = "--start-with-computer";
#[cfg(desktop)]
const NO_AUTOSTART_ARG: &str = "--no-start-with-computer";

#[cfg(desktop)]
fn autostart_asked_for(args: impl IntoIterator<Item = String>) -> Option<bool> {
    args.into_iter().fold(None, |asked, arg| match arg.as_str() {
        AUTOSTART_ARG => Some(true),
        NO_AUTOSTART_ARG => Some(false),
        _ => asked,
    })
}

#[cfg(desktop)]
fn start_with_computer_by_default(handle: &tauri::AppHandle) {
    if let Some(enabled) = autostart_asked_for(std::env::args().skip(1)) {
        if let Err(e) = set_autostart(handle.clone(), enabled) {
            tracing::warn!("could not change whether Commy starts with the computer: {e}");
        }
        return;
    }
    let due = autostart_default_due(&handle.state::<App>().voice.lock_or_recover(), instance::autostart_allowed_here());
    if !due {
        return;
    }
    if let Err(e) = set_autostart(handle.clone(), true) {
        tracing::warn!("could not set Commy to start with the computer: {e}");
    }
}

#[tauri::command]
fn set_auto_update(app: tauri::State<App>, handle: tauri::AppHandle, enabled: bool) -> VoiceSettings {
    let settings = app.update_voice(|voice| voice.auto_update = enabled);
    account_session::spawn(async move {
        if enabled {
            updater::check(&handle).await;
        } else {
            updater::look(&handle).await;
        }
    });
    settings
}

#[tauri::command]
fn set_update_policy(app: tauri::State<App>, handle: tauri::AppHandle, policy: updater::UpdatePolicy) -> CmdResult<VoiceSettings> {
    let (channel, hold) = policy.settings(instance::TEST_BUILD)?;
    let settings = app.update_voice(|voice| {
        voice.update_channel = channel;
        voice.update_hold = hold;
    });
    updater::policy_changed(&handle);
    Ok(settings)
}

#[tauri::command]
async fn startup_status(handle: tauri::AppHandle) -> CmdResult<startup::StartupView> {
    Ok(startup::current(&handle).await)
}

#[tauri::command]
async fn startup_continue(handle: tauri::AppHandle) -> CmdResult<startup::StartupView> {
    startup::hand_off();
    startup::end_first_load();
    Ok(startup::current(&handle).await)
}

#[tauri::command]
async fn startup_first_load(handle: tauri::AppHandle) -> CmdResult<startup::StartupView> {
    startup::begin_first_load();
    Ok(startup::current(&handle).await)
}

pub(crate) fn leave_cleanly(handle: &tauri::AppHandle) {
    liveness::say_goodbye(&handle.state::<App>());
    catchup::save_unsaved(&handle.state::<App>());
    plex::stop_on_exit(handle);
}

#[tauri::command]
fn get_update_status(handle: tauri::AppHandle) -> updater::UpdateStatus {
    updater::status(&handle)
}

#[tauri::command]
async fn check_for_updates(handle: tauri::AppHandle) -> CmdResult<updater::UpdateStatus> {
    Ok(updater::check(&handle).await)
}

#[tauri::command]
fn restart_to_update(handle: tauri::AppHandle) -> CmdResult<()> {
    updater::restart(&handle)
}

async fn run_dm_loop(
    handle: tauri::AppHandle,
    mut incoming: tokio::sync::mpsc::UnboundedReceiver<commy_net::node::IncomingDm>,
) {
    while let Some(dm) = incoming.recv().await {
        take_dm(&handle, dm, true).await;
    }
}

pub(crate) async fn take_dm(handle: &tauri::AppHandle, dm: commy_net::node::IncomingDm, ring: bool) {
    let app = handle.state::<App>();
    let node = dm.node;
    let Some(envelope) = private_dms::open(handle, dm.envelope).await else { return };
    let dm = commy_net::node::IncomingDm { envelope, node };
    let sender = dm.envelope.message.from;
    let received = if ring { outbox::receive_dm(handle, dm) } else { outbox::receive_dm(&dm_sync::Quiet(handle.clone()), dm) };
    match received {
        outbox::Received::Report { from, content } => receive_report(&app, handle, from, &content),
        outbox::Received::Reply { to, signal } => {
            let _ = send_friend_signal(&app, to, signal, None).await;
        }
        outbox::Received::Call { from, call, note } => calls::on_signal(&app, handle, from, call, note).await,
        outbox::Received::GroupInvite { from, ticket, key } => join_group(&app, handle, from, &ticket, key).await,
        outbox::Received::Nudge { heard, name } => notify_anyway::heard(&app, handle, heard, name),
        outbox::Received::Taken => {
            dm_sync::noticed(handle, sender);
            let contact = app.dms.lock_or_recover().contacts.get(&sender).cloned();
            if let Some(profile) = contact {
                profile_images::prefetch(handle, &profile);
            }
        }
        outbox::Received::Dropped => {}
    }
}

async fn run_media_loop(
    handle: tauri::AppHandle,
    mut channels: tokio::sync::mpsc::UnboundedReceiver<MediaChannel>,
) {
    while let Some(media) = channels.recv().await {
        let app = handle.state::<App>();
        match media.hello.clone() {
            MediaHello::Voice { user, channel } => {
                let server = app.voice_session.lock_or_recover().as_ref().map(|s| s.server);
                let caller = server.map(|server| caller_of(&app, server, user)).unwrap_or_default();
                let mut session = app.voice_session.lock_or_recover();
                match session.as_mut() {
                    Some(s) if s.channel == channel => s.attach_peer(user, media, caller),
                    _ => tracing::debug!("voice call for a channel we are not in"),
                }
            }
            MediaHello::CameraSubscribe { user, channel } => {
                let mut camera = app.camera.lock_or_recover();
                match camera.as_mut() {
                    Some(c) if c.channel == channel => {
                        c.add_subscriber(media.outgoing.clone());
                        tracing::info!("viewer {} subscribed to our camera", user);
                    }
                    _ => tracing::debug!("camera subscribe while camera is off"),
                }
            }
            MediaHello::ScreenSubscribe { user, channel, .. } => {
                let share = app.screen_share.lock_or_recover();
                match share.as_ref() {
                    Some(s) if s.channel == channel => {
                        let codecs = media.hello.video_codecs().to_vec();
                        let MediaChannel { incoming, outgoing, connection, meter, .. } = media;
                        let relayed: compressed_lane::RelayProbe = std::sync::Arc::new(move || commy_net::link_path(&connection).kind == "relay");
                        s.add_viewer(user, outgoing, incoming, codecs, compressed_lane::ViewerLink { relayed, meter });
                        tracing::info!("viewer {} subscribed to our screen", user);
                    }
                    _ => tracing::debug!("screen subscribe while not sharing"),
                }
            }
        }
    }
}

pub(crate) fn open_account(handle: &tauri::AppHandle, dir: std::path::PathBuf) {
    let app = handle.state::<App>();
    if app.data_dir.set(dir.clone()).is_err() {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!("could not create the account folder: {e}");
    }
    if let Some(mut profile) = persist::load_profile(&dir) {
        profile.activity = None;
        profile.activity_cover = None;
        profile.activity_since = None;
        *app.profile.lock_or_recover() = Some(profile);
    }
    if let Some(dms) = persist::load_dms(&dir) {
        *app.dms.lock_or_recover() = dms;
    }
    stream_deck::load(&app, &handle);
    if let Some(storage) = persist::load_storage(&dir) {
        *app.storage.lock_or_recover() = storage;
    }
    *app.listings.lock_or_recover() = directory::load(&dir);
    match persist::load_safety(&dir) {
        Some(safety) => *app.safety.lock_or_recover() = safety,
        None => {
            let partners = app.dms.lock_or_recover().partners();
            app.safety.lock_or_recover().accepted.extend(partners);
        }
    }
    if let Some(voice) = persist::load_voice(&dir) {
        voice.apply_to(&mut app.processor.lock_or_recover());
        let (app_choice, tray_choice) = (voice.app_icon.clone(), voice.tray_icon.clone());
        *app.voice.lock_or_recover() = voice;
        your_voice::apply(&app);
        app_icon::apply(&handle, Some(dir.as_path()), &app_choice, &tray_choice);
    }
    #[cfg(desktop)]
    start_with_computer_by_default(handle);
    {
        let mut servers = app.servers.lock_or_recover();
        for state in persist::load_servers(&dir) {
            servers.insert(state.server.id, state);
        }
    }
    start_away(&app);
    *app.deleted.lock_or_recover() = deleted::DeletedServers::load(&dir, chrono::Utc::now().timestamp_millis());
    let mut awaiting = persist::load_awaiting(&dir);
    {
        let servers = app.servers.lock_or_recover();
        awaiting.retain(|id| servers.contains_key(id));
    }
    *app.awaiting_snapshot.lock_or_recover() = awaiting;
    let mut queue = outbox::Outbox::load(&dir);
    let now = chrono::Utc::now();
    let pruned = app.servers.lock_or_recover().values().fold(false, |acc, s| queue.prune(s, now) | acc);
    *app.outbox.lock_or_recover() = queue;
    if pruned {
        app.persist_outbox();
    }
    let mut bell = doorbell::Doorbell::load(&dir);
    {
        let servers = app.servers.lock_or_recover();
        bell.retain_servers(|id| servers.contains_key(id));
    }
    *app.doorbell.lock_or_recover() = bell;
    *app.knocks.lock_or_recover() = knock::Knocks::load(&dir);
    {
        let handle = handle.clone();
        account_session::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let voice = handle.state::<App>().voice.lock_or_recover().clone();
            register_hotkeys(&handle, &voice);
            overlay::refresh(&handle);
        });
    }
    let handle = handle.clone();
    let signed_in = account::is_signed_in(&app.account.lock_or_recover());
    let key_file = app.data_dir().map(|dir| dir.join(commy_core::identity::IDENTITY_FILE));
    if signed_in && key_file.as_ref().is_some_and(|path| !path.exists()) {
        app.mark_key_unsettled();
    }
    if let Err(e) = app.reload_identity() {
        tracing::error!("identity key unavailable: {e}");
    }
    if app.hold_unsettled_key(signed_in, KEY_SETTLE_MAX) {
        let handle = handle.clone();
        account_session::spawn(async move {
            tokio::time::sleep(KEY_SETTLE_MAX).await;
            settle::settle_key(&handle).await;
        });
    }

    let node_key = app
        .data_dir()
        .and_then(|dir| persist::load_or_create_node_key(dir));
    let node_port = app.data_dir().and_then(|dir| persist::load_node_port(dir));

    account_session::spawn(doorbell::run(handle.clone()));
    account_session::spawn(directory::keep_listings_current(handle.clone()));
    server_guard::keep_home_card(&handle);
    let session_check = account_session::spawn(account::verify_saved_session(handle.clone()));
    account_session::spawn(account::link_this_device(handle.clone()));
    account_session::spawn(account::watch_session(handle.clone()));
    let (net_events, net_received) = tokio::sync::mpsc::unbounded_channel();
    account_session::spawn(run_net_loop(handle.clone(), net_received));
    let sync_started = node_key.as_ref().is_some_and(|key| start_server_sync(&handle, net_events.clone(), CommyNode::id_of_secret(key)));
    let saved_ticket = node_key.as_ref().and_then(|key| relay_ticket::for_start(&app, &data_encoding::HEXLOWER.encode(&CommyNode::id_of_secret(key))));
    account_session::spawn(async move {
        match CommyNode::spawn_with_ticket(node_key, node_port, saved_ticket).await {
            Ok((mut node, events, media, dms)) => {
                let app = handle.state::<App>();
                let node_id = node.node_id_bytes();
                if let (Some(dir), Some(port)) = (app.data_dir(), node.bound_port()) {
                    persist::save_node_port(dir, port);
                }
                let hex = node.node_id_hex();
                if let Some(asks) = node.take_entry_key_requests() {
                    account_session::spawn(entry_list::run_entry_key_requests(handle.clone(), asks));
                }
                if let Some(asks) = node.take_mirror_requests() {
                    account_session::spawn(mirror::run_mirror_requests(handle.clone(), asks));
                }
                if let Some(asks) = node.take_knock_requests() {
                    account_session::spawn(knock::run_requests(handle.clone(), asks));
                }
                account_session::spawn(knock::run(handle.clone()));

                let me = app.profile.lock_or_recover().as_ref().map(|p| p.id);
                let stored_invites = app
                    .data_dir()
                    .map(|d| persist::load_invites(d))
                    .unwrap_or_default();
                if !sync_started {
                    settle_placeholders(&app, &stored_invites, node_id);
                }
                let awaiting = app.awaiting_snapshot.lock_or_recover().clone();
                let to_restore: Vec<(ServerId, String, bool)> = {
                    let servers = app.servers.lock_or_recover();
                    servers
                        .values()
                        .map(|s| {
                            let id = s.server.id;
                            let rejoin = awaiting.contains(&id) && stored_invites.contains_key(&id);
                            (id, s.server.name.clone(), Some(s.server.owner) == me && !rejoin)
                        })
                        .collect()
                };
                for (id, name, owned) in to_restore {
                    if owned {
                        match node.host_server(id, &name, app.own_key_for_tickets()).await {
                            Ok(ticket) => {
                                app.invites.lock_or_recover().insert(id, ticket.encode());
                            }
                            Err(e) => tracing::warn!("re-host failed for {name}: {e}"),
                        }
                    } else if let Some(raw) = stored_invites.get(&id) {
                        match ServerTicket::decode(raw) {
                            Ok(ticket) => {
                                if let Err(e) = node.rejoin_server(&ticket).await {
                                    tracing::warn!("rejoin failed for {name}: {e}");
                                }
                                app.invites.lock_or_recover().insert(id, raw.clone());
                            }
                            Err(e) => tracing::warn!("stored invite corrupt for {name}: {e}"),
                        }
                    }
                }
                app.persist_invites();
                let retired = app.deleted.lock_or_recover().to_rejoin();
                for (id, gone) in retired {
                    let rejoined = match gone.ticket.as_deref().map(ServerTicket::decode) {
                        Some(Ok(ticket)) => node.rejoin_server(&ticket).await,
                        Some(Err(e)) => Err(e.into()),
                        None => node.host_server(id, &gone.name, app.own_key_for_tickets()).await.map(|_| ()),
                    };
                    if let Err(e) = rejoined {
                        tracing::debug!("could not stay on a deleted server to pass on its deletion: {e}");
                    }
                }

                *app.node_hex.lock_or_recover() = Some(hex.clone());
                let me = {
                    let mut profile = app.profile.lock_or_recover();
                    if let Some(p) = profile.as_mut() {
                        p.node = Some(hex);
                    }
                    profile.clone()
                };
                app.persist_profile();
                if let Some(me) = me {
                    let mut servers = app.servers.lock_or_recover();
                    for state in servers.values_mut() {
                        let sid = state.server.id;
                        let _ = state.apply(ServerEvent::MemberJoin {
                            server: sid,
                            profile: me.clone(),
                        });
                    }
                }
                node.set_catchup_store(catchup::store(&handle));
                node.set_media_gate(media_gate(&handle));
                node.set_blob_gate(blob_gate(&handle));
                node.set_gossip_keys(gossip_keys(&handle));
                open_shelf(&app, &node).await;
                *app.net.lock().await = Some(node);
                host_unhosted(&app).await;
                tracing::info!("iroh node online");

                account_session::spawn(run_media_loop(handle.clone(), media));
                account_session::spawn(run_dm_loop(handle.clone(), dms));
                account_session::spawn(run_afk_watchdog(handle.clone()));
                if cfg!(desktop) {
                    account_session::spawn(run_seat_beats(handle.clone()));
                }
                account_session::spawn(run_voice_redialer(handle.clone()));
                account_session::spawn(run_status_expiry(handle.clone()));
                account_session::spawn(push_wake::run_quiet_hours(handle.clone()));
                account_session::spawn(run_event_reminders(handle.clone()));
                {
                    let handle = handle.clone();
                    account_session::spawn(async move {
                        let answered = session_check.await.unwrap_or(false);
                        entry_list::schedule(&handle);
                        if !answered {
                            account::keep_checking_session(handle).await;
                        }
                    });
                }
                account_session::spawn(read_state::run(handle.clone()));
                account_session::spawn(passes::run(handle.clone()));
                account_session::spawn(relay_ticket::run(handle.clone()));
                account_session::spawn(run_share_heartbeat(handle.clone()));
                account_session::spawn(liveness::run(handle.clone()));
                account_session::spawn(run_activity_watcher(handle.clone()));
                account_session::spawn(run_retention_pruner(handle.clone()));
                account_session::spawn(run_mesh_healer(handle.clone()));
                account_session::spawn(run_storage_roster(handle.clone()));
                account_session::spawn(channel_lock::run(handle.clone()));
                if !sync_started {
                    start_server_sync(&handle, net_events.clone(), node_id);
                }
                account_session::spawn(voice_gate::run(handle.clone()));
                account_session::spawn(wake::run_watchdog(handle.clone()));
                account_session::spawn(run_blob_restore(handle.clone()));
                account_session::spawn(catchup::run_periodic(handle.clone()));
                account_session::spawn(outbox::run_dm_outbox(handle.clone()));
                forward_net_events(events, net_events).await;
            }
            Err(e) => tracing::error!("P2P stack failed to start: {e}"),
        }
    });
}

#[cfg(mobile)]
fn note_phone_moved(handle: &tauri::AppHandle, to_front: bool) {
    let in_voice = active_voice_channel(&handle.state::<App>()).is_some();
    if to_front {
        tracing::info!(in_voice, "Commy came back to the front");
    } else {
        tracing::info!(in_voice, "Commy went to the background");
    }
}

fn on_resumed(handle: &tauri::AppHandle) {
    page_watch::came_to_front(handle);
    entry_list::on_resumed(handle);
    account_log::nudge();
    dm_sync::nudge();
    community_sync::nudge();
    push_wake::on_resumed(handle);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    panic_log::install();
    debug_log::init();

    #[cfg(target_os = "macos")]
    if beta_handover::take_own_bundle_name_before_start() {
        return;
    }
    #[cfg(desktop)]
    beta_handover::take_over_old_test_build_before_start();
    #[cfg(desktop)]
    data_location::resolve_before_start();
    instance::apply_test_build_data_dir();

    let launch_link = invite_link::link_from_args();
    #[cfg(desktop)]
    if let Some(dir) = single_instance::data_dir() {
        let minimized = std::env::args().any(|arg| arg == "--minimized");
        let request = invite_link::launch_request(launch_link.as_deref(), minimized);
        if !single_instance::first_copy(&dir, &request) {
            return;
        }
    }
    #[cfg(desktop)]
    data_location::finish_scheduled_before_start();

    instance::apply_webview_data_dir_before_any_window();
    commy_view::keys::set_private_groups(Some(private_groups::hooks()));
    #[cfg(target_os = "linux")]
    open_files::raise_before_any_window();
    #[cfg(target_os = "linux")]
    camera_fix::apply_before_any_window();

    let builder = tauri::Builder::default()
        .manage(App::default())
        .manage(updater::Updates::default())
        .register_asynchronous_uri_scheme_protocol("commy-media", |ctx, request, responder| {
            let handle = ctx.app_handle().clone();
            let uri = request.uri().to_string();
            tauri::async_runtime::spawn(async move {
                let app = handle.state::<App>();
                responder.respond(account::media_image(&app, &uri).await);
            });
        })
        .register_asynchronous_uri_scheme_protocol(plex::SCHEME, |ctx, request, responder| {
            let handle = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                responder.respond(plex::serve(handle, request).await);
            });
        })
        .plugin(tauri_plugin_notification::init());
    #[cfg(mobile)]
    let builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(commy_app_lock::init());
    #[cfg(target_os = "ios")]
    let builder = builder.plugin(commy_apple_sign_in::init()).plugin(commy_call_pip::init());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(call_service::init()).plugin(relaunch::init()).plugin(push_wake::init()).plugin(screen_service::init()).plugin(app_sign_in::init()).plugin(share_sheet::init());
    #[cfg(target_os = "ios")]
    let builder = builder.plugin(push_wake::init());
    #[cfg(target_os = "linux")]
    let builder = builder.on_permission_request(|_, kind| media_permission::answer(kind));
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|handle, shortcut, event| {
                    let pressed = event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed;
                    on_hotkey(handle, shortcut.id(), pressed);
                })
                .build(),
        );
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    let builder = builder.on_web_content_process_terminate(|webview| page_watch::page_process_ended(webview));
    builder
        .on_page_load(|webview, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                page_watch::page_loading(webview);
            }
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Focused(true)) && window.label() == "main" {
                account::check_session_soon();
            }
            #[cfg(desktop)]
            if matches!(event, tauri::WindowEvent::ThemeChanged(_)) && window.label() == "main" {
                app_icon::theme_changed(window.app_handle());
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != "main" {
                    return;
                }
                let to_tray = window.state::<App>().voice.lock_or_recover().close_to_tray;
                if to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                    let first = {
                        let app = window.state::<App>();
                        let mut seen = false;
                        app.update_voice(|voice| {
                            seen = voice.tray_hint_seen;
                            voice.tray_hint_seen = true;
                        });
                        !seen
                    };
                    if first {
                        let _ = toast::show(
                            window.app_handle(),
                            "Commy is still running",
                            tray::still_running_note(),
                            None,
                        );
                    }
                }
            }
        })
        .setup(|tauri_app| {
            let handle = tauri_app.handle().clone();
            let label = std::env::var("COMMY_INSTANCE_LABEL").ok();
            if let Some(title) = instance::window_title(instance::TEST_BUILD, label.as_deref()) {
                if let Some(window) = tauri_app.get_webview_window("main") {
                    let _ = window.set_title(&title);
                }
            }
            #[cfg(windows)]
            if let Some(window) = tauri_app.get_webview_window("main") {
                let _ = window.set_decorations(false);
            }
            updater::init(&handle);
            updater::start(&handle);
            let data_dir = std::env::var("COMMY_DATA_DIR")
                .ok()
                .map(std::path::PathBuf::from)
                .or_else(|| tauri_app.path().app_data_dir().ok());
            if let Some(dir) = data_dir.as_deref() {
                debug_log::attach(dir);
            }
            let show_window = data_dir.as_deref().is_some_and(account_folder::take_show_window);
            match tray::build(&handle) {
                Ok(()) => {
                    if !show_window && std::env::args().any(|arg| arg == "--minimized") {
                        if let Some(window) = tauri_app.get_webview_window("main") {
                            let _ = window.hide();
                        }
                    }
                }
                Err(e) => tracing::warn!("tray icon unavailable: {e}"),
            }
            let toast_icon = tauri_app.path().app_data_dir().ok().and_then(|dir| {
                std::fs::create_dir_all(&dir).ok()?;
                let path = dir.join(data_location::NOTIFICATION_ICON_FILE);
                std::fs::write(&path, tray::ICON_PNG).ok()?;
                Some(path)
            });
            toast::register(toast_icon.as_deref());
            toast::ensure_start_menu_shortcut(data_dir.as_deref().and_then(app_icon::saved_taskbar_icon).as_deref());
            let app = tauri_app.state::<App>();

            if let Some(dir) = data_dir {
                if let Err(why) = local_key::unlock(&dir) {
                    tracing::error!("local files are encrypted and their key is unavailable: {why}");
                    #[cfg(desktop)]
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Error)
                        .set_title("Commy cannot open your data")
                        .set_description(format!(
                            "Your messages and keys on this computer are encrypted, and Commy could not get their key from your system keychain ({why}). Allow Commy to use it, then start Commy again."
                        ))
                        .show();
                    std::process::exit(1);
                }
                let _ = app.base_dir.set(dir.clone());
                app_lock::start(&handle, &dir);
                call_pip::start(&handle);
                account_folder::remove_doomed_folders(&dir);
                link_safety::start(&handle, &dir);
                server_guard::start(&handle, &dir);
                invite_link::register_scheme();
                invite_link::start(&handle, &dir, launch_link);
                *app.account.lock_or_recover() = account::load(&dir);
                tauri::async_runtime::spawn(account::resume_sign_in(handle.clone()));
                account_folder::set_aside_unowned_data(&dir);
                if let Some(folder) = account::ready_folder(&app) {
                    open_account(&handle, folder);
                }
            }
            startup::start(&handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            take_video_frame,
            take_video_chunks,
            ask_keyframe,
            set_video_decoders,
            server_clock::server_clock,
            doorbell::get_awaited,
            notify_anyway::notify_anyway,
            link_preview::prepare_link_preview,
            link_safety::check_link,
            server_guard::home_status,
            server_guard::trust_sync_host,
            server_guard::listed_servers,
            set_blocked_homes,
            account::account_status,
            account_log::sync_prefs_load,
            account_log::sync_prefs_set,
            account::set_account_server,
            account::verify_account_server,
            account::account_begin_sign_in,
            account::account_cancel_sign_in,
            app_sign_in::account_in_app_options,
            app_sign_in::account_sign_in_password,
            app_sign_in::account_sign_up_email,
            app_sign_in::account_request_password_reset,
            app_sign_in::account_sign_in_code,
            app_sign_in::account_sign_in_apple,
            app_sign_in::account_sign_in_sheet,
            app_sign_in::account_cancel_browser_sign_in,
            app_sign_in::account_sign_in_passkey,
            account::account_sign_out,
            account::account_delete_start,
            account::account_delete_finish,
            account::account_switch,
            account::account_sign_out_other,
            account::account_claim_profile,
            account::account_open_folder,
            voice_stats,
            set_server_afk_timeout,
            list_friends,
            friend_action,
            set_about,
            set_profile_look,
            set_window_title,
            has_custom_titlebar,
            window_action,
            set_icons,
            choose_custom_icon,
            get_custom_icon,
            set_pronouns,
            moderate_voice,
            set_stage_speaker,
            raise_hand,
            set_nickname,
            move_voice_member,
            ban_member,
            unban_member,
            time_out_member,
            clear_timeout,
            set_user_voice,
            set_role_banner,
            set_game_db,
            set_gif_key,
            search_games,
            game_details,
            gif_search,
            sticker_search,
            get_overlay_settings,
            overlay_hotkey_problems,
            voice_hotkey_problems,
            set_input_mode,
            press_talk,
            set_voice_hotkeys,
            set_sensitivity,
            mic_level,
            send_typing,
            set_overlay_settings,
            preview_overlay,
            set_game_tags,
            set_rules,
            set_automod,
            accept_rules,
            set_onboarding,
            answer_onboarding,
            save_event,
            delete_event,
            set_rsvp,
            move_channels,
            create_category,
            set_channel_limit,
            set_channel_slow_mode,
            set_thread,
            set_forum_tags,
            post_forum,
            edit_forum_post,
            update_role,
            set_own_role,
            get_safety,
            set_status_expiry,
            set_blocked,
            set_dm_settings,
            set_profile_privacy,
            accept_dm_request,
            decline_dm_request,
            report_user,
            list_reports,
            dismiss_report,
            add_emoji,
            remove_emoji,
            add_sound,
            remove_sound,
            set_sound_emoji,
            set_expression_settings,
            set_sound_sharing,
            set_join_sounds_allowed,
            set_expression_switch,
            list_join_waits,
            cancel_join_request,
            send_join_note,
            set_join_approval,
            set_day_keys,
            answer_join_request,
            set_join_sound,
            set_server_tag,
            set_tip_jar,
            set_file_store,
            test_file_store,
            set_sync_host,
            test_sync_host,
            sync_host_release,
            set_upload_limit,
            set_tts_allowed,
            set_pet,
            set_pet_look,
            bot_store::set_pet_voice,
            bot_store::talk_to_pet,
            bot_store::pet_talk,
            care_for_pet,
            wear_server_tag,
            set_activities_enabled,
            set_role_access,
            add_sticker,
            remove_sticker,
            add_emoticon,
            remove_emoticon,
            set_expression_sharing,
            search_emoji_catalog,
            fetch_catalog_image,
            store_catalog_emoji,
            store_catalog_sticker,
            list_shareable_sounds,
            play_shared_sound,
            set_server_public,
            play_soundboard,
            set_activity,
            set_media_watch,
            set_channel_autoplay,
            take_picture_back,
            plex::plex_status,
            plex::plex_sign_in,
            plex::plex_sign_in_check,
            plex::plex_sign_out,
            plex::plex_servers,
            plex::plex_browse,
            plex::plex_mark,
            plex::plex_play,
            plex::plex_check,
            plex::plex_screen_stream,
            plex::plex_report,
            plex::plex_stop,
            plex::plex_stop_all,
            send_activity_input,
            send_activity_queue,
            stream_deck::get_stream_deck,
            stream_deck::set_stream_deck_enabled,
            stream_deck::forget_stream_deck,
            stream_deck::answer_stream_deck_pairing,
            stream_deck::update_stream_deck_plugin,
            fetch_expression,
            pick_sound,
            list_shareable_expressions,
            ui_ready,
            ui_booted,
            is_mobile_app,
            can_share_screen,
            share_sheet::share_link,
            app_lock::app_lock_status,
            app_lock::app_lock_away,
            app_lock::app_lock_back,
            app_lock::app_lock_unlock,
            app_lock::app_lock_set,
            init_user,
            get_user,
            create_server,
            templates::list_server_templates,
            templates::preview_server_template,
            templates::export_server_template,
            join_server,
            list_servers,
            get_server,
            get_invite,
            bot_store::store_crew,
            bot_store::add_store_bot,
            bot_store::set_bot_scope,
            bot_store::set_addon,
            bot_store::store_listings,
            bot_store::add_listed_bot,
            bot_store::report_listed_bot,
            invite_link::resolve_invite_link,
            invite_link::create_invite_link,
            invite_link::list_invites,
            invite_link::revoke_invite,
            invite_link::invite_full_link,
            invite_link::account_server_info,
            invite_link::take_pending_invite_link,
            push_wake::take_notification_target,
            directory::publish_listing,
            directory::set_listing_picture,
            directory::unlist_server,
            directory::server_listing,
            directory::browse_directory,
            entry_list::entry_list_status,
            entry_list::entry_list_sync,
            entry_list::adopt_account_profile,
            entry_list::entry_list_recovery_code,
            entry_list::entry_list_key_copy,
            entry_list::entry_list_set_key_copy,
            account_move::start_account_move,
            account_move::follow_account_move,
            account_move::account_moved_to,
            account_move::account_move_pending,
            account_move::take_account_moved_in,
            entry_list::entry_list_use_recovery_code,
            entry_list::entry_list_start_over,
            entry_list::entry_list_answer_held,
            entry_list::entry_list_earlier,
            entry_list::entry_list_bring_back,
            entry_list::answer_entry_key_request,
            read_state::read_state_load,
            read_state::read_state_set,
            read_state::read_state_mark_read,
            read_state::read_state_sync,
            pins::pins_load,
            drive::drive_view,
            drive::drive_new_folder,
            drive::drive_rename,
            drive::drive_remove,
            drive::drive_stop_keeping,
            drive::drive_upload,
            drive::drive_download,
            pins::pin_dm,
            pins::pin_channel,
            saved::saved_list,
            saved::saved_set,
            saved::reminder_set,
            saved::reminder_cancel,
            get_messages,
            open_channel,
            send_message,
            attach_file,
            attach_bytes,
            pick_upload,
            picked_upload_bytes,
            send_picked_upload,
            send_picked_dm_upload,
            open_url,
            note_user_activity,
            download_attachment,
            find_sent_file,
            set_voice_channel,
            list_share_sources,
            set_afk_timeout,
            set_afk_channel,
            set_avatar,
            set_profile_banner,
            set_share_activity,
            set_activity_games_only,
            update_channel,
            set_channel_banner,
            set_channel_color,
            set_channel_kind,
            set_channel_activity,
            set_channel_sensitive,
            set_voice_status,
            set_channel_access,
            pin_message,
            get_pins,
            send_poll,
            vote_poll,
            close_poll,
            voice_invite::send_voice_invite,
            voice_invite::send_dm_voice_invite,
            voice_invite::voice_channel_presence,
            search_messages,
            search_dms,
            edit_message,
            delete_message,
            list_audio_devices,
            set_audio_devices,
            start_camera,
            stop_camera,
            push_camera_frame,
            watch_camera,
            stop_watching_camera,
            notify,
            speech::speech_voices,
            speech::speech_speak,
            speech::speech_play,
            watch_sound::watch_sound,
            watch_sound::watch_sound_stop,
            speech::speech_stop,
            speech::speech_problem,
            sounds::sound_output,
            sound_route::sound_route,
            sound_route::choose_sound,
            sound_route::watch_playing,
            sounds::sound_play,
            image_save::save_image,
            sounds::sound_stop,
            voice_pack::voice_pack_status,
            data_location::data_folder,
            data_location::storage_usage,
            data_location::open_data_folder,
            data_location::pick_data_folder,
            data_location::plan_data_folder_move,
            data_location::move_data_folder,
            data_location::clear_cache,
            data_location::clear_all_data,
            voice_pack::voice_pack_download,
            voice_pack::voice_pack_file,
            voice_pack::voice_pack_remove,
            set_unread,
            set_close_to_tray,
            voice_gate,
            set_wait_for_connection,
            debug_log_status,
            set_verbose_logging,
            open_log_folder,
            save_log_bundle,
            run_connection_check,
            tray_prompt_due,
            autostart_allowed,
            finish_tray_prompt,
            get_autostart,
            set_autostart,
            set_auto_update,
            set_update_policy,
            startup_status,
            startup_continue,
            startup_first_load,
            get_update_status,
            check_for_updates,
            restart_to_update,
            set_server_image,
            fetch_server_image,
            set_reaction,
            pick_image,
            pick_avatar_model,
            share_source_preview,
            own_share_frame,
            set_volumes,
            create_role,
            delete_role,
            set_member_role,
            list_dm_threads,
            get_dm_messages,
            open_dm,
            send_dm,
            private_dms::private_dms_on,
            private_dms::set_private_dms,
            private_dms::privacy_mode_offered,
            private_dms::dm_privacy,
            private_groups::group_privacy,
            private_dms::private_backup_status,
            private_dms::turn_on_private_backup,
            private_dms::turn_off_private_backup,
            private_dms::restore_private_backup,
            edit_dm,
            delete_dm,
            set_dm_reaction,
            attach_dm_file,
            attach_dm_bytes,
            create_group_dm,
            add_group_members,
            calls::start_dm_call,
            calls::answer_dm_call,
            calls::end_dm_call,
            calls::get_dm_call,
            call_pip::call_pip_facing,
            rename_server,
            create_channel,
            delete_channel,
            kick_member,
            leave_server,
            delete_server,
            transfer_ownership,
            audit_log,
            update_profile,
            start_mic_test,
            stop_mic_test,
            ask_for_microphone,
            get_attachment_preview,
            get_profile_image,
            get_storage_settings,
            set_history_window,
            set_store_for_others,
            get_attachment_video,
            start_voice_recording,
            cancel_voice_recording,
            send_voice_message,
            send_dm_voice_message,
            get_voice_message,
            start_screen_share,
            switch_screen_share,
            stop_screen_share,
            send_stream_ink,
            set_stream_ink,
            clear_stream_ink,
            block_stream_ink,
            share_audio_supported,
            video_encoder_ready,
            set_stream_volume,
            watch_screen,
            stop_watching,
            get_voice_settings,
            set_noise_cancellation,
            set_noise_engine,
            set_echo_cancellation,
            set_auto_level,
            your_voice_status,
            start_voice_print,
            voice_print_speech_seconds,
            cancel_voice_print,
            finish_voice_print,
            set_your_voice_only,
            delete_voice_print,
            set_voice_filter,
            set_muted,
            set_deafened,
        ])
        .build(tauri::generate_context!())
        .expect("failed to run Commy")
        .run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                leave_cleanly(handle);
            }
            if let tauri::RunEvent::Resumed = event {
                on_resumed(handle);
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                tray::show_main_window(handle);
            }
            #[cfg(mobile)]
            if let tauri::RunEvent::WindowEvent { event: tauri::WindowEvent::Resumed, .. } = &event {
                note_phone_moved(handle, true);
                app_lock::came_back(handle);
                on_resumed(handle);
            }
            #[cfg(target_os = "android")]
            if let tauri::RunEvent::WindowEvent { event: tauri::WindowEvent::Suspended, .. } = &event {
                page_watch::went_away();
                app_lock::went_away();
            }
            #[cfg(target_os = "ios")]
            if let tauri::RunEvent::WindowEvent { event: tauri::WindowEvent::Suspended, .. } = &event {
                page_watch::went_away();
                note_phone_moved(handle, false);
                if relaunch::reopen_needed() {
                    leave_cleanly(handle);
                    handle.cleanup_before_exit();
                    std::process::exit(0);
                }
            }
            invite_link::on_run_event(handle, &event)
        });
}

#[cfg(test)]
mod hygiene_tests {
    use super::*;

    #[test]
    fn only_web_links_open_and_they_open_as_parsed() {
        assert_eq!(web_url(" https://commy.chat/docs ").as_deref(), Some("https://commy.chat/docs"));
        assert_eq!(web_url("http://localhost:3100/i/abc#key").as_deref(), Some("http://localhost:3100/i/abc#key"));
        assert_eq!(web_url("HTTPS://Example.ORG").as_deref(), Some("https://example.org/"));
        assert_eq!(web_url("file:///etc/passwd"), None);
        assert_eq!(web_url("javascript:alert(1)"), None);
        assert_eq!(web_url("commy://commy.chat/i/abc"), None);
        assert_eq!(web_url("https://"), None);
        assert_eq!(web_url("not a link"), None);
        assert_eq!(web_url(""), None);
    }

    #[test]
    fn images_load_on_their_own_only_up_to_five_megabytes() {
        assert_eq!(preview_limit(false), 5 * 1024 * 1024);
        assert_eq!(preview_limit(true), commy_net::node::MAX_BLOB_BYTES);
        assert!(preview_limit(false) < preview_limit(true));
    }

    #[test]
    fn peer_file_names_are_cleaned_before_the_save_dialog() {
        assert_eq!(safe_file_name("report.pdf"), "report.pdf");
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("..\\windows\\system32\\x.dll"), "x.dll");
        assert_eq!(safe_file_name("photos/"), "photos");
        assert_eq!(safe_file_name("/"), "file");
        assert_eq!(safe_file_name(".bashrc"), "bashrc");
        assert_eq!(safe_file_name("  notes.txt. "), "notes.txt");
        assert_eq!(safe_file_name("a\u{0}b\r\nc.txt"), "abc.txt");
        assert_eq!(safe_file_name("CON"), "_CON");
        assert_eq!(safe_file_name("lpt1.txt"), "_lpt1.txt");
        assert_eq!(safe_file_name("com9"), "_com9");
        assert_eq!(safe_file_name("console.log"), "console.log");
        assert_eq!(safe_file_name("what?.png"), "what_.png");
        assert_eq!(safe_file_name(""), "file");
        assert_eq!(safe_file_name("..."), "file");
        let long = format!("{}.jpeg", "x".repeat(500));
        let cleaned = safe_file_name(&long);
        assert_eq!(cleaned.chars().count(), MAX_FILE_NAME_CHARS);
        assert!(cleaned.ends_with(".jpeg"));
        let no_ext = safe_file_name(&"y".repeat(300));
        assert_eq!(no_ext.chars().count(), MAX_FILE_NAME_CHARS);
    }

    #[cfg(desktop)]
    #[test]
    fn a_new_install_starts_with_the_computer_unless_someone_already_chose() {
        let fresh = VoiceSettings::default();
        assert!(autostart_default_due(&fresh, true));
        assert!(!autostart_default_due(&fresh, false), "test builds and bench copies never start with the computer");
        let prompted = VoiceSettings { tray_prompt_seen: true, ..VoiceSettings::default() };
        assert!(!autostart_default_due(&prompted, true), "the choice made in the tray prompt stays");
        let decided = VoiceSettings { autostart_decided: true, ..VoiceSettings::default() };
        assert!(!autostart_default_due(&decided, true), "a choice made in Settings stays");
    }

    #[cfg(desktop)]
    #[test]
    fn commy_setup_can_turn_starting_with_the_computer_on_or_off() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert_eq!(autostart_asked_for(args(&[AUTOSTART_ARG])), Some(true));
        assert_eq!(autostart_asked_for(args(&["--minimized", NO_AUTOSTART_ARG])), Some(false));
        assert_eq!(autostart_asked_for(args(&["--minimized"])), None);
    }
}

#[cfg(test)]
mod share_tests {
    use super::*;

    #[test]
    fn parses_monitor_and_window_sources() {
        assert_eq!(parse_source(Some("monitor"), Some(3)), Some((SourceKind::Monitor, 3)));
        assert_eq!(parse_source(Some("window"), Some(42)), Some((SourceKind::Window, 42)));
    }

    #[test]
    fn missing_or_unknown_source_means_primary_monitor() {
        assert_eq!(parse_source(None, None), None);
        assert_eq!(parse_source(Some("monitor"), None), None);
        assert_eq!(parse_source(Some("camera"), Some(1)), None);
    }
}
