use commy_core::IdentityKey;
use serde::{Deserialize, Serialize};

use crate::keys::DeviceKey;
use crate::{decode, encode, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedCopy {
    pub to_device: DeviceKey,
    pub prekey: bool,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub from_account: IdentityKey,
    pub from_device: DeviceKey,
    pub copies: Vec<SealedCopy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Addressed {
    pub from_account: IdentityKey,
    pub from_device: DeviceKey,
    pub to_account: IdentityKey,
    pub to_device: DeviceKey,
    pub body: Vec<u8>,
}

impl Envelope {
    pub fn copy_for(&self, device: &DeviceKey) -> Option<&SealedCopy> {
        self.copies.iter().find(|copy| copy.to_device == *device)
    }

    pub fn devices(&self) -> impl Iterator<Item = DeviceKey> + '_ {
        self.copies.iter().map(|copy| copy.to_device)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        decode(bytes)
    }
}
