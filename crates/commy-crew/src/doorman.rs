use commy_bot::installs::{self, Listed};
use std::path::{Path, PathBuf};

pub use commy_bot::installs::{pending, pending_count, slug, Asked, Doorman, Taken, MAX_PENDING, PENDING_DIR};

pub fn bot_folder(root: &Path, name: &str) -> PathBuf {
    root.join(slug(name))
}

pub fn listing(root: &Path) -> Vec<Listed> {
    crate::CREW.iter().map(|name| Listed::new(*name, bot_folder(root, name))).collect()
}

pub fn take(root: &Path, body: &[u8], now_ms: i64) -> Result<Taken, String> {
    installs::take(&listing(root), body, now_ms)
}
