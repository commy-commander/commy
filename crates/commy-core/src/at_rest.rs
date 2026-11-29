use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};

pub const MAGIC: &[u8] = b"commy-sealed-v1\n";
const NONCE_BYTES: usize = 12;

static DEVICE_KEY: OnceLock<[u8; 32]> = OnceLock::new();
static FOLDER_KEY: RwLock<Option<(PathBuf, [u8; 32])>> = RwLock::new(None);

pub fn install(key: [u8; 32]) -> bool {
    DEVICE_KEY.set(key).is_ok()
}

pub fn install_folder(dir: &Path, key: [u8; 32]) -> bool {
    let mut open = FOLDER_KEY.write().unwrap_or_else(|e| e.into_inner());
    let fresh = open.as_ref().is_none_or(|(held_dir, held)| held_dir != dir || *held != key);
    *open = Some((dir.to_path_buf(), key));
    fresh
}

pub fn close_folder() {
    *FOLDER_KEY.write().unwrap_or_else(|e| e.into_inner()) = None;
}

fn folder_key_for(path: &Path) -> Option<[u8; 32]> {
    match FOLDER_KEY.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some((dir, key)) if path.starts_with(dir) => Some(*key),
        _ => None,
    }
}

fn key_for(path: &Path) -> Option<[u8; 32]> {
    folder_key_for(path).or_else(|| DEVICE_KEY.get().copied())
}

pub fn reseal_for_folder(path: &Path, folder_key: &[u8; 32]) -> io::Result<bool> {
    let bytes = std::fs::read(path)?;
    if is_sealed(&bytes) && open_with(Some(folder_key), bytes.clone()).is_ok() {
        return Ok(false);
    }
    let plain = open_with(DEVICE_KEY.get(), bytes)?;
    let tmp = path.with_extension("reseal.tmp");
    std::fs::write(&tmp, seal_with(folder_key, &plain))?;
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

pub fn installed() -> bool {
    DEVICE_KEY.get().is_some()
}

pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn seal_with(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new_from_slice(key).expect("32 byte key");
    let nonce: [u8; NONCE_BYTES] = rand::random();
    let body = cipher
        .encrypt(&Nonce::from(nonce), Payload { msg: plain, aad: MAGIC })
        .expect("in-memory encryption cannot fail");
    [MAGIC, &nonce, &body].concat()
}

pub fn open_with(key: Option<&[u8; 32]>, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    if !is_sealed(&bytes) {
        return Ok(bytes);
    }
    let locked = || io::Error::new(io::ErrorKind::InvalidData, "sealed with a key this device does not have");
    let key = key.ok_or_else(locked)?;
    let rest = &bytes[MAGIC.len()..];
    if rest.len() < NONCE_BYTES {
        return Err(locked());
    }
    let (nonce, body) = rest.split_at(NONCE_BYTES);
    let nonce: [u8; NONCE_BYTES] = nonce.try_into().expect("split at the nonce length");
    let cipher = Aes256Gcm::new_from_slice(key).expect("32 byte key");
    cipher.decrypt(&Nonce::from(nonce), Payload { msg: body, aad: MAGIC }).map_err(|_| locked())
}

pub fn seal(path: &Path, plain: &[u8]) -> Vec<u8> {
    match key_for(path) {
        Some(key) => seal_with(&key, plain),
        None => plain.to_vec(),
    }
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    open_either(folder_key_for(path), DEVICE_KEY.get(), std::fs::read(path)?)
}

fn open_either(folder_key: Option<[u8; 32]>, device_key: Option<&[u8; 32]>, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    let Some(folder_key) = folder_key else { return open_with(device_key, bytes) };
    match open_with(Some(&folder_key), bytes.clone()) {
        Err(e) if e.kind() == io::ErrorKind::InvalidData && device_key.is_some() => open_with(device_key, bytes).map_err(|_| e),
        opened => opened,
    }
}

pub fn read_to_string(path: &Path) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write(path: &Path, plain: &[u8]) -> io::Result<()> {
    std::fs::write(path, seal(path, plain))
}

pub fn write_private(path: &Path, plain: &[u8]) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&seal(path, plain))?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    #[test]
    fn sealed_bytes_open_with_the_same_key_only() {
        let sealed = seal_with(&KEY, b"hello");
        assert!(is_sealed(&sealed));
        assert!(!sealed.windows(5).any(|w| w == b"hello"));
        assert_eq!(open_with(Some(&KEY), sealed.clone()).unwrap(), b"hello");
        assert_eq!(open_with(Some(&[8; 32]), sealed.clone()).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(open_with(None, sealed).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn sealing_twice_gives_different_bytes() {
        assert_ne!(seal_with(&KEY, b"same"), seal_with(&KEY, b"same"));
    }

    #[test]
    fn plain_files_from_older_versions_still_read() {
        assert_eq!(open_with(Some(&KEY), b"{\"a\":1}".to_vec()).unwrap(), b"{\"a\":1}");
        assert_eq!(open_with(None, b"plain".to_vec()).unwrap(), b"plain");
    }

    #[test]
    fn files_in_the_open_folder_use_its_key_and_others_do_not() {
        let base = std::env::temp_dir().join(format!("commy-at-rest-folder-{}", std::process::id()));
        let folder = base.join("accounts").join("a");
        std::fs::create_dir_all(&folder).unwrap();
        let folder_key = [9u8; 32];
        std::fs::write(folder.join("old.json"), b"older").unwrap();
        assert!(install_folder(&folder, folder_key));
        assert!(!install_folder(&folder, folder_key), "the same folder and key again changes nothing");

        write(&folder.join("dms.json"), b"secret").unwrap();
        let raw = std::fs::read(folder.join("dms.json")).unwrap();
        assert_eq!(open_with(Some(&folder_key), raw).unwrap(), b"secret");
        assert_eq!(read(&folder.join("dms.json")).unwrap(), b"secret");

        write(&base.join("account.json"), b"shared").unwrap();
        assert_eq!(std::fs::read(base.join("account.json")).unwrap(), b"shared", "outside the folder only the device key applies");

        assert!(reseal_for_folder(&folder.join("old.json"), &folder_key).unwrap());
        assert!(!reseal_for_folder(&folder.join("old.json"), &folder_key).unwrap());
        assert_eq!(read(&folder.join("old.json")).unwrap(), b"older");

        let next = base.join("accounts").join("b");
        std::fs::create_dir_all(&next).unwrap();
        let next_key = [4u8; 32];
        assert!(install_folder(&next, next_key), "another account opened in place brings its own key");
        write(&next.join("profile.json"), b"second account").unwrap();
        assert_eq!(open_with(Some(&next_key), std::fs::read(next.join("profile.json")).unwrap()).unwrap(), b"second account");
        assert!(read(&folder.join("dms.json")).is_err(), "the closed account's files stay closed");
        close_folder();
        write(&next.join("after.json"), b"plain").unwrap();
        assert_eq!(std::fs::read(next.join("after.json")).unwrap(), b"plain", "nothing uses a closed folder's key");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_file_sealed_with_the_device_key_still_opens_inside_a_locked_folder() {
        let device = [3u8; 32];
        let folder = [5u8; 32];
        assert_eq!(open_either(Some(folder), Some(&device), seal_with(&device, b"written before")).unwrap(), b"written before");
        assert_eq!(open_either(Some(folder), Some(&device), seal_with(&folder, b"usual")).unwrap(), b"usual");
        assert_eq!(open_either(Some(folder), None, seal_with(&device, b"lost")).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(open_either(Some(folder), Some(&device), seal_with(&[6; 32], b"neither")).is_err());
        assert_eq!(open_either(None, Some(&device), seal_with(&device, b"device")).unwrap(), b"device");
    }

    #[test]
    fn a_cut_off_file_is_refused() {
        let sealed = seal_with(&KEY, b"hello");
        assert!(open_with(Some(&KEY), sealed[..MAGIC.len() + 4].to_vec()).is_err());
        assert!(open_with(Some(&KEY), sealed[..sealed.len() - 1].to_vec()).is_err());
    }
}
