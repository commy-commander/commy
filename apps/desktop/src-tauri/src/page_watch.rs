use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime, Webview};

const MAIN_WEBVIEW: &str = "main";
const START_PATIENCE: Duration = Duration::from_secs(8);
const RESTARTS_BEFORE_GIVING_UP: u32 = 3;

static STARTED: AtomicBool = AtomicBool::new(false);
static IN_FRONT: AtomicBool = AtomicBool::new(true);
static RESTARTS: AtomicU32 = AtomicU32::new(0);
static WATCH_TURN: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Fine,
    WaitForFront,
    Restart,
    GiveUp,
}

fn verdict(started: bool, in_front: bool, restarts: u32) -> Verdict {
    if started {
        Verdict::Fine
    } else if !in_front {
        Verdict::WaitForFront
    } else if restarts >= RESTARTS_BEFORE_GIVING_UP {
        Verdict::GiveUp
    } else {
        Verdict::Restart
    }
}

fn is_main<R: Runtime>(webview: &Webview<R>) -> bool {
    webview.label() == MAIN_WEBVIEW
}

pub fn page_loading<R: Runtime>(webview: &Webview<R>) {
    if !is_main(webview) {
        return;
    }
    STARTED.store(false, Ordering::SeqCst);
    crate::push_wake::page_reloading();
    watch(webview.app_handle());
}

pub fn page_started() {
    STARTED.store(true, Ordering::SeqCst);
    RESTARTS.store(0, Ordering::SeqCst);
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn page_process_ended<R: Runtime>(webview: &Webview<R>) {
    tracing::info!(in_front = IN_FRONT.load(Ordering::SeqCst), "the system ended the page's web process; loading the page again");
    STARTED.store(false, Ordering::SeqCst);
    if let Err(e) = webview.reload() {
        tracing::warn!("could not load the page again after its web process ended: {e}");
    }
}

pub fn came_to_front<R: Runtime>(handle: &AppHandle<R>) {
    IN_FRONT.store(true, Ordering::SeqCst);
    if !STARTED.load(Ordering::SeqCst) {
        watch(handle);
    }
}

#[cfg(mobile)]
pub fn went_away() {
    IN_FRONT.store(false, Ordering::SeqCst);
}

fn watch<R: Runtime>(handle: &AppHandle<R>) {
    if !cfg!(mobile) {
        return;
    }
    let turn = WATCH_TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = handle.clone();
    let spawned = std::thread::Builder::new().name("page-watch".into()).spawn(move || {
        std::thread::sleep(START_PATIENCE);
        if WATCH_TURN.load(Ordering::SeqCst) == turn {
            act(&handle);
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("could not watch the page start: {e}");
    }
}

fn act<R: Runtime>(handle: &AppHandle<R>) {
    let restarts = RESTARTS.load(Ordering::SeqCst);
    match verdict(STARTED.load(Ordering::SeqCst), IN_FRONT.load(Ordering::SeqCst), restarts) {
        Verdict::Fine | Verdict::WaitForFront => {}
        Verdict::GiveUp => tracing::warn!(restarts, "the page still has not started; leaving it as it is"),
        Verdict::Restart => {
            RESTARTS.store(restarts + 1, Ordering::SeqCst);
            tracing::info!(attempt = restarts + 1, "the page never finished starting; loading it again");
            restart(handle);
        }
    }
}

fn restart<R: Runtime>(handle: &AppHandle<R>) {
    let Some(webview) = handle.get_webview_window(MAIN_WEBVIEW) else { return };
    if let Err(e) = webview.reload() {
        tracing::warn!("could not load the page again: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_started_page_is_left_alone() {
        assert_eq!(verdict(true, true, 0), Verdict::Fine);
        assert_eq!(verdict(true, false, RESTARTS_BEFORE_GIVING_UP), Verdict::Fine);
    }

    #[test]
    fn a_stuck_page_in_front_is_loaded_again() {
        assert_eq!(verdict(false, true, 0), Verdict::Restart);
        assert_eq!(verdict(false, true, RESTARTS_BEFORE_GIVING_UP - 1), Verdict::Restart);
    }

    #[test]
    fn a_stuck_page_waits_until_commy_is_back_in_front() {
        assert_eq!(verdict(false, false, 0), Verdict::WaitForFront);
    }

    #[test]
    fn a_page_that_keeps_failing_is_not_reloaded_forever() {
        assert_eq!(verdict(false, true, RESTARTS_BEFORE_GIVING_UP), Verdict::GiveUp);
    }
}
