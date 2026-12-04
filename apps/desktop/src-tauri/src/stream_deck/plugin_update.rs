use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use serde::Serialize;

pub const PLUGIN_FILE: &str = "commy-soundboard.streamDeckPlugin";
pub const FINAL_BUILD: u64 = 1000;
const RELEASE_CANDIDATE: &str = "rc";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PLUGIN_BYTES: usize = 32 * 1024 * 1024;
const DOWNLOAD_FOLDER: &str = "commy-stream-deck";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "message", rename_all = "snake_case")]
pub enum PluginUpdate {
    #[default]
    Current,
    Outdated,
    Downloading,
    Opened,
    Failed(String),
}

pub fn plugin_version_for(app_version: &str) -> Option<String> {
    let version = semver::Version::parse(app_version.trim_start_matches('v')).ok()?;
    let build = if version.pre.is_empty() {
        FINAL_BUILD
    } else {
        let mut parts = version.pre.as_str().split('.');
        let (Some(RELEASE_CANDIDATE), Some(number), None) = (parts.next(), parts.next(), parts.next()) else {
            return None;
        };
        number.parse().ok()?
    };
    Some(format!("{}.{}.{}.{build}", version.major, version.minor, version.patch))
}

fn numbers(version: &str) -> Option<[u64; 4]> {
    let mut out = [0; 4];
    let mut parts = version.trim().split('.');
    for slot in out.iter_mut() {
        match parts.next() {
            Some(part) => *slot = part.parse().ok()?,
            None => break,
        }
    }
    parts.next().is_none().then_some(out)
}

pub fn is_outdated(installed: Option<&str>, wanted: &str) -> bool {
    let Some(wanted) = numbers(wanted) else { return false };
    match installed.and_then(numbers) {
        Some(installed) => installed < wanted,
        None => true,
    }
}

pub fn release_url(releases: &str, app_version: &str, file: &str) -> String {
    format!("{}/v{}/{file}", releases.trim_end_matches('/'), app_version.trim_start_matches('v'))
}

fn decode_text(encoded: &str) -> Result<String, String> {
    let raw = base64::engine::general_purpose::STANDARD.decode(encoded.trim()).map_err(|_| "unreadable signature".to_string())?;
    String::from_utf8(raw).map_err(|_| "unreadable signature".to_string())
}

fn trusted_field<'a>(comment: &'a str, key: &str) -> Option<&'a str> {
    comment.split('\t').find_map(|field| field.strip_prefix(key)?.strip_prefix(':'))
}

pub fn check_signature(bytes: &[u8], signature: &str, public_key: &str, app_version: &str) -> Result<(), String> {
    let key = minisign_verify::PublicKey::decode(&decode_text(public_key)?).map_err(|_| "unreadable release key".to_string())?;
    let signature = minisign_verify::Signature::decode(&decode_text(signature)?).map_err(|_| "unreadable signature".to_string())?;
    key.verify(bytes, &signature, true).map_err(|_| "the plugin download is not signed by Commy".to_string())?;
    let comment = signature.trusted_comment();
    let signed_for = trusted_field(comment, "version").map(|v| v.trim_start_matches('v'));
    if signed_for != Some(app_version.trim_start_matches('v')) {
        return Err("the plugin download was signed for another version".into());
    }
    if trusted_field(comment, "file").is_some_and(|file| file != PLUGIN_FILE) {
        return Err("the plugin download was signed as another file".into());
    }
    Ok(())
}

pub fn release_key(config: &tauri::Config) -> Option<String> {
    config.plugins.0.get("updater")?.get("pubkey")?.as_str().map(str::to_string)
}

async fn fetch(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client.get(url).timeout(DOWNLOAD_TIMEOUT).send().await.map_err(|_| "Could not reach the download server.".to_string())?;
    if !response.status().is_success() {
        return Err(format!("The download server answered {}.", response.status().as_u16()));
    }
    let bytes = response.bytes().await.map_err(|_| "The download stopped part way.".to_string())?;
    if bytes.len() > MAX_PLUGIN_BYTES {
        return Err("The plugin download is too large.".into());
    }
    Ok(bytes.to_vec())
}

pub async fn download(releases: &str, app_version: &str, public_key: &str) -> Result<PathBuf, String> {
    let client = reqwest::Client::builder()
        .user_agent(format!("Commy/{app_version}"))
        .build()
        .map_err(|e| e.to_string())?;
    let plugin = fetch(&client, &release_url(releases, app_version, PLUGIN_FILE)).await?;
    let signature = fetch(&client, &release_url(releases, app_version, &format!("{PLUGIN_FILE}.sig"))).await?;
    check_signature(&plugin, &String::from_utf8_lossy(&signature), public_key, app_version)?;
    let folder = std::env::temp_dir().join(DOWNLOAD_FOLDER);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(PLUGIN_FILE);
    std::fs::write(&path, plugin).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_candidates_and_finals_map_to_the_packed_plugin_version() {
        assert_eq!(plugin_version_for("1.2.1-rc.10").as_deref(), Some("1.2.1.10"));
        assert_eq!(plugin_version_for("v1.2.1").as_deref(), Some("1.2.1.1000"));
    }

    #[test]
    fn builds_without_a_published_plugin_offer_no_update() {
        assert_eq!(plugin_version_for("1.2.1-nightly.20261204"), None);
        assert_eq!(plugin_version_for("1.2.1-dev"), None);
        assert_eq!(plugin_version_for("0.1.0-dev"), None);
        assert_eq!(plugin_version_for("not a version"), None);
    }

    #[test]
    fn an_older_or_unknown_plugin_is_outdated() {
        assert!(is_outdated(None, "1.2.1.10"));
        assert!(is_outdated(Some("0.1.0.0"), "1.2.1.10"));
        assert!(is_outdated(Some("1.2.1.9"), "1.2.1.10"));
        assert!(is_outdated(Some("1.2.1.10"), "1.2.1.1000"));
        assert!(is_outdated(Some("garbage"), "1.2.1.10"));
    }

    #[test]
    fn the_same_or_a_newer_plugin_is_current() {
        assert!(!is_outdated(Some("1.2.1.10"), "1.2.1.10"));
        assert!(!is_outdated(Some("1.2.1.1000"), "1.2.1.10"));
        assert!(!is_outdated(Some("1.3.0.1"), "1.2.1.1000"));
        assert!(!is_outdated(Some("1.2"), "1.1.9.1000"));
        assert!(!is_outdated(None, "garbage"));
    }

    #[test]
    fn the_plugin_comes_from_this_versions_release_folder() {
        assert_eq!(
            release_url("https://releases.commy.chat/", "1.2.1-rc.10", PLUGIN_FILE),
            "https://releases.commy.chat/v1.2.1-rc.10/commy-soundboard.streamDeckPlugin"
        );
    }

    #[test]
    fn trusted_comment_fields_are_read_by_name() {
        let comment = "timestamp:1700000000\tfile:commy-soundboard.streamDeckPlugin\tversion:1.2.1";
        assert_eq!(trusted_field(comment, "version"), Some("1.2.1"));
        assert_eq!(trusted_field(comment, "file"), Some(PLUGIN_FILE));
        assert_eq!(trusted_field(comment, "versions"), None);
    }

    #[test]
    fn the_release_key_comes_from_the_updater_config() {
        let config: tauri::Config = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert!(release_key(&config).is_some_and(|key| decode_text(&key).is_ok()));
    }

    #[test]
    fn a_download_that_fails_the_signature_is_refused() {
        let config: tauri::Config = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let key = release_key(&config).unwrap();
        assert!(check_signature(b"plugin", "not base64", &key, "1.2.1").is_err());
        let wrong = base64::engine::general_purpose::STANDARD.encode("untrusted comment: x\nRWQ\ntrusted comment: y\nAAAA\n");
        assert!(check_signature(b"plugin", &wrong, &key, "1.2.1").is_err());
    }
}
