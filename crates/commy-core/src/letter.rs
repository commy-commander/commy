use crate::day_chain;
use crate::identity::{Identity, IdentityKey};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use curve25519_dalek::montgomery::MontgomeryPoint;
use sha2::{Digest, Sha256};

const HEAD_BYTES: usize = 32 + 12;

pub fn secret_for(secret: &[u8], domain: &[u8], subject: &[u8]) -> [u8; 32] {
    day_chain::derive(&Sha256::digest(secret).into(), &[domain, subject])
}

fn letter_key(domain: &[u8], shared: &[u8; 32], ephemeral: &[u8; 32], point: &[u8; 32]) -> [u8; 32] {
    day_chain::derive(shared, &[domain, ephemeral, point])
}

pub fn seal(domain: &[u8], plain: &[u8], to: &IdentityKey) -> Option<String> {
    let point = to.agreement_point()?;
    let secret: [u8; 32] = rand::random();
    let ephemeral = MontgomeryPoint::mul_base_clamped(secret).to_bytes();
    let shared = MontgomeryPoint(point).mul_clamped(secret).to_bytes();
    if shared == [0u8; 32] {
        return None;
    }
    let nonce: [u8; 12] = rand::random();
    let cipher = Aes256Gcm::new_from_slice(&letter_key(domain, &shared, &ephemeral, &point)).expect("32 byte key");
    let sealed = cipher.encrypt(&Nonce::from(nonce), Payload { msg: plain, aad: domain }).ok()?;
    let mut bytes = Vec::with_capacity(HEAD_BYTES + sealed.len());
    bytes.extend_from_slice(&ephemeral);
    bytes.extend_from_slice(&nonce);
    bytes.extend_from_slice(&sealed);
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

pub fn open(domain: &[u8], sealed: &str, by: &Identity) -> Option<Vec<u8>> {
    let bytes = URL_SAFE_NO_PAD.decode(sealed.trim()).ok()?;
    if bytes.len() <= HEAD_BYTES {
        return None;
    }
    let ephemeral: [u8; 32] = bytes[..32].try_into().ok()?;
    let nonce: [u8; 12] = bytes[32..HEAD_BYTES].try_into().ok()?;
    let point = by.public().agreement_point()?;
    let shared = by.agree(ephemeral)?;
    let cipher = Aes256Gcm::new_from_slice(&letter_key(domain, &shared, &ephemeral, &point)).expect("32 byte key");
    cipher.decrypt(&Nonce::from(nonce), Payload { msg: &bytes[HEAD_BYTES..], aad: domain }).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_opens_only_for_its_reader_and_its_purpose() {
        let (reader, other) = (Identity::generate(), Identity::generate());
        let sealed = seal(b"one", b"hello", &reader.public()).unwrap();
        assert_eq!(open(b"one", &sealed, &reader).as_deref(), Some(&b"hello"[..]));
        assert!(open(b"two", &sealed, &reader).is_none());
        assert!(open(b"one", &sealed, &other).is_none());
        assert!(open(b"one", "nonsense", &reader).is_none());
    }
}
