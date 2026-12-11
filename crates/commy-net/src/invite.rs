use chrono::{DateTime, SecondsFormat, Utc};
use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::{Permissions, ServerState, TrackedInvite, UserId};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::invite_key::{self, InviteSecrets, TYPED_KEY_LEN};
use crate::sealed::{self, Purpose, SealKey};
use crate::sync_streams::SharedKey;

pub const SCHEME: &str = "commy";
pub const APP_SCHEMES: [&str; 2] = [SCHEME, "commy-beta"];
const CODE_ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LENGTH: usize = 8;
const MIN_NAME_LEN: usize = 3;
const MAX_NAME_LEN: usize = 32;
const RESERVED_NAMES: &[&str] = &[
    "admin", "commy", "support", "help", "staff", "official", "moderator", "mod", "team", "security", "login",
    "account", "download", "docs", "privacy", "invite", "invites",
];
pub const MAX_INVITE_BACKGROUND_BYTES: usize = 400 * 1024;
pub const MAX_INVITE_PICTURE_BYTES: usize = 256 * 1024;
pub const MAX_LINK_LEN: usize = 2048;
pub const CREATE_PATH: &str = "/api/auth/commy/invites/create";
pub const RESOLVE_PATH: &str = "/api/auth/commy/invites/resolve";
pub const BACKGROUND_PATH: &str = "/api/auth/commy/invites/background";
pub const REVOKE_PATH: &str = "/api/auth/commy/invites/revoke";
pub const OPEN_PATH: &str = "/api/auth/commy/invites/open";
pub const CLAIM_PATH: &str = "/api/auth/commy/invites/claim";
pub const USES_CHOICES: [u32; 5] = [1, 5, 10, 25, 100];
pub const NEEDS_PASSWORD: &str = "This invite needs a password";
pub const USED_UP: &str = "This invite was already used. Ask for a new link.";
pub const OPEN_AGAIN: &str = "Open the invite link again to join";
pub const INCOMPLETE_LINK: &str = "Part of this invite link is missing. Ask whoever sent it to copy the whole link again.";
pub const OLD_ACCOUNT_SERVER: &str = "Your account server needs an update before it can make invite links";

pub fn host_of(origin: &str) -> String {
    origin.split("://").nth(1).unwrap_or(origin).to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    QuarterHour,
    Hour,
    FourHours,
    TwelveHours,
    Day,
    Week,
    Month,
    Never,
}

impl Expiry {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "15m" => Expiry::QuarterHour,
            "1h" => Expiry::Hour,
            "4h" => Expiry::FourHours,
            "12h" => Expiry::TwelveHours,
            "1d" => Expiry::Day,
            "7d" => Expiry::Week,
            "30d" => Expiry::Month,
            "never" => Expiry::Never,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Expiry::QuarterHour => "15m",
            Expiry::Hour => "1h",
            Expiry::FourHours => "4h",
            Expiry::TwelveHours => "12h",
            Expiry::Day => "1d",
            Expiry::Week => "7d",
            Expiry::Month => "30d",
            Expiry::Never => "never",
        }
    }

    pub fn length(self) -> Option<chrono::Duration> {
        match self {
            Expiry::QuarterHour => Some(chrono::Duration::minutes(15)),
            Expiry::Hour => Some(chrono::Duration::hours(1)),
            Expiry::FourHours => Some(chrono::Duration::hours(4)),
            Expiry::TwelveHours => Some(chrono::Duration::hours(12)),
            Expiry::Day => Some(chrono::Duration::days(1)),
            Expiry::Week => Some(chrono::Duration::days(7)),
            Expiry::Month => Some(chrono::Duration::days(30)),
            Expiry::Never => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteLink {
    pub origin: String,
    pub code: String,
    pub key: Option<String>,
}

impl InviteLink {
    pub fn url(&self) -> String {
        match &self.key {
            Some(key) => format!("{}/i/{}#{key}", self.origin, self.code),
            None => format!("{}/i/{}", self.origin, self.code),
        }
    }

    pub fn host(&self) -> String {
        host_of(&self.origin)
    }

    pub fn endpoint(&self, path: &str) -> String {
        self.endpoint_with(path, &[])
    }

    pub fn endpoint_with(&self, path: &str, pairs: &[(&str, &str)]) -> String {
        let mut url = Url::parse(&format!("{}{path}", self.origin)).expect("an invite origin makes a valid url");
        url.query_pairs_mut().append_pair("code", &self.code);
        for (name, value) in pairs {
            url.query_pairs_mut().append_pair(name, value);
        }
        url.into()
    }

    pub fn typed_key(&self) -> Option<&str> {
        self.key.as_deref().filter(|key| key.len() == TYPED_KEY_LEN)
    }

    pub fn secrets(&self) -> Option<InviteSecrets> {
        self.typed_key().map(|key| InviteSecrets::derive(&self.code, key))
    }

    pub fn name_secrets(&self, password: Option<&str>) -> InviteSecrets {
        name_lock(&self.code, password)
    }

    pub fn open_endpoint(&self, secrets: &InviteSecrets) -> String {
        self.endpoint_with(OPEN_PATH, &[("proof", &secrets.proof)])
    }

    pub fn checked_open_endpoint(&self, secrets: &InviteSecrets, password: Option<&str>) -> String {
        match password.map(|p| secrets.password_proof(p)) {
            Some(proof) => self.endpoint_with(OPEN_PATH, &[("proof", &secrets.proof), ("password", &proof)]),
            None => self.open_endpoint(secrets),
        }
    }

    pub fn background_endpoint(&self, secrets: &InviteSecrets) -> String {
        self.endpoint_with(BACKGROUND_PATH, &[("proof", &secrets.proof)])
    }

    pub fn claim_endpoint(&self, secrets: &InviteSecrets, claim: &str, password: Option<&str>) -> String {
        let password_proof = password.map(|p| secrets.password_proof(p));
        let mut pairs = vec![("proof", secrets.proof.as_str()), ("claim", claim)];
        if let Some(proof) = password_proof.as_deref() {
            pairs.push(("password", proof));
        }
        self.endpoint_with(CLAIM_PATH, &pairs)
    }
}

fn is_loopback(host: &str) -> bool {
    host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host.ends_with(".localhost")
}

fn origin_of(url: &Url) -> Option<String> {
    let host = url.host_str()?.to_ascii_lowercase();
    match url.scheme() {
        "https" => {}
        "http" if is_loopback(&host) => {}
        _ => return None,
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

pub fn normalize_origin(input: &str) -> Option<String> {
    origin_of(&Url::parse(input.trim()).ok()?)
}

pub fn normalize_code(input: &str) -> Option<String> {
    let code = input.trim().to_ascii_uppercase();
    (code.len() == CODE_LENGTH && code.chars().all(|c| CODE_ALPHABET.contains(c))).then_some(code)
}

fn normalize_name(input: &str) -> Option<String> {
    let name = input.trim().to_ascii_lowercase();
    let shape = (MIN_NAME_LEN..=MAX_NAME_LEN).contains(&name.len())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--");
    shape.then_some(name)
}

fn normalize_link_code(input: &str) -> Option<String> {
    normalize_code(input).or_else(|| normalize_name(input))
}

pub fn custom_name(input: &str) -> Result<String, String> {
    let name = normalize_name(input)
        .ok_or("Custom names are 3 to 32 letters, numbers or single dashes, like pixel-pioneers")?;
    if RESERVED_NAMES.contains(&name.as_str()) {
        return Err("That name is reserved. Pick another one.".into());
    }
    Ok(name)
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = input.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn valid_key(fragment: &str) -> Option<String> {
    if let Some(typed) = invite_key::normalize_typed_key(fragment) {
        return Some(typed);
    }
    SealKey::from_text(fragment).ok().map(|_| fragment.to_string())
}

pub fn parse(input: &str) -> Option<InviteLink> {
    let input = input.trim();
    if input.len() > MAX_LINK_LEN {
        return None;
    }
    let url = Url::parse(input).ok()?;
    let mut segments: Vec<&str> = url.path_segments()?.collect();
    if segments.last() == Some(&"") {
        segments.pop();
    }

    let (origin, code) = if APP_SCHEMES.contains(&url.scheme()) {
        if url.host_str() != Some("i") || segments.len() != 2 {
            return None;
        }
        let host = percent_decode(segments[0])?.to_ascii_lowercase();
        let host_ok = !host.is_empty()
            && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
        if !host_ok {
            return None;
        }
        (normalize_origin(&format!("https://{host}"))?, segments[1])
    } else {
        if segments.len() != 2 || segments[0] != "i" || url.query().is_some() {
            return None;
        }
        (origin_of(&url)?, segments[1])
    };
    let key = match url.fragment() {
        None => None,
        Some(fragment) => Some(valid_key(fragment)?),
    };
    Some(InviteLink { origin, code: normalize_link_code(code)?, key })
}

pub fn looks_like_link(input: &str) -> bool {
    parse(input).is_some()
}

#[derive(Debug, Clone, Serialize)]
pub struct ResolvedInvite {
    pub server_id: String,
    pub link: String,
    pub host: String,
    pub server_name: String,
    pub ticket: String,
    pub expires_at: Option<String>,
    pub trusted: bool,
    pub account_server_host: String,
    pub background: Option<String>,
    pub picture: Option<String>,
    #[serde(skip)]
    pub sync_host: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResolveResponse {
    #[serde(default)]
    pub ticket: String,
    pub expires_at: Option<String>,
    #[serde(default)]
    pub has_background: bool,
    #[serde(default)]
    pub keyed: bool,
    #[serde(default)]
    pub name_only: bool,
    #[serde(default)]
    pub needs_password: bool,
}

pub const RESOLVE_V2: (&str, &str) = ("v", "2");

#[derive(Deserialize)]
pub struct BackgroundResponse {
    pub background: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenResponse {
    pub card: String,
    pub expires_at: Option<String>,
    #[serde(default)]
    pub has_background: bool,
    #[serde(default)]
    pub needs_password: bool,
    #[serde(default)]
    pub uses_left: Option<u32>,
    #[serde(default)]
    pub picture: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimResponse {
    pub ticket: String,
    pub expires_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateResponse {
    pub url: String,
    pub expires_at: Option<String>,
    #[serde(default)]
    pub keyed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreatedInvite {
    pub url: String,
    pub expires_at: Option<String>,
}

pub fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.trim()).ok().map(|t| t.with_timezone(&Utc))
}

pub fn effective_expiry(
    server: Option<DateTime<Utc>>,
    sealed: Option<SealedExpiry>,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, String> {
    let sealed = match sealed {
        Some(SealedExpiry::At(t)) if t <= now => return Err("This invite has expired. Ask for a new link.".into()),
        Some(SealedExpiry::At(t)) => Some(t),
        Some(SealedExpiry::Never) | None => None,
    };
    Ok(earliest(server, sealed))
}

pub fn earliest(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

pub fn stamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn clip(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

const REVOKE_PROOF_DOMAIN: &str = "commy-invite-revoke-proof/v1";

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    data_encoding::HEXLOWER.encode(&sha2::Sha256::digest(bytes))
}

pub fn revoke_proof(revoke_key: &str) -> String {
    sha256_hex(format!("{REVOKE_PROOF_DOMAIN}|{revoke_key}").as_bytes())
}

pub fn revoke_hash(revoke_key: &str) -> String {
    sha256_hex(revoke_proof(revoke_key).as_bytes())
}

#[derive(Serialize, Deserialize)]
struct SealedInvite {
    #[serde(rename = "t")]
    ticket: String,
    #[serde(rename = "n")]
    name: String,
    #[serde(rename = "e", default, skip_serializing_if = "Option::is_none")]
    expires: Option<i64>,
    #[serde(rename = "p", default, skip_serializing_if = "std::ops::Not::not")]
    permanent: bool,
    #[serde(rename = "k", default, skip_serializing_if = "Option::is_none")]
    community: Option<SharedKey>,
    #[serde(rename = "s", default, skip_serializing_if = "Option::is_none")]
    sync_host: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealedExpiry {
    At(DateTime<Utc>),
    Never,
}

#[cfg(test)]
fn seal_ticket(key: &SealKey, raw: &str, name: &str, expiry: SealedExpiry) -> String {
    seal_ticket_with(key, raw, name, expiry, None, None)
}

pub fn seal_ticket_with(key: &SealKey, raw: &str, name: &str, expiry: SealedExpiry, community: Option<(KeyId, &ChannelSecret)>, sync_host: Option<&str>) -> String {
    let (expires, permanent) = match expiry {
        SealedExpiry::At(t) => (Some(t.timestamp()), false),
        SealedExpiry::Never => (None, true),
    };
    let community = community.map(|(id, secret)| SharedKey::of(id, secret));
    let sync_host = sync_host.filter(|origin| commy_core::sync_host::is_sync_host(origin)).map(str::to_string);
    let invite = SealedInvite { ticket: raw.to_string(), name: name.to_string(), expires, permanent, community, sync_host };
    let payload = serde_json::to_vec(&invite).expect("invite serialization cannot fail");
    key.seal(Purpose::Invite, &payload)
}

fn sealed_invite(stored: &str, key: &str) -> Option<SealedInvite> {
    sealed_invite_with(stored, &SealKey::from_text(key).ok()?)
}

fn sealed_invite_with(stored: &str, key: &SealKey) -> Option<SealedInvite> {
    let bytes = key.open(Purpose::Invite, stored.trim()).ok()?;
    serde_json::from_slice::<SealedInvite>(&bytes).ok()
}

#[derive(Serialize, Deserialize)]
struct SealedCard {
    #[serde(rename = "n")]
    name: String,
    #[serde(rename = "e", default, skip_serializing_if = "Option::is_none")]
    expires: Option<i64>,
    #[serde(rename = "p", default, skip_serializing_if = "std::ops::Not::not")]
    permanent: bool,
    #[serde(rename = "i", default, skip_serializing_if = "Option::is_none")]
    server: Option<String>,
    #[serde(rename = "h", default, skip_serializing_if = "Option::is_none")]
    sync_host: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub expiry: Option<SealedExpiry>,
    pub server: Option<commy_core::ServerId>,
    pub sync_host: Option<String>,
}

pub struct CardFacts<'a> {
    pub name: &'a str,
    pub expiry: SealedExpiry,
    pub server: Option<commy_core::ServerId>,
    pub sync_host: Option<&'a str>,
}

fn expiry_parts(expiry: SealedExpiry) -> (Option<i64>, bool) {
    match expiry {
        SealedExpiry::At(t) => (Some(t.timestamp()), false),
        SealedExpiry::Never => (None, true),
    }
}

fn sealed_expiry_of(permanent: bool, expires: Option<i64>) -> Result<Option<SealedExpiry>, String> {
    Ok(match (permanent, expires) {
        (true, _) => Some(SealedExpiry::Never),
        (false, Some(secs)) => Some(SealedExpiry::At(DateTime::from_timestamp(secs, 0).ok_or("The invite server sent an invalid invite")?)),
        (false, None) => None,
    })
}

pub fn seal_card(key: &SealKey, facts: CardFacts) -> String {
    let (expires, permanent) = expiry_parts(facts.expiry);
    let card = SealedCard {
        name: facts.name.to_string(),
        expires,
        permanent,
        server: facts.server.map(|id| id.to_string()),
        sync_host: facts.sync_host.map(str::to_string),
    };
    key.seal(Purpose::Invite, &serde_json::to_vec(&card).expect("card serialization cannot fail"))
}

pub fn open_card(key: &SealKey, stored: &str) -> Result<Card, String> {
    let bytes = key.open(Purpose::Invite, stored.trim()).map_err(|_| "This invite link is damaged or was changed".to_string())?;
    let card: SealedCard = serde_json::from_slice(&bytes).map_err(|_| "The invite server sent an invalid invite".to_string())?;
    Ok(Card {
        name: clip(&card.name, 100),
        expiry: sealed_expiry_of(card.permanent, card.expires)?,
        server: card.server.and_then(|id| id.parse().ok()),
        sync_host: card.sync_host.filter(|origin| commy_core::sync_host::is_sync_host(origin)),
    })
}

pub fn community_key_in(stored: &str, key: &str) -> Option<(KeyId, ChannelSecret)> {
    sealed_invite(stored, key)?.community?.open()
}

pub fn sync_host_in(stored: &str, key: &str) -> Option<String> {
    sealed_invite(stored, key)?.sync_host.filter(|origin| commy_core::sync_host::is_sync_host(origin))
}

fn text_key(key: Option<&str>) -> Result<Option<SealKey>, String> {
    key.map(|k| SealKey::from_text(k).map_err(|_| "This invite link is damaged".to_string())).transpose()
}

pub fn open_ticket(stored: &str, key: Option<&str>) -> Result<(String, Option<SealedExpiry>), String> {
    open_ticket_with(stored, text_key(key)?.as_ref())
}

fn open_ticket_with(stored: &str, key: Option<&SealKey>) -> Result<(String, Option<SealedExpiry>), String> {
    let stored = stored.trim();
    match key {
        Some(key) => {
            let bytes = key
                .open(Purpose::Invite, stored)
                .map_err(|_| "This invite link is damaged or was changed".to_string())?;
            let invite: SealedInvite =
                serde_json::from_slice(&bytes).map_err(|_| "The invite server sent an invalid invite".to_string())?;
            Ok((invite.ticket, sealed_expiry_of(invite.permanent, invite.expires)?))
        }
        None if sealed::is_sealed(stored) => Err("This invite link is missing its key. Ask for a new link.".into()),
        None => Ok((stored.to_string(), None)),
    }
}

pub fn expiry_choice(expires: Option<&str>) -> Result<Expiry, String> {
    match expires {
        None => Ok(Expiry::Week),
        Some(value) => Expiry::parse(value).ok_or_else(|| "unknown invite expiry".to_string()),
    }
}

pub fn uses_choice(uses: Option<u32>) -> Result<Option<u32>, String> {
    match uses {
        Some(n) if !USES_CHOICES.contains(&n) => Err("unknown invite use limit".into()),
        other => Ok(other),
    }
}

pub fn password_choice(password: Option<&str>) -> Result<Option<String>, String> {
    match password.filter(|p| !p.trim().is_empty()) {
        None => Ok(None),
        Some(p) => invite_key::normalize_password(p).map(Some).ok_or_else(|| format!("Keep the invite password to {} characters", invite_key::MAX_PASSWORD_CHARS)),
    }
}

pub fn name_choice(name: Option<&str>) -> Result<Option<String>, String> {
    name.filter(|n| !n.trim().is_empty()).map(custom_name).transpose()
}

pub fn check_create(state: &ServerState, me: UserId, expiry: Expiry, custom: bool) -> Result<(), String> {
    let perms = state.server.permissions_for(me);
    if !perms.allows(Permissions::CREATE_INVITES) {
        return Err("you do not have permission to invite people".into());
    }
    if custom && !perms.allows(Permissions::MANAGE_SERVER) {
        return Err("you do not have permission to pick a custom invite name".into());
    }
    if expiry == Expiry::Never && !state.server.public {
        return Err("Only links to a public server can last forever".into());
    }
    Ok(())
}

pub const OLD_LINK: &str = "This link was made by an older version of Commy, so its full link cannot be shown again. Make a new one to share.";

pub fn link_key(revoke_key: &str, custom: bool) -> (SealKey, String) {
    SealKey::for_invite_link(revoke_key, custom)
}

pub fn is_custom_code(code: &str) -> bool {
    normalize_code(code).as_deref() != Some(code)
}

pub fn typed_tracked_link(invite: &TrackedInvite) -> InviteLink {
    InviteLink { origin: invite.origin.clone(), code: invite.code.clone(), key: Some(invite_key::typed_key_for(&invite.revoke_key)) }
}

pub fn name_only_link(invite: &TrackedInvite) -> InviteLink {
    InviteLink { origin: invite.origin.clone(), code: invite.code.clone(), key: None }
}

pub fn tracked_link(invite: &TrackedInvite) -> InviteLink {
    let (_, key) = link_key(&invite.revoke_key, is_custom_code(&invite.code));
    InviteLink { origin: invite.origin.clone(), code: invite.code.clone(), key: Some(key) }
}

pub fn same_code(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

pub fn new_revoke_key() -> String {
    SealKey::generate().to_text()
}

pub struct CreateRequest<'a> {
    pub raw_ticket: &'a str,
    pub server_name: &'a str,
    pub expiry: Expiry,
    pub custom: Option<&'a str>,
    pub community: Option<(KeyId, &'a ChannelSecret)>,
    pub sync_host: Option<&'a str>,
    pub background: Option<&'a [u8]>,
    pub picture: Option<&'a [u8]>,
    pub revoke_key: &'a str,
    pub max_uses: Option<u32>,
    pub password: Option<&'a str>,
}

pub struct NewInvite {
    pub code: String,
    pub typed_key: Option<String>,
    pub secrets: InviteSecrets,
}

impl NewInvite {
    pub fn name_only(&self) -> bool {
        self.typed_key.is_none()
    }
}

pub fn new_invite_code() -> String {
    use rand::Rng;
    let alphabet = CODE_ALPHABET.as_bytes();
    let mut rng = rand::rngs::OsRng;
    (0..CODE_LENGTH).map(|_| alphabet[rng.gen_range(0..alphabet.len())] as char).collect()
}

pub fn new_invite(custom: Option<&str>, revoke_key: &str, password: Option<&str>) -> NewInvite {
    match custom {
        Some(name) => NewInvite { code: name.to_string(), typed_key: None, secrets: name_lock(name, password) },
        None => {
            let code = new_invite_code();
            let typed_key = invite_key::typed_key_for(revoke_key);
            let secrets = InviteSecrets::derive(&code, &typed_key);
            NewInvite { code, typed_key: Some(typed_key), secrets }
        }
    }
}

const NAME_LOCK: &str = "commy-name-lock|";

fn name_lock(name: &str, password: Option<&str>) -> InviteSecrets {
    InviteSecrets::derive(name, &format!("{NAME_LOCK}{}", password.unwrap_or("")))
}

pub fn new_claim_id() -> String {
    SealKey::generate_short().1
}

pub fn create_body(invite: &NewInvite, request: &CreateRequest, now: DateTime<Utc>) -> (serde_json::Value, Option<DateTime<Utc>>) {
    let sealed_expiry = match request.expiry.length() {
        Some(length) => SealedExpiry::At(now + length),
        None => SealedExpiry::Never,
    };
    let seal = &invite.secrets.seal;
    let mut body = serde_json::json!({
        "ticket": seal_ticket_with(seal, request.raw_ticket, request.server_name, sealed_expiry, request.community, request.sync_host),
        "card": seal_card(seal, CardFacts {
            name: request.server_name,
            expiry: sealed_expiry,
            server: crate::ServerTicket::decode(request.raw_ticket).ok().map(|t| t.server_id),
            sync_host: request.sync_host,
        }),
        "keyHash": invite_key::proof_hash(&invite.secrets.proof),
        "expiresIn": request.expiry.as_str(),
        "revokeHash": revoke_hash(request.revoke_key),
    });
    match request.custom {
        Some(name) => body["code"] = serde_json::json!(name),
        None => body["inviteCode"] = serde_json::json!(invite.code),
    }
    if let Some(uses) = request.max_uses {
        body["maxUses"] = serde_json::json!(uses);
    }
    match (invite.name_only(), request.password) {
        (true, password) => {
            body["nameOnly"] = serde_json::json!(true);
            if password.is_some() {
                body["passwordLocked"] = serde_json::json!(true);
            }
        }
        (false, Some(password)) => body["passwordHash"] = serde_json::json!(invite_key::proof_hash(&invite.secrets.password_proof(password))),
        (false, None) => {}
    }
    if let Some(background) = request.background {
        body["background"] = serde_json::json!(seal.seal(Purpose::InviteBackground, background));
    }
    if let Some(picture) = request.picture.filter(|p| p.len() <= MAX_INVITE_PICTURE_BYTES) {
        body["picture"] = serde_json::json!(seal.seal(Purpose::InvitePicture, picture));
    }
    let sealed_at = match sealed_expiry {
        SealedExpiry::At(t) => Some(t),
        SealedExpiry::Never => None,
    };
    (body, sealed_at)
}

pub struct Created {
    pub invite: CreatedInvite,
    pub code: String,
    pub expires_at: Option<DateTime<Utc>>,
}

pub fn created(origin: &str, invite: &NewInvite, reply: CreateResponse, sealed_at: Option<DateTime<Utc>>) -> Result<Created, String> {
    let Some(link) = parse(&reply.url).filter(|l| l.origin == origin && l.key.is_none()) else {
        return Err("The invite server sent an unexpected link".into());
    };
    if !reply.keyed || !same_code(&invite.code, &link.code) {
        return Err(OLD_ACCOUNT_SERVER.into());
    }
    let code = invite.code.clone();
    let url = InviteLink { code: code.clone(), key: invite.typed_key.clone(), ..link }.url();
    let expires_at = earliest(reply.expires_at.as_deref().and_then(parse_time), sealed_at);
    Ok(Created { invite: CreatedInvite { url, expires_at: expires_at.map(stamp) }, code, expires_at })
}

pub fn track_event(server: commy_core::ServerId, creator: UserId, origin: String, created: &Created, revoke_key: String, now_ms: i64) -> commy_core::ServerEvent {
    let invite = TrackedInvite {
        origin,
        code: created.code.clone(),
        creator,
        created_at: now_ms,
        expires_at: created.expires_at.map(|t| t.timestamp_millis()),
        revoke_key,
    };
    commy_core::ServerEvent::InviteTrack { server, invite }
}

pub struct Opened {
    pub ticket: crate::ServerTicket,
    pub expires_at: Option<DateTime<Utc>>,
    pub community: Option<(KeyId, ChannelSecret)>,
    pub sync_host: Option<String>,
}

pub fn open_reply(link: &InviteLink, reply: &ResolveResponse, now: DateTime<Utc>) -> Result<Opened, String> {
    opened_with(text_key(link.key.as_deref())?.as_ref(), &reply.ticket, reply.expires_at.as_deref(), now)
}

pub fn open_claim(secrets: &InviteSecrets, reply: &ClaimResponse, now: DateTime<Utc>) -> Result<Opened, String> {
    opened_with(Some(&secrets.seal), &reply.ticket, reply.expires_at.as_deref(), now)
}

pub fn open_preview(secrets: &InviteSecrets, reply: &OpenResponse, now: DateTime<Utc>) -> Result<Card, String> {
    let card = open_card(&secrets.seal, &reply.card)?;
    effective_expiry(reply.expires_at.as_deref().and_then(parse_time), card.expiry, now)?;
    Ok(card)
}

fn opened_with(key: Option<&SealKey>, stored: &str, server_expiry: Option<&str>, now: DateTime<Utc>) -> Result<Opened, String> {
    let (raw, sealed_expiry) = open_ticket_with(stored, key)?;
    let ticket = crate::ServerTicket::decode(&raw).map_err(|_| "The invite server sent an invalid invite".to_string())?;
    let sealed = key.and_then(|key| sealed_invite_with(stored, key));
    let community = sealed.as_ref().and_then(|s| s.community.as_ref()).and_then(SharedKey::open);
    let sync_host = sealed.and_then(|s| s.sync_host).filter(|origin| commy_core::sync_host::is_sync_host(origin));
    let expires_at = effective_expiry(server_expiry.and_then(parse_time), sealed_expiry, now)?;
    Ok(Opened { ticket, expires_at, community, sync_host })
}

pub fn previewed(link: &InviteLink, card: &Card, reply: &OpenResponse, account_origin: &str, background: Option<String>, now: DateTime<Utc>) -> Result<ResolvedInvite, String> {
    let expires_at = effective_expiry(reply.expires_at.as_deref().and_then(parse_time), card.expiry, now)?;
    Ok(ResolvedInvite {
        server_id: card.server.map(|id| id.to_string()).unwrap_or_default(),
        link: link.url(),
        host: link.host(),
        server_name: card.name.clone(),
        ticket: String::new(),
        expires_at: expires_at.map(stamp),
        trusted: link.origin == account_origin,
        account_server_host: host_of(account_origin),
        background,
        picture: None,
        sync_host: card.sync_host.clone(),
    })
}

pub fn resolved(link: &InviteLink, opened: &Opened, account_origin: &str, background: Option<String>) -> ResolvedInvite {
    ResolvedInvite {
        server_id: opened.ticket.server_id.to_string(),
        link: link.url(),
        host: link.host(),
        server_name: clip(&opened.ticket.server_name, 100),
        ticket: opened.ticket.encode(),
        expires_at: opened.expires_at.map(stamp),
        trusted: link.origin == account_origin,
        account_server_host: host_of(account_origin),
        background,
        picture: None,
        sync_host: opened.sync_host.clone(),
    }
}

pub fn open_background(sealed: &str, key: &str) -> Option<Vec<u8>> {
    open_background_with(sealed, &SealKey::from_text(key).ok()?)
}

pub fn open_background_with(sealed: &str, key: &SealKey) -> Option<Vec<u8>> {
    let bytes = key.open(Purpose::InviteBackground, sealed).ok()?;
    (bytes.len() <= MAX_INVITE_BACKGROUND_BYTES).then_some(bytes)
}

pub fn open_picture(secrets: &InviteSecrets, reply: &OpenResponse) -> Option<Vec<u8>> {
    let bytes = secrets.seal.open(Purpose::InvitePicture, reply.picture.as_deref()?.trim()).ok()?;
    (bytes.len() <= MAX_INVITE_PICTURE_BYTES).then_some(bytes)
}

#[derive(Debug, Clone, Serialize)]
pub struct InviteView {
    pub origin: String,
    pub host: String,
    pub code: String,
    pub custom: bool,
    pub creator: String,
    pub creator_name: String,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub can_revoke: bool,
}

pub fn invite_views(state: &ServerState, me: UserId, now_ms: i64) -> Vec<InviteView> {
    let manager = state.server.permissions_for(me).allows(Permissions::MANAGE_SERVER);
    state
        .tracked_invites(now_ms)
        .into_iter()
        .filter(|i| manager || i.creator == me)
        .map(|i| InviteView {
            origin: i.origin.clone(),
            host: host_of(&i.origin),
            code: i.code.clone(),
            custom: is_custom_code(&i.code),
            creator: i.creator.to_string(),
            creator_name: commy_core::audit::member_name(state, i.creator).unwrap_or_else(|| "Someone".into()),
            created_at: i.created_at,
            expires_at: i.expires_at,
            can_revoke: true,
        })
        .collect()
}

pub fn revocable(state: &ServerState, me: UserId, origin: &str, code: &str) -> Result<TrackedInvite, String> {
    let invite = state.tracked_invite(origin, code).cloned().ok_or("That invite is already gone")?;
    let manager = state.server.permissions_for(me).allows(Permissions::MANAGE_SERVER);
    if !manager && invite.creator != me {
        return Err("Only its maker or someone who can manage the server can revoke this invite".into());
    }
    Ok(invite)
}

pub fn revoke_body(invite: &TrackedInvite) -> serde_json::Value {
    serde_json::json!({ "code": invite.code, "secret": revoke_proof(&invite.revoke_key) })
}

pub fn legacy_revoke_body(invite: &TrackedInvite) -> serde_json::Value {
    serde_json::json!({ "code": invite.code, "secret": invite.revoke_key })
}

pub fn revoke_event(server: commy_core::ServerId, invite: TrackedInvite) -> commy_core::ServerEvent {
    commy_core::ServerEvent::InviteRevoke { server, origin: invite.origin, code: invite.code, creator: invite.creator }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request<'a>(raw: &'a str, revoke_key: &'a str, custom: Option<&'a str>) -> CreateRequest<'a> {
        CreateRequest { raw_ticket: raw, server_name: "Pixel Pioneers", expiry: Expiry::Day, custom, community: None, sync_host: None, background: None, picture: None, revoke_key, max_uses: None, password: None }
    }

    fn reply_for(invite: &NewInvite) -> CreateResponse {
        CreateResponse { url: format!("https://commy.chat/i/{}", invite.code), expires_at: None, keyed: true }
    }

    #[test]
    fn a_created_invite_opens_with_its_short_key_and_carries_the_community_key() {
        let server = commy_core::ServerId::new();
        let raw = crate::ServerTicket::new(server, "Pixel Pioneers", [3; 32], Vec::new()).encode();
        let (id, secret) = (KeyId::random(), ChannelSecret::random());
        let revoke_key = new_revoke_key();
        let invite = new_invite(None, &revoke_key, None);
        assert!(normalize_code(&invite.code).is_some());
        let request = CreateRequest { community: Some((id, &secret)), ..request(&raw, &revoke_key, None) };
        let now = Utc::now();
        let (body, sealed_at) = create_body(&invite, &request, now);
        assert_eq!(body["expiresIn"], "1d");
        assert_eq!(body["inviteCode"], invite.code.as_str());
        assert_eq!(body["revokeHash"], revoke_hash(&revoke_key));
        assert_eq!(body["keyHash"], invite_key::proof_hash(&invite.secrets.proof));
        assert!(body.get("maxUses").is_none() && body.get("passwordHash").is_none() && body.get("code").is_none());
        let ticket = body["ticket"].as_str().unwrap();
        assert!(!ticket.contains(&raw) && !body["card"].as_str().unwrap().contains("Pixel"));

        let made = created("https://commy.chat", &invite, reply_for(&invite), sealed_at).unwrap();
        assert_eq!(made.code, invite.code);
        assert_eq!(made.invite.url, format!("https://commy.chat/i/{}#{}", invite.code, invite.typed_key.as_deref().unwrap()));
        let link = parse(&made.invite.url).unwrap();
        let secrets = link.secrets().expect("a typed key");
        assert_eq!(secrets.proof, invite.secrets.proof);

        let preview = OpenResponse { card: body["card"].as_str().unwrap().into(), expires_at: None, has_background: false, needs_password: false, uses_left: None, picture: None };
        let card = open_preview(&secrets, &preview, now).unwrap();
        assert_eq!(card.name, "Pixel Pioneers");
        assert_eq!(card.server, Some(server), "the join card can tell a member they are already in");
        let shown_early = previewed(&link, &card, &preview, "https://commy.chat", None, now).unwrap();
        assert_eq!(shown_early.server_id, server.to_string());
        assert!(shown_early.ticket.is_empty(), "a preview holds no ticket, so opening a link spends no use");
        assert!(open_preview(&secrets, &preview, now + chrono::Duration::days(2)).is_err());

        let claimed = ClaimResponse { ticket: ticket.into(), expires_at: None };
        let opened = open_claim(&secrets, &claimed, now).unwrap();
        assert_eq!(opened.ticket.server_id, server);
        assert_eq!(opened.community, Some((id, secret)));
        let shown = resolved(&link, &opened, "https://commy.chat", None);
        assert!(shown.trusted);
        assert_eq!(shown.server_name, "Pixel Pioneers");

        let event = track_event(server, UserId::new(), "https://commy.chat".into(), &made, revoke_key, 1);
        let commy_core::ServerEvent::InviteTrack { invite: tracked, .. } = event else { panic!("not a tracked invite") };
        assert_eq!(typed_tracked_link(&tracked).url(), made.invite.url, "a manager can copy the same link again");
    }

    #[test]
    fn limits_and_passwords_go_to_the_server_only_as_hashes() {
        let raw = crate::ServerTicket::new(commy_core::ServerId::new(), "Pixel Pioneers", [3; 32], Vec::new()).encode();
        let revoke_key = new_revoke_key();
        let invite = new_invite(None, &revoke_key, Some("blue-otter"));
        let typed_key = invite.typed_key.clone().unwrap();
        let picture = [0xffu8, 0xd8, 0xff, 1, 2, 3];
        let request = CreateRequest { max_uses: Some(1), password: Some("blue-otter"), background: Some(&picture), ..request(&raw, &revoke_key, None) };
        let (body, _) = create_body(&invite, &request, Utc::now());
        assert_eq!(body["maxUses"], 1);
        assert!(body.get("nameOnly").is_none() && body.get("passwordLocked").is_none());
        let password_hash = body["passwordHash"].as_str().unwrap();
        assert_eq!(password_hash, invite_key::proof_hash(&invite.secrets.password_proof("blue-otter")));
        assert!(!body.to_string().contains("blue-otter"));
        let background = body["background"].as_str().unwrap();
        assert_eq!(open_background_with(background, &invite.secrets.seal).as_deref(), Some(&picture[..]));

        let link = parse(&format!("https://commy.chat/i/{}#{}", invite.code, typed_key.to_uppercase())).unwrap();
        let secrets = link.secrets().unwrap();
        let claim = link.claim_endpoint(&secrets, "claim-id", Some("blue-otter"));
        assert!(claim.starts_with(&format!("https://commy.chat/api/auth/commy/invites/claim?code={}&proof=", invite.code)));
        assert!(claim.contains("&claim=claim-id&password="));
        assert!(!claim.contains(&typed_key) && !claim.contains("blue-otter"), "neither the key nor the password leave the device");
        assert!(link.open_endpoint(&secrets).contains(&format!("proof={}", secrets.proof)));
    }

    #[test]
    fn custom_links_are_just_the_name_and_still_bring_people_in_with_the_community_key() {
        let server = commy_core::ServerId::new();
        let raw = crate::ServerTicket::new(server, "Pixel Pioneers", [3; 32], Vec::new()).encode();
        let (id, secret) = (KeyId::random(), ChannelSecret::random());
        let revoke_key = new_revoke_key();
        let invite = new_invite(Some("pixel-pioneers"), &revoke_key, None);
        assert!(invite.name_only());
        let request = CreateRequest { community: Some((id, &secret)), max_uses: Some(5), ..request(&raw, &revoke_key, Some("pixel-pioneers")) };
        let now = Utc::now();
        let (body, sealed_at) = create_body(&invite, &request, now);
        assert_eq!(body["code"], "pixel-pioneers");
        assert_eq!(body["nameOnly"], true);
        assert!(body.get("passwordLocked").is_none() && body.get("passwordHash").is_none() && body.get("inviteCode").is_none());
        let made = created("https://commy.chat", &invite, reply_for(&invite), sealed_at).unwrap();
        assert_eq!(made.invite.url, "https://commy.chat/i/pixel-pioneers");

        let link = parse("https://commy.chat/i/Pixel-Pioneers").unwrap();
        assert!(link.key.is_none());
        let secrets = link.name_secrets(None);
        assert_eq!(secrets.proof, invite.secrets.proof);
        let claimed = ClaimResponse { ticket: body["ticket"].as_str().unwrap().into(), expires_at: None };
        let opened = open_claim(&secrets, &claimed, now).unwrap();
        assert_eq!(opened.ticket.server_id, server);
        assert_eq!(opened.community.map(|(key, _)| key), Some(id));

        let tracked = TrackedInvite { origin: "https://commy.chat".into(), code: "pixel-pioneers".into(), creator: UserId::new(), created_at: 1, expires_at: None, revoke_key };
        assert_eq!(name_only_link(&tracked).url(), made.invite.url);
    }

    #[test]
    fn the_server_picture_rides_sealed_so_the_join_card_can_show_it() {
        let raw = crate::ServerTicket::new(commy_core::ServerId::new(), "Pixel Pioneers", [3; 32], Vec::new()).encode();
        let revoke_key = new_revoke_key();
        let invite = new_invite(None, &revoke_key, None);
        let picture = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
        let with_picture = CreateRequest { picture: Some(&picture), ..request(&raw, &revoke_key, None) };
        let (body, _) = create_body(&invite, &with_picture, Utc::now());
        let sealed = body["picture"].as_str().unwrap();
        assert!(sealed.starts_with("sealed1."));
        assert!(open_background_with(sealed, &invite.secrets.seal).is_none(), "a picture cannot stand in for a background");

        let reply = |picture: Option<&str>| OpenResponse {
            card: body["card"].as_str().unwrap().into(),
            expires_at: None,
            has_background: false,
            needs_password: false,
            uses_left: None,
            picture: picture.map(str::to_string),
        };
        assert_eq!(open_picture(&invite.secrets, &reply(Some(sealed))).as_deref(), Some(&picture[..]));
        assert_eq!(open_picture(&invite.secrets, &reply(None)), None, "older account servers send no picture");
        let stranger = new_invite(None, &new_revoke_key(), None);
        assert_eq!(open_picture(&stranger.secrets, &reply(Some(sealed))), None);

        let huge = vec![0u8; MAX_INVITE_PICTURE_BYTES + 1];
        let (body, _) = create_body(&invite, &CreateRequest { picture: Some(&huge), ..request(&raw, &revoke_key, None) }, Utc::now());
        assert!(body.get("picture").is_none(), "an oversized picture is left out and the card shows initials");
    }

    #[test]
    fn a_password_locks_a_custom_link_instead_of_a_key() {
        let raw = crate::ServerTicket::new(commy_core::ServerId::new(), "Pixel Pioneers", [3; 32], Vec::new()).encode();
        let (id, secret) = (KeyId::random(), ChannelSecret::random());
        let revoke_key = new_revoke_key();
        let invite = new_invite(Some("pixel-pioneers"), &revoke_key, Some("blue-otter"));
        let request = CreateRequest { community: Some((id, &secret)), password: Some("blue-otter"), ..request(&raw, &revoke_key, Some("pixel-pioneers")) };
        let (body, _) = create_body(&invite, &request, Utc::now());
        assert_eq!(body["nameOnly"], true);
        assert_eq!(body["passwordLocked"], true);
        assert!(body.get("passwordHash").is_none());
        assert!(!body.to_string().contains("blue-otter"));

        let link = parse("https://commy.chat/i/pixel-pioneers").unwrap();
        assert_ne!(link.name_secrets(None).proof, invite.secrets.proof, "the name alone opens nothing");
        assert_ne!(link.name_secrets(Some("blue-otteR")).proof, invite.secrets.proof);
        let secrets = link.name_secrets(Some("blue-otter"));
        assert_eq!(secrets.proof, invite.secrets.proof);
        let claimed = ClaimResponse { ticket: body["ticket"].as_str().unwrap().into(), expires_at: None };
        assert_eq!(open_claim(&secrets, &claimed, Utc::now()).unwrap().community, Some((id, secret)));
        assert!(!link.claim_endpoint(&secrets, "claim-id", None).contains("password"));
    }

    #[test]
    fn an_account_server_without_short_keys_is_refused() {
        let invite = new_invite(None, &new_revoke_key(), None);
        let old = CreateResponse { keyed: false, ..reply_for(&invite) };
        assert_eq!(created("https://commy.chat", &invite, old, None).err().as_deref(), Some(OLD_ACCOUNT_SERVER));
        let other_code = CreateResponse { url: "https://commy.chat/i/ZZ23CD45".into(), expires_at: None, keyed: true };
        assert!(created("https://commy.chat", &invite, other_code, None).is_err());
        let elsewhere = CreateResponse { url: format!("https://evil.example/i/{}", invite.code), expires_at: None, keyed: true };
        assert!(created("https://commy.chat", &invite, elsewhere, None).is_err());
    }

    #[test]
    fn links_made_before_short_keys_still_open() {
        let server = commy_core::ServerId::new();
        let raw = crate::ServerTicket::new(server, "Gabagool", [3; 32], Vec::new()).encode();
        let revoke_key = new_revoke_key();
        for custom in [false, true] {
            let (key, key_text) = link_key(&revoke_key, custom);
            let sealed = seal_ticket(&key, &raw, "Gabagool", SealedExpiry::Never);
            let code = if custom { "partyzzz" } else { "AB23CD45" };
            let link = parse(&format!("https://commy.chat/i/{code}#{key_text}")).unwrap();
            assert!(link.typed_key().is_none() && link.secrets().is_none());
            let resolve = ResolveResponse { ticket: sealed, ..Default::default() };
            assert_eq!(open_reply(&link, &resolve, Utc::now()).unwrap().ticket.server_id, server);
            let tracked = TrackedInvite { origin: "https://commy.chat".into(), code: code.into(), creator: UserId::new(), created_at: 1, expires_at: None, revoke_key: revoke_key.clone() };
            assert_eq!(tracked_link(&tracked).url(), format!("https://commy.chat/i/{code}#{key_text}"));
        }
    }

    #[test]
    fn use_limits_and_passwords_are_checked_before_they_are_sent() {
        assert_eq!(uses_choice(None), Ok(None));
        assert_eq!(uses_choice(Some(1)), Ok(Some(1)));
        assert!(uses_choice(Some(7)).is_err());
        assert_eq!(password_choice(Some("  ")), Ok(None));
        assert_eq!(password_choice(Some(" blue-otter ")), Ok(Some("blue-otter".into())));
        assert!(password_choice(Some(&"x".repeat(65))).is_err());
        assert_ne!(new_claim_id(), new_claim_id());
    }

    #[test]
    fn only_inviters_make_links_and_only_managers_name_them_or_make_them_forever() {
        let owner = UserId::new();
        let mut state = ServerState::new(commy_core::Server::new("Hangout", owner));
        let profile = commy_core::UserProfile::new("member");
        let member = profile.id;
        state.apply(commy_core::ServerEvent::MemberJoin { server: state.server.id, profile }).unwrap();
        assert!(check_create(&state, owner, Expiry::Week, true).is_ok());
        assert!(check_create(&state, owner, Expiry::Never, false).is_err());
        assert!(check_create(&state, member, Expiry::Week, true).is_err());
        assert_eq!(expiry_choice(None), Ok(Expiry::Week));
        assert!(expiry_choice(Some("90d")).is_err());
        assert_eq!(name_choice(Some("  ")), Ok(None));
        assert!(name_choice(Some("admin")).is_err());
    }

    fn test_key() -> String {
        data_encoding::BASE64URL_NOPAD.encode(&(0u8..32).collect::<Vec<_>>())
    }

    fn link(origin: &str, code: &str) -> Option<InviteLink> {
        Some(InviteLink { origin: origin.into(), code: code.into(), key: None })
    }

    fn keyed(origin: &str, code: &str) -> Option<InviteLink> {
        Some(InviteLink { origin: origin.into(), code: code.into(), key: Some(test_key()) })
    }

    #[test]
    fn parses_links_with_short_typed_keys() {
        let l = parse("https://commy.chat/i/ab23cd45#K7M2X-9Q4T8").unwrap();
        assert_eq!(l, InviteLink { origin: "https://commy.chat".into(), code: "AB23CD45".into(), key: Some("k7m2x9q4t8".into()) });
        assert_eq!(l.url(), "https://commy.chat/i/AB23CD45#k7m2x9q4t8");
        assert_eq!(parse("commy://i/commy.chat/pixel-pioneers#k7m2x9q4t8").unwrap().typed_key(), Some("k7m2x9q4t8"));
        for bad in ["https://commy.chat/i/AB23CD45#k7m2x9q4t", "https://commy.chat/i/AB23CD45#k7m2x9q4t8z", "https://commy.chat/i/AB23CD45#k7m2x9q4tu"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn parses_links_with_keys() {
        let key = test_key();
        assert_eq!(parse(&format!("https://commy.chat/i/AB23CD45#{key}")), keyed("https://commy.chat", "AB23CD45"));
        assert_eq!(parse(&format!("commy://i/commy.chat/AB23CD45#{key}")), keyed("https://commy.chat", "AB23CD45"));
        let l = parse(&format!("commy://i/localhost%3A8443/AB23CD45#{key}")).unwrap();
        assert_eq!(l.url(), format!("https://localhost:8443/i/AB23CD45#{key}"));
        assert_eq!(parse(&l.url()), Some(l));
        let too_long = format!("https://commy.chat/i/AB23CD45#{key}A");
        let bad_char = format!("https://commy.chat/i/AB23CD45#{}+", &key[..key.len() - 1]);
        for bad in ["https://commy.chat/i/AB23CD45#", "https://commy.chat/i/AB23CD45#short", &too_long, &bad_char] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn sealed_tickets_need_their_key() {
        let text = test_key();
        let key = SealKey::from_text(&text).unwrap();
        let sealed = seal_ticket(&key, "commyticket", "Pixel Pioneers", SealedExpiry::Never);
        assert!(!sealed.contains("commyticket") && !sealed.contains("Pixel"));
        assert_eq!(open_ticket(&sealed, Some(&text)).unwrap(), ("commyticket".into(), Some(SealedExpiry::Never)));
        assert!(open_ticket(&sealed, None).is_err());
        assert!(open_ticket(&sealed, Some(&SealKey::generate().to_text())).is_err());
        assert!(open_ticket("commyticket", Some(&text)).is_err());
        assert_eq!(open_ticket(" commyticket ", None).unwrap(), ("commyticket".into(), None));
    }

    #[test]
    fn the_sealed_expiry_wins() {
        let text = test_key();
        let key = SealKey::from_text(&text).unwrap();
        let at = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let sealed = seal_ticket(&key, "commyticket", "Pixel Pioneers", SealedExpiry::At(at));
        let (_, expiry) = open_ticket(&sealed, Some(&text)).unwrap();
        assert_eq!(expiry, Some(SealedExpiry::At(at)));

        let before = at - chrono::Duration::days(1);
        let later = at + chrono::Duration::days(300);
        assert_eq!(effective_expiry(Some(later), expiry, before), Ok(Some(at)));
        assert_eq!(effective_expiry(None, expiry, before), Ok(Some(at)));
        assert!(effective_expiry(Some(later), expiry, at).is_err());
        assert!(effective_expiry(None, expiry, later).is_err());
        assert_eq!(effective_expiry(Some(before), expiry, before - chrono::Duration::hours(1)), Ok(Some(before)));
        assert_eq!(effective_expiry(None, Some(SealedExpiry::Never), later), Ok(None));
        assert_eq!(effective_expiry(Some(at), None, before), Ok(Some(at)));
    }

    #[test]
    fn a_sealed_invite_can_carry_the_community_key() {
        let text = test_key();
        let key = SealKey::from_text(&text).unwrap();
        let (id, secret) = (KeyId::random(), ChannelSecret::random());
        let sealed = seal_ticket_with(&key, "commyticket", "Pixel Pioneers", SealedExpiry::Never, Some((id, &secret)), None);
        assert!(!sealed.contains(&data_encoding::BASE64URL_NOPAD.encode(secret.bytes())));
        assert_eq!(open_ticket(&sealed, Some(&text)).unwrap(), ("commyticket".into(), Some(SealedExpiry::Never)));
        assert_eq!(community_key_in(&sealed, &text), Some((id, secret)));
        assert_eq!(community_key_in(&sealed, &SealKey::generate().to_text()), None);
        let plain = seal_ticket(&key, "commyticket", "Pixel Pioneers", SealedExpiry::Never);
        assert_eq!(community_key_in(&plain, &text), None);
    }

    #[test]
    fn a_sealed_invite_carries_the_communitys_sync_host() {
        let text = test_key();
        let key = SealKey::from_text(&text).unwrap();
        let sealed = seal_ticket_with(&key, "commyticket", "Pixel Pioneers", SealedExpiry::Never, None, Some("https://sync.example.org"));
        assert!(!sealed.contains("sync.example.org"), "the host is sealed like the rest of the invite");
        assert_eq!(sync_host_in(&sealed, &text).as_deref(), Some("https://sync.example.org"));
        assert_eq!(sync_host_in(&sealed, &SealKey::generate().to_text()), None);
        assert_eq!(open_ticket(&sealed, Some(&text)).unwrap().0, "commyticket");
        let unclean = seal_ticket_with(&key, "commyticket", "Pixel Pioneers", SealedExpiry::Never, None, Some("http://sync.example.org"));
        assert_eq!(sync_host_in(&unclean, &text), None);
        let forged = key.seal(Purpose::Invite, br#"{"t":"commyticket","n":"P","s":"https://10.0.0.1"}"#);
        assert_eq!(sync_host_in(&forged, &text), None, "a host that is not a public address is ignored");
        let plain = seal_ticket(&key, "commyticket", "Pixel Pioneers", SealedExpiry::Never);
        assert_eq!(sync_host_in(&plain, &text), None, "invites without a host keep the account server's sync");
    }

    #[test]
    fn invites_sealed_before_expiries_still_open() {
        let text = test_key();
        let key = SealKey::from_text(&text).unwrap();
        let old = key.seal(Purpose::Invite, br#"{"t":"commyticket","n":"Pixel Pioneers"}"#);
        assert_eq!(open_ticket(&old, Some(&text)).unwrap(), ("commyticket".into(), None));
    }

    #[test]
    fn expiry_choices_round_trip() {
        for value in ["15m", "1h", "4h", "12h", "1d", "7d", "30d", "never"] {
            assert_eq!(Expiry::parse(value).unwrap().as_str(), value);
        }
        assert_eq!(Expiry::parse("90d"), None);
        assert_eq!(Expiry::Never.length(), None);
        assert_eq!(Expiry::Month.length(), Some(chrono::Duration::days(30)));
        assert_eq!(Expiry::QuarterHour.length(), Some(chrono::Duration::minutes(15)));
        assert_eq!(Expiry::FourHours.length(), Some(chrono::Duration::hours(4)));
    }

    #[test]
    fn parses_https_links() {
        assert_eq!(parse("https://commy.chat/i/AB23CD45"), link("https://commy.chat", "AB23CD45"));
        assert_eq!(parse("  https://Chat.Example.org/i/ab23cd45/ "), link("https://chat.example.org", "AB23CD45"));
        assert_eq!(parse("https://example.org:8443/i/AB23CD45"), link("https://example.org:8443", "AB23CD45"));
        assert_eq!(parse("http://localhost:3000/i/AB23CD45"), link("http://localhost:3000", "AB23CD45"));
    }

    #[test]
    fn parses_deep_links() {
        assert_eq!(parse("commy://i/commy.chat/AB23CD45"), link("https://commy.chat", "AB23CD45"));
        assert_eq!(parse("commy://i/localhost%3A8443/AB23CD45"), link("https://localhost:8443", "AB23CD45"));
        assert_eq!(parse("commy://i/Example.ORG/ab23cd45/"), link("https://example.org", "AB23CD45"));
    }

    #[test]
    fn the_beta_app_opens_its_own_deep_links() {
        assert_eq!(parse("commy-beta://i/staging.commy.chat/AB23CD45"), link("https://staging.commy.chat", "AB23CD45"));
        assert_eq!(parse("commy-beta://i/localhost%3A8443/AB23CD45/"), link("https://localhost:8443", "AB23CD45"));
        let key = test_key();
        assert_eq!(parse(&format!("commy-beta://i/staging.commy.chat/AB23CD45#{key}")), keyed("https://staging.commy.chat", "AB23CD45"));
        for bad in ["commy-beta://x/staging.commy.chat/AB23CD45", "commy-beta://i/evil.com%2Fpath/AB23CD45", "commy-alpha://i/commy.chat/AB23CD45"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for bad in [
            "",
            "commyabcdefghijklmnopqrstuvwxyz234567abcdefgh",
            "http://example.org/i/AB23CD45",
            "ftp://example.org/i/AB23CD45",
            "https://example.org/invite/AB23CD45",
            "https://example.org/i/AB23CD45/extra",
            "https://example.org/i/AB23CD45?next=evil",
            "https://user:pw@example.org/i/AB23CD45",
            "https://example.org/i/AB",
            "https://example.org/i/AB_23",
            "commy://x/example.org/AB23CD45",
            "commy://i/evil.com%2Fpath/AB23CD45",
            "commy://i/a%40evil.com/AB23CD45",
            "commy://i/example.org/AB23CD45/more",
            "commy://i//AB23CD45",
            "commy://i/%ZZ/AB23CD45",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse(&format!("https://example.org/i/{}", "A".repeat(MAX_LINK_LEN))), None);
        assert_eq!(parse("https://example.org/i/AB23CD4O").unwrap().code, "ab23cd4o");
    }

    #[test]
    fn custom_names_parse_with_a_short_key() {
        let (_, short) = SealKey::generate_short();
        let l = parse(&format!("https://commy.chat/i/Pixel-Pioneers#{short}")).unwrap();
        assert_eq!(l, InviteLink { origin: "https://commy.chat".into(), code: "pixel-pioneers".into(), key: Some(short.clone()) });
        assert_eq!(parse(&l.url()), Some(l));
        assert_eq!(parse(&format!("commy://i/commy.chat/team42#{short}")).unwrap().code, "team42");
        for bad in ["https://commy.chat/i/-pixel", "https://commy.chat/i/pixel--pioneers", "https://commy.chat/i/pi", "https://commy.chat/i/pixel_pioneers"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn custom_names_are_checked_before_they_are_claimed() {
        assert_eq!(custom_name("  Pixel-Pioneers "), Ok("pixel-pioneers".into()));
        assert_eq!(custom_name("abc"), Ok("abc".into()));
        assert_eq!(custom_name(&"a".repeat(MAX_NAME_LEN)), Ok("a".repeat(MAX_NAME_LEN)));
        for bad in ["ab", "", "has space", "-lead", "trail-", "two--dashes", "emoji\u{1f600}", "admin", "Commy"] {
            assert!(custom_name(bad).is_err(), "{bad}");
        }
        assert!(custom_name(&"a".repeat(MAX_NAME_LEN + 1)).is_err());
        assert_eq!(custom_name("pixel-pi"), Ok("pixel-pi".into()));
        assert_eq!(custom_name("Gabagool"), Ok("gabagool".into()));
        assert_eq!(custom_name("partyzzz"), Ok("partyzzz".into()));
    }

    #[test]
    fn link_round_trips_through_its_url() {
        let l = parse("commy://i/localhost%3A8443/AB23CD45").unwrap();
        assert_eq!(l.url(), "https://localhost:8443/i/AB23CD45");
        assert_eq!(l.host(), "localhost:8443");
        assert_eq!(parse(&l.url()), Some(l));
    }

    #[test]
    fn origins_are_normalized() {
        assert_eq!(normalize_origin("https://Commy.Chat/"), Some("https://commy.chat".into()));
        assert_eq!(normalize_origin("https://commy.chat/some/path"), Some("https://commy.chat".into()));
        assert_eq!(normalize_origin("http://commy.chat"), None);
        assert_eq!(normalize_origin("http://127.0.0.1:3001"), Some("http://127.0.0.1:3001".into()));
        assert_eq!(normalize_origin("not a url"), None);
    }
}
