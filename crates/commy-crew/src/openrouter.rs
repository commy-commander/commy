use anyhow::{bail, Context, Result};
use commy_core::at_rest;
use data_encoding::BASE64URL_NOPAD;
use crate::kit::JsonFile;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const API: &str = "https://openrouter.ai/api/v1";
pub const SIGN_IN_PAGE: &str = "https://openrouter.ai/auth";
pub const KEYS_PAGE: &str = "https://openrouter.ai/keys";
pub const KEY_VARIABLE: &str = "OPENROUTER_API_KEY";
pub const KEY_FILE: &str = "openrouter.key";
pub const KEY_LABEL: &str = "Commy buddy";
pub const SUGGESTED_LIMIT_USD: u32 = 5;
pub const DEFAULT_MODEL: &str = "anthropic/claude-haiku-5.5";
pub const MAX_ANSWER_TOKENS: u32 = 2000;
pub const MAX_REPLY_BYTES: usize = 256 * 1024;
pub const MAX_MODEL_CHARS: usize = 100;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        let plain = !text.is_empty() && text.len() <= 512 && text.bytes().all(|b| b.is_ascii_graphic());
        plain.then(|| Self(text.to_string()))
    }

    pub(crate) fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(hidden)")
    }
}

pub struct KeyFile {
    path: PathBuf,
}

impl KeyFile {
    pub fn in_folder(folder: &Path) -> Self {
        Self { path: folder.join(KEY_FILE) }
    }

    pub fn load(&self) -> Result<Option<Key>> {
        match at_rest::read_to_string(&self.path) {
            Ok(text) => Ok(Some(Key::new(&text).with_context(|| format!("{} is damaged; connect again", self.path.display()))?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("could not read {}", self.path.display())),
        }
    }

    pub fn save(&self, key: &Key) -> Result<()> {
        let fresh = self.path.with_extension("key.new");
        if let Err(e) = std::fs::remove_file(&fresh) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(e).with_context(|| format!("could not replace {}", fresh.display()));
            }
        }
        at_rest::write_private(&fresh, key.secret().as_bytes()).with_context(|| format!("could not write {}", fresh.display()))?;
        std::fs::rename(&fresh, &self.path).with_context(|| format!("could not replace {}", self.path.display()))
    }

    pub fn forget(&self) -> Result<bool> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e).with_context(|| format!("could not remove {}", self.path.display())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub model: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { model: DEFAULT_MODEL.into() }
    }
}

pub fn settings_in(folder: &Path) -> JsonFile<Settings> {
    JsonFile::new(folder.join("openrouter.json"))
}

pub fn connection_in(folder: &Path) -> Result<Option<OpenRouter>> {
    let given = std::env::var(KEY_VARIABLE).ok().filter(|text| !text.trim().is_empty());
    let key = match given {
        Some(text) => Some(Key::new(&text).with_context(|| format!("{KEY_VARIABLE} does not hold a key"))?),
        None => KeyFile::in_folder(folder).load()?,
    };
    key.map(|key| OpenRouter::new(API, key, &settings_in(folder).load()?.model)).transpose()
}

#[derive(Clone, PartialEq, Eq)]
pub struct Return {
    pub address: String,
    pub state: String,
}

pub struct SignIn {
    verifier: String,
    back: Option<Return>,
}

impl Default for SignIn {
    fn default() -> Self {
        Self { verifier: random_text(), back: None }
    }
}

pub fn random_text() -> String {
    BASE64URL_NOPAD.encode(&rand::random::<[u8; 32]>())
}

impl SignIn {
    pub fn coming_back_to(back: Return) -> Self {
        Self { back: Some(back), ..Self::default() }
    }

    pub fn challenge(&self) -> String {
        BASE64URL_NOPAD.encode(&Sha256::digest(self.verifier.as_bytes()))
    }

    pub fn page(&self) -> String {
        let mut page = reqwest::Url::parse(SIGN_IN_PAGE).expect("the sign-in page is a valid address");
        if let Some(back) = &self.back {
            page.query_pairs_mut().append_pair("callback_url", &back.address).append_pair("state", &back.state);
        }
        page.query_pairs_mut()
            .append_pair("code_challenge", &self.challenge())
            .append_pair("code_challenge_method", "S256")
            .append_pair("key_label", KEY_LABEL)
            .append_pair("limit", &SUGGESTED_LIMIT_USD.to_string());
        page.into()
    }

    pub async fn finish(self, api: &str, code: &str) -> Result<Key> {
        let code = code.trim();
        if code.is_empty() {
            bail!("no code was given");
        }
        let body = json!({ "code": code, "code_verifier": self.verifier, "code_challenge_method": "S256" });
        let response = http()?
            .post(format!("{api}/auth/keys"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("could not reach OpenRouter"))?;
        if !response.status().is_success() {
            bail!("OpenRouter did not take that code. Codes work once and for 10 minutes, so start again");
        }
        #[derive(Deserialize)]
        struct Granted {
            key: String,
        }
        let bytes = read_capped(response).await.map_err(|_| anyhow::anyhow!("OpenRouter's answer was cut off; start again"))?;
        let granted: Granted = serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("OpenRouter's answer had no key in it"))?;
        Key::new(&granted.key).context("OpenRouter's answer had no key in it")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    People,
    Buddy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub speaker: Speaker,
    pub words: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the key was refused")]
    KeyRefused,
    #[error("the spending limit or credit is used up")]
    OutOfCredit,
    #[error("no private provider offers this model")]
    NoPrivateProvider,
    #[error("the request was declined")]
    Declined,
    #[error("too busy")]
    Busy,
    #[error("no usable answer")]
    NoAnswer,
}

#[derive(Debug, Clone)]
pub struct OpenRouter {
    api: String,
    key: Key,
    model: String,
    http: reqwest::Client,
}

pub fn is_model_name(text: &str) -> bool {
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b':' | b'~');
    text.len() <= MAX_MODEL_CHARS && text.split_once('/').is_some_and(|(maker, name)| !maker.is_empty() && !name.is_empty()) && text.bytes().all(known)
}

impl OpenRouter {
    pub fn new(api: &str, key: Key, model: &str) -> Result<Self> {
        if !is_model_name(model) {
            bail!("a model looks like {DEFAULT_MODEL}; the list is on https://openrouter.ai/models");
        }
        Ok(Self { api: api.trim_end_matches('/').to_string(), key, model: model.to_string(), http: http()? })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn request(&self, rules: &str, lines: &[Line]) -> Value {
        let mut messages = vec![json!({ "role": "system", "content": rules })];
        messages.extend(lines.iter().map(|line| {
            let role = match line.speaker {
                Speaker::People => "user",
                Speaker::Buddy => "assistant",
            };
            json!({ "role": role, "content": line.words })
        }));
        json!({
            "model": self.model,
            "messages": messages,
            "max_tokens": MAX_ANSWER_TOKENS,
            "reasoning": { "effort": "low", "exclude": true },
            "provider": { "zdr": true, "data_collection": "deny", "sort": "price" },
        })
    }

    pub async fn budget(&self) -> Result<Budget, Refusal> {
        let response = self.http.get(format!("{}/key", self.api)).bearer_auth(self.key.secret()).timeout(CONNECT_TIMEOUT).send().await.map_err(|_| Refusal::Busy)?;
        let status = response.status().as_u16();
        let bytes = read_capped(response).await?;
        if !(200..300).contains(&status) {
            return Err(refusal(status, &Value::Null));
        }
        Ok(read_budget(&bytes))
    }

    pub async fn answer(&self, rules: &str, lines: &[Line]) -> Result<String, Refusal> {
        let response = self
            .http
            .post(format!("{}/chat/completions", self.api))
            .bearer_auth(self.key.secret())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(self.request(rules, lines).to_string())
            .send()
            .await
            .map_err(|_| Refusal::Busy)?;
        let status = response.status().as_u16();
        let bytes = read_capped(response).await?;
        read_answer(status, &bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Budget {
    pub used: Option<f64>,
    pub limit: Option<f64>,
    pub left: Option<f64>,
}

fn read_budget(bytes: &[u8]) -> Budget {
    let body: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    let amount = |name: &str| body.pointer(&format!("/data/{name}")).and_then(Value::as_f64).filter(|n| n.is_finite());
    let (limit, left) = (amount("limit"), amount("limit_remaining"));
    let used = limit.zip(left).map(|(limit, left)| (limit - left).max(0.0)).or_else(|| amount("usage"));
    Budget { used, limit, left }
}

pub(crate) fn http() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(ANSWER_TIMEOUT)
        .user_agent("Commy bot")
        .build()
        .context("could not set up the connection to OpenRouter")
}

async fn read_capped(mut response: reqwest::Response) -> Result<Vec<u8>, Refusal> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Refusal::Busy)? {
        if bytes.len() + chunk.len() > MAX_REPLY_BYTES {
            return Err(Refusal::NoAnswer);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn refusal(code: u16, problem: &Value) -> Refusal {
    let budget = problem.pointer("/metadata/limit_source").and_then(Value::as_str).is_some_and(|source| source.ends_with("budget") || source.ends_with("key_limit"));
    match code {
        401 => Refusal::KeyRefused,
        402 => Refusal::OutOfCredit,
        403 if budget => Refusal::OutOfCredit,
        403 => Refusal::Declined,
        404 => Refusal::NoPrivateProvider,
        408 | 429 | 500..=599 => Refusal::Busy,
        _ => Refusal::NoAnswer,
    }
}

fn read_answer(status: u16, bytes: &[u8]) -> Result<String, Refusal> {
    let body: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    let problem = body.get("error").or_else(|| body.pointer("/choices/0/error")).filter(|e| !e.is_null());
    if !(200..300).contains(&status) || problem.is_some() {
        let none = Value::Null;
        let problem = problem.unwrap_or(&none);
        let code = problem.get("code").and_then(Value::as_u64).and_then(|c| u16::try_from(c).ok()).unwrap_or(status);
        return Err(refusal(code, problem));
    }
    let words = body.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or_default().trim();
    if words.is_empty() {
        return Err(Refusal::NoAnswer);
    }
    Ok(words.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(status: u16, body: Value) -> Result<String, Refusal> {
        read_answer(status, body.to_string().as_bytes())
    }

    #[test]
    fn the_sign_in_page_carries_the_challenge_and_never_the_verifier() {
        let sign_in = SignIn { verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(), back: None };
        assert_eq!(sign_in.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let page = sign_in.page();
        assert!(page.starts_with("https://openrouter.ai/auth?code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256"), "{page}");
        assert!(page.contains("limit=5") && !page.contains(&sign_in.verifier));
        assert_ne!(SignIn::default().verifier, SignIn::default().verifier);
        assert_eq!(SignIn::default().verifier.len(), 43);
        let page = SignIn::coming_back_to(Return { address: "https://chat.example/crew/talk/back".into(), state: "abc".into() }).page();
        assert!(page.contains("callback_url=https%3A%2F%2Fchat.example%2Fcrew%2Ftalk%2Fback&state=abc&"), "{page}");
    }

    #[test]
    fn the_budget_counts_what_the_limit_has_seen() {
        let read = |data: Value| read_budget(json!({ "data": data }).to_string().as_bytes());
        assert_eq!(read(json!({ "usage": 7.5, "limit": 5, "limit_remaining": 3.75 })), Budget { used: Some(1.25), limit: Some(5.0), left: Some(3.75) });
        assert_eq!(read(json!({ "usage": 0.5, "limit": null, "limit_remaining": null })), Budget { used: Some(0.5), limit: None, left: None });
        assert_eq!(read_budget(b"<html>"), Budget::default());
    }

    #[test]
    fn a_key_never_shows_itself() {
        let key = Key::new(" sk-or-secret \n").unwrap();
        assert_eq!(key.secret(), "sk-or-secret");
        assert!(!format!("{key:?}").contains("secret"));
        let router = OpenRouter::new(API, key, DEFAULT_MODEL).unwrap();
        assert!(!format!("{router:?}").contains("sk-or-secret"));
        assert!(Key::new("two words").is_none() && Key::new("  ").is_none());
    }

    #[test]
    fn a_key_is_kept_replaced_and_forgotten() {
        let folder = std::env::temp_dir().join(format!("commy-buddy-key-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = KeyFile::in_folder(&folder);
        assert!(file.load().unwrap().is_none());
        file.save(&Key::new("first").unwrap()).unwrap();
        file.save(&Key::new("second").unwrap()).unwrap();
        assert_eq!(file.load().unwrap(), Key::new("second"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(folder.join(KEY_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(file.forget().unwrap());
        assert!(!file.forget().unwrap());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_with_a_key_connects_with_its_model() {
        let folder = std::env::temp_dir().join(format!("commy-buddy-folder-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&folder).unwrap();
        KeyFile::in_folder(&folder).save(&Key::new("k").unwrap()).unwrap();
        assert_eq!(connection_in(&folder).unwrap().unwrap().model(), DEFAULT_MODEL);
        settings_in(&folder).save(&Settings { model: "maker/other".into() }).unwrap();
        assert_eq!(connection_in(&folder).unwrap().unwrap().model(), "maker/other");
        settings_in(&folder).save(&Settings { model: "nonsense".into() }).unwrap();
        assert!(connection_in(&folder).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_request_asks_for_providers_that_keep_nothing() {
        let router = OpenRouter::new(API, Key::new("k").unwrap(), DEFAULT_MODEL).unwrap();
        let lines = [Line { speaker: Speaker::People, words: "hi".into() }, Line { speaker: Speaker::Buddy, words: "hello".into() }];
        let request = router.request("be kind", &lines);
        assert_eq!(request["provider"], json!({ "zdr": true, "data_collection": "deny", "sort": "price" }));
        assert_eq!(request["max_tokens"], MAX_ANSWER_TOKENS);
        assert_eq!(request["reasoning"], json!({ "effort": "low", "exclude": true }), "long thinking would use up the answer");
        let roles: Vec<&str> = request["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["system", "user", "assistant"]);
        assert!(request.get("user").is_none() && request.get("metadata").is_none());
    }

    #[test]
    fn model_names_are_checked() {
        assert!(is_model_name(DEFAULT_MODEL));
        assert!(is_model_name("deepseek/deepseek-v4.1-flash-1214:tee"));
        for bad in ["", "haiku", "/x", "x/", "a b/c", "x/\"y"] {
            assert!(!is_model_name(bad), "{bad}");
        }
    }

    #[test]
    fn answers_and_refusals_are_told_apart() {
        assert_eq!(said(200, json!({ "choices": [{ "message": { "content": " hey " } }] })), Ok("hey".into()));
        assert_eq!(said(200, json!({ "choices": [{ "message": { "content": null } }] })), Err(Refusal::NoAnswer));
        assert_eq!(said(401, json!({ "error": { "code": 401, "message": "x" } })), Err(Refusal::KeyRefused));
        assert_eq!(said(402, json!({ "error": { "code": 402 } })), Err(Refusal::OutOfCredit));
        assert_eq!(said(403, json!({ "error": { "code": 403, "metadata": { "limit_source": "openrouter_key_limit" } } })), Err(Refusal::OutOfCredit));
        assert_eq!(said(403, json!({ "error": { "code": 403, "metadata": { "error_type": "refusal" } } })), Err(Refusal::Declined));
        assert_eq!(said(404, json!({ "error": { "code": 404 } })), Err(Refusal::NoPrivateProvider));
        assert_eq!(said(200, json!({ "error": { "code": 502 } })), Err(Refusal::Busy));
        assert_eq!(said(200, json!({ "choices": [{ "error": { "code": 429 }, "message": { "content": "half" } }] })), Err(Refusal::Busy));
        assert_eq!(read_answer(503, b"<html>"), Err(Refusal::Busy));
        assert_eq!(read_answer(200, b"<html>"), Err(Refusal::NoAnswer));
    }
}
