use std::rc::Rc;

use chrono::Utc;
use commy_core::bot_install::BotInstall;
use commy_core::{Permissions, ServerId};
use serde_json::{json, Value};

use super::{parse, Args, Session};
use crate::account;

impl Session {
    async fn crew_path(&self) -> Option<String> {
        let reply = self.request("GET", account::DISCOVERY_PATH, None).await.ok()?;
        account::crew_path(&reply, &self.origin)
    }

    pub(super) async fn bot_store_command(self: &Rc<Self>, cmd: &str, args: Args) -> Result<Value, String> {
        let Some(path) = self.crew_path().await else {
            return match cmd {
                "store_crew" => Ok(json!({ "available": false, "bots": [] })),
                _ => Err("This account server doesn't run store bots yet".into()),
            };
        };
        if cmd == "store_crew" {
            let reply = self.request("GET", &format!("{path}/bots"), None).await;
            let body: Value = match reply {
                Ok(reply) if reply.ok() => serde_json::from_str(&reply.body).unwrap_or(Value::Null),
                _ => return Ok(json!({ "available": false, "bots": [] })),
            };
            return Ok(roster(&body));
        }
        let server: ServerId = parse(args.server_id.as_ref(), "server")?;
        let bot = args.bot.unwrap_or_default();
        self.need_permission(server, Permissions::MANAGE_SERVER, "add bots")?;
        let invite = self.invite_command("get_invite", Args { server_id: Some(server.to_string()), ..Args::default() }).await?;
        let invite = invite.as_str().ok_or("Couldn't make an invite")?.to_string();
        let (me, identity) = self.client.borrow().me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let request = BotInstall::sign(&bot, server, me.id, Utc::now().timestamp_millis(), &identity);
        let reply = self
            .request("POST", &format!("{path}/install"), Some(json!({ "bot": bot, "invite": invite, "request": request })))
            .await
            .map_err(|_| "Couldn't reach the bot store. Check your connection and try again.".to_string())?;
        added(reply.ok(), &reply.body)
    }

    async fn listing_path(&self, name: &str) -> Option<String> {
        let reply = self.request("GET", account::DISCOVERY_PATH, None).await.ok()?;
        account::endpoint_path(&reply, &self.origin, name)
    }

    pub(super) async fn listing_command(self: &Rc<Self>, cmd: &str, args: Args) -> Result<Value, String> {
        if cmd == "store_listings" {
            let Some(path) = self.listing_path("botList").await else { return Ok(json!({ "available": false, "bots": [] })) };
            let body: Value = match self.request("GET", &path, None).await {
                Ok(reply) if reply.ok() => serde_json::from_str(&reply.body).unwrap_or(Value::Null),
                _ => return Ok(json!({ "available": false, "bots": [] })),
            };
            return Ok(roster(&body));
        }
        let slug = args.slug.clone().unwrap_or_default();
        if cmd == "report_listed_bot" {
            let path = self.listing_path("botReport").await.ok_or("This account server doesn't take bot reports")?;
            let reason = args.reason.clone().unwrap_or_default();
            let reply = self
                .request("POST", &path, Some(json!({ "slug": slug, "reason": reason })))
                .await
                .map_err(|_| "Couldn't send the report. Check your connection and try again.".to_string())?;
            if !reply.ok() {
                return Err(answer_error(&reply.body, "The report couldn't be sent"));
            }
            return Ok(json!({ "ok": true }));
        }
        let path = self.listing_path("botInstall").await.ok_or("This account server doesn't list other people's bots")?;
        let server: ServerId = parse(args.server_id.as_ref(), "server")?;
        let bot = args.bot.clone().unwrap_or_default();
        self.need_permission(server, Permissions::MANAGE_SERVER, "add bots")?;
        let invite = self.invite_command("get_invite", Args { server_id: Some(server.to_string()), ..Args::default() }).await?;
        let invite = invite.as_str().ok_or("Couldn't make an invite")?.to_string();
        let (me, identity) = self.client.borrow().me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let request = BotInstall::sign(&bot, server, me.id, Utc::now().timestamp_millis(), &identity);
        let reply = self
            .request("POST", &path, Some(json!({ "slug": slug, "invite": invite, "request": request })))
            .await
            .map_err(|_| "Couldn't reach the bot store. Check your connection and try again.".to_string())?;
        added(reply.ok(), &reply.body)
    }
}

fn answer_error(body: &str, fallback: &str) -> String {
    let body: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    body.get("error").or_else(|| body.get("message")).and_then(Value::as_str).unwrap_or(fallback).to_string()
}

fn roster(body: &Value) -> Value {
    match body.get("bots") {
        Some(bots) if bots.is_array() => json!({ "available": true, "bots": bots }),
        _ => json!({ "available": false, "bots": [] }),
    }
}

fn added(ok: bool, text: &str) -> Result<Value, String> {
    let body: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    match body.get("status").and_then(Value::as_str) {
        Some("joining" | "already") if ok => Ok(body),
        _ => Err(answer_error(text, "The bot store couldn't add that bot")),
    }
}
