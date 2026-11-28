use std::collections::{BTreeMap, BTreeSet};

use commy_core::{at_rest, IdentityKey, ServerId};
use serde::{Deserialize, Serialize};
use vodozemac::megolm::{
    GroupSession, GroupSessionPickle, InboundGroupSession, InboundGroupSessionPickle, MegolmMessage,
    SessionConfig, SessionKey,
};

use crate::keys::{derived_key, DeviceKey};
use crate::{decode, encode, open_saved, PrivacyError, Result};

pub const SENDER_KEY_MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const SENDER_KEY_MAX_MESSAGES: u32 = 1000;

const OUTBOUND_SAVE_LABEL: &[u8] = b"commy-privacy/outbound-sender-key/v1";
const INBOUND_SAVE_LABEL: &[u8] = b"commy-privacy/inbound-sender-keys/v1";
const PICKLE_KEY_LABEL: &[u8] = b"commy-privacy/sender-key-pickle/v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenderKeyShare {
    pub group: ServerId,
    pub session_id: String,
    pub key: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupSealed {
    pub group: ServerId,
    pub from_account: IdentityKey,
    pub from_device: DeviceKey,
    pub session_id: String,
    pub body: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct GroupAddressed {
    group: ServerId,
    from_account: IdentityKey,
    from_device: DeviceKey,
    body: Vec<u8>,
}

pub struct OutboundSenderKey {
    group: ServerId,
    session: GroupSession,
    created_ms: i64,
    sent: u32,
    shared_with: BTreeSet<DeviceKey>,
}

#[derive(Serialize, Deserialize)]
struct SavedOutbound {
    group: ServerId,
    session: String,
    created_ms: i64,
    sent: u32,
    shared_with: Vec<DeviceKey>,
}

struct Received {
    from_account: IdentityKey,
    session: InboundGroupSession,
}

#[derive(Default)]
pub struct InboundSenderKeys {
    keys: BTreeMap<(ServerId, DeviceKey, String), Received>,
}

#[derive(Serialize, Deserialize)]
struct SavedInbound {
    keys: Vec<(ServerId, DeviceKey, String, IdentityKey, String)>,
}

impl SenderKeyShare {
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        decode(bytes)
    }
}

impl GroupSealed {
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        encode(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        decode(bytes)
    }
}

impl OutboundSenderKey {
    pub fn new(group: ServerId, now_ms: i64) -> Self {
        Self {
            group,
            session: GroupSession::new(SessionConfig::version_1()),
            created_ms: now_ms,
            sent: 0,
            shared_with: BTreeSet::new(),
        }
    }

    pub fn group(&self) -> ServerId {
        self.group
    }

    pub fn session_id(&self) -> String {
        self.session.session_id()
    }

    pub fn share(&self) -> SenderKeyShare {
        SenderKeyShare { group: self.group, session_id: self.session_id(), key: self.session.session_key().to_bytes() }
    }

    pub fn not_shared_with(&self, devices: impl IntoIterator<Item = DeviceKey>) -> Vec<DeviceKey> {
        let mut missing: Vec<DeviceKey> = devices.into_iter().filter(|device| !self.shared_with.contains(device)).collect();
        missing.sort();
        missing.dedup();
        missing
    }

    pub fn mark_shared(&mut self, devices: impl IntoIterator<Item = DeviceKey>) {
        self.shared_with.extend(devices);
    }

    pub fn is_worn_out(&self, now_ms: i64) -> bool {
        now_ms - self.created_ms >= SENDER_KEY_MAX_AGE_MS || self.sent >= SENDER_KEY_MAX_MESSAGES
    }

    pub fn must_replace(&self, now_ms: i64, member_devices: &[DeviceKey]) -> bool {
        self.is_worn_out(now_ms) || self.shared_with.iter().any(|device| !member_devices.contains(device))
    }

    pub fn seal(&mut self, from_account: &IdentityKey, from_device: &DeviceKey, body: &[u8]) -> Result<GroupSealed> {
        let addressed = GroupAddressed {
            group: self.group,
            from_account: *from_account,
            from_device: *from_device,
            body: body.to_vec(),
        };
        let message = self.session.encrypt(encode(&addressed)?);
        self.sent = self.sent.saturating_add(1);
        Ok(GroupSealed {
            group: self.group,
            from_account: *from_account,
            from_device: *from_device,
            session_id: self.session_id(),
            body: message.to_bytes(),
        })
    }

    pub fn save(&self, base_key: &[u8; 32]) -> Result<Vec<u8>> {
        let saved = SavedOutbound {
            group: self.group,
            session: self.session.pickle().encrypt(&derived_key(base_key, PICKLE_KEY_LABEL)),
            created_ms: self.created_ms,
            sent: self.sent,
            shared_with: self.shared_with.iter().copied().collect(),
        };
        Ok(at_rest::seal_with(&derived_key(base_key, OUTBOUND_SAVE_LABEL), &encode(&saved)?))
    }

    pub fn load(bytes: &[u8], base_key: &[u8; 32]) -> Result<Self> {
        let saved: SavedOutbound = open_saved(bytes, &derived_key(base_key, OUTBOUND_SAVE_LABEL))?;
        let pickle = GroupSessionPickle::from_encrypted(&saved.session, &derived_key(base_key, PICKLE_KEY_LABEL))
            .map_err(|_| PrivacyError::BadSave)?;
        Ok(Self {
            group: saved.group,
            session: GroupSession::from_pickle(pickle),
            created_ms: saved.created_ms,
            sent: saved.sent,
            shared_with: saved.shared_with.into_iter().collect(),
        })
    }
}

impl InboundSenderKeys {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn accept(&mut self, from_account: &IdentityKey, from_device: &DeviceKey, share: &SenderKeyShare) -> Result<()> {
        let key = SessionKey::from_bytes(&share.key).map_err(|_| PrivacyError::Unreadable)?;
        let mut session = InboundGroupSession::new(&key, SessionConfig::version_1());
        if session.session_id() != share.session_id {
            return Err(PrivacyError::Misaddressed);
        }
        let slot = (share.group, *from_device, share.session_id.clone());
        match self.keys.get_mut(&slot) {
            Some(held) if held.from_account != *from_account => Err(PrivacyError::Misaddressed),
            Some(held) => {
                if let Some(merged) = held.session.merge(&mut session) {
                    held.session = merged;
                }
                Ok(())
            }
            None => {
                self.keys.insert(slot, Received { from_account: *from_account, session });
                Ok(())
            }
        }
    }

    pub fn holds(&self, group: &ServerId, from_device: &DeviceKey, session_id: &str) -> bool {
        self.keys.contains_key(&(*group, *from_device, session_id.to_string()))
    }

    pub fn open(&mut self, sealed: &GroupSealed) -> Result<Vec<u8>> {
        let slot = (sealed.group, sealed.from_device, sealed.session_id.clone());
        let held = self.keys.get_mut(&slot).ok_or(PrivacyError::UnknownSenderKey)?;
        if held.from_account != sealed.from_account {
            return Err(PrivacyError::Misaddressed);
        }
        let message = MegolmMessage::from_bytes(&sealed.body).map_err(|_| PrivacyError::Unreadable)?;
        let plain = held.session.decrypt(&message).map_err(|_| PrivacyError::Unreadable)?.plaintext;
        let addressed: GroupAddressed = decode(&plain)?;
        let matches = addressed.group == sealed.group
            && addressed.from_account == sealed.from_account
            && addressed.from_device == sealed.from_device;
        if !matches {
            return Err(PrivacyError::Misaddressed);
        }
        Ok(addressed.body)
    }

    pub fn forget_device(&mut self, device: &DeviceKey) {
        self.keys.retain(|(_, from_device, _), _| from_device != device);
    }

    pub fn forget_group(&mut self, group: &ServerId) {
        self.keys.retain(|(held_group, _, _), _| held_group != group);
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn save(&self, base_key: &[u8; 32]) -> Result<Vec<u8>> {
        let pickle_key = derived_key(base_key, PICKLE_KEY_LABEL);
        let saved = SavedInbound {
            keys: self
                .keys
                .iter()
                .map(|((group, device, session_id), held)| {
                    (*group, *device, session_id.clone(), held.from_account, held.session.pickle().encrypt(&pickle_key))
                })
                .collect(),
        };
        Ok(at_rest::seal_with(&derived_key(base_key, INBOUND_SAVE_LABEL), &encode(&saved)?))
    }

    pub fn load(bytes: &[u8], base_key: &[u8; 32]) -> Result<Self> {
        let saved: SavedInbound = open_saved(bytes, &derived_key(base_key, INBOUND_SAVE_LABEL))?;
        let pickle_key = derived_key(base_key, PICKLE_KEY_LABEL);
        let mut keys = BTreeMap::new();
        for (group, device, session_id, from_account, pickle) in saved.keys {
            let pickle = InboundGroupSessionPickle::from_encrypted(&pickle, &pickle_key).map_err(|_| PrivacyError::BadSave)?;
            keys.insert(
                (group, device, session_id),
                Received { from_account, session: InboundGroupSession::from_pickle(pickle) },
            );
        }
        Ok(Self { keys })
    }
}
