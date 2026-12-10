use std::net::SocketAddr;
use std::path::PathBuf;

use crate::limits::Limits;
use commy_sync::report_seal::ReportKey;

pub const DEFAULT_PORT: u16 = 3002;
pub const DEFAULT_RETENTION_DAYS: u32 = 90;

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub database_url: Option<String>,
    pub database_owner_url: Option<String>,
    pub db_pool: u32,
    pub retention_days: u32,
    pub trust_proxy: bool,
    pub limits: Limits,
    pub fcm_service_account: Option<String>,
    pub apns: Option<ApnsSettings>,
    pub version: Option<String>,
    pub relay: Option<String>,
    pub public_relay_fallback: bool,
    pub admin: Option<AdminSettings>,
    pub operator: Option<String>,
    pub abuse_contact: Option<Contact>,
    pub report_key: Option<ReportKey>,
    pub smtp: Option<SmtpSettings>,
    pub server_key: Option<KeySeed>,
    pub gateway: Option<GatewaySettings>,
    pub push_via: Option<PushVia>,
    pub passes: Option<PassSettings>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassSettings {
    pub issuer: String,
    pub keys_url: String,
    pub required: bool,
}

pub const REPORT_KEY_PROBLEM: &str = "SYNC_REPORT_KEY must be the commy-report-key1. line printed by `commy-sync report-key`";

fn report_key(env: &impl Fn(&str) -> Option<String>) -> Result<Option<ReportKey>, String> {
    match env("SYNC_REPORT_KEY").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(text) => ReportKey::from_text(&text).map(Some).ok_or_else(|| REPORT_KEY_PROBLEM.to_string()),
    }
}

fn pass_settings(env: &impl Fn(&str) -> Option<String>) -> Result<Option<PassSettings>, String> {
    let set = |name: &str| env(name).map(|v| v.trim().trim_end_matches('/').to_string()).filter(|v| !v.is_empty());
    let required = match set("SYNC_PASSES_REQUIRED").map(|v| v.to_ascii_lowercase()).as_deref() {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => return Err("SYNC_PASSES_REQUIRED must be true or false".into()),
    };
    let Some(issuer) = set("SYNC_PASS_ISSUER").filter(|v| !v.eq_ignore_ascii_case("none")) else {
        return if required { Err("SYNC_PASSES_REQUIRED needs SYNC_PASS_ISSUER".into()) } else { Ok(None) };
    };
    let host = issuer
        .strip_prefix("https://")
        .or_else(|| issuer.strip_prefix("http://"))
        .ok_or("SYNC_PASS_ISSUER must be the https:// address of the account server")?;
    if host.is_empty() || host.contains(['/', '?', '#', '@', ' ']) {
        return Err("SYNC_PASS_ISSUER must be https:// followed by a domain, like https://accounts.example.org".into());
    }
    let keys_url = set("SYNC_PASS_KEYS_URL").unwrap_or_else(|| format!("{issuer}{}", commy_sync::pass::PASS_KEYS_PATH));
    if !keys_url.starts_with("https://") && !keys_url.starts_with("http://") {
        return Err("SYNC_PASS_KEYS_URL must be an http:// or https:// address".into());
    }
    Ok(Some(PassSettings { issuer, keys_url, required }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushVia {
    pub gateway: String,
    pub origin: String,
}

fn push_via(env: &impl Fn(&str) -> Option<String>) -> Result<Option<PushVia>, String> {
    let set = |name: &str| env(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let Some(gateway) = set("SYNC_PUSH_VIA").filter(|v| v != "off") else {
        return Ok(None);
    };
    if !gateway.starts_with("https://") {
        return Err("SYNC_PUSH_VIA must be an https:// address, such as https://commy.chat".into());
    }
    let domain = set("SYNC_DOMAIN").ok_or("SYNC_PUSH_VIA needs SYNC_DOMAIN, the domain this server answers on")?;
    let origin = crate::server_proof::clean_origin(&format!("https://{domain}")).ok_or("SYNC_DOMAIN must be a public domain name")?;
    Ok(Some(PushVia { gateway: gateway.trim_end_matches('/').to_string(), origin }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewaySettings {
    pub daily_budget: u64,
    pub alert_percent: u64,
    pub alert_webhook: Option<String>,
    pub blocklist: Option<String>,
}

pub const DEFAULT_GATEWAY_BUDGET: u64 = 100_000;
pub const DEFAULT_GATEWAY_ALERT_PERCENT: u64 = 75;

fn gateway_settings(env: &impl Fn(&str) -> Option<String>) -> Result<Option<GatewaySettings>, String> {
    let set = |name: &str| env(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    match set("SYNC_PUSH_GATEWAY").as_deref() {
        None | Some("off") => return Ok(None),
        Some("on") => {}
        Some(_) => return Err("SYNC_PUSH_GATEWAY must be on or off".into()),
    }
    let daily_budget = match set("SYNC_GATEWAY_DAILY_BUDGET") {
        Some(text) => text.parse::<u64>().ok().filter(|b| *b > 0).ok_or("SYNC_GATEWAY_DAILY_BUDGET must be a whole number of pings above 0")?,
        None => DEFAULT_GATEWAY_BUDGET,
    };
    let alert_percent = match set("SYNC_GATEWAY_ALERT_PERCENT") {
        Some(text) => text.parse::<u64>().ok().filter(|p| (1..=100).contains(p)).ok_or("SYNC_GATEWAY_ALERT_PERCENT must be between 1 and 100")?,
        None => DEFAULT_GATEWAY_ALERT_PERCENT,
    };
    let alert_webhook = set("ALERT_WEBHOOK_URL").filter(|url| url.starts_with("https://"));
    let blocklist = crate::gateway_blocklist::source(set("SYNC_GATEWAY_BLOCKLIST"))?;
    Ok(Some(GatewaySettings { daily_budget, alert_percent, alert_webhook, blocklist }))
}

#[derive(Clone, PartialEq, Eq)]
pub struct AdminSettings {
    pub password: String,
    pub listen: SocketAddr,
    pub domain: Option<String>,
    pub caddy_data: PathBuf,
    pub custom_tls: PathBuf,
    pub caddyfile: PathBuf,
    pub caddy_admin: String,
    pub caddy_tls: String,
    pub relay_probe: String,
    pub releases: String,
}

impl std::fmt::Debug for AdminSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminSettings").field("listen", &self.listen).field("domain", &self.domain).finish_non_exhaustive()
    }
}

pub const ADMIN_PORT: u16 = 3003;
pub const MIN_ADMIN_PASSWORD_CHARS: usize = 16;

fn admin_settings(env: &impl Fn(&str) -> Option<String>) -> Result<Option<AdminSettings>, String> {
    let set = |name: &str| env(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let Some(password) = set("SYNC_ADMIN_PASSWORD") else {
        return Ok(None);
    };
    if password.chars().count() < MIN_ADMIN_PASSWORD_CHARS {
        return Err(format!("SYNC_ADMIN_PASSWORD must be at least {MIN_ADMIN_PASSWORD_CHARS} characters"));
    }
    let port = match set("SYNC_ADMIN_PORT") {
        Some(text) => text.parse::<u16>().map_err(|_| "SYNC_ADMIN_PORT must be a TCP port".to_string())?,
        None => ADMIN_PORT,
    };
    Ok(Some(AdminSettings {
        password,
        listen: SocketAddr::from(([0, 0, 0, 0], port)),
        domain: set("SYNC_DOMAIN").map(|d| d.to_ascii_lowercase()),
        caddy_data: PathBuf::from(set("SYNC_CADDY_DATA").unwrap_or_else(|| "/caddy-data".into())),
        custom_tls: PathBuf::from(set("SYNC_CUSTOM_TLS").unwrap_or_else(|| "/custom-tls".into())),
        caddyfile: PathBuf::from(set("SYNC_CADDYFILE").unwrap_or_else(|| "/etc/commy/Caddyfile".into())),
        caddy_admin: set("SYNC_CADDY_ADMIN").unwrap_or_else(|| "http://caddy:2019".into()),
        caddy_tls: set("SYNC_CADDY_TLS").unwrap_or_else(|| "caddy:443".into()),
        relay_probe: set("SYNC_RELAY_PROBE").unwrap_or_else(|| "http://relay:3340/generate_204".into()),
        releases: set("SYNC_RELEASES_URL").unwrap_or_else(|| "https://releases.commy.chat/stable/latest.json".into()),
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Contact {
    Email(String),
    Page(String),
}

impl Contact {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let text = raw.trim();
        let plain = !text.is_empty() && text.len() <= 254 && !text.chars().any(|c| c.is_whitespace() || c.is_control() || "<>\"".contains(c));
        if plain && text.starts_with("https://") && text.len() > "https://".len() {
            return Ok(Contact::Page(text.to_string()));
        }
        let email = text.strip_prefix("mailto:").unwrap_or(text);
        match email.split_once('@') {
            Some((name, domain)) if plain && !name.is_empty() && domain.contains('.') && !domain.contains('@') => Ok(Contact::Email(email.to_string())),
            _ => Err("SYNC_ABUSE_CONTACT must be an email address or an https:// page".into()),
        }
    }

    pub fn shown(&self) -> &str {
        match self {
            Contact::Email(address) | Contact::Page(address) => address,
        }
    }

    pub fn email(&self) -> Option<&str> {
        match self {
            Contact::Email(address) => Some(address),
            Contact::Page(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmtpSettings {
    Url { url: String, from: String },
    Host { host: String, port: u16, user: Option<String>, password: Option<String>, from: String },
}

impl SmtpSettings {
    pub fn from(&self) -> &str {
        match self {
            SmtpSettings::Url { from, .. } | SmtpSettings::Host { from, .. } => from,
        }
    }
}

const DEFAULT_SMTP_PORT: u16 = 587;

fn smtp_settings(env: &impl Fn(&str) -> Option<String>) -> Result<Option<SmtpSettings>, String> {
    let set = |name: &str| env(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let user = set("SMTP_USER");
    let from = || set("EMAIL_FROM").or_else(|| user.clone()).ok_or("EMAIL_FROM or SMTP_USER must be set to send reports by email".to_string());
    if let Some(url) = set("SMTP_URL") {
        return Ok(Some(SmtpSettings::Url { url, from: from()? }));
    }
    let Some(host) = set("SMTP_HOST") else {
        return Ok(None);
    };
    let port = match set("SMTP_PORT") {
        Some(text) => text.parse::<u16>().map_err(|_| "SMTP_PORT must be a TCP port".to_string())?,
        None => DEFAULT_SMTP_PORT,
    };
    Ok(Some(SmtpSettings::Host { host, port, user: user.clone(), password: set("SMTP_PASSWORD"), from: from()? }))
}

#[derive(Clone, PartialEq, Eq)]
pub struct KeySeed(pub [u8; 32]);

impl std::fmt::Debug for KeySeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeySeed(hidden)")
    }
}

fn server_key_seed(env: &impl Fn(&str) -> Option<String>) -> Result<Option<KeySeed>, String> {
    let Some(text) = env("SYNC_SERVER_KEY").map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let bytes = data_encoding::HEXLOWER.decode(text.as_bytes()).map_err(|_| "SYNC_SERVER_KEY must be 64 hex characters".to_string())?;
    let seed: [u8; 32] = bytes.try_into().map_err(|_| "SYNC_SERVER_KEY must be 64 hex characters".to_string())?;
    Ok(Some(KeySeed(seed)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApnsSettings {
    pub key: String,
    pub key_id: String,
    pub team_id: String,
    pub topic: String,
}

fn apns_settings(env: &impl Fn(&str) -> Option<String>) -> Result<Option<ApnsSettings>, String> {
    let set = |name: &str| env(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let Some(key) = set("APNS_KEY") else {
        return Ok(None);
    };
    let key_id = set("APNS_KEY_ID").ok_or("APNS_KEY_ID must be set with APNS_KEY")?;
    let team_id = set("APNS_TEAM_ID").ok_or("APNS_TEAM_ID must be set with APNS_KEY")?;
    let topic = set("APNS_TOPIC").unwrap_or_else(|| crate::apns::DEFAULT_TOPIC.to_string());
    Ok(Some(ApnsSettings { key, key_id, team_id, topic }))
}

fn relay_url(env: &impl Fn(&str) -> Option<String>) -> Result<Option<String>, String> {
    let Some(url) = env("SYNC_RELAY_URL").map(|v| v.trim().trim_end_matches('/').to_string()).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let host = url.strip_prefix("https://").ok_or("SYNC_RELAY_URL must start with https://")?;
    if host.is_empty() || host.contains(['/', '?', '#', '@', ' ']) {
        return Err("SYNC_RELAY_URL must be https:// followed by a domain, like https://sync.example.org".into());
    }
    Ok(Some(url))
}

fn relay_fallback(env: &impl Fn(&str) -> Option<String>) -> Result<bool, String> {
    match env("SYNC_RELAY_FALLBACK").map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("pause") => Ok(false),
        Some("public") => Ok(true),
        Some(_) => Err("SYNC_RELAY_FALLBACK must be pause or public".into()),
    }
}

fn release_version(env: &impl Fn(&str) -> Option<String>) -> Option<String> {
    env("COMMY_VERSION").map(|v| v.trim().trim_start_matches('v').to_string()).filter(|v| !v.is_empty() && v.len() <= 40)
}

impl Config {
    pub fn from_env(env: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let port = match env("PORT") {
            Some(text) => text.trim().parse::<u16>().map_err(|_| "PORT must be a TCP port".to_string())?,
            None => DEFAULT_PORT,
        };
        let database_url = env("DATABASE_URL").map(|url| url.trim().to_string()).filter(|url| !url.is_empty());
        if let Some(url) = &database_url {
            if !url.starts_with("postgres") {
                return Err("DATABASE_URL must be a postgres:// connection string".into());
            }
        }
        let database_owner_url = env("DATABASE_OWNER_URL").map(|url| url.trim().to_string()).filter(|url| !url.is_empty());
        if let Some(url) = &database_owner_url {
            if !url.starts_with("postgres") {
                return Err("DATABASE_OWNER_URL must be a postgres:// connection string".into());
            }
            if database_url.is_none() {
                return Err("DATABASE_OWNER_URL needs DATABASE_URL for the service's own login".into());
            }
        }
        let retention_days = match env("SYNC_RETENTION_DAYS") {
            Some(text) => text.trim().parse::<u32>().map_err(|_| "SYNC_RETENTION_DAYS must be a whole number of days, 0 keeps everything".to_string())?,
            None => DEFAULT_RETENTION_DAYS,
        };
        let mut limits = Limits::default();
        if let Some(text) = env("SYNC_DAILY_BYTES_PER_ADDRESS") {
            limits.daily_bytes_per_address =
                text.trim().parse().map_err(|_| "SYNC_DAILY_BYTES_PER_ADDRESS must be a number of bytes".to_string())?;
        }
        if let Some(text) = env("SYNC_DAILY_BYTES_TOTAL") {
            limits.daily_bytes_total = text.trim().parse().map_err(|_| "SYNC_DAILY_BYTES_TOTAL must be a number of bytes".to_string())?;
        }
        if let Some(text) = env("SYNC_CONNECTIONS_PER_ADDRESS") {
            limits.connections_per_address =
                text.trim().parse().map_err(|_| "SYNC_CONNECTIONS_PER_ADDRESS must be a whole number".to_string())?;
        }
        if let Some(text) = env("SYNC_MAX_CONNECTIONS") {
            limits.connections_total = text.trim().parse().map_err(|_| "SYNC_MAX_CONNECTIONS must be a whole number".to_string())?;
        }
        let db_pool = match env("SYNC_DB_POOL").filter(|v| !v.trim().is_empty()) {
            Some(text) => text
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|size| (1..=crate::store::MAX_POOL_SIZE).contains(size))
                .ok_or(format!("SYNC_DB_POOL must be a number of database connections from 1 to {}", crate::store::MAX_POOL_SIZE))?,
            None => crate::store::DEFAULT_POOL_SIZE,
        };
        Ok(Config {
            listen: SocketAddr::from(([0, 0, 0, 0], port)),
            database_url,
            database_owner_url,
            db_pool,
            retention_days,
            trust_proxy: env("SYNC_TRUST_PROXY").is_none_or(|v| v.trim() != "false"),
            limits,
            fcm_service_account: env("FCM_SERVICE_ACCOUNT").filter(|v| !v.trim().is_empty()),
            apns: apns_settings(&env)?,
            version: release_version(&env),
            relay: relay_url(&env)?,
            public_relay_fallback: relay_fallback(&env)?,
            admin: admin_settings(&env)?,
            operator: env("SYNC_OPERATOR_NAME").map(|v| v.trim().chars().take(100).collect::<String>()).filter(|v| !v.is_empty()),
            abuse_contact: env("SYNC_ABUSE_CONTACT").filter(|v| !v.trim().is_empty()).map(|v| Contact::parse(&v)).transpose()?,
            report_key: report_key(&env)?,
            smtp: smtp_settings(&env)?,
            server_key: server_key_seed(&env)?,
            gateway: gateway_settings(&env)?,
            push_via: push_via(&env)?,
            passes: pass_settings(&env)?,
        })
    }

    pub fn summary(&self) -> String {
        format!(
            "port={} store={} retention={} trust_proxy={} wake={} reports={} gateway={}",
            self.listen.port(),
            if self.database_url.is_some() { "postgres" } else { "memory" },
            if self.retention_days == 0 { "forever".to_string() } else { format!("{}d", self.retention_days) },
            self.trust_proxy,
            self.wake_summary(),
            self.reports_summary(),
            self.gateway.as_ref().map_or("off".to_string(), |g| format!("{}/day", g.daily_budget)),
        )
    }

    fn reports_summary(&self) -> &'static str {
        match (&self.abuse_contact, &self.smtp) {
            (Some(Contact::Email(_)), Some(_)) => "emailed",
            (Some(_), _) => "kept",
            (None, _) => "kept-no-contact",
        }
    }

    fn wake_summary(&self) -> &'static str {
        match (self.fcm_service_account.is_some(), self.apns.is_some()) {
            (true, true) => "fcm+apns",
            (true, false) => "fcm",
            (false, true) => "apns",
            (false, false) => "off",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_env(|key| map.get(key).cloned())
    }

    #[test]
    fn new_stream_passes_come_from_one_named_account_server() {
        assert_eq!(config(&[]).unwrap().passes, None);
        let on = config(&[("SYNC_PASS_ISSUER", "https://accounts.example.org/")]).unwrap().passes.unwrap();
        assert_eq!(on.issuer, "https://accounts.example.org");
        assert_eq!(on.keys_url, "https://accounts.example.org/api/auth/commy/passes/keys");
        assert!(!on.required);
        let inside = config(&[("SYNC_PASS_ISSUER", "https://accounts.example.org"), ("SYNC_PASS_KEYS_URL", "http://auth:3001/api/auth/commy/passes/keys"), ("SYNC_PASSES_REQUIRED", "true")])
            .unwrap()
            .passes
            .unwrap();
        assert_eq!(inside.keys_url, "http://auth:3001/api/auth/commy/passes/keys");
        assert!(inside.required);
        assert!(config(&[("SYNC_PASSES_REQUIRED", "true")]).is_err(), "requiring passes needs somewhere to get them");
        assert_eq!(config(&[("SYNC_PASS_ISSUER", "none")]).unwrap().passes, None);
        assert_eq!(config(&[("SYNC_PASS_ISSUER", "http://localhost:3001")]).unwrap().passes.unwrap().issuer, "http://localhost:3001");
        assert!(config(&[("SYNC_PASS_ISSUER", "accounts.example.org")]).is_err());
        assert!(config(&[("SYNC_PASS_ISSUER", "https://accounts.example.org/path")]).is_err());
        assert!(config(&[("SYNC_PASS_ISSUER", "https://accounts.example.org"), ("SYNC_PASS_KEYS_URL", "ftp://x")]).is_err());
        assert!(config(&[("SYNC_PASS_ISSUER", "https://accounts.example.org"), ("SYNC_PASSES_REQUIRED", "maybe")]).is_err());
    }

    #[test]
    fn the_database_pool_size_is_set_within_bounds() {
        assert_eq!(config(&[]).unwrap().db_pool, crate::store::DEFAULT_POOL_SIZE);
        assert_eq!(config(&[("SYNC_DB_POOL", "")]).unwrap().db_pool, crate::store::DEFAULT_POOL_SIZE);
        assert_eq!(config(&[("SYNC_DB_POOL", " 40 ")]).unwrap().db_pool, 40);
        assert!(config(&[("SYNC_DB_POOL", "0")]).is_err());
        assert!(config(&[("SYNC_DB_POOL", "201")]).is_err());
        assert!(config(&[("SYNC_DB_POOL", "lots")]).is_err());
    }

    #[test]
    fn the_connection_ceilings_can_be_set() {
        let set = config(&[("SYNC_CONNECTIONS_PER_ADDRESS", "50"), ("SYNC_MAX_CONNECTIONS", "500")]).unwrap();
        assert_eq!((set.limits.connections_per_address, set.limits.connections_total), (50, 500));
        assert!(config(&[("SYNC_MAX_CONNECTIONS", "many")]).is_err());
    }

    #[test]
    fn defaults_keep_ninety_days_in_memory_behind_a_proxy() {
        let c = config(&[]).unwrap();
        assert_eq!(c.listen.port(), DEFAULT_PORT);
        assert_eq!(c.database_url, None);
        assert_eq!(c.retention_days, 90);
        assert!(c.trust_proxy);
        assert_eq!(c.summary(), "port=3002 store=memory retention=90d trust_proxy=true wake=off reports=kept-no-contact gateway=off");
    }

    #[test]
    fn a_server_key_seed_is_hex_and_kept_out_of_logs() {
        let seed = "ab".repeat(32);
        let c = config(&[("SYNC_SERVER_KEY", &seed)]).unwrap();
        assert_eq!(c.server_key, Some(KeySeed([0xab; 32])));
        assert!(!format!("{c:?}").contains("abab"));
        assert_eq!(config(&[]).unwrap().server_key, None);
        assert!(config(&[("SYNC_SERVER_KEY", "abc")]).is_err());
    }

    #[test]
    fn settings_are_read_and_checked() {
        let c = config(&[
            ("PORT", "4000"),
            ("DATABASE_URL", "postgres://u:p@db/commy_sync"),
            ("SYNC_RETENTION_DAYS", "0"),
            ("SYNC_TRUST_PROXY", "false"),
            ("SYNC_DAILY_BYTES_PER_ADDRESS", "1000"),
        ])
        .unwrap();
        assert_eq!(c.listen.port(), 4000);
        assert_eq!(c.database_url.as_deref(), Some("postgres://u:p@db/commy_sync"));
        assert_eq!(c.retention_days, 0);
        assert!(!c.trust_proxy);
        assert_eq!(c.limits.daily_bytes_per_address, 1000);
        assert!(c.summary().contains("retention=forever"));
        assert!(!c.summary().contains("u:p"));
        assert!(config(&[("PORT", "x")]).is_err());
        assert!(config(&[("DATABASE_URL", "mysql://x")]).is_err());
        assert!(config(&[("SYNC_RETENTION_DAYS", "-1")]).is_err());
        assert_eq!(config(&[("DATABASE_URL", " ")]).unwrap().database_url, None);
    }

    #[test]
    fn schema_changes_can_use_a_separate_owner_login() {
        let app = ("DATABASE_URL", "postgres://app:p@db/commy_sync");
        let owner = ("DATABASE_OWNER_URL", "postgres://owner:q@db/commy_sync");
        let c = config(&[app, owner]).unwrap();
        assert_eq!(c.database_owner_url.as_deref(), Some("postgres://owner:q@db/commy_sync"));
        assert!(!c.summary().contains("owner:q"));
        assert_eq!(config(&[app]).unwrap().database_owner_url, None);
        assert_eq!(config(&[app, ("DATABASE_OWNER_URL", " ")]).unwrap().database_owner_url, None);
        assert!(config(&[app, ("DATABASE_OWNER_URL", "mysql://x")]).is_err());
        assert!(config(&[owner]).err().unwrap().contains("DATABASE_URL"));
    }

    #[test]
    fn apple_push_needs_its_key_id_and_team() {
        assert!(config(&[("APNS_KEY", "k")]).err().unwrap().contains("APNS_KEY_ID"));
        assert!(config(&[("APNS_KEY", "k"), ("APNS_KEY_ID", "ABC")]).err().unwrap().contains("APNS_TEAM_ID"));
        let c = config(&[("APNS_KEY", "k"), ("APNS_KEY_ID", " ABC "), ("APNS_TEAM_ID", "TEAM")]).unwrap();
        assert_eq!(
            c.apns,
            Some(ApnsSettings { key: "k".into(), key_id: "ABC".into(), team_id: "TEAM".into(), topic: "chat.commy.mobile".into() })
        );
        assert!(c.summary().contains("wake=apns "));
        let both = config(&[("FCM_SERVICE_ACCOUNT", "{}"), ("APNS_KEY", "k"), ("APNS_KEY_ID", "A"), ("APNS_TEAM_ID", "T"), ("APNS_TOPIC", "x.y")]).unwrap();
        assert_eq!(both.apns.unwrap().topic, "x.y");
        assert!(config(&[("FCM_SERVICE_ACCOUNT", "{}"), ("APNS_KEY", "k"), ("APNS_KEY_ID", "A"), ("APNS_TEAM_ID", "T")]).unwrap().summary().contains("wake=fcm+apns "));
    }

    #[test]
    fn the_abuse_contact_is_an_email_or_an_https_page() {
        assert_eq!(Contact::parse(" abuse@example.org "), Ok(Contact::Email("abuse@example.org".into())));
        assert_eq!(Contact::parse("mailto:abuse@example.org"), Ok(Contact::Email("abuse@example.org".into())));
        assert_eq!(Contact::parse("https://example.org/abuse"), Ok(Contact::Page("https://example.org/abuse".into())));
        for bad in ["abuse", "@example.org", "abuse@localhost", "http://example.org", "a b@example.org", "<x>@example.org", "https://"] {
            assert!(Contact::parse(bad).is_err(), "{bad}");
        }
        let c = config(&[("SYNC_ABUSE_CONTACT", "abuse@example.org"), ("SYNC_OPERATOR_NAME", " Example Chat ")]).unwrap();
        assert_eq!(c.abuse_contact.as_ref().and_then(Contact::email), Some("abuse@example.org"));
        assert_eq!(c.operator.as_deref(), Some("Example Chat"));
        assert!(c.summary().ends_with("reports=kept gateway=off"));
        assert!(config(&[("SYNC_ABUSE_CONTACT", "nope")]).is_err());
    }

    #[test]
    fn report_email_uses_the_shared_smtp_settings() {
        let c = config(&[("SYNC_ABUSE_CONTACT", "abuse@example.org"), ("SMTP_HOST", "smtp.example.org"), ("SMTP_USER", "bot@example.org"), ("SMTP_PASSWORD", "pw")]).unwrap();
        assert_eq!(
            c.smtp,
            Some(SmtpSettings::Host { host: "smtp.example.org".into(), port: 587, user: Some("bot@example.org".into()), password: Some("pw".into()), from: "bot@example.org".into() })
        );
        assert!(c.summary().ends_with("reports=emailed gateway=off"));
        assert!(!c.summary().contains("pw"));
        let url = config(&[("SMTP_URL", "smtps://u:p@smtp.example.org"), ("EMAIL_FROM", "Commy <no-reply@example.org>")]).unwrap();
        assert_eq!(url.smtp.unwrap().from(), "Commy <no-reply@example.org>");
        assert!(config(&[("SMTP_HOST", "smtp.example.org")]).err().unwrap().contains("EMAIL_FROM"));
        assert!(config(&[("SMTP_HOST", "smtp.example.org"), ("SMTP_USER", "u"), ("SMTP_PORT", "x")]).is_err());
    }

    #[test]
    fn the_greeting_names_the_release_and_the_relay() {
        let c = config(&[("COMMY_VERSION", "v0.2.5"), ("SYNC_RELAY_URL", "https://sync.example.org/")]).unwrap();
        assert_eq!(c.version.as_deref(), Some("0.2.5"));
        assert_eq!(c.relay.as_deref(), Some("https://sync.example.org"));
        let plain = config(&[("SYNC_RELAY_URL", " ")]).unwrap();
        assert_eq!((plain.version, plain.relay), (None, None));
        assert!(config(&[("SYNC_RELAY_URL", "http://sync.example.org")]).is_err());
        assert!(config(&[("SYNC_RELAY_URL", "https://sync.example.org/relay")]).is_err());
    }

    #[test]
    fn voice_pauses_unless_the_operator_allows_the_public_relays() {
        assert!(!config(&[]).unwrap().public_relay_fallback);
        assert!(!config(&[("SYNC_RELAY_FALLBACK", "pause")]).unwrap().public_relay_fallback);
        assert!(config(&[("SYNC_RELAY_FALLBACK", "Public")]).unwrap().public_relay_fallback);
        assert!(config(&[("SYNC_RELAY_FALLBACK", "commy")]).is_err());
    }

    #[test]
    fn the_admin_page_is_off_until_it_has_a_long_password() {
        assert_eq!(config(&[]).unwrap().admin, None);
        assert!(config(&[("SYNC_ADMIN_PASSWORD", "short")]).err().unwrap().contains("at least 16"));
        let c = config(&[("SYNC_ADMIN_PASSWORD", "0123456789abcdef"), ("SYNC_DOMAIN", "Sync.Example.org"), ("SYNC_ADMIN_PORT", "4000")]).unwrap(); // gitleaks:allow
        let admin = c.admin.clone().unwrap();
        assert_eq!(admin.listen.port(), 4000);
        assert_eq!(admin.domain.as_deref(), Some("sync.example.org"));
        assert_eq!(admin.caddy_admin, "http://caddy:2019");
        assert!(!c.summary().contains("0123456789abcdef"));
        assert!(!format!("{c:?}").contains("0123456789abcdef"), "the password never shows in logs");
    }

    #[test]
    fn a_server_without_push_keys_can_send_through_a_gateway() {
        assert_eq!(config(&[]).unwrap().push_via, None);
        assert_eq!(config(&[("SYNC_PUSH_VIA", "off"), ("SYNC_DOMAIN", "sync.example.org")]).unwrap().push_via, None);
        let via = config(&[("SYNC_PUSH_VIA", "https://commy.chat/"), ("SYNC_DOMAIN", "Sync.Example.org")]).unwrap().push_via.unwrap();
        assert_eq!(via, PushVia { gateway: "https://commy.chat".into(), origin: "https://sync.example.org".into() });
        assert!(config(&[("SYNC_PUSH_VIA", "https://commy.chat")]).is_err(), "it needs this server's domain");
        assert!(config(&[("SYNC_PUSH_VIA", "http://commy.chat"), ("SYNC_DOMAIN", "sync.example.org")]).is_err());
        assert!(config(&[("SYNC_PUSH_VIA", "https://commy.chat"), ("SYNC_DOMAIN", "localhost")]).is_err());
    }

    #[test]
    fn the_push_gateway_is_off_unless_turned_on() {
        assert_eq!(config(&[]).unwrap().gateway, None);
        assert_eq!(config(&[("SYNC_PUSH_GATEWAY", "off")]).unwrap().gateway, None);
        let on = config(&[("SYNC_PUSH_GATEWAY", "on"), ("ALERT_WEBHOOK_URL", "https://hooks.example.org/x")]).unwrap();
        assert_eq!(
            on.gateway,
            Some(GatewaySettings {
                daily_budget: DEFAULT_GATEWAY_BUDGET,
                alert_percent: 75,
                alert_webhook: Some("https://hooks.example.org/x".into()),
                blocklist: Some(crate::gateway_blocklist::DEFAULT_SOURCE.into())
            })
        );
        assert!(on.summary().ends_with("gateway=100000/day"));
        let tuned = config(&[("SYNC_PUSH_GATEWAY", "on"), ("SYNC_GATEWAY_DAILY_BUDGET", "500"), ("SYNC_GATEWAY_ALERT_PERCENT", "50")]).unwrap();
        assert_eq!(tuned.gateway.as_ref().map(|g| (g.daily_budget, g.alert_percent)), Some((500, 50)));
        assert!(config(&[("SYNC_PUSH_GATEWAY", "yes")]).is_err());
        assert!(config(&[("SYNC_PUSH_GATEWAY", "on"), ("SYNC_GATEWAY_DAILY_BUDGET", "0")]).is_err());
        assert!(config(&[("SYNC_PUSH_GATEWAY", "on"), ("SYNC_GATEWAY_ALERT_PERCENT", "101")]).is_err());
    }
}
