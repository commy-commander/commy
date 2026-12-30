use crate::{current_profile, require_add_bots, signing_key, App, CmdResult};
use crate::lock_or_recover::LockOrRecover;
use commy_core::bot_install::{letter_keys, BotInstall, InstallLetter, LetterKey};
use commy_core::ServerId;
use serde_json::{json, Value};
use std::time::Duration;

const ASK_WAIT: Duration = Duration::from_secs(20);
const KEY_WAIT: Duration = Duration::from_secs(20);

async fn crew_url(app: &App) -> Option<String> {
    let doc = crate::account::discover(&app.http, &crate::account::effective_server()).await.ok()?;
    doc.endpoints.crew.map(|url| url.trim_end_matches('/').to_string())
}

const NO_BOT_KEY: &str = "This bot can't take a locked invite yet";

fn bot_key_of(bot_key: Option<&str>) -> CmdResult<commy_core::IdentityKey> {
    bot_key.and_then(|key| commy_core::IdentityKey::from_hex(key.trim())).ok_or_else(|| NO_BOT_KEY.to_string())
}

fn sealed_for(key: &commy_core::IdentityKey, (invite, keys): (String, Vec<LetterKey>), request: BotInstall, sync: Option<String>) -> CmdResult<String> {
    InstallLetter { invite, request, sync, keys }.seal(key).ok_or_else(|| "The Store couldn't add that bot".to_string())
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
pub async fn set_addon(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, slug: String, on: bool) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let me = current_profile(&app)?;
    let event = crate::managed(&app, sid, me.id, |state, _| commy_view::addon::set_addon(state, me.id, &slug, on))?;
    crate::apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
pub async fn set_bot_scope(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    bot: String,
    channel_ids: Vec<String>,
    role_id: Option<String>,
) -> CmdResult<()> {
    let sid: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let bot: commy_core::UserId = bot.parse().map_err(|_| "unknown bot".to_string())?;
    let channels = channel_ids.iter().map(|c| c.parse()).collect::<Result<Vec<commy_core::ChannelId>, _>>().map_err(|_| "unknown channel".to_string())?;
    let role = role_id.as_deref().map(str::parse::<commy_core::RoleId>).transpose().map_err(|_| "unknown role".to_string())?;
    let me = current_profile(&app)?;
    let event = crate::managed(&app, sid, me.id, |state, _| commy_view::bot_scope::set_bot_scope(state, me.id, bot, &channels, role))?;
    crate::apply_and_broadcast(&app, &handle, sid, event).await
}

#[tauri::command]
pub async fn add_store_bot(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    bot: String,
    bot_user: Option<String>,
    bot_key: Option<String>,
) -> CmdResult<Value> {
    let server: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    require_add_bots(&app, server)?;
    let key = bot_key_of(bot_key.as_deref())?;
    let url = crew_url(&app).await.ok_or("This account server doesn't run store bots yet")?;
    let invite = bot_invite(&app, &handle, server, bot_user.as_deref()).await?;
    let me = current_profile(&app)?;
    let request = BotInstall::sign(&bot, server, me.id, chrono::Utc::now().timestamp_millis(), &signing_key(&app)?);
    let sealed = sealed_for(&key, invite, request, sync_host_of(&app, server))?;
    let res = app
        .http
        .post(format!("{url}/install"))
        .timeout(ASK_WAIT)
        .json(&json!({ "bot": bot, "sealed": sealed }))
        .send()
        .await
        .map_err(|_| "Couldn't reach the Store. Check your connection and try again.".to_string())?;
    let ok = res.status().is_success();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !ok {
        return Err(answer_error(&body, "The Store couldn't add that bot"));
    }
    added(body, "The Store couldn't add that bot")
}

#[tauri::command]
pub async fn set_pet_voice(app: tauri::State<'_, App>, handle: tauri::AppHandle, server_id: String, bot: Option<String>) -> CmdResult<()> {
    let server: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let bot = bot.as_deref().map(str::parse::<commy_core::UserId>).transpose().map_err(|_| "unknown bot".to_string())?;
    let me = current_profile(&app)?;
    let event = crate::managed(&app, server, me.id, |state, perms| commy_view::pet::set_voice(state, perms, bot))?;
    crate::apply_and_broadcast(&app, &handle, server, event).await
}

#[tauri::command]
pub fn talk_to_pet(app: tauri::State<'_, App>, server_id: String, pressed: bool) -> CmdResult<Value> {
    let server: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let pet = app.servers.lock_or_recover().get(&server).and_then(commy_view::pet::out_loud).ok_or(commy_view::pet::NO_VOICE)?;
    let mut session = app.voice_session.lock_or_recover();
    let session = session.as_mut().filter(|session| session.server == server).ok_or(commy_view::pet::NOT_IN_CALL)?;
    let here = session.talk_to_pet(pet, pressed);
    Ok(json!({ "here": here, "line": session.pet_line_view() }))
}

#[tauri::command]
pub async fn pet_talk(app: tauri::State<'_, App>, server_id: String, ask: String, words: Option<String>, bot_key: Option<String>) -> CmdResult<Value> {
    let server: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    let ask = commy_core::pet_talk::TalkAsk::named(&ask, words.as_deref()).ok_or("unknown ask")?;
    let url = crew_url(&app).await.ok_or(commy_view::pet::NOT_ANSWERING)?;
    let me = current_profile(&app)?;
    let now = chrono::Utc::now().timestamp_millis();
    let letter = commy_view::pet::ask_talker(server, me.id, &signing_key(&app)?, bot_key.as_deref().unwrap_or_default(), ask, now)?;
    let sent = app.http.post(format!("{url}/talk")).timeout(ASK_WAIT).json(&letter).send().await;
    let res = sent.map_err(|_| commy_view::pet::NOT_ANSWERING.to_string())?;
    let ok = res.status().is_success();
    commy_view::pet::talker_said(ok, &res.text().await.unwrap_or_default())
}

fn limited_arrival(app: &App, server: ServerId, bot: Option<commy_core::UserId>) -> Option<Vec<LetterKey>> {
    let bot = bot?;
    let holder = crate::channel_lock::holder_of(app);
    let servers = app.servers.lock_or_recover();
    let state = servers.get(&server).filter(|state| commy_core::bot_scope::limited(&state.server, bot))?;
    Some(letter_keys(holder.arrival_keys(state, bot, &commy_net::community_streams::CommunityLanes(server))))
}

async fn bot_invite(app: &App, handle: &tauri::AppHandle, server: ServerId, bot_user: Option<&str>) -> CmdResult<(String, Vec<LetterKey>)> {
    let bot = bot_user.and_then(|user| user.parse::<commy_core::UserId>().ok());
    let me = current_profile(app)?;
    let answer = crate::managed(app, server, me.id, |state, perms| commy_view::join_requests::admit_bot(state, perms, me.id, bot))?;
    if let Some(event) = answer {
        crate::apply_and_broadcast(app, handle, server, event).await?;
    }
    crate::settle::wait_for_settled_key(app, KEY_WAIT).await;
    let community = crate::channel_lock::made_invite_key(app, handle, server).await;
    let keys = limited_arrival(app, server, bot);
    if !commy_core::bot_install::carries_keys(community.is_some(), keys.as_deref()) {
        return Err(commy_core::bot_install::NOT_READY.into());
    }
    let invite = crate::ticket_code_keyed(app, server, keys.is_none()).await?;
    Ok((invite, keys.unwrap_or_default()))
}

fn sync_host_of(app: &App, server: ServerId) -> Option<String> {
    app.servers.lock_or_recover().get(&server).and_then(|state| state.server.sync_host.clone())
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
pub async fn add_listed_bot(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    server_id: String,
    slug: String,
    bot: String,
    bot_user: Option<String>,
    bot_key: Option<String>,
) -> CmdResult<Value> {
    let server: ServerId = server_id.parse().map_err(|_| "unknown server".to_string())?;
    require_add_bots(&app, server)?;
    let key = bot_key_of(bot_key.as_deref())?;
    let (account, token) = signed_in(&app)?;
    let doc = crate::account::discover(&app.http, &account).await?;
    let url = doc.endpoints.bot_install.ok_or("This account server doesn't list other people's bots")?;
    let invite = bot_invite(&app, &handle, server, bot_user.as_deref()).await?;
    let me = current_profile(&app)?;
    let request = BotInstall::sign(&bot, server, me.id, chrono::Utc::now().timestamp_millis(), &signing_key(&app)?);
    let sealed = sealed_for(&key, invite, request, sync_host_of(&app, server))?;
    let res = app
        .http
        .post(url)
        .bearer_auth(token)
        .timeout(ASK_WAIT + Duration::from_secs(5))
        .json(&json!({ "slug": slug, "sealed": sealed }))
        .send()
        .await
        .map_err(|_| "Couldn't reach the Store. Check your connection and try again.".to_string())?;
    let ok = res.status().is_success();
    let body: Value = res.json().await.unwrap_or(Value::Null);
    if !ok {
        return Err(answer_error(&body, "The Store couldn't add that bot"));
    }
    added(body, "The Store couldn't add that bot")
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
