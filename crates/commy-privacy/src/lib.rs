mod device;
mod device_list;
mod envelope;
mod keys;
mod one_time_keys;
mod sender_key;
mod upload;

pub use device::{LocalDevice, Recipient, MAX_SESSIONS_PER_DEVICE};
pub use device_list::{DeviceList, DeviceRecord, SignedDeviceList};
pub use envelope::{Envelope, SealedCopy};
pub use keys::{save_key_for, DeviceKey};
pub use one_time_keys::{OneTimeKey, ONE_TIME_KEYS_TO_PUBLISH};
pub use sender_key::{
    GroupSealed, InboundSenderKeys, OutboundSenderKey, SenderKeyShare, SENDER_KEY_MAX_AGE_MS,
    SENDER_KEY_MAX_MESSAGES,
};
pub use upload::{CheckedUpload, ClaimedKeys, KeyUpload, MAX_DEVICES_PER_ACCOUNT, UPLOAD_FRESH_MS};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrivacyError {
    #[error("these devices need a one-time key before a message can be sealed for them")]
    NeedsKeys(Vec<DeviceKey>),
    #[error("the one-time key is not signed by the device it claims to be from")]
    BadOneTimeKey,
    #[error("the device list is not signed by its account")]
    BadDeviceList,
    #[error("the sender's device is not on the sender's device list")]
    UnknownSenderDevice,
    #[error("the message holds no copy for this device")]
    NoCopyForThisDevice,
    #[error("the message could not be opened")]
    Unreadable,
    #[error("the message names a different sender or recipient than the session")]
    Misaddressed,
    #[error("no sender key with that id came from that device")]
    UnknownSenderKey,
    #[error("saved keys could not be read with this key")]
    BadSave,
    #[error("the key upload is too old or was already taken")]
    StaleUpload,
    #[error("the device list is older than the one already held")]
    OlderDeviceList,
    #[error("no device list is held for this account yet")]
    NoDeviceList,
    #[error("the account lists more devices than allowed")]
    TooManyDevices,
    #[error("the key upload is not signed by its device")]
    BadUploadSignature,
    #[error("the key upload carries more keys than allowed")]
    TooManyKeys,
    #[error("the value could not be encoded")]
    Encoding,
}

pub type Result<T> = std::result::Result<T, PrivacyError>;

pub(crate) fn encode<T: serde::Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    commy_core::wire_layout::encode(value).map_err(|_| PrivacyError::Encoding)
}

pub(crate) fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    commy_core::wire_layout::decode(bytes).map_err(|_| PrivacyError::Unreadable)
}

pub(crate) fn open_saved<T: serde::de::DeserializeOwned>(bytes: &[u8], save_key: &[u8; 32]) -> Result<T> {
    if !commy_core::at_rest::is_sealed(bytes) {
        return Err(PrivacyError::BadSave);
    }
    let plain = commy_core::at_rest::open_with(Some(save_key), bytes.to_vec()).map_err(|_| PrivacyError::BadSave)?;
    decode(&plain).map_err(|_| PrivacyError::BadSave)
}
