use argon2::{Algorithm, Argon2, Params, Version};
use sha2::Digest;

use crate::sealed::SealKey;

pub const TYPED_KEY_LEN: usize = 10;
const TYPED_KEY_ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
const TYPED_KEY_DOMAIN: &[u8] = b"commy-invite-typed-key-v2";
const SALT_DOMAIN: &str = "commy-invite-v2|";
const SEAL_DOMAIN: &[u8] = b"commy-invite-v2-seal";
const PROOF_DOMAIN: &[u8] = b"commy-invite-v2-proof";
const PASSWORD_DOMAIN: &[u8] = b"commy-invite-v2-password";
pub const STRETCH_MEMORY_KIB: u32 = 32 * 1024;
pub const STRETCH_PASSES: u32 = 3;
pub const STRETCH_LANES: u32 = 1;
pub const MAX_PASSWORD_CHARS: usize = 64;

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = sha2::Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

pub fn typed_key_for(revoke_key: &str) -> String {
    let digest = sha256(&[TYPED_KEY_DOMAIN, revoke_key.as_bytes()]);
    digest[..TYPED_KEY_LEN].iter().map(|b| TYPED_KEY_ALPHABET[usize::from(b & 31)] as char).collect()
}

fn typed_key_char(c: char) -> Option<char> {
    let c = c.to_ascii_lowercase();
    let c = match c {
        'i' | 'l' => '1',
        'o' => '0',
        other => other,
    };
    TYPED_KEY_ALPHABET.contains(&(c as u8)).then_some(c)
}

pub fn normalize_typed_key(input: &str) -> Option<String> {
    let key: Option<String> = input.trim().chars().filter(|c| *c != '-' && *c != ' ').map(typed_key_char).collect();
    key.filter(|k| k.len() == TYPED_KEY_LEN)
}

pub fn normalize_password(input: &str) -> Option<String> {
    let password = input.trim();
    (!password.is_empty() && password.chars().count() <= MAX_PASSWORD_CHARS).then(|| password.to_string())
}

pub fn proof_hash(proof: &str) -> String {
    hex(&sha256(&[proof.as_bytes()]))
}

#[derive(Clone)]
pub struct InviteSecrets {
    stretched: [u8; 32],
    pub seal: SealKey,
    pub proof: String,
}

impl std::fmt::Debug for InviteSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InviteSecrets(..)")
    }
}

impl InviteSecrets {
    pub fn derive(code: &str, typed_key: &str) -> Self {
        let params = Params::new(STRETCH_MEMORY_KIB, STRETCH_PASSES, STRETCH_LANES, Some(32)).expect("fixed stretch settings are valid");
        let salt = format!("{SALT_DOMAIN}{}", code.trim().to_ascii_lowercase());
        let mut stretched = [0u8; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(typed_key.as_bytes(), salt.as_bytes(), &mut stretched)
            .expect("a fixed-size stretch cannot fail");
        let seal = SealKey::from_bytes(sha256(&[SEAL_DOMAIN, &stretched]));
        let proof = hex(&sha256(&[PROOF_DOMAIN, &stretched]));
        Self { stretched, seal, proof }
    }

    pub fn password_proof(&self, password: &str) -> String {
        hex(&sha256(&[PASSWORD_DOMAIN, &self.stretched, password.as_bytes()]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sealed::Purpose;

    #[test]
    fn typed_keys_are_short_and_easy_to_read_aloud() {
        let key = typed_key_for("revoke-key");
        assert_eq!(key.len(), TYPED_KEY_LEN);
        assert!(key.bytes().all(|b| TYPED_KEY_ALPHABET.contains(&b)));
        assert_eq!(typed_key_for("revoke-key"), key, "a manager can rebuild the same link");
        assert_ne!(typed_key_for("another"), key);
    }

    #[test]
    fn typed_keys_forgive_case_dashes_and_look_alikes() {
        assert_eq!(normalize_typed_key("K7M2X-9Q4T8").as_deref(), Some("k7m2x9q4t8"));
        assert_eq!(normalize_typed_key("ilo0123456").as_deref(), Some("1100123456"));
        assert_eq!(normalize_typed_key("k7m2x9q4t"), None, "too short");
        assert_eq!(normalize_typed_key("k7m2x9q4t8z"), None, "too long");
        assert_eq!(normalize_typed_key("k7m2x9q4tu"), None, "u is left out of the alphabet");
        assert_eq!(normalize_typed_key("k7m2x9q4t#"), None);
    }

    #[test]
    fn passwords_are_trimmed_and_bounded() {
        assert_eq!(normalize_password("  blue-otter "), Some("blue-otter".into()));
        assert_eq!(normalize_password("   "), None);
        assert_eq!(normalize_password(&"x".repeat(MAX_PASSWORD_CHARS + 1)), None);
    }

    #[test]
    fn each_code_and_key_lock_their_own_invite() {
        let a = InviteSecrets::derive("VHC2EK4H", "k7m2x9q4t8");
        let again = InviteSecrets::derive("VHC2EK4H", "k7m2x9q4t8");
        assert_eq!(a.proof, again.proof);
        assert_eq!(a.seal, again.seal);
        let other_code = InviteSecrets::derive("CQDD84ZZ", "k7m2x9q4t8");
        let other_key = InviteSecrets::derive("VHC2EK4H", "k7m2x9q4t9");
        assert_eq!(InviteSecrets::derive("vhc2ek4h", "k7m2x9q4t8").proof, a.proof, "a code read back in either case opens the same invite");
        assert_ne!(a.proof, other_code.proof, "the same key on another code opens nothing");
        assert_ne!(a.proof, other_key.proof);
        let sealed = a.seal.seal(Purpose::Invite, b"ticket");
        assert!(other_key.seal.open(Purpose::Invite, &sealed).is_err());
        assert_eq!(again.seal.open(Purpose::Invite, &sealed).unwrap(), b"ticket");
    }

    #[test]
    fn the_proof_tells_the_server_nothing_that_opens_the_invite() {
        let secrets = InviteSecrets::derive("pixel-pioneers", "k7m2x9q4t8");
        assert_ne!(secrets.proof.as_bytes(), &secrets.seal.bytes()[..]);
        assert_eq!(proof_hash(&secrets.proof).len(), 64);
        assert_ne!(proof_hash(&secrets.proof), secrets.proof);
        assert_ne!(secrets.password_proof("blue-otter"), secrets.password_proof("blue-otteR"));
        assert_ne!(secrets.password_proof("blue-otter"), secrets.proof);
    }

    #[test]
    fn matches_the_web_page_vector() {
        let secrets = InviteSecrets::derive("VHC2EK4H", "k7m2x9q4t8");
        assert_eq!(secrets.proof, WEB_VECTOR_PROOF);
        assert_eq!(hex(secrets.seal.bytes()), WEB_VECTOR_SEAL);
        assert_eq!(secrets.password_proof("blue-otter"), WEB_VECTOR_PASSWORD_PROOF);
    }

    const WEB_VECTOR_PROOF: &str = "cffe6785f8cba1a4ba073f54f3ecea1c51753b2ad2c4b94ad86246e424472e17";
    const WEB_VECTOR_SEAL: &str = "dac6176104b3c94c6bacad6ee645c57dd354109779b1108916f40f5eea1251ca";
    const WEB_VECTOR_PASSWORD_PROOF: &str = "4d23fbeb52bb26f6e9efff43347b3190a0990fe0bca27705dcb5514ac88f7685";
}
