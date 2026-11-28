use std::fs::{OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use crate::data_location::{DATA_DIR_VAR, RUNNING_LOCK_FILE};
use crate::instance::{BETA_APP, STABLE_APP_ID, TEST_BUILD_DIR};

#[derive(Debug, PartialEq)]
enum Handover {
    NothingToTake,
    OldCopyStillOpen,
    KeyStayed(String),
    Moved,
    MoveFailed(String),
}

pub fn take_over_old_test_build_before_start() {
    if !BETA_APP || std::env::var_os(DATA_DIR_VAR).is_some() {
        return;
    }
    let Some(beta_home) = crate::data_location::platform_dir() else { return };
    let Some(old) = old_test_build_folder(&beta_home) else { return };
    match take_over(&old, &beta_home, carry_key) {
        Handover::NothingToTake => {}
        Handover::Moved => {
            forget_old_key(&old);
            tracing::info!("moved the test build's data from {} to {}", old.display(), beta_home.display());
        }
        Handover::OldCopyStillOpen => {
            tracing::warn!("the old test build is still open in {}, so Commy Beta starts with its own data", old.display())
        }
        Handover::KeyStayed(why) => tracing::warn!("the old test build's data stays in {}: {why}", old.display()),
        Handover::MoveFailed(why) => tracing::warn!("could not move the old test build's data from {}: {why}", old.display()),
    }
}

fn old_test_build_folder(beta_home: &Path) -> Option<PathBuf> {
    Some(beta_home.parent()?.join(STABLE_APP_ID).join(TEST_BUILD_DIR))
}

fn take_over(old: &Path, new: &Path, carry: impl FnOnce(&Path, &Path) -> Result<(), String>) -> Handover {
    if new.exists() || !holds_data(old) {
        return Handover::NothingToTake;
    }
    if still_open(old) {
        return Handover::OldCopyStillOpen;
    }
    if let Err(why) = carry(old, new) {
        return Handover::KeyStayed(why);
    }
    match std::fs::rename(old, new) {
        Ok(()) => Handover::Moved,
        Err(e) => Handover::MoveFailed(e.to_string()),
    }
}

fn holds_data(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

fn still_open(dir: &Path) -> bool {
    let Ok(lock) = OpenOptions::new().write(true).open(dir.join(RUNNING_LOCK_FILE)) else { return false };
    matches!(lock.try_lock(), Err(TryLockError::WouldBlock))
}

#[cfg(target_os = "macos")]
fn carry_key(old: &Path, new: &Path) -> Result<(), String> {
    crate::local_key::carry(old, new)
}

#[cfg(not(target_os = "macos"))]
fn carry_key(_old: &Path, _new: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
fn forget_old_key(old: &Path) {
    crate::local_key::forget(old);
}

#[cfg(not(target_os = "macos"))]
fn forget_old_key(_old: &Path) {}

#[cfg(target_os = "macos")]
pub fn take_own_bundle_name_before_start() -> bool {
    if !BETA_APP {
        return false;
    }
    let Some(bundle) = std::env::current_exe().ok().as_deref().and_then(bundle_of) else { return false };
    let Some(renamed) = renamed_bundle(&bundle, crate::instance::STABLE_APP_NAME, crate::instance::APP_NAME) else {
        return false;
    };
    if renamed.exists() {
        return false;
    }
    if let Err(e) = std::fs::rename(&bundle, &renamed) {
        tracing::warn!("could not rename {} to {}: {e}", bundle.display(), renamed.display());
        return false;
    }
    tracing::info!("renamed {} to {}", bundle.display(), renamed.display());
    std::process::Command::new("/usr/bin/open").arg("-n").arg(&renamed).spawn().is_ok()
}

#[cfg(any(target_os = "macos", test))]
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.parent()?.parent()?.parent()?;
    (bundle.extension().is_some_and(|ext| ext == "app")).then(|| bundle.to_path_buf())
}

#[cfg(any(target_os = "macos", test))]
fn renamed_bundle(bundle: &Path, old_name: &str, new_name: &str) -> Option<PathBuf> {
    let named_old = bundle.file_name()? == format!("{old_name}.app").as_str();
    named_old.then(|| bundle.with_file_name(format!("{new_name}.app")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("commy-beta-handover-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn old_test_build(root: &Path) -> PathBuf {
        let old = root.join(STABLE_APP_ID).join(TEST_BUILD_DIR);
        std::fs::create_dir_all(old.join("webview")).unwrap();
        std::fs::write(old.join("account.json"), b"{}").unwrap();
        std::fs::write(old.join(RUNNING_LOCK_FILE), b"").unwrap();
        old
    }

    fn no_key(_: &Path, _: &Path) -> Result<(), String> {
        Ok(())
    }

    #[test]
    fn the_old_test_build_sits_beside_the_beta_folder() {
        let beta = Path::new("appdata").join("chat.commy.desktop.beta");
        assert_eq!(old_test_build_folder(&beta), Some(Path::new("appdata").join("chat.commy.desktop").join("test-build")));
    }

    #[test]
    fn the_first_beta_start_takes_the_old_test_build_data_and_leaves_the_stable_data() {
        let root = root("moves");
        let old = old_test_build(&root);
        std::fs::write(root.join(STABLE_APP_ID).join("account.json"), b"stable").unwrap();
        let beta = root.join(crate::instance::BETA_APP_ID);
        assert_eq!(take_over(&old, &beta, no_key), Handover::Moved);
        assert!(beta.join("account.json").is_file());
        assert!(beta.join("webview").is_dir());
        assert!(!old.exists());
        assert_eq!(std::fs::read(root.join(STABLE_APP_ID).join("account.json")).unwrap(), b"stable");
        assert_eq!(take_over(&old, &beta, no_key), Handover::NothingToTake, "only once");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_existing_beta_folder_is_never_replaced() {
        let root = root("kept");
        let old = old_test_build(&root);
        let beta = root.join(crate::instance::BETA_APP_ID);
        std::fs::create_dir_all(&beta).unwrap();
        assert_eq!(take_over(&old, &beta, no_key), Handover::NothingToTake);
        assert!(old.join("account.json").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_moves_without_old_data() {
        let root = root("empty");
        let old = root.join(STABLE_APP_ID).join(TEST_BUILD_DIR);
        let beta = root.join(crate::instance::BETA_APP_ID);
        assert_eq!(take_over(&old, &beta, no_key), Handover::NothingToTake);
        std::fs::create_dir_all(&old).unwrap();
        assert_eq!(take_over(&old, &beta, no_key), Handover::NothingToTake);
        assert!(!beta.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_old_test_build_that_is_still_open_keeps_its_data() {
        let root = root("open");
        let old = old_test_build(&root);
        let running = OpenOptions::new().write(true).open(old.join(RUNNING_LOCK_FILE)).unwrap();
        running.try_lock().unwrap();
        let beta = root.join(crate::instance::BETA_APP_ID);
        assert_eq!(take_over(&old, &beta, no_key), Handover::OldCopyStillOpen);
        assert!(old.join("account.json").is_file());
        drop(running);
        assert_eq!(take_over(&old, &beta, no_key), Handover::Moved);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_data_stays_put_when_its_key_cannot_follow() {
        let root = root("key");
        let old = old_test_build(&root);
        let beta = root.join(crate::instance::BETA_APP_ID);
        let refused = take_over(&old, &beta, |_, _| Err("the keychain refused".into()));
        assert_eq!(refused, Handover::KeyStayed("the keychain refused".into()));
        assert!(old.join("account.json").is_file());
        assert!(!beta.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_beta_that_an_old_test_build_updated_in_place_takes_its_own_name() {
        let exe = Path::new("/Applications/Commy.app/Contents/MacOS/commy-desktop");
        let bundle = bundle_of(exe).unwrap();
        assert_eq!(bundle, Path::new("/Applications/Commy.app"));
        assert_eq!(renamed_bundle(&bundle, "Commy", "Commy Beta"), Some(PathBuf::from("/Applications/Commy Beta.app")));
        assert_eq!(renamed_bundle(Path::new("/Applications/Commy Beta.app"), "Commy", "Commy Beta"), None);
        assert_eq!(renamed_bundle(Path::new("/Applications/My Commy.app"), "Commy", "Commy Beta"), None);
        assert_eq!(bundle_of(Path::new("/usr/bin/commy-desktop")), None);
    }
}
