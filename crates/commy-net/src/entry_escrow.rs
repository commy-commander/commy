use crate::sealed::{Purpose, SealKey};

pub const VAULT_ITEM: &str = "entry-key";
pub const LOCK_ID: &str = "656e7472792d6b65792d657363726f77";
pub const FORGET_EARLIER_PATH: &str = "vault/earlier/forget";
const DEVICES_ONLY: &[u8] = b"devices-only";

pub fn wrapping_key(server_key_hex: &str) -> Option<SealKey> {
    let bytes = data_encoding::HEXLOWER_PERMISSIVE.decode(server_key_hex.trim().as_bytes()).ok()?;
    Some(SealKey::from_bytes(bytes.try_into().ok()?))
}

pub fn wrap(wrapping: &SealKey, key: &SealKey) -> String {
    wrapping.seal(Purpose::EntryKeyEscrow, key.to_text().as_bytes())
}

pub fn unwrap(wrapping: &SealKey, sealed: &str) -> Option<SealKey> {
    let text = wrapping.open(Purpose::EntryKeyEscrow, sealed).ok()?;
    SealKey::from_text(std::str::from_utf8(&text).ok()?).ok()
}

pub fn devices_only(wrapping: &SealKey) -> String {
    wrapping.seal(Purpose::EntryKeyEscrow, DEVICES_ONLY)
}

pub fn says_devices_only(wrapping: &SealKey, sealed: &str) -> bool {
    wrapping.open(Purpose::EntryKeyEscrow, sealed).is_ok_and(|text| text == DEVICES_ONLY)
}

pub fn copy_to_keep(wrapping: &SealKey, held: Option<&str>, key: &SealKey) -> Option<String> {
    match held {
        Some(sealed) if says_devices_only(wrapping, sealed) => None,
        Some(sealed) if unwrap(wrapping, sealed).as_ref() == Some(key) => None,
        _ => Some(wrap(wrapping, key)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_copy_opens_with_the_same_server_key_only() {
        let server_key = "ab".repeat(32);
        let wrapping = wrapping_key(&server_key).unwrap();
        let key = SealKey::generate();
        let stored = wrap(&wrapping, &key);
        assert!(stored.starts_with(crate::sealed::SEALED_PREFIX));
        assert!(!stored.contains(&key.to_text()));
        assert_eq!(unwrap(&wrapping_key(&server_key.to_uppercase()).unwrap(), &stored), Some(key));
        assert_eq!(unwrap(&wrapping_key(&"cd".repeat(32)).unwrap(), &stored), None);
        assert!(wrapping_key("abc").is_none());
    }

    #[test]
    fn the_lock_id_is_one_the_account_server_takes() {
        assert_eq!(LOCK_ID.len(), 32);
        assert!(LOCK_ID.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn a_devices_only_choice_is_never_overwritten_with_the_key() {
        let wrapping = SealKey::generate();
        let key = SealKey::generate();
        let choice = devices_only(&wrapping);
        assert!(says_devices_only(&wrapping, &choice));
        assert!(!says_devices_only(&SealKey::generate(), &choice));
        assert_eq!(unwrap(&wrapping, &choice), None);
        assert_eq!(copy_to_keep(&wrapping, Some(&choice), &key), None);
    }

    #[test]
    fn the_copy_is_written_only_when_missing_or_for_another_key() {
        let wrapping = SealKey::generate();
        let key = SealKey::generate();
        let fresh = copy_to_keep(&wrapping, None, &key).unwrap();
        assert_eq!(unwrap(&wrapping, &fresh), Some(key.clone()));
        assert!(!says_devices_only(&wrapping, &fresh));
        assert_eq!(copy_to_keep(&wrapping, Some(&fresh), &key), None);
        let older = wrap(&wrapping, &SealKey::generate());
        assert_eq!(copy_to_keep(&wrapping, Some(&older), &key).and_then(|sealed| unwrap(&wrapping, &sealed)), Some(key));
    }
}
