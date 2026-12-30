use anyhow::{bail, Context, Result};
use commy_core::identity::{self, Identity};
use commy_core::bot_install::LetterKey;
use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::{ServerId, ServerState, Snapshot, UserProfile};
use crate::webhook::{Webhook, MAX_WEBHOOKS};
use commy_net::ServerTicket;
use data_encoding::HEXLOWER;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const NODE_FILE: &str = "node.key";
pub const PROFILE_FILE: &str = "profile.json";
pub const SERVERS_DIR: &str = "servers";
pub const TOKEN_FILE: &str = "bridge.token";
pub const WEBHOOKS_FILE: &str = "webhooks.json";
pub const WEBHOOK_URLS_DIR: &str = "webhooks";
pub const MAX_NAME_CHARS: usize = 32;
pub const AVATAR_FILE: &str = "avatar.img";
pub const MAX_AVATAR_BYTES: usize = 512 * 1024;
pub const PICTURES_DIR: &str = "pictures";
pub const MAX_KEPT_PICTURES: usize = 2000;
pub const INVITES_DIR: &str = "invites";
pub const SYNC_FILE: &str = "sync.json";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arrival {
    pub key: Option<(KeyId, ChannelSecret)>,
    pub sync_host: Option<String>,
    pub lanes: Vec<LetterKey>,
}

impl Arrival {
    pub fn is_empty(&self) -> bool {
        !self.opens() && self.sync_host.is_none()
    }

    pub fn opens(&self) -> bool {
        self.key.is_some() || !self.lanes.is_empty()
    }
}

#[derive(Serialize, Deserialize)]
struct SavedArrival {
    invite: String,
    #[serde(default)]
    sync: Option<String>,
    #[serde(default)]
    lanes: Vec<LetterKey>,
}

#[derive(Serialize, Deserialize)]
struct SavedServer {
    ticket: String,
    #[serde(default)]
    state: Option<Snapshot>,
}

pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn identity(&self) -> Result<Identity> {
        identity::load_or_create(&self.root).context("could not read or create the bot's identity key")
    }

    pub fn node_secret(&self) -> Result<[u8; 32]> {
        let path = self.root.join(NODE_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let bytes = HEXLOWER.decode(text.trim().as_bytes()).ok();
                return bytes.and_then(|b| <[u8; 32]>::try_from(b).ok()).context("node.key is damaged");
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("could not read node.key"),
        }
        let secret: [u8; 32] = rand::random();
        write_atomically(&self.root, &path, HEXLOWER.encode(&secret).as_bytes())?;
        Ok(secret)
    }

    pub fn avatar(&self) -> Result<Option<Vec<u8>>> {
        match std::fs::read(self.root.join(AVATAR_FILE)) {
            Ok(bytes) => Ok(Some(checked_avatar(bytes).context("avatar.img is not a usable picture; set it again with the avatar command")?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).context("could not read avatar.img"),
        }
    }

    pub fn save_avatar(&self, bytes: Vec<u8>) -> Result<()> {
        let bytes = checked_avatar(bytes)?;
        write_atomically(&self.root, &self.root.join(AVATAR_FILE), &bytes)
    }

    pub fn clear_avatar(&self) -> Result<bool> {
        match std::fs::remove_file(self.root.join(AVATAR_FILE)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e).context("could not remove avatar.img"),
        }
    }

    fn picture_path(&self, blob: &str) -> Option<std::path::PathBuf> {
        let plain = !blob.is_empty() && blob.len() <= 128 && blob.bytes().all(|b| b.is_ascii_alphanumeric());
        plain.then(|| self.root.join(PICTURES_DIR).join(format!("{blob}.img")))
    }

    pub fn keeps_picture(&self, blob: &str) -> bool {
        self.picture_path(blob).is_some_and(|p| p.exists())
    }

    pub fn keep_picture(&self, blob: &str, bytes: &[u8]) -> Result<()> {
        let path = self.picture_path(blob).context("that is not a picture id")?;
        let bytes = checked_avatar(bytes.to_vec())?;
        if self.kept_pictures().len() >= MAX_KEPT_PICTURES {
            bail!("the bot already keeps {MAX_KEPT_PICTURES} pictures");
        }
        write_atomically(&self.root.join(PICTURES_DIR), &path, &bytes)
    }

    pub fn forget_picture(&self, blob: &str) -> Result<bool> {
        let Some(path) = self.picture_path(blob) else { return Ok(false) };
        match std::fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e).context("could not remove a kept picture"),
        }
    }

    pub fn kept_pictures(&self) -> Vec<(String, Vec<u8>)> {
        let Ok(entries) = std::fs::read_dir(self.root.join(PICTURES_DIR)) else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                let blob = name.strip_suffix(".img")?.to_string();
                let bytes = std::fs::read(entry.path()).ok().filter(|b| b.len() <= MAX_AVATAR_BYTES && is_avatar_picture(b))?;
                Some((blob, bytes))
            })
            .collect()
    }

    pub fn profile(&self) -> Result<Option<UserProfile>> {
        match std::fs::read(self.root.join(PROFILE_FILE)) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).context("profile.json is damaged")?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).context("could not read profile.json"),
        }
    }

    pub fn create_profile(&self, name: &str) -> Result<UserProfile> {
        if self.profile()?.is_some() {
            bail!("this folder already has a bot; use another --data folder for a second one");
        }
        let name = valid_name(name)?;
        let identity = self.identity()?;
        self.node_secret()?;
        let mut profile = UserProfile::new(name);
        profile.identity = Some(identity.public());
        self.save_profile(&profile)?;
        Ok(profile)
    }

    pub fn save_profile(&self, profile: &UserProfile) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(profile)?;
        write_atomically(&self.root, &self.root.join(PROFILE_FILE), &bytes)
    }

    pub fn server_ids(&self) -> Vec<ServerId> {
        let Ok(entries) = std::fs::read_dir(self.root.join(SERVERS_DIR)) else { return Vec::new() };
        entries
            .filter_map(|e| e.ok()?.path().file_name()?.to_str()?.strip_suffix(".json")?.parse().ok())
            .collect()
    }

    pub fn server(&self, server: ServerId) -> Option<(ServerTicket, Option<ServerState>)> {
        let bytes = std::fs::read(self.root.join(SERVERS_DIR).join(server_file(server))).ok()?;
        let saved: SavedServer = serde_json::from_slice(&bytes).ok()?;
        let ticket = ServerTicket::decode(&saved.ticket).ok()?;
        Some((ticket, saved.state.map(ServerState::from_snapshot)))
    }

    pub fn servers(&self) -> Result<Vec<(ServerTicket, Option<ServerState>)>> {
        let dir = self.root.join(SERVERS_DIR);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).context("could not list saved servers"),
        };
        let mut out = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let saved: SavedServer = match std::fs::read(&path).map_err(anyhow::Error::from).and_then(|b| Ok(serde_json::from_slice(&b)?)) {
                Ok(saved) => saved,
                Err(e) => {
                    tracing::warn!("skipping {}: {e}", path.display());
                    continue;
                }
            };
            let Ok(ticket) = ServerTicket::decode(&saved.ticket) else {
                tracing::warn!("skipping {}: the invite is damaged", path.display());
                continue;
            };
            out.push((ticket, saved.state.map(ServerState::from_snapshot)));
        }
        out.sort_by(|a, b| a.0.server_name.cmp(&b.0.server_name));
        Ok(out)
    }

    pub fn save_server(&self, ticket: &ServerTicket, state: Option<&ServerState>) -> Result<()> {
        self.save_copy(ticket, state.map(ServerState::snapshot))
    }

    pub fn save_copy(&self, ticket: &ServerTicket, state: Option<commy_core::Snapshot>) -> Result<()> {
        let saved = SavedServer { ticket: ticket.encode(), state };
        let dir = self.root.join(SERVERS_DIR);
        let bytes = serde_json::to_vec(&saved)?;
        write_atomically(&dir, &dir.join(server_file(ticket.server_id)), &bytes)
    }

    pub fn bridge_token(&self, reset: bool) -> Result<String> {
        let path = self.root.join(TOKEN_FILE);
        if !reset {
            match std::fs::read_to_string(&path) {
                Ok(text) if !text.trim().is_empty() => return Ok(text.trim().to_string()),
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).context("could not read bridge.token"),
            }
        }
        let token = HEXLOWER.encode(&rand::random::<[u8; 32]>());
        write_atomically(&self.root, &path, token.as_bytes())?;
        Ok(token)
    }

    pub fn webhooks(&self) -> Result<Vec<Webhook>> {
        match std::fs::read(self.root.join(WEBHOOKS_FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("webhooks.json is damaged"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e).context("could not read webhooks.json"),
        }
    }

    pub fn add_webhook(&self, hook: Webhook) -> Result<Webhook> {
        let mut hooks = self.webhooks()?;
        if hooks.len() >= MAX_WEBHOOKS {
            bail!("this bot already has {MAX_WEBHOOKS} webhooks; remove one first");
        }
        hooks.push(hook.clone());
        self.save_webhooks(&hooks)?;
        let url = format!("http://127.0.0.1:{}{}\n", crate::webhook::DEFAULT_PORT, hook.path());
        write_atomically(&self.root.join(WEBHOOK_URLS_DIR), &self.webhook_url_file(&hook.id), url.as_bytes())?;
        Ok(hook)
    }

    pub fn webhook_url_file(&self, id: &str) -> PathBuf {
        self.root.join(WEBHOOK_URLS_DIR).join(format!("{}.url", id.trim()))
    }

    pub fn remove_webhook(&self, id: &str) -> Result<bool> {
        let mut hooks = self.webhooks()?;
        let before = hooks.len();
        hooks.retain(|h| h.id != id.trim());
        if hooks.len() == before {
            return Ok(false);
        }
        self.save_webhooks(&hooks)?;
        let _ = std::fs::remove_file(self.webhook_url_file(id));
        Ok(true)
    }

    fn save_webhooks(&self, hooks: &[Webhook]) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(hooks)?;
        write_atomically(&self.root, &self.root.join(WEBHOOKS_FILE), &bytes)
    }

    pub fn save_arrival(&self, ticket: &ServerTicket, arrival: &Arrival) -> Result<()> {
        if arrival.is_empty() {
            return Ok(());
        }
        let invite = ticket.encode_with_key(arrival.key.as_ref().map(|(id, secret)| (*id, secret)));
        let saved = SavedArrival { invite, sync: arrival.sync_host.clone(), lanes: arrival.lanes.clone() };
        let dir = self.root.join(INVITES_DIR);
        write_atomically(&dir, &dir.join(server_file(ticket.server_id)), &serde_json::to_vec(&saved)?)
    }

    pub fn arrival(&self, server: ServerId) -> Arrival {
        let Ok(bytes) = std::fs::read(self.root.join(INVITES_DIR).join(server_file(server))) else { return Arrival::default() };
        let Ok(saved) = serde_json::from_slice::<SavedArrival>(&bytes) else { return Arrival::default() };
        let key = ServerTicket::decode_with_key(&saved.invite).ok().filter(|(ticket, _)| ticket.server_id == server).and_then(|(_, key)| key);
        let sync_host = saved.sync.as_deref().and_then(commy_core::sync_host::clean_sync_host);
        Arrival { key, sync_host, lanes: saved.lanes }
    }

    pub fn sync_state(&self) -> crate::sync::Saved {
        std::fs::read(self.root.join(SYNC_FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn save_sync_state(&self, saved: &crate::sync::Saved) -> Result<()> {
        write_atomically(&self.root, &self.root.join(SYNC_FILE), &serde_json::to_vec(saved)?)
    }

    pub fn remove_server(&self, server: ServerId) -> Result<()> {
        let _ = std::fs::remove_file(self.root.join(INVITES_DIR).join(server_file(server)));
        match std::fs::remove_file(self.root.join(SERVERS_DIR).join(server_file(server))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e).context("could not forget the server"),
            _ => Ok(()),
        }
    }

    pub fn has_server(&self, server: ServerId) -> bool {
        self.root.join(SERVERS_DIR).join(server_file(server)).exists()
    }
}

fn server_file(server: ServerId) -> String {
    format!("{server}.json")
}

pub fn valid_name(name: &str) -> Result<String> {
    let name = name.trim();
    let ok = !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    if !ok {
        bail!("a bot name is 1 to {MAX_NAME_CHARS} letters, digits, spaces, dots, dashes or underscores");
    }
    Ok(name.to_string())
}

pub fn ticket_in(text: &str) -> Result<ServerTicket> {
    invite_in(text).map(|(ticket, _)| ticket)
}

pub fn invite_in(text: &str) -> Result<(ServerTicket, Arrival)> {
    let text = text.trim();
    if text.starts_with("http://") || text.starts_with("https://") {
        bail!("use Copy Invite Code in Invite People (the code starts with commy), not a link");
    }
    let (ticket, key) = text
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| word.starts_with("commy"))
        .find_map(|word| ServerTicket::decode_with_key(word).ok())
        .context("no Commy invite found in that text")?;
    if ticket.owner.is_none() {
        bail!("this invite code is from an older version; copy a new one from Invite People in the app");
    }
    Ok((ticket, Arrival { key, sync_host: None, lanes: Vec::new() }))
}

fn write_atomically(dir: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let tmp = dir.join(format!(".{}.tmp", HEXLOWER.encode(&rand::random::<[u8; 6]>())));
    let result = identity::write_private(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.with_context(|| format!("could not write {}", path.display()))
}

pub fn is_avatar_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff]) || bytes.starts_with(&[0x89, b'P', b'N', b'G']) || bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
}

fn checked_avatar(bytes: Vec<u8>) -> Result<Vec<u8>> {
    if bytes.len() > MAX_AVATAR_BYTES {
        bail!("the picture is larger than {} KB", MAX_AVATAR_BYTES / 1024);
    }
    if !is_avatar_picture(&bytes) {
        bail!("the picture must be a PNG, JPEG or GIF");
    }
    Ok(bytes)
}
