use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::lock_or_recover::LockOrRecover;
use crate::state::App;

const FILE: &str = "relay-ticket.json";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const RENEW_BEFORE_MS: i64 = 10 * DAY_MS;
const USABLE_FOR_MS: i64 = 60 * 60 * 1000;
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
const NOT_READY_WAIT: Duration = Duration::from_secs(20);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Deserialize)]
struct TicketReply {
    ticket: String,
    expires: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    server: String,
    node: String,
    ticket: String,
    expires: i64,
}

impl Saved {
    fn fits(&self, server: &str, node: &str) -> bool {
        self.server == server && self.node == node
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Renewal {
    Held,
    NotReady,
    Failed,
}

fn load(dir: &Path) -> Option<Saved> {
    serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()
}

fn save(dir: &Path, saved: &Saved) {
    let Ok(bytes) = serde_json::to_vec(saved) else { return };
    if let Err(e) = std::fs::write(dir.join(FILE), bytes) {
        tracing::warn!("could not keep the relay ticket: {e}");
    }
}

fn usable(saved: Option<Saved>, server: &str, node: &str, now: i64) -> Option<String> {
    saved.filter(|saved| saved.fits(server, node) && saved.expires - now > USABLE_FOR_MS).map(|saved| saved.ticket)
}

pub fn for_start(app: &App, node: &str) -> Option<String> {
    let (server, _) = app.account.lock_or_recover().credentials("relay_ticket")?;
    usable(load(app.data_dir()?), &server, node, chrono::Utc::now().timestamp_millis())
}

fn wants_new(saved: Option<&Saved>, server: &str, node: &str, now: i64) -> bool {
    saved.is_none_or(|saved| !saved.fits(server, node) || saved.expires - now < RENEW_BEFORE_MS)
}

fn next_check(renewal: &Renewal) -> Duration {
    match renewal {
        Renewal::Held => CHECK_EVERY,
        Renewal::NotReady => NOT_READY_WAIT,
        Renewal::Failed => RETRY_AFTER,
    }
}

async fn fetch(app: &App, server: &str, token: &str, node: &str) -> Result<TicketReply, String> {
    if !crate::account::ensure_linked(app).await {
        return Err("this device is not linked to the account yet".into());
    }
    let res = app
        .http
        .post(format!("{server}/api/auth/commy/relay-ticket"))
        .bearer_auth(token)
        .json(&serde_json::json!({ "nodeId": node }))
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("answered {}", res.status()));
    }
    res.json().await.map_err(|e| e.to_string())
}

async fn renew(handle: &AppHandle) -> Renewal {
    let app = handle.state::<App>();
    let Some((server, token)) = app.account.lock_or_recover().credentials("relay_ticket") else { return Renewal::NotReady };
    let Some(node) = app.node_hex.lock_or_recover().clone() else { return Renewal::NotReady };
    let Some(dir) = app.data_dir().cloned() else { return Renewal::NotReady };
    let Some(switch) = app.net.lock().await.as_ref().map(|net| net.relay_switch()) else { return Renewal::NotReady };
    let saved = load(&dir);
    if !wants_new(saved.as_ref(), &server, &node, chrono::Utc::now().timestamp_millis()) {
        return Renewal::Held;
    }
    match fetch(&app, &server, &token, &node).await {
        Ok(reply) => {
            switch.come_home_with_ticket(reply.ticket.clone()).await;
            save(&dir, &Saved { server, node, ticket: reply.ticket, expires: reply.expires });
            Renewal::Held
        }
        Err(why) => {
            tracing::info!("relay ticket not renewed: {why}");
            Renewal::Failed
        }
    }
}

pub async fn run(handle: AppHandle) {
    loop {
        let renewal = renew(&handle).await;
        tokio::time::sleep(next_check(&renewal)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "https://friends.example.org";
    const NODE: &str = "abab";

    fn saved(expires: i64) -> Saved {
        Saved { server: HOME.into(), node: NODE.into(), ticket: "v1.t".into(), expires }
    }

    #[test]
    fn a_ticket_is_renewed_ten_days_before_it_ends_or_when_the_account_or_device_changes() {
        let held = saved(30 * DAY_MS);
        assert!(wants_new(None, HOME, NODE, 0));
        assert!(!wants_new(Some(&held), HOME, NODE, 0));
        assert!(!wants_new(Some(&held), HOME, NODE, 20 * DAY_MS - 1));
        assert!(wants_new(Some(&held), HOME, NODE, 20 * DAY_MS + 1));
        assert!(wants_new(Some(&held), "https://commy.chat", NODE, 0), "another account server signs its own");
        assert!(wants_new(Some(&held), HOME, "cdcd", 0), "a ticket names one device");
    }

    #[test]
    fn the_saved_ticket_is_used_at_start_while_it_lasts() {
        assert_eq!(usable(Some(saved(DAY_MS)), HOME, NODE, 0).as_deref(), Some("v1.t"));
        assert_eq!(usable(Some(saved(DAY_MS)), HOME, NODE, DAY_MS - USABLE_FOR_MS), None, "nearly ended");
        assert_eq!(usable(Some(saved(DAY_MS)), "https://commy.chat", NODE, 0), None);
        assert_eq!(usable(None, HOME, NODE, 0), None);
    }

    #[test]
    fn the_ticket_is_kept_in_the_data_folder() {
        let dir = std::env::temp_dir().join(format!("commy-relay-ticket-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        save(&dir, &saved(DAY_MS));
        assert_eq!(load(&dir), Some(saved(DAY_MS)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_app_that_is_not_ready_asks_again_soon() {
        assert!(next_check(&Renewal::NotReady) < next_check(&Renewal::Failed));
        assert!(next_check(&Renewal::Failed) < next_check(&Renewal::Held));
    }
}
