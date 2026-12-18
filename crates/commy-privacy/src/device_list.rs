use commy_core::{Identity, IdentityKey, Signature};
use serde::{Deserialize, Serialize};

use crate::keys::{device_signature_holds, signed_message, DeviceKey};
use crate::{decode, encode, PrivacyError, Result};

const DEVICE_JOINS_ACCOUNT: &[u8] = b"commy-privacy/device-joins-account/v1";
const ACCOUNT_LISTS_DEVICES: &[u8] = b"commy-privacy/account-lists-devices/v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub key: DeviceKey,
    pub signing: [u8; 32],
    pub added_ms: i64,
    pub joined_sig: Signature,
}

impl DeviceRecord {
    pub(crate) fn join_message(account: &IdentityKey, key: &DeviceKey, signing: &[u8; 32]) -> Vec<u8> {
        signed_message(DEVICE_JOINS_ACCOUNT, &[&account.0, &key.0, signing])
    }

    pub fn joined(&self, account: &IdentityKey) -> bool {
        device_signature_holds(&self.signing, &Self::join_message(account, &self.key, &self.signing), &self.joined_sig)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceList {
    pub account: IdentityKey,
    pub version: u64,
    pub devices: Vec<DeviceRecord>,
    #[serde(default)]
    pub private_dms: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedDeviceList {
    pub list: DeviceList,
    pub sig: Signature,
}

impl DeviceList {
    pub fn first(account: IdentityKey, device: DeviceRecord) -> Self {
        Self { account, version: 1, devices: vec![device], private_dms: false }
    }

    pub fn with_device(&self, device: DeviceRecord) -> Self {
        let mut next = self.next_version();
        next.devices.retain(|known| known.key != device.key);
        next.devices.push(device);
        next
    }

    pub fn trimmed_to(mut self, most: usize, keep: &DeviceKey) -> Self {
        while self.devices.len() > most {
            let oldest = self.devices.iter().enumerate().filter(|(_, device)| device.key != *keep).min_by_key(|(_, device)| device.added_ms);
            let Some((at, _)) = oldest else { break };
            self.devices.remove(at);
        }
        self
    }

    pub fn without_device(&self, key: &DeviceKey) -> Self {
        let mut next = self.next_version();
        next.devices.retain(|known| known.key != *key);
        next
    }

    pub fn with_private_dms(&self, on: bool) -> Self {
        Self { private_dms: on, ..self.next_version() }
    }

    pub fn device(&self, key: &DeviceKey) -> Option<&DeviceRecord> {
        self.devices.iter().find(|device| device.key == *key)
    }

    pub fn keys(&self) -> impl Iterator<Item = DeviceKey> + '_ {
        self.devices.iter().map(|device| device.key)
    }

    pub fn sign(self, identity: &Identity) -> Result<SignedDeviceList> {
        if identity.public() != self.account || !self.every_device_joined() {
            return Err(PrivacyError::BadDeviceList);
        }
        let sig = identity.sign(&Self::signed_bytes(&self)?);
        Ok(SignedDeviceList { list: self, sig })
    }

    fn next_version(&self) -> Self {
        Self { account: self.account, version: self.version + 1, devices: self.devices.clone(), private_dms: self.private_dms }
    }

    fn every_device_joined(&self) -> bool {
        self.devices.iter().all(|device| device.joined(&self.account))
    }

    fn signed_bytes(list: &DeviceList) -> Result<Vec<u8>> {
        Ok(signed_message(ACCOUNT_LISTS_DEVICES, &[&encode(list)?]))
    }
}

impl SignedDeviceList {
    pub fn verified(&self) -> Option<&DeviceList> {
        let bytes = DeviceList::signed_bytes(&self.list).ok()?;
        let signed = self.list.account.verify(&bytes, &self.sig);
        (signed && self.list.every_device_joined()).then_some(&self.list)
    }

    pub fn verified_for(&self, account: &IdentityKey) -> Option<&DeviceList> {
        self.verified().filter(|list| list.account == *account)
    }

    pub fn replaces(&self, held: Option<&SignedDeviceList>) -> bool {
        let Some(list) = self.verified() else {
            return false;
        };
        match held.and_then(SignedDeviceList::verified) {
            Some(older) => older.account == list.account && list.version > older.version,
            None => true,
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        decode(bytes)
    }
}
