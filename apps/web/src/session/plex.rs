use std::collections::HashMap;
use std::rc::Rc;

use commy_plex as plex;
use commy_plex::view::{self, BrowseView, Place, PlayView, SignInStart, NOT_SHARED, SIGNED_OUT, UNREACHABLE};
use n0_future::{FuturesUnordered, StreamExt};
use serde_json::Value;

use super::{to_json, Args, Session};
use crate::plex_browser::{browser_connections, headers_json, link_to_adopt, link_to_share, stored_at, usable_device_id, DEVICE_KEY, LINK_AT_KEY, LINK_SHARED_KEY, TOKEN_KEY};
use crate::sync_book::plex_link_record;

const PRODUCT: &str = "Commy";
const PLATFORM: &str = "Web";
const REQUEST_WAIT_MS: u32 = 12_000;
const PROBE_WAIT_MS: u32 = 4_000;
const BROWSE_WAIT_MS: u32 = 30_000;

#[derive(Clone)]
pub(super) struct Reached {
    base: String,
    token: String,
}

#[derive(Default)]
pub(super) struct PlexReach {
    reached: HashMap<String, Reached>,
    live: HashMap<String, String>,
}

fn method_name(method: plex::Method) -> &'static str {
    match method {
        plex::Method::Get => "GET",
        plex::Method::Post => "POST",
        plex::Method::Put => "PUT",
    }
}


impl Session {
    pub(super) async fn plex_command(self: &Rc<Self>, cmd: &str, args: Args) -> Result<Value, String> {
        match cmd {
            "plex_status" => Ok(Value::Bool(self.plex_token().is_some())),
            "plex_sign_in" => to_json(&self.plex_sign_in().await?),
            "plex_link_code" => to_json(&self.plex_link_code().await?),
            "plex_sign_in_check" => Ok(Value::Bool(self.plex_sign_in_check(args.pin.ok_or("missing sign-in code")?).await?)),
            "plex_sign_out" => {
                self.plex.borrow_mut().reached.clear();
                self.host.remove(TOKEN_KEY);
                self.note_plex_link(None);
                Ok(Value::Null)
            }
            "plex_servers" => {
                let device = self.plex_device();
                let token = self.plex_token().ok_or(SIGNED_OUT)?;
                to_json(&view::server_views(self.plex_servers(&device, &token).await?))
            }
            "plex_browse" => {
                let server = args.server.ok_or("missing Plex server")?;
                let place = args.place.ok_or("missing place in the library")?;
                let first = self.plex_browse(&server, &place).await;
                to_json(&if self.worth_retrying(&first, &server) { self.plex_browse(&server, &place).await? } else { first? })
            }
            "plex_play" => {
                let server = args.server.ok_or("missing Plex server")?;
                let item = args.item.ok_or("missing Plex title")?;
                let choice = args.choice.unwrap_or_default();
                let first = self.plex_play(&server, &item, choice).await;
                to_json(&if self.worth_retrying(&first, &server) { self.plex_play(&server, &item, choice).await? } else { first? })
            }
            "plex_mark" => {
                let server = args.server.ok_or("missing Plex server")?;
                let item = args.item.ok_or("missing Plex title")?;
                let device = self.plex_device();
                let at = self.plex_reach(&device, &server).await?;
                self.plex_send(plex::mark_watched(&device, &at.base, &at.token, &item, args.watched.unwrap_or(true)), REQUEST_WAIT_MS).await?;
                Ok(Value::Null)
            }
            "plex_report" => {
                let server = args.server.ok_or("missing Plex server")?;
                let item = args.item.ok_or("missing Plex title")?;
                let state = view::play_state(args.state.as_deref().unwrap_or("stopped"));
                let device = self.plex_device();
                let at = self.plex_reach(&device, &server).await?;
                let found = view::first_item(&self.plex_send(plex::item(&device, &at.base, &at.token, &item), REQUEST_WAIT_MS).await?)?;
                self.plex_send(plex::timeline(&device, &at.base, &at.token, &found, state, args.position_ms.unwrap_or(0), args.session.as_deref()), REQUEST_WAIT_MS).await?;
                Ok(Value::Null)
            }
            "plex_stop" => {
                let server = args.server.ok_or("missing Plex server")?;
                let session = args.session.ok_or("missing Plex session")?;
                self.plex.borrow_mut().live.remove(&session);
                let device = self.plex_device();
                let at = self.plex_reach(&device, &server).await?;
                self.plex_send(plex::stop_transcode(&device, &at.base, &at.token, &session), REQUEST_WAIT_MS).await?;
                Ok(Value::Null)
            }
            "plex_stop_all" => {
                self.plex_stop_recorded(&self.plex_device(), "").await;
                Ok(Value::Null)
            }
            _ => Err(format!("{cmd} is not available in the web app yet")),
        }
    }

    fn plex_token(&self) -> Option<String> {
        self.host.load(TOKEN_KEY).filter(|token| !token.is_empty())
    }

    fn plex_device(&self) -> plex::Device {
        let client_id = usable_device_id(self.host.load(DEVICE_KEY)).unwrap_or_else(|| {
            let id = data_encoding::HEXLOWER.encode(&rand::random::<[u8; 16]>());
            self.host.save(DEVICE_KEY, &id);
            id
        });
        plex::Device {
            client_id,
            product: PRODUCT.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            platform: PLATFORM.into(),
            device_name: format!("{PRODUCT} in a browser"),
        }
    }

    async fn plex_send(&self, request: plex::Request, wait_ms: u32) -> Result<String, String> {
        let answer = self
            .host
            .storage_request(method_name(request.method), &request.url, &headers_json(&request.headers), &[], wait_ms)
            .await
            .map_err(|_| UNREACHABLE.to_string())?;
        let status = answer.as_ref().map(|answer| answer.status).unwrap_or(0);
        if status == 0 {
            return Err(UNREACHABLE.into());
        }
        if !(200..300).contains(&status) {
            return Err(view::failure(status));
        }
        let bytes = answer.and_then(|answer| answer.body).unwrap_or_default();
        String::from_utf8(bytes).map_err(|_| UNREACHABLE.to_string())
    }

    async fn plex_sign_in(&self) -> Result<SignInStart, String> {
        let device = self.plex_device();
        let body = self.plex_send(plex::create_pin(&device), REQUEST_WAIT_MS).await?;
        let pin = plex::parse_pin(&body).map_err(|e| e.to_string())?;
        Ok(SignInStart { pin: pin.id, url: plex::auth_url(&device, &pin.code), code: None, expires_in: pin.expires_in })
    }

    async fn plex_link_code(&self) -> Result<SignInStart, String> {
        let device = self.plex_device();
        let body = self.plex_send(plex::create_short_pin(&device), REQUEST_WAIT_MS).await?;
        let pin = plex::parse_pin(&body).map_err(|e| e.to_string())?;
        Ok(SignInStart { pin: pin.id, url: plex::short_code_url(&pin.code), code: Some(pin.code), expires_in: pin.expires_in })
    }

    async fn plex_sign_in_check(&self, pin: u64) -> Result<bool, String> {
        let device = self.plex_device();
        let body = self.plex_send(plex::check_pin(&device, pin), REQUEST_WAIT_MS).await?;
        let Some(token) = plex::parse_pin(&body).map_err(|e| e.to_string())?.claimed_token().map(str::to_string) else { return Ok(false) };
        self.plex.borrow_mut().reached.clear();
        self.host.save(TOKEN_KEY, &token);
        self.note_plex_link(Some(token));
        Ok(true)
    }

    fn note_plex_link(&self, token: Option<String>) {
        let at = chrono::Utc::now().timestamp_millis();
        self.host.save(LINK_AT_KEY, &at.to_string());
        self.send_plex_link(token, at);
    }

    fn send_plex_link(&self, token: Option<String>, at: i64) {
        self.append_account(plex_link_record(token.as_deref(), at));
    }

    pub(super) fn share_plex_link_if_newer(&self) {
        let token = self.plex_token();
        let at = stored_at(self.host.load(LINK_AT_KEY));
        let shared = stored_at(self.host.load(LINK_SHARED_KEY));
        let Some((token, at)) = link_to_share(token.as_deref(), at, shared, chrono::Utc::now().timestamp_millis()) else { return };
        self.host.save(LINK_AT_KEY, &at.to_string());
        self.send_plex_link(token, at);
    }

    pub(super) fn adopt_plex_link(&self, token: Option<String>, at: i64) {
        if at > stored_at(self.host.load(LINK_SHARED_KEY)) {
            self.host.save(LINK_SHARED_KEY, &at.to_string());
        }
        if !link_to_adopt(stored_at(self.host.load(LINK_AT_KEY)), at) {
            return;
        }
        self.plex.borrow_mut().reached.clear();
        match &token {
            Some(token) => self.host.save(TOKEN_KEY, token),
            None => self.host.remove(TOKEN_KEY),
        }
        self.host.save(LINK_AT_KEY, &at.to_string());
        self.emit("plex-link-changed", Value::Bool(token.is_some()));
    }

    async fn plex_servers(&self, device: &plex::Device, token: &str) -> Result<Vec<plex::Server>, String> {
        let body = self.plex_send(plex::resources(device, token), REQUEST_WAIT_MS).await?;
        plex::parse_servers(&body).map_err(|e| e.to_string())
    }

    async fn plex_reach(&self, device: &plex::Device, server_id: &str) -> Result<Reached, String> {
        if let Some(known) = self.plex.borrow().reached.get(server_id).cloned() {
            return Ok(known);
        }
        let account = self.plex_token().ok_or(SIGNED_OUT)?;
        let all = self.plex_servers(device, &account).await?;
        let server = all.iter().find(|s| s.id == server_id).ok_or(NOT_SHARED)?;
        let token = server.token(&account).to_string();
        let mut probes: FuturesUnordered<_> = browser_connections(server)
            .into_iter()
            .map(|connection| {
                let request = plex::identity(device, &connection.uri, &token);
                let base = connection.uri.trim_end_matches('/').to_string();
                async move { (base, self.plex_send(request, PROBE_WAIT_MS).await.is_ok()) }
            })
            .collect();
        while let Some((base, answered)) = probes.next().await {
            if answered {
                let found = Reached { base, token: token.clone() };
                self.plex.borrow_mut().reached.insert(server_id.to_string(), found.clone());
                return Ok(found);
            }
        }
        Err(UNREACHABLE.into())
    }

    fn worth_retrying<T>(&self, result: &Result<T, String>, server: &str) -> bool {
        let stale = matches!(result, Err(e) if e == UNREACHABLE);
        if stale {
            self.plex.borrow_mut().reached.remove(server);
        }
        stale
    }

    async fn plex_browse(&self, server: &str, place: &Place) -> Result<BrowseView, String> {
        let device = self.plex_device();
        let at = self.plex_reach(&device, server).await?;
        let body = self.plex_send(view::place_request(&device, &at.base, &at.token, place), BROWSE_WAIT_MS).await?;
        view::browse_view(&body, place, |thumb, art| {
            let (width, height) = art.size();
            Some(plex::image_url(&at.base, &at.token, thumb, width, height))
        })
    }

    async fn plex_stop_recorded(&self, device: &plex::Device, keep: &str) {
        let recorded: Vec<(String, String)> = self.plex.borrow_mut().live.drain().filter(|(session, _)| session != keep).collect();
        for (session, server) in recorded {
            if let Ok(at) = self.plex_reach(device, &server).await {
                let _ = self.plex_send(plex::stop_transcode(device, &at.base, &at.token, &session), PROBE_WAIT_MS).await;
            }
        }
    }

    async fn plex_stop_strays(&self, device: &plex::Device, at: &Reached, keep: &str) {
        self.plex_stop_recorded(device, keep).await;
        let Ok(body) = self.plex_send(plex::now_playing(device, &at.base, &at.token), PROBE_WAIT_MS).await else { return };
        for session in plex::own_transcodes(&body, &device.client_id).into_iter().filter(|session| session != keep) {
            let _ = self.plex_send(plex::stop_transcode(device, &at.base, &at.token, &session), PROBE_WAIT_MS).await;
        }
    }

    async fn plex_check_decision(&self, device: &plex::Device, at: &Reached, rating_key: &str, session: &str, fit: plex::Fit) -> Result<(), String> {
        let Ok(body) = self.plex_send(plex::decision(device, &at.base, &at.token, rating_key, session, fit), REQUEST_WAIT_MS).await else { return Ok(()) };
        plex::turned_down(&body).map_or(Ok(()), Err)
    }

    async fn plex_play(&self, server: &str, item: &str, choice: view::PlayChoice) -> Result<PlayView, String> {
        let device = self.plex_device();
        let at = self.plex_reach(&device, server).await?;
        let session = plex::device_session(&device).unwrap_or_else(|| data_encoding::HEXLOWER.encode(&rand::random::<[u8; 12]>()));
        self.plex_stop_strays(&device, &at, &session).await;
        let mut found = view::first_item(&self.plex_send(plex::item(&device, &at.base, &at.token, item), REQUEST_WAIT_MS).await?)?;
        let tracks = found.first_part().and_then(|part| part.id).and_then(|part| plex::select_tracks(&device, &at.base, &at.token, part, choice.audio_pick(), choice.subtitle_pick()));
        if let Some(tracks) = tracks {
            self.plex_send(tracks, REQUEST_WAIT_MS).await?;
            found = view::first_item(&self.plex_send(plex::item(&device, &at.base, &at.token, item), REQUEST_WAIT_MS).await?)?;
        }
        let fit = choice.fit(false);
        let (path, session) = match plex::choose_stream(&device, &at.base, &at.token, &found, &session, fit) {
            plex::Stream::Direct { url } => (url, None),
            plex::Stream::Hls { url, session } => (url, Some(session)),
        };
        if let Some(session) = &session {
            self.plex_check_decision(&device, &at, &found.rating_key, session, fit).await?;
        }
        if let Some(session) = &session {
            self.plex.borrow_mut().live.insert(session.clone(), server.to_string());
        }
        Ok(view::play_view(path, session, &found))
    }
}
