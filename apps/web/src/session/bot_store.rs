use std::rc::Rc;

use chrono::Utc;
use commy_core::bot_install::{self, letter_keys, BotInstall, InstallLetter, LetterKey};
use commy_core::pet_talk::TalkAsk;
use commy_core::{IdentityKey, ServerId, UserId};
use commy_view::pet;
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
                "pet_talk" => Err(pet::NOT_ANSWERING.into()),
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
        if cmd == "pet_talk" {
            let ask = args.ask.as_deref().and_then(|ask| TalkAsk::named(ask, args.words.as_deref())).ok_or("unknown ask")?;
            let (me, identity) = self.client.borrow().me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
            let letter = pet::ask_talker(server, me.id, &identity, args.bot_key.as_deref().unwrap_or_default(), ask, Utc::now().timestamp_millis())?;
            let reply = self.request("POST", &format!("{path}/talk"), Some(letter)).await.map_err(|_| pet::NOT_ANSWERING.to_string())?;
            return pet::talker_said(reply.ok(), &reply.body);
        }
        let bot = args.bot.unwrap_or_default();
        self.need_add_bots(server)?;
        let key = bot_key_of(args.bot_key.as_deref())?;
        let invite = self.bot_invite(server, args.bot_user.as_deref()).await?;
        let (me, identity) = self.client.borrow().me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let request = BotInstall::sign(&bot, server, me.id, Utc::now().timestamp_millis(), &identity);
        let sealed = sealed_for(&key, invite, request, self.sync_host_of(server))?;
        let reply = self
            .request("POST", &format!("{path}/install"), Some(json!({ "bot": bot, "sealed": sealed })))
            .await
            .map_err(|_| "Couldn't reach the Store. Check your connection and try again.".to_string())?;
        added(reply.ok(), &reply.body)
    }

    fn limited_arrival(&self, server: ServerId, bot: Option<UserId>) -> Option<Vec<LetterKey>> {
        let bot = bot?;
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        let state = servers.get(&server).filter(|state| commy_core::bot_scope::limited(&state.server, bot))?;
        Some(letter_keys(client.keys().arrival_keys(state, bot, &commy_net::community_streams::CommunityLanes(server))))
    }

    async fn bot_invite(self: &Rc<Self>, server: ServerId, bot_user: Option<&str>) -> Result<(String, Vec<LetterKey>), String> {
        let bot = bot_user.and_then(|user| user.parse::<UserId>().ok());
        let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
        let answer = {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            let state = servers.get(&server).ok_or("This server is still loading")?;
            commy_view::join_requests::admit_bot(state, state.server.permissions_for(me), me, bot)?
        };
        if let Some(event) = answer {
            let payload = self.client.borrow().act(server, |_, _, _, _| Ok(event))?;
            self.publish(server, &payload);
            self.emit("server-event", json!(server.to_string()));
        }
        let community = self.made_invite_key(server)?;
        let keys = self.limited_arrival(server, bot);
        if !bot_install::carries_keys(community, keys.as_deref()) {
            return Err(bot_install::NOT_READY.into());
        }
        let invite = self.invite_code(server, keys.is_none()).await?;
        Ok((invite, keys.unwrap_or_default()))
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
        self.need_add_bots(server)?;
        let key = bot_key_of(args.bot_key.as_deref())?;
        let invite = self.bot_invite(server, args.bot_user.as_deref()).await?;
        let (me, identity) = self.client.borrow().me.lock().unwrap().clone().ok_or("Your servers are not unlocked yet")?;
        let request = BotInstall::sign(&bot, server, me.id, Utc::now().timestamp_millis(), &identity);
        let sealed = sealed_for(&key, invite, request, self.sync_host_of(server))?;
        let reply = self
            .request("POST", &path, Some(json!({ "slug": slug, "sealed": sealed })))
            .await
            .map_err(|_| "Couldn't reach the Store. Check your connection and try again.".to_string())?;
        added(reply.ok(), &reply.body)
    }
}

const NO_BOT_KEY: &str = "This bot can't take a locked invite yet";

fn bot_key_of(bot_key: Option<&str>) -> Result<IdentityKey, String> {
    bot_key.and_then(|key| IdentityKey::from_hex(key.trim())).ok_or_else(|| NO_BOT_KEY.to_string())
}

fn sealed_for(key: &IdentityKey, (invite, keys): (String, Vec<LetterKey>), request: BotInstall, sync: Option<String>) -> Result<String, String> {
    InstallLetter { invite, request, sync, keys }.seal(key).ok_or_else(|| "The Store couldn't add that bot".to_string())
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
        _ => Err(answer_error(text, "The Store couldn't add that bot")),
    }
}
