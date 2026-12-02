use crate::{current_profile, invite_code, require_manage_server, signing_key, App, CmdResult};
use crate::lock_or_recover::LockOrRecover;
use commy_core::bot_install::BotInstall;
use commy_core::ServerId;
use serde_json::{json, Value};
use std::time::Duration;

const ASK_WAIT: Duration = Duration::from_secs(20);

async fn crew_url(app: &App) -> Option<String> {
    let doc = crate::account::discover(&app.http, &crate::account::effective_server()).await.ok()?;
    doc.endpoints.crew.map(|url| url.trim_end_matches('/').to_string())
}

fn answer_error(body: &Value, fallback: &str) -> String {
    body.get("error").or_else(|| body.get("message")).and_then(Value::as_str).unwrap_or(fallback).to_string()
}

fn roster(body: &Value) -> Value {
    match body.get("bots") {
        Some(bots) if bots.is_array() => json!({ "available": true, "bots": bots }),
        _ => json!({ "available": false, "bots": [] }),
    }
}

fn added(body: Value, fallback: &str) -> CmdResult<Value> {
    match body.get("status").and_then(Value::as_str) {
        Some("joining" | "already") => Ok(body),
        _ => Err(answer_error(&body, fallback)),
    }
}

#[tauri::command]
pub async fn store_crew(app: tauri::State<'_, App>) -> CmdResult<Value> {
    let Some(url) = crew_url(&app).await else { return Ok(json!({ "available": false, "bots": [] })) };
    let sent = app.http.get(format!("{url}/bots")).timeout(ASK_WAIT).send().await;
    let body: Value = match sent {
        Ok(res) if res.status().is_success() => res.json().await.unwrap_or(Value::Null),
        _ => return Ok(json!({ "available": false, "bots": [] })),
    };
    Ok(roster(&body))
}

#[tauri::command]
pub async fn add_store_bot(app: tauri::State<'_, App>, server_id: String, bot: String) -> CmdResult<Value> {
    let server: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    require_manage_server(&app, server, "add bots")?;
    let url = crew_url(&app).await.ok_or("This account server doesn't run store bots yet")?;
    let invite = invite_code(&app, server).await?;
    let me = current_profile(&app)?;
    let request = BotInstall::sign(&bot, server, me.id, chrono::Utc::now().timestamp_millis(), &signing_key(&app)?);
    let res = app
        .http
        .post(format!("{url}/install"))
        .timeout(ASK_WAIT)
        .json(&json!({ "bot": bot, "invite": invite, "request": request }))
        .send()
        .await
        .map_err(|_| "Couldn't reach the bot store. Check your connection and try again.".to_string())?;
    let ok = res.status().is_success();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !ok {
        return Err(answer_error(&body, "The bot store couldn't add that bot"));
    }
    added(body, "The bot store couldn't add that bot")
}

fn no_listings() -> Value {
    json!({ "available": false, "bots": [] })
}

fn signed_in(app: &App) -> Result<(String, String), String> {
    app.account.lock_or_recover().credentials("bot_listing").ok_or_else(|| "Sign in to your account to add bots from the store".to_string())
}

#[tauri::command]
pub async fn store_listings(app: tauri::State<'_, App>) -> CmdResult<Value> {
    let Ok(doc) = crate::account::discover(&app.http, &crate::account::effective_server()).await else { return Ok(no_listings()) };
    let Some(url) = doc.endpoints.bot_list else { return Ok(no_listings()) };
    let body: Value = match app.http.get(url).timeout(ASK_WAIT).send().await {
        Ok(res) if res.status().is_success() => res.json().await.unwrap_or(Value::Null),
        _ => return Ok(no_listings()),
    };
    Ok(roster(&body))
}

#[tauri::command]
pub async fn add_listed_bot(app: tauri::State<'_, App>, server_id: String, slug: String, bot: String) -> CmdResult<Value> {
    let server: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    require_manage_server(&app, server, "add bots")?;
    let (account, token) = signed_in(&app)?;
    let doc = crate::account::discover(&app.http, &account).await?;
    let url = doc.endpoints.bot_install.ok_or("This account server doesn't list other people's bots")?;
    let invite = invite_code(&app, server).await?;
    let me = current_profile(&app)?;
    let request = BotInstall::sign(&bot, server, me.id, chrono::Utc::now().timestamp_millis(), &signing_key(&app)?);
    let res = app
        .http
        .post(url)
        .bearer_auth(token)
        .timeout(ASK_WAIT + Duration::from_secs(5))
        .json(&json!({ "slug": slug, "invite": invite, "request": request }))
        .send()
        .await
        .map_err(|_| "Couldn't reach the bot store. Check your connection and try again.".to_string())?;
    let ok = res.status().is_success();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !ok {
        return Err(answer_error(&body, "The bot store couldn't add that bot"));
    }
    added(body, "The bot store couldn't add that bot")
}

#[tauri::command]
pub async fn report_listed_bot(app: tauri::State<'_, App>, slug: String, reason: String) -> CmdResult<Value> {
    let (account, token) = signed_in(&app)?;
    let doc = crate::account::discover(&app.http, &account).await?;
    let url = doc.endpoints.bot_report.ok_or("This account server doesn't take bot reports")?;
    let res = app
        .http
        .post(url)
        .bearer_auth(token)
        .timeout(ASK_WAIT)
        .json(&json!({ "slug": slug, "reason": reason }))
        .send()
        .await
        .map_err(|_| "Couldn't send the report. Check your connection and try again.".to_string())?;
    let ok = res.status().is_success();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !ok {
        return Err(answer_error(&body, "The report couldn't be sent"));
    }
    Ok(json!({ "ok": true }))
}
