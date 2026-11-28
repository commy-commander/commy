use commy_core::Signature;
use serde::{Deserialize, Serialize};

use crate::device_list::DeviceRecord;
use crate::keys::{device_signature_holds, signed_message, DeviceKey};

pub const ONE_TIME_KEYS_TO_PUBLISH: usize = 50;

const DEVICE_OFFERS_KEY: &[u8] = b"commy-privacy/device-offers-key/v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneTimeKey {
    pub device: DeviceKey,
    pub key: [u8; 32],
    pub fallback: bool,
    pub sig: Signature,
}

impl OneTimeKey {
    pub(crate) fn offer_message(device: &DeviceKey, key: &[u8; 32], fallback: bool) -> Vec<u8> {
        signed_message(DEVICE_OFFERS_KEY, &[&device.0, key, &[u8::from(fallback)]])
    }

    pub fn offered_by(&self, device: &DeviceRecord) -> bool {
        self.device == device.key
            && device_signature_holds(&device.signing, &Self::offer_message(&self.device, &self.key, self.fallback), &self.sig)
    }
}
