use crate::lock_or_recover::LockOrRecover;
use crate::state::App;
use crate::{current_profile, node_hex_for_user, CmdResult};
use commy_core::ids::CALL_SERVER;
use commy_core::{Activity, CallActivity, CallNote, CallSignal, ChannelId, DmAction, DmMessage, UserId, UserProfile};
use crate::media_engine::{should_dial, CameraSession};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

pub const RING_FOR: Duration = Duration::from_secs(45);
static RING_SENDING: std::sync::LazyLock<std::sync::Arc<tokio::sync::Mutex<()>>> = std::sync::LazyLock::new(Default::default);
static ANSWER_TAPPED: std::sync::Mutex<Option<(UserId, Instant)>> = std::sync::Mutex::new(None);

#[derive(Debug, Clone)]
pub struct DmCall {
    pub partner: UserId,
    pub channel: ChannelId,
    pub outgoing: bool,
    pub active: bool,
    pub since: Instant,
    pub partner_camera: bool,
    pub partner_screen: bool,
    pub activity: Option<Activity>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DmCallView {
    pub state: String,
    pub user: String,
    pub name: String,
    pub outgoing: bool,
    pub seconds: u64,
    pub reason: Option<String>,
    pub partner_camera: bool,
    pub partner_screen: bool,
    pub activity: Option<Activity>,
}

fn view(app: &App, call: &DmCall, state: &str, reason: Option<&str>) -> DmCallView {
    DmCallView {
        state: state.to_string(),
        user: call.partner.to_string(),
        name: crate::known_name(app, call.partner),
        outgoing: call.outgoing,
        seconds: call.since.elapsed().as_secs(),
        reason: reason.map(str::to_string),
        partner_camera: call.partner_camera,
        partner_screen: call.partner_screen,
        activity: call.activity.clone(),
    }
}

fn announce(app: &App, handle: &tauri::AppHandle, call: &DmCall, state: &str, reason: Option<&str>) -> DmCallView {
    let view = view(app, call, state, reason);
    let _ = handle.emit("dm-call", &view);
    crate::call_pip::sync(app);
    view
}

pub fn current(app: &App) -> Option<DmCallView> {
    let call = app.dm_call.lock_or_recover().clone()?;
    Some(view(app, &call, if call.active { "active" } else { "ringing" }, None))
}

fn busy(app: &App) -> bool {
    app.voice_session.lock_or_recover().is_some() || app.dm_call.lock_or_recover().is_some()
}

fn active(app: &App) -> Option<DmCall> {
    app.dm_call.lock_or_recover().clone().filter(|c| c.active)
}

pub fn camera_peer(app: &App, user: UserId) -> Option<(String, ChannelId)> {
    let call = active(app).filter(|c| c.partner == user && c.partner_camera)?;
    Some((node_hex_for_user(app, user)?, call.channel))
}

pub async fn start_camera(app: &App) -> CmdResult<()> {
    let call = active(app).ok_or("start the call first")?;
    *app.camera.lock_or_recover() = Some(CameraSession::new(CALL_SERVER, call.channel));
    crate::call_pip::sync(app);
    tell_camera(app, &call, true).await;
    Ok(())
}

pub async fn stop_camera(app: &App) -> CmdResult<()> {
    let Some(session) = app.camera.lock_or_recover().take() else { return Ok(()) };
    crate::call_pip::sync(app);
    if let Some(call) = active(app).filter(|c| c.channel == session.channel) {
        tell_camera(app, &call, false).await;
    }
    Ok(())
}

pub fn screen_peer(app: &App, user: UserId) -> Option<(String, ChannelId)> {
    let call = active(app).filter(|c| c.partner == user && c.partner_screen)?;
    Some((node_hex_for_user(app, user)?, call.channel))
}

pub async fn tell_screen(app: &App, on: bool) {
    let Some(call) = active(app) else { return };
    if let Err(e) = send_signal(app, call.partner, call.channel, CallNote::Screen { on }).await {
        tracing::info!("could not tell {} the screen share is {}: {e}", call.partner, if on { "on" } else { "off" });
    }
}

async fn tell_camera(app: &App, call: &DmCall, on: bool) {
    if let Err(e) = send_signal(app, call.partner, call.channel, CallNote::Camera { on }).await {
        tracing::info!("could not tell {} the camera is {}: {e}", call.partner, if on { "on" } else { "off" });
    }
}

fn drop_call_cameras(app: &App, call: &DmCall) {
    {
        let mut camera = app.camera.lock_or_recover();
        if camera.as_ref().is_some_and(|c| c.server == CALL_SERVER) {
            *camera = None;
        }
    }
    app.camera_watches.lock_or_recover().remove(&call.partner);
    app.frames.take(&crate::frames::camera_key(call.partner));
    drop_call_screens(app, call);
}

fn drop_call_screens(app: &App, call: &DmCall) {
    {
        let mut share = app.screen_share.lock_or_recover();
        if share.as_ref().is_some_and(|s| s.server == CALL_SERVER && s.channel == call.channel) {
            *share = None;
            app.own_preview.lock_or_recover().take();
        }
    }
    app.watches.lock_or_recover().remove(&call.partner);
    app.frames.take(&crate::frames::screen_key(call.partner));
}

fn matching(app: &App, partner: UserId, channel: ChannelId) -> Option<DmCall> {
    app.dm_call.lock_or_recover().clone().filter(|c| c.partner == partner && c.channel == channel)
}

async fn send_signal(app: &App, to: UserId, call: ChannelId, note: impl Into<CallNote>) -> CmdResult<()> {
    send_signal_then(app, to, call, note, || {}).await
}

async fn send_signal_then(app: &App, to: UserId, call: ChannelId, note: impl Into<CallNote>, stored: impl FnOnce()) -> CmdResult<()> {
    send_call_dm(app, to, |me| DmMessage::acting(me, to, DmAction::call(call, note), ""), stored).await
}

async fn send_hang_up(app: &App, call: &DmCall) -> CmdResult<()> {
    send_call_dm(app, call.partner, |me| commy_view::dms::hang_up(me, call.partner, call.channel, call.active), || {}).await
}

async fn send_call_dm(app: &App, to: UserId, message: impl FnOnce(UserId) -> DmMessage, stored: impl FnOnce()) -> CmdResult<()> {
    let _signing = app.signing.read().await;
    let me = current_profile(app)?;
    let hex = node_hex_for_user(app, to);
    crate::send_direct_dm_then(app, &me, hex.as_deref(), message(me.id), "they are offline right now", None, stored).await
}

pub fn peer_ok(app: &App, user: UserId, node_hex: &str, channel: ChannelId) -> bool {
    let active = app.dm_call.lock_or_recover().as_ref().is_some_and(|c| c.active && c.partner == user && c.channel == channel);
    active && node_hex_for_user(app, user).is_some_and(|hex| hex.eq_ignore_ascii_case(node_hex))
}

fn stop_session(app: &App, channel: ChannelId) {
    let mine = app.voice_session.lock_or_recover().as_ref().is_some_and(|s| s.server == CALL_SERVER && s.channel == channel);
    if mine {
        let testing = crate::pause_mic_test(app);
        *app.voice_session.lock_or_recover() = None;
        crate::voice_filter::apply(app);
        crate::resume_mic_test(app, testing);
    }
}

pub async fn end(app: &App, handle: &tauri::AppHandle, notify: bool, reason: &str) {
    let Some(call) = app.dm_call.lock_or_recover().take() else { return };
    stop_session(app, call.channel);
    drop_call_cameras(app, &call);
    announce(app, handle, &call, "ended", Some(reason));
    if notify {
        let _after_the_ring = RING_SENDING.lock().await;
        if let Err(e) = send_hang_up(app, &call).await {
            tracing::debug!("could not tell {} the call ended: {e}", call.partner);
        }
    }
}

pub fn dial_partner(app: &App, handle: &tauri::AppHandle, me: &UserProfile) {
    let Some(call) = app.dm_call.lock_or_recover().clone().filter(|c| c.active) else { return };
    let (Some(ours), Some(theirs)) = (me.node.clone(), node_hex_for_user(app, call.partner)) else { return };
    if should_dial(&ours, &theirs) && crate::claim_voice_dial(app, call.channel, call.partner) {
        crate::dial_voice_peer(handle, commy_core::ids::CALL_SERVER, call.partner, theirs, call.channel, me.id);
    }
}

async fn connect(app: &tauri::State<'_, App>, handle: &tauri::AppHandle, call: DmCall) -> CmdResult<()> {
    let me = current_profile(app)?;
    let voice = app.voice.lock_or_recover().clone();
    crate::start_voice_session(app, handle, CALL_SERVER, call.channel, &voice, me.id);
    crate::apply_personal_volumes(app);
    let still_on = {
        let mut slot = app.dm_call.lock_or_recover();
        match slot.as_mut() {
            Some(c) if c.channel == call.channel => {
                c.active = true;
                c.since = Instant::now();
                c.partner_camera = false;
                c.partner_screen = false;
                c.activity = None;
                Some(c.clone())
            }
            _ => None,
        }
    };
    let Some(call) = still_on else {
        stop_session(app, call.channel);
        return Err("the call ended".into());
    };
    dial_partner(app, handle, &me);
    announce(app, handle, &call, "active", None);
    Ok(())
}

fn ring_timeout(handle: tauri::AppHandle, channel: ChannelId) {
    crate::account_session::spawn(async move {
        tokio::time::sleep(RING_FOR).await;
        let app = handle.state::<App>();
        let stale = app.dm_call.lock_or_recover().clone().filter(|c| c.channel == channel && !c.active);
        if let Some(call) = stale {
            let reason = if call.outgoing { "unanswered" } else { "missed" };
            end(&app, &handle, call.outgoing, reason).await;
        }
    });
}

pub async fn on_signal(app: &tauri::State<'_, App>, handle: &tauri::AppHandle, from: UserId, channel: ChannelId, note: CallNote) {
    let signal = match note {
        CallNote::Signal(signal) => signal,
        CallNote::Camera { on } => {
            if let Some(call) = partner_camera_changed(app, from, channel, on) {
                announce(app, handle, &call, if call.active { "active" } else { "ringing" }, None);
            }
            return;
        }
        CallNote::Screen { on } => {
            if let Some(call) = partner_screen_changed(app, from, channel, on) {
                announce(app, handle, &call, "active", None);
            }
            return;
        }
        CallNote::Activity(step) => {
            let stepped = {
                let mut slot = app.dm_call.lock_or_recover();
                slot.as_mut()
                    .filter(|c| c.active && c.partner == from && c.channel == channel)
                    .is_some_and(|c| commy_view::calls::step_call_activity(&mut c.activity, from, &step))
            };
            if stepped {
                let heard = commy_view::calls::heard_call_activity(channel, from, &step);
                let _ = handle.emit(heard.event(), heard.payload());
            }
            return;
        }
    };
    match signal {
        CallSignal::Ring => {
            if matching(app, from, channel).is_some() {
                return;
            }
            if busy(app) {
                let _ = send_signal(app, from, channel, CallSignal::Decline).await;
                return;
            }
            let call = DmCall { partner: from, channel, outgoing: false, active: false, since: Instant::now(), partner_camera: false, partner_screen: false, activity: None };
            *app.dm_call.lock_or_recover() = Some(call.clone());
            announce(app, handle, &call, "ringing", None);
            ring_timeout(handle.clone(), channel);
            answer_if_tapped(handle);
        }
        CallSignal::Accept => {
            let Some(call) = matching(app, from, channel).filter(|c| c.outgoing && !c.active) else { return };
            if let Err(e) = connect(app, handle, call).await {
                tracing::warn!("call could not start: {e}");
                end(app, handle, true, "failed").await;
            }
        }
        CallSignal::Decline => {
            if matching(app, from, channel).is_some() {
                end(app, handle, false, "declined").await;
            }
        }
        CallSignal::HangUp => {
            if let Some(call) = matching(app, from, channel) {
                end(app, handle, false, if call.active { "hung_up" } else { "missed" }).await;
            }
        }
    }
}

pub async fn activity(app: &App, handle: &tauri::AppHandle, step: CallActivity) -> CmdResult<()> {
    let me = current_profile(app)?;
    let call = {
        let mut slot = app.dm_call.lock_or_recover();
        let call = slot.as_mut().filter(|c| c.active).ok_or(commy_view::calls::START_THE_CALL_FIRST)?;
        if !commy_view::calls::step_call_activity(&mut call.activity, me.id, &step) {
            return Err(commy_view::calls::call_activity_refusal(&step).into());
        }
        call.clone()
    };
    if matches!(step, CallActivity::Set { .. }) {
        let heard = commy_view::calls::heard_call_activity(call.channel, me.id, &step);
        let _ = handle.emit(heard.event(), heard.payload());
    }
    send_signal(app, call.partner, call.channel, CallNote::Activity(step)).await
}

fn partner_camera_changed(app: &App, from: UserId, channel: ChannelId, on: bool) -> Option<DmCall> {
    let mut slot = app.dm_call.lock_or_recover();
    let call = slot.as_mut().filter(|c| c.partner == from && c.channel == channel)?;
    if !on {
        app.camera_watches.lock_or_recover().remove(&from);
    }
    call.partner_camera = on;
    Some(call.clone())
}

fn partner_screen_changed(app: &App, from: UserId, channel: ChannelId, on: bool) -> Option<DmCall> {
    let mut slot = app.dm_call.lock_or_recover();
    let call = slot.as_mut().filter(|c| c.active && c.partner == from && c.channel == channel)?;
    if !on {
        app.watches.lock_or_recover().remove(&from);
        app.frames.take(&crate::frames::screen_key(from));
    }
    call.partner_screen = on;
    Some(call.clone())
}

fn tapped_for(tapped: &mut Option<(UserId, Instant)>, partner: UserId) -> bool {
    let wanted = tapped.is_some_and(|(user, at)| user == partner && at.elapsed() < RING_FOR);
    if wanted || tapped.is_some_and(|(_, at)| at.elapsed() >= RING_FOR) {
        *tapped = None;
    }
    wanted
}

fn answer_if_tapped(handle: &tauri::AppHandle) {
    let app = handle.state::<App>();
    let Some(partner) = app.dm_call.lock_or_recover().as_ref().filter(|c| !c.outgoing && !c.active).map(|c| c.partner) else { return };
    if !tapped_for(&mut ANSWER_TAPPED.lock_or_recover(), partner) {
        return;
    }
    let handle = handle.clone();
    crate::account_session::spawn(async move {
        if let Err(e) = answer_dm_call(handle.state::<App>(), handle.clone(), true).await {
            tracing::info!("could not answer the call from the notification: {e}");
        }
    });
}

pub fn answer_from_notification(handle: &tauri::AppHandle, user: &str) {
    let Ok(partner) = user.parse::<UserId>() else { return };
    *ANSWER_TAPPED.lock_or_recover() = Some((partner, Instant::now()));
    answer_if_tapped(handle);
}

pub fn settled_elsewhere(app: &App, handle: &tauri::AppHandle, partner: UserId, channel: ChannelId, signal: CallSignal) {
    if !matches!(signal, CallSignal::Accept | CallSignal::Decline) {
        return;
    }
    let ringing = {
        let mut slot = app.dm_call.lock_or_recover();
        match slot.as_ref() {
            Some(c) if c.partner == partner && c.channel == channel && !c.outgoing && !c.active => slot.take(),
            _ => None,
        }
    };
    if let Some(call) = ringing {
        announce(app, handle, &call, "ended", Some("elsewhere"));
    }
}

#[tauri::command]
pub async fn start_dm_call(app: tauri::State<'_, App>, handle: tauri::AppHandle, user_id: String) -> CmdResult<DmCallView> {
    let (_, partner) = crate::dm_partner(&app, &user_id)?;
    if busy(&app) {
        return Err("leave your current call or voice channel first".into());
    }
    let channel = ChannelId::new();
    let call = DmCall { partner, channel, outgoing: true, active: false, since: Instant::now(), partner_camera: false, partner_screen: false, activity: None };
    *app.dm_call.lock_or_recover() = Some(call.clone());
    ring_timeout(handle.clone(), channel);
    let ringing = announce(&app, &handle, &call, "ringing", None);
    let sender = handle.clone();
    let sending = RING_SENDING.clone().lock_owned().await;
    crate::account_session::spawn(async move {
        let app = sender.state::<App>();
        let rung = send_signal_then(&app, partner, channel, CallSignal::Ring, move || drop(sending)).await;
        if let Err(e) = rung {
            tracing::info!("could not ring {partner}: {e}");
            let ours = app.dm_call.lock_or_recover().as_ref().is_some_and(|c| c.channel == channel && !c.active);
            if ours {
                end(&app, &sender, false, "offline").await;
            }
        }
    });
    Ok(ringing)
}

#[tauri::command]
pub async fn answer_dm_call(app: tauri::State<'_, App>, handle: tauri::AppHandle, accept: bool) -> CmdResult<()> {
    let call = app
        .dm_call
        .lock_or_recover()
        .clone()
        .filter(|c| !c.outgoing && !c.active)
        .ok_or("nobody is calling")?;
    if !accept {
        app.dm_call.lock_or_recover().take();
        let _ = send_signal(&app, call.partner, call.channel, CallSignal::Decline).await;
        announce(&app, &handle, &call, "ended", Some("declined"));
        return Ok(());
    }
    if let Err(e) = send_signal(&app, call.partner, call.channel, CallSignal::Accept).await {
        end(&app, &handle, false, "failed").await;
        return Err(e);
    }
    connect(&app, &handle, call).await
}

#[tauri::command]
pub async fn end_dm_call(app: tauri::State<'_, App>, handle: tauri::AppHandle) -> CmdResult<()> {
    end(&app, &handle, true, "hung_up").await;
    Ok(())
}

#[tauri::command]
pub fn get_dm_call(app: tauri::State<App>) -> Option<DmCallView> {
    current(&app)
}

pub fn forget() {
    *ANSWER_TAPPED.lock_or_recover() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_tap_answers_only_that_callers_ring_and_only_once() {
        let (caller, other) = (UserId::new(), UserId::new());
        let mut tapped = Some((caller, Instant::now()));
        assert!(!tapped_for(&mut tapped, other), "someone else's ring is not answered");
        assert!(tapped.is_some(), "the tap still waits for its caller's ring");
        assert!(tapped_for(&mut tapped, caller));
        assert!(!tapped_for(&mut tapped, caller), "a tap answers one ring");
        let mut stale = Instant::now().checked_sub(RING_FOR).map(|at| (caller, at));
        assert!(!tapped_for(&mut stale, caller), "a tap from a call long over answers nothing");
        assert!(stale.is_none());
    }
}
