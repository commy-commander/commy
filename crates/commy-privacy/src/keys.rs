use commy_core::Signature;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::fmt;
use vodozemac::{Curve25519PublicKey, Ed25519PublicKey, Ed25519Signature};

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeviceKey(pub [u8; 32]);

impl DeviceKey {
    pub(crate) fn curve(&self) -> Curve25519PublicKey {
        Curve25519PublicKey::from_bytes(self.0)
    }

    pub(crate) fn of(curve: Curve25519PublicKey) -> Self {
        Self(curve.to_bytes())
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceKey({})", &self.to_hex()[..12])
    }
}

pub(crate) fn signed_message(label: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut message = Vec::with_capacity(label.len() + parts.iter().map(|part| part.len() + 4).sum::<usize>());
    message.extend_from_slice(label);
    for part in parts {
        message.extend_from_slice(&(part.len() as u32).to_be_bytes());
        message.extend_from_slice(part);
    }
    message
}

pub(crate) fn device_signature_holds(signing: &[u8; 32], message: &[u8], sig: &Signature) -> bool {
    let Ok(key) = Ed25519PublicKey::from_slice(signing) else {
        return false;
    };
    let Ok(sig) = Ed25519Signature::from_slice(&sig.0) else {
        return false;
    };
    key.verify(message, &sig).is_ok()
}

pub(crate) fn as_commy_signature(sig: Ed25519Signature) -> Signature {
    Signature(sig.to_bytes())
}

pub fn save_key_for(secret: &[u8; 32]) -> [u8; 32] {
    derived_key(secret, b"commy-privacy/device-save/v1")
}

pub(crate) fn derived_key(base: &[u8; 32], label: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(base).expect("HMAC takes any key length");
    mac.update(label);
    mac.finalize().into_bytes().into()
}
