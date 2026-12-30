use std::rc::Rc;
use std::time::Duration;

use chrono::Utc;
use commy_core::channel_key::{ChannelSecret, KeyId, KeyScope};
use commy_core::server::ImageRef;
use commy_core::{Permissions, ServerId};
use commy_net::invite::{self, BackgroundResponse, ClaimResponse, CreateRequest, CreateResponse, InviteLink, OpenResponse, ResolveResponse};
use commy_net::invite_key::InviteSecrets;
use commy_net::{KnockReply, ServerTicket, TicketError};
use commy_view::ServerSummary;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{parse, to_json, Args, Session};
use crate::account::Reply;
use crate::files;

const JOIN_WAIT: Duration = Duration::from_secs(20);
const JOIN_POLL: Duration = Duration::from_millis(250);
const DEFAULT_ACCOUNT_SERVER: &str = "https://commy.chat";
const OPEN_A_LINK: &str = "This invite can't bring you in from the browser. Open it in the Commy app, or ask for a newer link.";
const TURNED_AWAY: &str = "This server did not let you in";
const ELSEWHERE_WAIT_MS: u32 = 15_000;

#[derive(Default)]
pub(super) struct Limits {
    pub max_uses: Option<u32>,
    pub password: Option<String>,
}

#[derive(Deserialize)]
struct ErrorReply {
    message: Option<String>,
}

pub(super) fn invite_reply<T: DeserializeOwned>(reply: Reply) -> Result<T, String> {
    if !reply.ok() {
        let message = serde_json::from_str::<ErrorReply>(&reply.body).ok().and_then(|e| e.message);
        return Err(message.map_or_else(|| format!("the invite server answered {}", reply.status), |m| invite::clip(&m, 200)));
    }
    serde_json::from_str(&reply.body).map_err(|_| "The invite server sent an invalid reply".to_string())
}

fn unreachable_host(link: &InviteLink) -> String {
    format!("Could not reach {} to open this invite", link.host())
}

fn reply_of(answer: Option<crate::host::StorageAnswer>) -> Option<Reply> {
    let answer = answer.filter(|answer| answer.status != 0)?;
    let body = answer.body.unwrap_or_default();
    Some(Reply { status: answer.status, body: String::from_utf8_lossy(&body).into_owned() })
}

impl Session {
    pub(super) async fn invite_command(self: &Rc<Self>, cmd: &str, args: Args) -> Result<Value, String> {
        match cmd {
            "account_server_info" => Ok(json!({ "origin": self.origin, "host": self.host_name(), "is_default": self.origin == DEFAULT_ACCOUNT_SERVER })),
            "get_invite" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                self.need_permission(server, Permissions::CREATE_INVITES, "invite people")?;
                Ok(Value::String(self.invite_text(server).await?))
            }
            "create_invite_link" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let expiry = invite::expiry_choice(args.expires.as_deref())?;
                let name = invite::name_choice(args.name.as_deref())?;
                let limits = Limits { max_uses: invite::uses_choice(args.uses)?, password: invite::password_choice(args.password.as_deref())? };
                to_json(&self.create_invite(server, expiry, name, limits).await?)
            }
            "resolve_invite_link" => {
                let invite = self.resolve_invite(args.link.as_deref().unwrap_or(""), args.password.as_deref()).await?;
                let community_host = self.join_host(invite.sync_host.as_deref());
                to_json(&commy_view::listed::InvitePreview { invite, community_host })
            }
            "join_server" => {
                let given = args.ticket.clone().unwrap_or_default();
                let ticket = match args.link.as_deref() {
                    Some(link) if given.trim().is_empty() => self.claim_pending(link).await?,
                    _ => given,
                };
                self.join_invited(&ticket, args.note.as_deref().unwrap_or("")).await
            }
            "list_invites" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
                let client = self.client.borrow();
                let servers = client.servers.lock().unwrap();
                let state = servers.get(&server).ok_or("This server is still loading")?;
                to_json(&invite::invite_views(state, me, Utc::now().timestamp_millis()))
            }
            "invite_full_link" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                to_json(&self.full_link(server, args.origin.as_deref().unwrap_or(""), args.code.as_deref().unwrap_or("")).await?)
            }
            "revoke_invite" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                self.revoke(server, args.origin.as_deref().unwrap_or(""), args.code.as_deref().unwrap_or("")).await.map(|_| Value::Null)
            }
            _ => Err(format!("{cmd} is not available in the web app yet")),
        }
    }

    pub(super) async fn invite_text(&self, server: ServerId) -> Result<String, String> {
        let asks_to_join = self.client.borrow().servers.lock().unwrap().get(&server).is_some_and(|s| s.server.join_approval);
        self.invite_code(server, !asks_to_join).await
    }

    fn given_key(&self, server: ServerId) -> Option<(KeyId, ChannelSecret)> {
        self.sync.borrow().as_ref().and_then(|live| live.book.given().remove(&server))
    }

    pub(super) fn made_invite_key(&self, server: ServerId) -> Result<bool, String> {
        let held = |given| self.client.borrow().invite_ticket(server, given).map(|(_, key)| key.is_some());
        if !held(self.given_key(server))? {
            self.tend_keys(server, Some(KeyScope::Community));
        }
        held(self.given_key(server))
    }

    pub(super) async fn invite_code(&self, server: ServerId, keyed: bool) -> Result<String, String> {
        let given = self.given_key(server);
        let (ticket, community) = self.client.borrow().invite_ticket(server, given)?;
        let community = community.filter(|_| keyed);
        Ok(self.reachable(ticket).await.encode_with_key(community.as_ref().map(|(key, secret)| (*key, secret))))
    }

    pub(super) fn sync_host_of(&self, server: ServerId) -> Option<String> {
        self.client.borrow().servers.lock().unwrap().get(&server).and_then(|state| state.server.sync_host.clone())
    }

    pub(super) fn need_add_bots(&self, server: ServerId) -> Result<(), String> {
        let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        commy_view::manage::need_add_bots(state.server.permissions_for(me))
    }

    pub(super) fn need_permission(&self, server: ServerId, needed: Permissions, action: &str) -> Result<(), String> {
        let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        let state = servers.get(&server).ok_or("This server is still loading")?;
        commy_view::manage::need(state.server.permissions_for(me), needed, action)
    }

    pub(super) async fn create_invite(&self, server: ServerId, expiry: invite::Expiry, name: Option<String>, limits: Limits) -> Result<invite::CreatedInvite, String> {
        let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
        {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            let state = servers.get(&server).ok_or("This server is still loading")?;
            invite::check_create(state, me, expiry, name.is_some())?;
        }
        let given = self.given_key(server);
        let (ticket, community) = self.client.borrow().invite_ticket(server, given)?;
        let asks_to_join = self.client.borrow().servers.lock().unwrap().get(&server).is_some_and(|state| state.server.join_approval);
        let community = community.filter(|_| !asks_to_join);
        let background = self.invite_background_bytes(server).await;
        let picture = self.invite_picture_bytes(server).await;
        let chosen = self.client.borrow().servers.lock().unwrap().get(&server).and_then(|state| state.server.sync_host.clone());
        let sync_host = commy_view::away::invite_host(chosen.as_deref(), self.place_of(server).as_deref());
        let raw = self.reachable(ticket.clone()).await.encode();
        let revoke_key = invite::new_revoke_key();
        let made_invite = invite::new_invite(name.as_deref(), &revoke_key, limits.password.as_deref());
        let request = CreateRequest {
            raw_ticket: &raw,
            server_name: &ticket.server_name,
            expiry,
            custom: name.as_deref(),
            community: community.as_ref().map(|(id, secret)| (*id, secret)),
            sync_host: sync_host.as_deref(),
            background: background.as_deref(),
            picture: picture.as_deref(),
            revoke_key: &revoke_key,
            max_uses: limits.max_uses,
            password: limits.password.as_deref(),
        };
        let (body, sealed_at) = invite::create_body(&made_invite, &request, Utc::now());
        let reply: CreateResponse = invite_reply(self.request("POST", invite::CREATE_PATH, Some(body)).await?)?;
        let made = invite::created(&self.origin, &made_invite, reply, sealed_at)?;
        let event = invite::track_event(server, me, self.origin.clone(), &made, revoke_key, Utc::now().timestamp_millis());
        let tracked = self.client.borrow().act(server, |_, _, _, _| Ok(event));
        if let Ok(payload) = tracked {
            self.publish(server, &payload);
            self.emit("server-event", json!(server.to_string()));
        }
        Ok(made.invite)
    }

    async fn invite_read(&self, link: &InviteLink, path: &str) -> Result<Reply, String> {
        let url = link.endpoint(path);
        if link.origin == self.origin {
            return self.request("GET", &url, None).await;
        }
        let answer = self.host.storage_request("GET", &url, "{}", &[], ELSEWHERE_WAIT_MS).await.map_err(|_| unreachable_host(link))?;
        reply_of(answer).ok_or_else(|| unreachable_host(link))
    }

    async fn full_link(&self, server: ServerId, origin: &str, code: &str) -> Result<String, String> {
        let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
        let tracked = {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            let state = servers.get(&server).ok_or("This server is still loading")?;
            invite::revocable(state, me, origin, code)?
        };
        let plain = invite::name_only_link(&tracked);
        let stub: ResolveResponse = self.read_reply(&plain, &plain.endpoint_with(invite::RESOLVE_PATH, &[invite::RESOLVE_V2])).await?;
        if stub.name_only {
            return Ok(plain.url());
        }
        if stub.keyed {
            let typed = invite::typed_tracked_link(&tracked);
            let secrets = typed.secrets().ok_or(invite::OLD_LINK)?;
            let preview: OpenResponse = self.read_reply(&typed, &typed.open_endpoint(&secrets)).await?;
            invite::open_preview(&secrets, &preview, Utc::now()).map_err(|_| invite::OLD_LINK.to_string())?;
            return Ok(typed.url());
        }
        let link = invite::tracked_link(&tracked);
        invite::open_reply(&link, &stub, Utc::now()).map_err(|_| invite::OLD_LINK.to_string())?;
        Ok(link.url())
    }

    async fn read_reply<T: DeserializeOwned>(&self, link: &InviteLink, url: &str) -> Result<T, String> {
        let reply = if link.origin == self.origin {
            self.request("GET", url, None).await?
        } else {
            let answer = self.host.storage_request("GET", url, "{}", &[], ELSEWHERE_WAIT_MS).await.map_err(|_| unreachable_host(link))?;
            reply_of(answer).ok_or_else(|| unreachable_host(link))?
        };
        invite_reply(reply)
    }

    fn claim_id_for(&self, link: &InviteLink) -> String {
        self.invite_claims.borrow_mut().entry(link.url()).or_insert_with(invite::new_claim_id).clone()
    }

    async fn invite_background_bytes(&self, server: ServerId) -> Option<Vec<u8>> {
        let image = self.client.borrow().servers.lock().unwrap().get(&server)?.invite_background()?.to_string();
        let image = ImageRef::parse(&image)?;
        self.picture(&image.blob, Some(&image.provider), invite::MAX_INVITE_BACKGROUND_BYTES, commy_view::pictures::is_jpeg_or_png).await.ok()
    }

    async fn invite_picture_bytes(&self, server: ServerId) -> Option<Vec<u8>> {
        let icon = self.client.borrow().servers.lock().unwrap().get(&server)?.server.icon.clone()?;
        let icon = ImageRef::parse(&icon)?;
        self.picture(&icon.blob, Some(&icon.provider), invite::MAX_INVITE_PICTURE_BYTES, commy_view::pictures::is_server_picture).await.ok()
    }

    async fn preview_keyed(&self, link: &InviteLink, secrets: InviteSecrets, password: Option<&str>) -> Result<invite::ResolvedInvite, String> {
        let password = invite::password_choice(password)?;
        let preview: OpenResponse = self.read_reply(link, &link.checked_open_endpoint(&secrets, password.as_deref())).await?;
        let card = invite::open_preview(&secrets, &preview, Utc::now())?;
        if preview.needs_password && password.is_none() {
            return Err(invite::NEEDS_PASSWORD.into());
        }
        if preview.uses_left == Some(0) {
            return Err(invite::USED_UP.into());
        }
        let background = match preview.has_background {
            true => self.keyed_background(link, &secrets).await,
            false => None,
        };
        let mut resolved = invite::previewed(link, &card, &preview, &self.origin, background, Utc::now())?;
        resolved.picture = invite::open_picture(&secrets, &preview)
            .filter(|bytes| commy_view::pictures::is_server_picture(bytes))
            .map(|bytes| files::data_url(commy_view::pictures::picture_mime(&bytes), &bytes));
        self.invite_pending.borrow_mut().insert(resolved.link.clone(), (link.clone(), secrets, password));
        Ok(resolved)
    }

    async fn claim_pending(&self, url: &str) -> Result<String, String> {
        let (link, secrets, password) = self.invite_pending.borrow().get(url).cloned().ok_or(invite::OPEN_AGAIN)?;
        let claim = self.claim_id_for(&link);
        let claimed: ClaimResponse = self.read_reply(&link, &link.claim_endpoint(&secrets, &claim, password.as_deref())).await?;
        let opened = invite::open_claim(&secrets, &claimed, Utc::now())?;
        self.invite_pending.borrow_mut().remove(url);
        Ok(self.finish_resolve(&link, (opened, None))?.ticket)
    }

    async fn keyed_background(&self, link: &InviteLink, secrets: &InviteSecrets) -> Option<String> {
        let body: BackgroundResponse = self.read_reply(link, &link.background_endpoint(secrets)).await.ok()?;
        let bytes = invite::open_background_with(&body.background, &secrets.seal).filter(|b| commy_view::pictures::is_jpeg_or_png(b))?;
        Some(files::data_url(commy_view::pictures::picture_mime(&bytes), &bytes))
    }

    async fn resolve_invite(&self, raw: &str, password: Option<&str>) -> Result<invite::ResolvedInvite, String> {
        let link = invite::parse(raw).ok_or("That is not a Commy invite link")?;
        if let Some(secrets) = link.secrets() {
            return self.preview_keyed(&link, secrets, password).await;
        }
        let body: ResolveResponse = self.read_reply(&link, &link.endpoint_with(invite::RESOLVE_PATH, &[invite::RESOLVE_V2])).await?;
        if body.name_only && link.key.is_none() {
            let password = invite::password_choice(password)?;
            if body.needs_password && password.is_none() {
                return Err(invite::NEEDS_PASSWORD.into());
            }
            let secrets = link.name_secrets(password.as_deref());
            return self.preview_keyed(&link, secrets, None).await;
        }
        if body.keyed {
            return Err(invite::INCOMPLETE_LINK.into());
        }
        let opened = invite::open_reply(&link, &body, Utc::now())?;
        let background = match (body.has_background, link.key.as_deref()) {
            (true, Some(key)) => self.invite_background(&link, key).await,
            _ => None,
        };
        self.finish_resolve(&link, (opened, background))
    }

    fn finish_resolve(&self, link: &InviteLink, (opened, background): (invite::Opened, Option<String>)) -> Result<invite::ResolvedInvite, String> {
        if let Some(key) = opened.community.clone() {
            self.invited.borrow_mut().insert(opened.ticket.server_id, key);
        }
        match opened.sync_host.clone() {
            Some(host) => self.invited_hosts.borrow_mut().insert(opened.ticket.server_id, host),
            None => self.invited_hosts.borrow_mut().remove(&opened.ticket.server_id),
        };
        Ok(invite::resolved(link, &opened, &self.origin, background))
    }

    async fn invite_background(&self, link: &InviteLink, key: &str) -> Option<String> {
        let reply = self.invite_read(link, invite::BACKGROUND_PATH).await.ok()?;
        let body: BackgroundResponse = invite_reply(reply).ok()?;
        let bytes = invite::open_background(&body.background, key).filter(|b| commy_view::pictures::is_jpeg_or_png(b))?;
        Some(files::data_url(commy_view::pictures::picture_mime(&bytes), &bytes))
    }

    async fn join_invited(self: &Rc<Self>, raw: &str, note: &str) -> Result<Value, String> {
        let (ticket, carried) = ServerTicket::decode_with_key(raw.trim()).map_err(unreadable_invite_words)?;
        let server = ticket.server_id;
        if let Some(summary) = self.client.borrow().summary(server) {
            return to_json(&summary);
        }
        if let Some(carried) = carried {
            self.invited.borrow_mut().entry(server).or_insert(carried);
        }
        let raw = &ticket.encode();
        let asked_at = Utc::now().timestamp_millis();
        match self.knock(&ticket, note, asked_at).await {
            Some(KnockReply::Waiting(lobby)) => {
                let key = self.invited.borrow().get(&server).cloned().ok_or(OPEN_A_LINK)?;
                let view = self.edit_knocks(|knocks| {
                    knocks.ask(server, raw.trim(), &key, lobby, note, asked_at);
                    knocks.view(server)
                });
                self.emit("join-waits-changed", Value::Null);
                return Ok(view.unwrap_or(Value::Null));
            }
            Some(KnockReply::TurnedAway) => return Err(TURNED_AWAY.into()),
            _ => {}
        }
        self.edit_knocks(|knocks| knocks.remove(server));
        let key = self.invited.borrow_mut().remove(&server).ok_or(OPEN_A_LINK)?;
        if ticket.owner.is_none() {
            return Err("That invite is damaged".into());
        }
        let deadline = web_time::Instant::now() + JOIN_WAIT;
        while self.sync.borrow().is_none() && web_time::Instant::now() < deadline {
            n0_future::time::sleep(JOIN_POLL).await;
        }
        self.join_group(raw.trim(), Some(key), true);
        while web_time::Instant::now() < deadline {
            if let Some(summary) = self.client.borrow().summary(server) {
                return to_json(&summary);
            }
            n0_future::time::sleep(JOIN_POLL).await;
        }
        self.emit("servers-changed", Value::Null);
        to_json(&ServerSummary { id: server.to_string(), name: ticket.server_name, member_count: 0, icon: None, can_invite: false, group: false, tag: None, host_removed: false, host_blocked: false })
    }

    pub(super) async fn reachable(&self, ticket: ServerTicket) -> ServerTicket {
        let widening = self.node.lock().await.as_ref().map(|node| node.invite_ticket(&ticket));
        match widening {
            Some(widening) => widening.await,
            None => ticket,
        }
    }

    pub(super) async fn knock(&self, ticket: &ServerTicket, note: &str, asked_at: i64) -> Option<KnockReply> {
        let request = self.client.borrow().join_ask(ticket.server_id, note, asked_at)?;
        let knocking = self.node.lock().await.as_ref()?.knock(ticket, request);
        knocking.await
    }

    pub(super) async fn revoke_at_account_server(&self, invites: Vec<commy_core::TrackedInvite>) {
        for invite in invites.iter().filter(|invite| invite.origin == self.origin) {
            let _ = self.revoke_request(invite).await;
        }
    }

    async fn revoke_request(&self, invite: &commy_core::TrackedInvite) -> Result<crate::account::Reply, String> {
        let reply = self.request("POST", invite::REVOKE_PATH, Some(invite::revoke_body(invite))).await?;
        if reply.status != 403 {
            return Ok(reply);
        }
        self.request("POST", invite::REVOKE_PATH, Some(invite::legacy_revoke_body(invite))).await
    }

    async fn revoke(&self, server: ServerId, origin: &str, code: &str) -> Result<(), String> {
        let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
        let invite = {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            let state = servers.get(&server).ok_or("This server is still loading")?;
            invite::revocable(state, me, origin, code)?
        };
        if invite.origin != self.origin {
            return Err(format!("This invite was made on {}. Revoke it from the desktop app.", invite::host_of(&invite.origin)));
        }
        let reply = self.revoke_request(&invite).await?;
        if !reply.ok() && reply.status != 404 {
            invite_reply::<Value>(reply)?;
        }
        let event = invite::revoke_event(server, invite);
        let payload = self.client.borrow().act(server, |_, _, _, _| Ok(event))?;
        self.publish(server, &payload);
        self.emit("server-event", json!(server.to_string()));
        Ok(())
    }
}

const RELOAD_FOR_NEWER_INVITE: &str = "This invite needs a newer version of Commy. Reload the page, then try again.";

fn unreadable_invite_words(refusal: TicketError) -> String {
    match refusal {
        TicketError::BadVersion(_) => RELOAD_FOR_NEWER_INVITE.into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_invite_asks_for_a_reload_and_other_refusals_keep_their_words() {
        assert_eq!(unreadable_invite_words(TicketError::BadVersion(9)), RELOAD_FOR_NEWER_INVITE);
        assert_eq!(unreadable_invite_words(TicketError::BadPrefix), "That is not a Commy invite link.");
    }
}
