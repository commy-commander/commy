use std::collections::BTreeMap;

use commy_core::{at_rest, IdentityKey};
use serde::{Deserialize, Serialize};
use vodozemac::olm::{Account, AccountPickle, OlmMessage, Session, SessionConfig, SessionPickle};
use vodozemac::Curve25519PublicKey;

use crate::device_list::{DeviceRecord, SignedDeviceList};
use crate::envelope::{Addressed, Envelope, SealedCopy};
use crate::keys::{as_commy_signature, derived_key, DeviceKey};
use crate::one_time_keys::OneTimeKey;
use crate::upload::KeyUpload;
use crate::{decode, encode, open_saved, PrivacyError, Result};

pub const MAX_SESSIONS_PER_DEVICE: usize = 4;

const SAVE_KEY_LABEL: &[u8] = b"commy-privacy/save/v1";
const PICKLE_KEY_LABEL: &[u8] = b"commy-privacy/pickle/v1";
const PREKEY_MESSAGE: usize = 0;
const NORMAL_MESSAGE: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Recipient {
    pub account: IdentityKey,
    pub device: DeviceKey,
}

pub struct LocalDevice {
    account: Account,
    sessions: BTreeMap<DeviceKey, Vec<Session>>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    account: String,
    sessions: Vec<(DeviceKey, Vec<String>)>,
}

impl Default for LocalDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalDevice {
    pub fn new() -> Self {
        Self { account: Account::new(), sessions: BTreeMap::new() }
    }

    pub fn key(&self) -> DeviceKey {
        DeviceKey::of(self.account.curve25519_key())
    }

    pub fn record(&self, account: &IdentityKey, added_ms: i64) -> DeviceRecord {
        let key = self.key();
        let signing = *self.account.ed25519_key().as_bytes();
        let joined_sig = as_commy_signature(self.account.sign(DeviceRecord::join_message(account, &key, &signing)));
        DeviceRecord { key, signing, added_ms, joined_sig }
    }

    pub fn fresh_one_time_keys(&mut self, count: usize) -> Vec<OneTimeKey> {
        let count = count.min(self.account.max_number_of_one_time_keys());
        if count > 0 {
            self.account.generate_one_time_keys(count);
        }
        let mut offered: Vec<OneTimeKey> = self
            .account
            .one_time_keys()
            .values()
            .map(|key| self.offer(key, false))
            .chain(self.account.fallback_key().values().map(|key| self.offer(key, true)))
            .collect();
        offered.sort_by_key(|offer| (offer.fallback, offer.key));
        self.account.mark_keys_as_published();
        offered
    }

    pub fn fresh_fallback_key(&mut self) -> Vec<OneTimeKey> {
        self.account.generate_fallback_key();
        self.fresh_one_time_keys(0)
    }

    pub fn upload(&self, account: &IdentityKey, list: Option<SignedDeviceList>, keys: Vec<OneTimeKey>, at: i64) -> Result<KeyUpload> {
        let device = self.key();
        let signed = KeyUpload::signed_bytes(account, &device, &list, &keys, at)?;
        let sig = as_commy_signature(self.account.sign(signed));
        Ok(KeyUpload { account: *account, device, list, keys, at, sig })
    }

    pub fn has_session_with(&self, device: &DeviceKey) -> bool {
        self.sessions.get(device).is_some_and(|sessions| !sessions.is_empty())
    }

    pub fn needs_keys(&self, to: &[Recipient]) -> Vec<DeviceKey> {
        let mut missing: Vec<DeviceKey> = to
            .iter()
            .map(|recipient| recipient.device)
            .filter(|device| *device != self.key() && !self.has_session_with(device))
            .collect();
        missing.sort();
        missing.dedup();
        missing
    }

    pub fn start_session(&mut self, theirs: &SignedDeviceList, key: &OneTimeKey) -> Result<()> {
        let list = theirs.verified().ok_or(PrivacyError::BadDeviceList)?;
        let device = list.device(&key.device).ok_or(PrivacyError::UnknownSenderDevice)?;
        if !key.offered_by(device) {
            return Err(PrivacyError::BadOneTimeKey);
        }
        let session = self
            .account
            .create_outbound_session(
                SessionConfig::version_1(),
                device.key.curve(),
                Curve25519PublicKey::from_bytes(key.key),
            )
            .map_err(|_| PrivacyError::BadOneTimeKey)?;
        self.keep(device.key, session);
        Ok(())
    }

    pub fn seal(&mut self, me: &IdentityKey, to: &[Recipient], body: &[u8]) -> Result<Envelope> {
        let missing = self.needs_keys(to);
        if !missing.is_empty() {
            return Err(PrivacyError::NeedsKeys(missing));
        }
        let from_device = self.key();
        let mut recipients: Vec<Recipient> = to.iter().copied().filter(|recipient| recipient.device != from_device).collect();
        recipients.sort();
        recipients.dedup_by_key(|recipient| recipient.device);
        let mut copies = Vec::with_capacity(recipients.len());
        for recipient in recipients {
            let addressed = Addressed {
                from_account: *me,
                from_device,
                to_account: recipient.account,
                to_device: recipient.device,
                body: body.to_vec(),
            };
            let plain = encode(&addressed)?;
            let session = self
                .sessions
                .get_mut(&recipient.device)
                .and_then(|sessions| sessions.first_mut())
                .ok_or_else(|| PrivacyError::NeedsKeys(vec![recipient.device]))?;
            let message = session.encrypt(plain).map_err(|_| PrivacyError::Encoding)?;
            let (kind, body) = message.to_parts();
            copies.push(SealedCopy { to_device: recipient.device, prekey: kind == PREKEY_MESSAGE, body });
        }
        Ok(Envelope { from_account: *me, from_device, copies })
    }

    pub fn open(&mut self, me: &IdentityKey, sender: &SignedDeviceList, envelope: &Envelope) -> Result<Vec<u8>> {
        let list = sender.verified_for(&envelope.from_account).ok_or(PrivacyError::BadDeviceList)?;
        list.device(&envelope.from_device).ok_or(PrivacyError::UnknownSenderDevice)?;
        let copy = envelope.copy_for(&self.key()).ok_or(PrivacyError::NoCopyForThisDevice)?;
        let kind = if copy.prekey { PREKEY_MESSAGE } else { NORMAL_MESSAGE };
        let message = OlmMessage::from_parts(kind, &copy.body).map_err(|_| PrivacyError::Unreadable)?;
        let plain = self.decrypt_from(envelope.from_device, &message)?;
        let addressed: Addressed = decode(&plain)?;
        let meant_for_us = addressed.from_account == envelope.from_account
            && addressed.from_device == envelope.from_device
            && addressed.to_account == *me
            && addressed.to_device == self.key();
        if !meant_for_us {
            return Err(PrivacyError::Misaddressed);
        }
        Ok(addressed.body)
    }

    pub fn forget_device(&mut self, device: &DeviceKey) {
        self.sessions.remove(device);
    }

    pub fn save(&self, base_key: &[u8; 32]) -> Result<Vec<u8>> {
        let pickle_key = derived_key(base_key, PICKLE_KEY_LABEL);
        let saved = Saved {
            account: self.account.pickle().encrypt(&pickle_key),
            sessions: self
                .sessions
                .iter()
                .map(|(device, sessions)| {
                    (*device, sessions.iter().map(|session| session.pickle().encrypt(&pickle_key)).collect())
                })
                .collect(),
        };
        Ok(at_rest::seal_with(&derived_key(base_key, SAVE_KEY_LABEL), &encode(&saved)?))
    }

    pub fn load(bytes: &[u8], base_key: &[u8; 32]) -> Result<Self> {
        let saved: Saved = open_saved(bytes, &derived_key(base_key, SAVE_KEY_LABEL))?;
        let pickle_key = derived_key(base_key, PICKLE_KEY_LABEL);
        let account = AccountPickle::from_encrypted(&saved.account, &pickle_key).map_err(|_| PrivacyError::BadSave)?;
        let mut sessions = BTreeMap::new();
        for (device, pickles) in saved.sessions {
            let restored = pickles
                .iter()
                .map(|pickle| SessionPickle::from_encrypted(pickle, &pickle_key).map(Session::from_pickle))
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|_| PrivacyError::BadSave)?;
            sessions.insert(device, restored);
        }
        Ok(Self { account: Account::from_pickle(account), sessions })
    }

    fn offer(&self, key: &Curve25519PublicKey, fallback: bool) -> OneTimeKey {
        let device = self.key();
        let key = key.to_bytes();
        let sig = as_commy_signature(self.account.sign(OneTimeKey::offer_message(&device, &key, fallback)));
        OneTimeKey { device, key, fallback, sig }
    }

    fn decrypt_from(&mut self, device: DeviceKey, message: &OlmMessage) -> Result<Vec<u8>> {
        if let OlmMessage::PreKey(prekey) = message {
            let session_id = prekey.session_id();
            let known = self
                .sessions
                .get(&device)
                .and_then(|sessions| sessions.iter().position(|session| session.session_id() == session_id));
            if known.is_none() {
                let created = self
                    .account
                    .create_inbound_session(SessionConfig::version_1(), device.curve(), prekey)
                    .map_err(|_| PrivacyError::Unreadable)?;
                self.keep(device, created.session);
                return Ok(created.plaintext);
            }
        }
        let sessions = self.sessions.get_mut(&device).ok_or(PrivacyError::Unreadable)?;
        let (index, plain) = sessions
            .iter_mut()
            .enumerate()
            .find_map(|(index, session)| session.decrypt(message).ok().map(|plain| (index, plain)))
            .ok_or(PrivacyError::Unreadable)?;
        let used = sessions.remove(index);
        sessions.insert(0, used);
        Ok(plain)
    }

    fn keep(&mut self, device: DeviceKey, session: Session) {
        let sessions = self.sessions.entry(device).or_default();
        sessions.insert(0, session);
        sessions.truncate(MAX_SESSIONS_PER_DEVICE);
    }
}
