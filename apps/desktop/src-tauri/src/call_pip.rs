use crate::state::App;
use commy_core::UserId;

#[cfg(any(target_os = "ios", test))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Floating {
    pub armed: bool,
    pub partner_name: String,
    pub partner_camera: bool,
    pub own_camera: bool,
}

#[cfg(any(target_os = "ios", test))]
impl Floating {
    pub fn off() -> Self {
        Self { armed: false, partner_name: String::new(), partner_camera: false, own_camera: false }
    }

    pub fn for_call(partner_name: String, partner_camera: bool, own_camera: bool) -> Self {
        Self { armed: partner_camera || own_camera, partner_name, partner_camera, own_camera }
    }
}

#[cfg(target_os = "ios")]
pub fn wanted(app: &App) -> (Floating, Option<UserId>) {
    use crate::lock_or_recover::LockOrRecover;
    let Some(call) = app.dm_call.lock_or_recover().clone().filter(|c| c.active) else { return (Floating::off(), None) };
    let own = app
        .camera
        .lock_or_recover()
        .as_ref()
        .is_some_and(|c| c.server == commy_core::ids::CALL_SERVER && c.channel == call.channel);
    let floating = Floating::for_call(crate::known_name(app, call.partner), call.partner_camera, own);
    let partner = floating.partner_camera.then_some(call.partner);
    (floating, partner)
}

#[cfg(target_os = "ios")]
mod native {
    use super::Floating;
    use crate::lock_or_recover::LockOrRecover;
    use crate::state::App;
    use commy_call_pip::CallPipExt;
    use commy_core::UserId;
    use std::sync::{mpsc, Mutex, OnceLock};
    use tauri::{AppHandle, Manager};

    pub enum Ask {
        Update(Floating),
        Facing(String),
    }

    static ASKS: OnceLock<Mutex<mpsc::Sender<Ask>>> = OnceLock::new();
    static LAST: Mutex<Option<Floating>> = Mutex::new(None);
    static PARTNER: Mutex<Option<UserId>> = Mutex::new(None);

    pub fn start(handle: &AppHandle) {
        let (tx, rx) = mpsc::channel::<Ask>();
        if ASKS.set(Mutex::new(tx)).is_err() {
            return;
        }
        let worker = handle.clone();
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut asks = vec![first];
                asks.extend(rx.try_iter());
                let update = asks.iter().rev().find_map(|ask| match ask {
                    Ask::Update(floating) => Some(floating.clone()),
                    Ask::Facing(_) => None,
                });
                let facing = asks.iter().rev().find_map(|ask| match ask {
                    Ask::Facing(facing) => Some(facing.clone()),
                    Ask::Update(_) => None,
                });
                if let Some(facing) = facing {
                    if let Err(e) = worker.call_pip().run("facing", serde_json::json!({ "facing": facing })) {
                        tracing::info!("the floating call window could not switch cameras: {e}");
                    }
                }
                if let Some(floating) = update {
                    let args = serde_json::to_value(&floating).unwrap_or_default();
                    if let Err(e) = worker.call_pip().run("update", args) {
                        tracing::info!("the floating call window could not update: {e}");
                    }
                }
            }
        });
        let sink = handle.clone();
        commy_call_pip::on_own_frame(move |jpeg, width, height| {
            let app = sink.state::<App>();
            let mut camera = app.camera.lock_or_recover();
            if let Some(session) = camera.as_mut().filter(|c| c.server == commy_core::ids::CALL_SERVER) {
                session.push(width, height, jpeg);
            }
        });
    }

    fn ask(ask: Ask) {
        if let Some(tx) = ASKS.get() {
            let _ = tx.lock_or_recover().send(ask);
        }
    }

    pub fn sync(app: &App) {
        let (floating, partner) = super::wanted(app);
        *PARTNER.lock_or_recover() = partner;
        {
            let mut last = LAST.lock_or_recover();
            if last.as_ref() == Some(&floating) {
                return;
            }
            *last = Some(floating.clone());
        }
        ask(Ask::Update(floating));
    }

    pub fn facing(facing: &str) {
        ask(Ask::Facing(facing.to_string()));
    }

    pub fn partner_frame(user: UserId, jpeg: &[u8]) {
        if *PARTNER.lock_or_recover() == Some(user) {
            commy_call_pip::partner_frame(jpeg);
        }
    }
}

pub fn start(handle: &tauri::AppHandle) {
    #[cfg(target_os = "ios")]
    native::start(handle);
    #[cfg(not(target_os = "ios"))]
    let _ = handle;
}

pub fn sync(app: &App) {
    #[cfg(target_os = "ios")]
    native::sync(app);
    #[cfg(not(target_os = "ios"))]
    let _ = app;
}

pub fn partner_frame(user: UserId, jpeg: &[u8]) {
    #[cfg(target_os = "ios")]
    native::partner_frame(user, jpeg);
    #[cfg(not(target_os = "ios"))]
    let _ = (user, jpeg);
}

pub const FACINGS: [&str; 2] = ["user", "environment"];

#[tauri::command]
pub fn call_pip_facing(facing: String) -> crate::CmdResult<()> {
    if !FACINGS.contains(&facing.as_str()) {
        return Err("that is not a camera side".into());
    }
    #[cfg(target_os = "ios")]
    native::facing(&facing);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_floats_only_when_a_camera_is_on() {
        assert!(!Floating::for_call("nova".into(), false, false).armed);
        assert!(Floating::for_call("nova".into(), true, false).armed);
        assert!(Floating::for_call("nova".into(), false, true).armed);
        assert!(!Floating::off().armed);
    }

    #[test]
    fn the_native_side_gets_camel_case_fields() {
        let json = serde_json::to_value(Floating::for_call("nova".into(), true, false)).unwrap();
        assert_eq!(json, serde_json::json!({ "armed": true, "partnerName": "nova", "partnerCamera": true, "ownCamera": false }));
    }

    #[test]
    fn only_the_two_camera_sides_are_accepted() {
        assert!(call_pip_facing("user".into()).is_ok());
        assert!(call_pip_facing("environment".into()).is_ok());
        assert!(call_pip_facing("sideways".into()).is_err());
    }
}
