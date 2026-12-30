use crate::live::{voice, Live};
use crate::openrouter::{is_model_name, Key, OpenRouter};
use anyhow::{Context, Result};
use commy_core::{at_rest, letter, ServerId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub const SECRET_VARIABLE: &str = "CREW_KEYS_SECRET";
pub const MIN_SECRET_CHARS: usize = 32;
const BOOK_DIR: &str = "talk";
const PAGE_DOMAIN: &[u8] = b"commy-crew-talk-page/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
}

pub const CHOICES: &[Choice] = &[
    Choice { id: "z-ai/glm-5.3-flash", name: "GLM 5.3 Flash", about: "Quick and low cost" },
    Choice { id: "deepseek/deepseek-v4.1-flash", name: "DeepSeek V4.1 Flash", about: "Quick and low cost" },
    Choice { id: "openai/gpt-6-luna", name: "GPT-6 Luna", about: "Quick and low cost" },
    Choice { id: "mistralai/mistral-5-flash", name: "Mistral 5 Flash", about: "Quick and low cost" },
    Choice { id: "anthropic/claude-haiku-5.5", name: "Claude Haiku 5.5", about: "Quick and low cost" },
    Choice { id: "google/gemini-3.8-flash", name: "Gemini 3.8 Flash", about: "Quick" },
    Choice { id: "anthropic/claude-sonnet-5.6", name: "Claude Sonnet 5.6", about: "Better at hard questions, costs more" },
];

pub fn is_choice(model: &str) -> bool {
    CHOICES.iter().any(|choice| choice.id == model)
}

pub fn secret_from_env() -> Option<String> {
    let secret = std::env::var(SECRET_VARIABLE).ok().filter(|text| !text.trim().is_empty())?;
    if secret.trim().len() < MIN_SECRET_CHARS {
        tracing::error!("{SECRET_VARIABLE} is shorter than {MIN_SECRET_CHARS} characters, so server pets can't talk");
        return None;
    }
    Some(secret.trim().to_string())
}

#[derive(Clone, PartialEq, Eq)]
pub struct Page {
    pub key: Key,
    pub model: String,
    pub on: bool,
    pub by: UserId,
    pub manner: String,
    pub voice: String,
}

#[derive(Serialize, Deserialize)]
struct Written {
    key: String,
    model: String,
    on: bool,
    by: UserId,
    #[serde(default)]
    manner: String,
    #[serde(default)]
    voice: String,
}

pub struct TalkBook {
    folder: PathBuf,
    secret: String,
    api: String,
    open: Mutex<HashMap<ServerId, Option<Page>>>,
}

impl TalkBook {
    pub fn new(bot_folder: &Path, secret: impl Into<String>, api: impl Into<String>) -> Self {
        Self { folder: bot_folder.join(BOOK_DIR), secret: secret.into(), api: api.into(), open: Mutex::default() }
    }

    pub fn api(&self) -> &str {
        &self.api
    }

    fn pages(&self) -> MutexGuard<'_, HashMap<ServerId, Option<Page>>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn path(&self, server: ServerId) -> PathBuf {
        self.folder.join(format!("{server}.page"))
    }

    fn lock_for(&self, server: ServerId) -> [u8; 32] {
        letter::secret_for(self.secret.as_bytes(), PAGE_DOMAIN, server.to_string().as_bytes())
    }

    fn read(&self, server: ServerId) -> Result<Option<Page>> {
        let bytes = match std::fs::read(self.path(server)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).context("could not read a server's page"),
        };
        anyhow::ensure!(at_rest::is_sealed(&bytes), "a server's page is not locked");
        let plain = at_rest::open_with(Some(&self.lock_for(server)), bytes).context("could not unlock a server's page")?;
        let written: Written = serde_json::from_slice(&plain).map_err(|_| anyhow::anyhow!("a server's page is damaged"))?;
        let key = Key::new(&written.key).context("a server's page has no key")?;
        anyhow::ensure!(is_model_name(&written.model), "a server's page names no model");
        Ok(Some(Page { key, model: written.model, on: written.on, by: written.by, manner: written.manner, voice: written.voice }))
    }

    pub fn page(&self, server: ServerId) -> Option<Page> {
        self.pages()
            .entry(server)
            .or_insert_with(|| {
                self.read(server).unwrap_or_else(|e| {
                    tracing::warn!("{server} has to connect OpenRouter again: {e:#}");
                    None
                })
            })
            .clone()
    }

    pub fn keep(&self, server: ServerId, page: Page) -> Result<()> {
        let mut pages = self.pages();
        std::fs::create_dir_all(&self.folder).with_context(|| format!("could not create {}", self.folder.display()))?;
        let written = Written { key: page.key.secret().to_string(), model: page.model.clone(), on: page.on, by: page.by, manner: page.manner.clone(), voice: page.voice.clone() };
        let sealed = at_rest::seal_with(&self.lock_for(server), &serde_json::to_vec(&written)?);
        let (path, fresh) = (self.path(server), self.path(server).with_extension("new"));
        gone(std::fs::remove_file(&fresh))?;
        at_rest::write_private(&fresh, &sealed).context("could not write a server's page")?;
        std::fs::rename(&fresh, &path).context("could not replace a server's page")?;
        pages.insert(server, Some(page));
        Ok(())
    }

    pub fn change(&self, server: ServerId, change: impl FnOnce(&mut Page)) -> Result<bool> {
        let Some(mut page) = self.page(server) else { return Ok(false) };
        change(&mut page);
        self.keep(server, page).map(|()| true)
    }

    pub fn tear_out(&self, server: ServerId) -> Result<bool> {
        let mut pages = self.pages();
        let had = gone(std::fs::remove_file(self.path(server)))?;
        pages.insert(server, None);
        Ok(had)
    }

    pub fn live(&self, page: &Page) -> Option<Live> {
        Live::new(&self.api, page.key.clone(), voice(&page.voice)?).ok()
    }

    pub fn router(&self, page: &Page) -> Result<OpenRouter> {
        OpenRouter::new(&self.api, page.key.clone(), &page.model)
    }
}

fn gone(removed: std::io::Result<()>) -> Result<bool> {
    match removed {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).context("could not remove a server's page"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openrouter::{API, DEFAULT_MODEL};

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("commy-talk-book-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn page(key: &str) -> Page {
        Page { key: Key::new(key).unwrap(), model: DEFAULT_MODEL.into(), on: true, by: UserId::new(), manner: String::new(), voice: String::new() }
    }

    #[test]
    fn each_server_keeps_its_own_locked_page() {
        let folder = folder();
        let secret = "s".repeat(MIN_SECRET_CHARS);
        let (one, two) = (ServerId::new(), ServerId::new());
        let book = TalkBook::new(&folder, &secret, API);
        assert!(book.page(one).is_none());
        let first = page("sk-or-first");
        book.keep(one, first.clone()).unwrap();
        book.keep(two, page("sk-or-second")).unwrap();
        let reopened = TalkBook::new(&folder, &secret, API);
        assert!(reopened.page(one) == Some(first));
        let on_disk = std::fs::read(reopened.path(one)).unwrap();
        assert!(!String::from_utf8_lossy(&on_disk).contains("sk-or"), "the key is never written in the clear");
        std::fs::copy(book.path(one), book.path(two)).unwrap();
        assert!(TalkBook::new(&folder, &secret, API).page(two).is_none(), "a page only opens for its own server");
        assert!(TalkBook::new(&folder, "another secret, just as long as it", API).page(one).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_page_can_be_changed_and_torn_out() {
        let folder = folder();
        let server = ServerId::new();
        let book = TalkBook::new(&folder, "x".repeat(MIN_SECRET_CHARS), API);
        assert!(!book.change(server, |page| page.on = false).unwrap());
        book.keep(server, page("k")).unwrap();
        assert!(book.change(server, |page| page.on = false).unwrap());
        assert!(!book.page(server).unwrap().on);
        assert!(book.tear_out(server).unwrap());
        assert!(!book.tear_out(server).unwrap());
        assert!(book.page(server).is_none());
        assert_eq!(std::fs::read_dir(folder.join(BOOK_DIR)).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_page_without_a_lock_is_refused() {
        let folder = folder();
        let server = ServerId::new();
        let book = TalkBook::new(&folder, "x".repeat(MIN_SECRET_CHARS), API);
        std::fs::create_dir_all(&book.folder).unwrap();
        let plain = serde_json::json!({ "key": "k", "model": DEFAULT_MODEL, "on": true, "by": UserId::new() });
        std::fs::write(book.path(server), plain.to_string()).unwrap();
        assert!(book.page(server).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_model_used_until_someone_picks_is_a_choice() {
        assert!(CHOICES.iter().all(|choice| is_model_name(choice.id)));
        assert!(is_choice(DEFAULT_MODEL) && !is_choice("maker/other"));
    }
}
