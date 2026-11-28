use commy_core::{IdentityKey, Signature};
use serde::{Deserialize, Serialize};

use crate::device_list::{DeviceList, SignedDeviceList};
use crate::keys::{device_signature_holds, signed_message, DeviceKey};
use crate::one_time_keys::{OneTimeKey, ONE_TIME_KEYS_TO_PUBLISH};
use crate::{decode, encode, PrivacyError, Result};

pub const UPLOAD_FRESH_MS: i64 = 10 * 60 * 1000;
pub const MAX_DEVICES_PER_ACCOUNT: usize = 16;

const DEVICE_UPLOADS_KEYS: &[u8] = b"commy-privacy/device-uploads-keys/v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyUpload {
    pub account: IdentityKey,
    pub device: DeviceKey,
    pub list: Option<SignedDeviceList>,
    pub keys: Vec<OneTimeKey>,
    pub at: i64,
    pub sig: Signature,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedUpload {
    pub list: Option<SignedDeviceList>,
    pub removed_devices: Vec<DeviceKey>,
    pub one_time_keys: Vec<OneTimeKey>,
    pub fallback: Option<OneTimeKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimedKeys {
    pub list: Option<SignedDeviceList>,
    pub keys: Vec<OneTimeKey>,
}

impl KeyUpload {
    pub(crate) fn signed_bytes(
        account: &IdentityKey,
        device: &DeviceKey,
        list: &Option<SignedDeviceList>,
        keys: &[OneTimeKey],
        at: i64,
    ) -> Result<Vec<u8>> {
        Ok(signed_message(
            DEVICE_UPLOADS_KEYS,
            &[&account.0, &device.0, &at.to_be_bytes(), &encode(list)?, &encode(keys)?],
        ))
    }

    pub fn check(&self, held: Option<&SignedDeviceList>, last_at: Option<i64>, now_ms: i64) -> Result<CheckedUpload> {
        if (now_ms - self.at).abs() > UPLOAD_FRESH_MS || last_at.is_some_and(|last| self.at <= last) {
            return Err(PrivacyError::StaleUpload);
        }
        let held_list = held.and_then(|held| held.verified_for(&self.account));
        let (list, newer) = match &self.list {
            Some(given) => {
                let verified = given.verified_for(&self.account).ok_or(PrivacyError::BadDeviceList)?;
                match held_list {
                    Some(old) if verified == old => (verified, None),
                    Some(old) if verified.version <= old.version => return Err(PrivacyError::OlderDeviceList),
                    _ => (verified, Some(given.clone())),
                }
            }
            None => (held_list.ok_or(PrivacyError::NoDeviceList)?, None),
        };
        if list.devices.len() > MAX_DEVICES_PER_ACCOUNT {
            return Err(PrivacyError::TooManyDevices);
        }
        let device = list.device(&self.device).ok_or(PrivacyError::UnknownSenderDevice)?;
        let signed = Self::signed_bytes(&self.account, &self.device, &self.list, &self.keys, self.at)?;
        if !device_signature_holds(&device.signing, &signed, &self.sig) {
            return Err(PrivacyError::BadUploadSignature);
        }
        if !self.keys.iter().all(|key| key.offered_by(device)) {
            return Err(PrivacyError::BadOneTimeKey);
        }
        let (fallbacks, one_time_keys): (Vec<OneTimeKey>, Vec<OneTimeKey>) =
            self.keys.iter().cloned().partition(|key| key.fallback);
        if fallbacks.len() > 1 || one_time_keys.len() > ONE_TIME_KEYS_TO_PUBLISH {
            return Err(PrivacyError::TooManyKeys);
        }
        let removed_devices = match (newer.is_some(), held_list) {
            (true, Some(old)) => removed_between(old, list),
            _ => Vec::new(),
        };
        Ok(CheckedUpload { list: newer, removed_devices, one_time_keys, fallback: fallbacks.into_iter().next() })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        decode(bytes)
    }
}

impl ClaimedKeys {
    pub fn checked(self, account: &IdentityKey, held: Option<&SignedDeviceList>) -> Result<(SignedDeviceList, Vec<OneTimeKey>)> {
        let given = self.list.ok_or(PrivacyError::NoDeviceList)?;
        let list = given.verified_for(account).ok_or(PrivacyError::BadDeviceList)?;
        if held.and_then(|held| held.verified_for(account)).is_some_and(|old| old.version > list.version) {
            return Err(PrivacyError::OlderDeviceList);
        }
        let keys = self
            .keys
            .into_iter()
            .filter(|key| list.device(&key.device).is_some_and(|device| key.offered_by(device)))
            .collect();
        Ok((given, keys))
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        decode(bytes)
    }
}

fn removed_between(old: &DeviceList, new: &DeviceList) -> Vec<DeviceKey> {
    old.keys().filter(|key| new.device(key).is_none()).collect()
}
