use std::collections::{BTreeSet, HashMap};

use commy_core::{DmAction, DmMessage, Identity, IdentityKey, ServerId};
use commy_privacy::{
    ClaimedKeys, DeviceKey, DeviceList, Envelope, InboundSenderKeys, KeyUpload, LocalDevice, OneTimeKey, OutboundSenderKey,
    PrivacyError, Recipient, SignedDeviceList, MAX_DEVICES_PER_ACCOUNT, ONE_TIME_KEYS_TO_PUBLISH,
};
use serde::{Deserialize, Serialize};

use crate::dm::DmEnvelope;
use crate::private_backup::{BackupDue, BackupState};

pub const PRIVATE_PLACEHOLDER: &str = "This message is private. Update Commy on this device to read it.";
pub const HIDDEN_REACTION: &str = "🔒";
pub const OFFERED: bool = false;
pub const HIDDEN_STATE: &str = "hidden";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Privacy {
    Plain,
    Private,
    WaitingForThem,
    WaitingForUs,
    OlderApp,
}

impl Privacy {
    pub fn sends_plainly(self) -> bool {
        matches!(self, Privacy::Plain | Privacy::OlderApp)
    }
}

pub fn privacy(mine: Option<&DeviceList>, theirs: Option<&DeviceList>) -> Privacy {
    let wanted = mine.is_some_and(|list| list.private_dms) || theirs.is_some_and(|list| list.private_dms);
    match (wanted, mine, theirs) {
        (false, _, _) => Privacy::Plain,
        (true, _, None) => Privacy::OlderApp,
        (true, None, Some(_)) => Privacy::WaitingForUs,
        (true, Some(_), Some(_)) => Privacy::Private,
    }
}

pub fn is_private(message: &DmMessage) -> bool {
    !message.private_copy.is_empty()
}

pub fn recipients(mine: &DeviceList, theirs: &DeviceList) -> Vec<Recipient> {
    let devices_of = |list: &DeviceList| list.devices.iter().map(|device| Recipient { account: list.account, device: device.key }).collect::<Vec<_>>();
    let mut all = devices_of(mine);
    if theirs.account != mine.account {
        all.extend(devices_of(theirs));
    }
    all
}

pub fn seal(device: &mut LocalDevice, identity: &Identity, node: &str, to: &[Recipient], envelope: &DmEnvelope) -> Result<DmEnvelope, PrivacyError> {
    let inner = &envelope.message;
    let plain = commy_core::wire_layout::encode(inner).map_err(|_| PrivacyError::Encoding)?;
    let sealed = device.seal(&identity.public(), to, &plain)?;
    let mut outer = DmMessage {
        id: inner.id,
        created_at: inner.created_at,
        action: shown_to_older_apps(&inner.action),
        ..DmMessage::new(inner.from, inner.to, placeholder_for(&inner.action))
    };
    outer.sign(node, identity);
    outer.private_copy = sealed.to_bytes()?;
    Ok(DmEnvelope { message: outer, sender: envelope.sender.clone(), note: envelope.note.clone() })
}

pub fn open(device: &mut LocalDevice, me: &IdentityKey, sender_list: &SignedDeviceList, outer: &DmEnvelope) -> Result<DmEnvelope, PrivacyError> {
    let sender_key = outer.sender.identity.ok_or(PrivacyError::BadDeviceList)?;
    let sealed = Envelope::from_bytes(&outer.message.private_copy)?;
    if sealed.from_account != sender_key {
        return Err(PrivacyError::Misaddressed);
    }
    let plain = device.open(me, sender_list, &sealed)?;
    let inner: DmMessage = commy_core::wire_layout::decode(&plain).map_err(|_| PrivacyError::Unreadable)?;
    let fits = inner.id == outer.message.id
        && inner.from == outer.message.from
        && inner.to == outer.message.to
        && !is_private(&inner)
        && inner.verify(&sender_key);
    if !fits {
        return Err(PrivacyError::Misaddressed);
    }
    Ok(DmEnvelope { message: inner, sender: outer.sender.clone(), note: outer.note.clone() })
}

fn shown_to_older_apps(action: &DmAction) -> DmAction {
    match action {
        DmAction::React { target, active, .. } => DmAction::React { target: *target, emoji: HIDDEN_REACTION.to_string(), active: *active },
        other => other.clone(),
    }
}

fn placeholder_for(action: &DmAction) -> &'static str {
    match action {
        DmAction::Post | DmAction::Edit { .. } => PRIVATE_PLACEHOLDER,
        _ => "",
    }
}

pub fn save_key(identity: &Identity) -> [u8; 32] {
    commy_privacy::save_key_for(&identity.to_bytes())
}

pub const REFILL_BELOW: u32 = 20;
pub const REPUBLISH_EVERY_MS: i64 = 6 * 60 * 60 * 1000;
pub const FALLBACK_EVERY_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const PARTNER_FRESH_MS: i64 = 60 * 60 * 1000;
pub const PUBLISH_RETRY_FIRST_MS: i64 = 60 * 1000;
pub const PUBLISH_RETRY_LONGEST_MS: i64 = 60 * 60 * 1000;

pub fn publish_retry_wait_ms(failures_before: u32) -> i64 {
    PUBLISH_RETRY_FIRST_MS.saturating_mul(1_i64 << failures_before.min(20)).min(PUBLISH_RETRY_LONGEST_MS)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    Plain(DmEnvelope),
    Private(DmEnvelope),
    NeedsList(IdentityKey),
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    list: Option<SignedDeviceList>,
    checked_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingUpload {
    pub upload: KeyUpload,
    list: Option<SignedDeviceList>,
    with_fallback: bool,
}

pub struct Keeper {
    pub(crate) me: IdentityKey,
    pub(crate) device: LocalDevice,
    pub(crate) own: Option<SignedDeviceList>,
    partners: HashMap<IdentityKey, Known>,
    left: Option<u32>,
    published_ms: Option<i64>,
    fallback_ms: Option<i64>,
    wanted: Option<bool>,
    copied_to: BTreeSet<DeviceKey>,
    backup: Option<BackupState>,
    pub(crate) group_out: HashMap<ServerId, OutboundSenderKey>,
    pub(crate) group_in: InboundSenderKeys,
    own_checked: bool,
    publish_failures: u32,
    publish_retry_at_ms: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct SavedKeeper {
    me: IdentityKey,
    device: Vec<u8>,
    own: Option<SignedDeviceList>,
    partners: Vec<(IdentityKey, Known)>,
    left: Option<u32>,
    published_ms: Option<i64>,
    fallback_ms: Option<i64>,
    wanted: Option<bool>,
    copied_to: BTreeSet<DeviceKey>,
    backup: Option<BackupState>,
    #[serde(default, with = "commy_core::wire_layout::later::keeper_group_out")]
    group_out: Vec<Vec<u8>>,
    #[serde(default, with = "commy_core::wire_layout::later::keeper_group_in")]
    group_in: Vec<u8>,
}

impl Keeper {
    pub fn new(me: IdentityKey) -> Self {
        Self {
            me,
            device: LocalDevice::new(),
            own: None,
            partners: HashMap::new(),
            left: None,
            published_ms: None,
            fallback_ms: None,
            wanted: None,
            copied_to: BTreeSet::new(),
            backup: None,
            group_out: HashMap::new(),
            group_in: InboundSenderKeys::new(),
            own_checked: false,
            publish_failures: 0,
            publish_retry_at_ms: None,
        }
    }

    pub fn me(&self) -> IdentityKey {
        self.me
    }

    pub fn device_key(&self) -> DeviceKey {
        self.device.key()
    }

    pub fn own_list(&self) -> Option<&SignedDeviceList> {
        self.own.as_ref()
    }

    pub fn private_on(&self) -> bool {
        self.own_setting().unwrap_or(false)
    }

    pub fn own_setting(&self) -> Option<bool> {
        self.wanted
            .or_else(|| self.own.as_ref().map(|own| own.list.private_dms))
            .or(self.own_checked.then_some(false))
    }

    pub fn own_known(&self) -> bool {
        self.own_setting().is_some()
    }

    pub fn partner_known(&self, partner: &IdentityKey) -> bool {
        *partner == self.me || self.partners.contains_key(partner)
    }

    pub fn set_private(&mut self, on: bool) {
        self.wanted = Some(on);
        self.publish_retry_at_ms = None;
    }

    pub fn publish_due(&self, now_ms: i64) -> bool {
        if self.publish_retry_at_ms.is_some_and(|at| now_ms < at) {
            return false;
        }
        self.wanted.is_some_and(|on| self.own.as_ref().is_none_or(|own| own.list.private_dms != on))
            || self.own.as_ref().is_none_or(|own| own.list.device(&self.device_key()).is_none())
            || self.left.is_none_or(|left| left < REFILL_BELOW)
            || self.published_ms.is_none_or(|at| now_ms - at >= REPUBLISH_EVERY_MS)
            || self.fallback_due(now_ms)
    }

    pub fn upload(&mut self, identity: &Identity, fetched: Option<&[u8]>, now_ms: i64) -> Result<PendingUpload, PrivacyError> {
        if identity.public() != self.me {
            return Err(PrivacyError::BadDeviceList);
        }
        let on_service = fetched
            .and_then(|found| ClaimedKeys::from_bytes(found).ok())
            .and_then(|claimed| claimed.checked(&self.me, None).ok())
            .map(|(list, _)| list);
        let newest = newest(self.own.clone(), on_service.clone());
        let record = self.device.record(&self.me, now_ms);
        let mine = record.key;
        let mut next = match &newest {
            Some(held) if held.list.device(&mine).is_some() => held.list.clone(),
            Some(held) => held.list.with_device(record).trimmed_to(MAX_DEVICES_PER_ACCOUNT, &mine),
            None => DeviceList::first(self.me, record),
        };
        if let Some(on) = self.wanted.filter(|on| *on != next.private_dms) {
            next = next.with_private_dms(on);
        }
        let list = match &newest {
            Some(held) if held.list == next && on_service.as_ref() == Some(held) => None,
            Some(held) if held.list == next => Some(held.clone()),
            _ => Some(next.sign(identity)?),
        };
        let mut keys = match self.left {
            Some(left) if left >= REFILL_BELOW => Vec::new(),
            Some(left) => self.device.fresh_one_time_keys(ONE_TIME_KEYS_TO_PUBLISH.saturating_sub(left as usize)),
            None => self.device.fresh_one_time_keys(ONE_TIME_KEYS_TO_PUBLISH),
        };
        let with_fallback = self.fallback_due(now_ms);
        if with_fallback {
            keys.extend(self.device.fresh_fallback_key());
        }
        let upload = self.device.upload(&self.me, list.clone(), keys, now_ms)?;
        Ok(PendingUpload { upload, list, with_fallback })
    }

    pub fn published(&mut self, pending: PendingUpload, left: u32, now_ms: i64) {
        if let Some(list) = pending.list {
            if self.wanted == Some(list.list.private_dms) {
                self.wanted = None;
            }
            self.own = Some(list);
        }
        self.own_checked = true;
        self.left = Some(left);
        self.published_ms = Some(now_ms);
        self.publish_failures = 0;
        self.publish_retry_at_ms = None;
        if pending.with_fallback {
            self.fallback_ms = Some(now_ms);
        }
    }

    pub fn publish_failed(&mut self, now_ms: i64) -> i64 {
        let wait = publish_retry_wait_ms(self.publish_failures);
        self.publish_failures = self.publish_failures.saturating_add(1);
        self.publish_retry_at_ms = Some(now_ms.saturating_add(wait));
        wait
    }

    fn fallback_due(&self, now_ms: i64) -> bool {
        self.fallback_ms.is_none_or(|at| now_ms - at >= FALLBACK_EVERY_MS)
    }

    pub fn partner_list(&self, partner: &IdentityKey) -> Option<&SignedDeviceList> {
        self.partners.get(partner).and_then(|known| known.list.as_ref())
    }

    pub fn partner_needs_refresh(&self, partner: &IdentityKey, now_ms: i64) -> bool {
        self.partners.get(partner).is_none_or(|known| now_ms - known.checked_ms >= PARTNER_FRESH_MS)
    }

    pub fn note_claimed(&mut self, account: &IdentityKey, found: Option<&[u8]>, now_ms: i64) -> Vec<OneTimeKey> {
        let held = if *account == self.me { self.own.clone() } else { self.partner_list(account).cloned() };
        let checked = found.map(|found| ClaimedKeys::from_bytes(found).and_then(|claimed| claimed.checked(account, held.as_ref())));
        let answered = !matches!(checked, Some(Err(_)));
        let (list, keys) = match checked {
            Some(Ok((list, keys))) => (Some(list), keys),
            Some(Err(_)) | None => (held, Vec::new()),
        };
        if *account == self.me {
            if list.is_some() {
                self.own = newest(self.own.take(), list);
            }
            self.own_checked |= answered;
        } else if answered || self.partners.contains_key(account) {
            self.partners.insert(*account, Known { list, checked_ms: now_ms });
        }
        keys
    }

    pub fn start_sessions(&mut self, account: &IdentityKey, keys: &[OneTimeKey]) -> usize {
        let list = if *account == self.me { self.own.clone() } else { self.partner_list(account).cloned() };
        let Some(list) = list else { return 0 };
        keys.iter().filter(|key| self.device.start_session(&list, key).is_ok()).count()
    }

    pub fn privacy_with(&self, partner: &IdentityKey) -> Privacy {
        let Some(mine) = self.own_setting() else { return Privacy::WaitingForUs };
        if !self.partner_known(partner) {
            return Privacy::WaitingForThem;
        }
        let theirs = self.partner_list(partner).map(|list| &list.list);
        let wanted = mine || theirs.is_some_and(|list| list.private_dms);
        match (wanted, self.own.is_some(), theirs.is_some() || *partner == self.me) {
            (false, _, _) => Privacy::Plain,
            (true, _, false) => Privacy::OlderApp,
            (true, false, true) => Privacy::WaitingForUs,
            (true, true, true) => Privacy::Private,
        }
    }

    pub fn partner_checked_ms(&self, partner: &IdentityKey) -> Option<i64> {
        self.partners.get(partner).map(|known| known.checked_ms)
    }

    pub fn missing_sessions(&self, partner: &IdentityKey) -> (Vec<DeviceKey>, Vec<DeviceKey>) {
        let missing = |list: Option<&SignedDeviceList>| {
            list.map(|list| self.device.needs_keys(&list.list.devices.iter().map(|d| Recipient { account: list.list.account, device: d.key }).collect::<Vec<_>>()))
                .unwrap_or_default()
        };
        let own = missing(self.own.as_ref());
        let theirs = if *partner == self.me { Vec::new() } else { missing(self.partner_list(partner)) };
        (own, theirs)
    }

    pub fn seal(&mut self, identity: &Identity, node: &str, partner: &IdentityKey, envelope: &DmEnvelope) -> Result<DmEnvelope, PrivacyError> {
        let own = self.own.clone().ok_or(PrivacyError::NoDeviceList)?;
        let theirs = if *partner == self.me { own.clone() } else { self.partner_list(partner).cloned().ok_or(PrivacyError::NoDeviceList)? };
        let reachable: Vec<Recipient> = recipients(&own.list, &theirs.list)
            .into_iter()
            .filter(|recipient| recipient.device == self.device_key() || self.device.has_session_with(&recipient.device))
            .collect();
        let reaches_them = *partner == self.me || reachable.iter().any(|recipient| recipient.account == *partner);
        if !reaches_them {
            return Err(PrivacyError::NeedsKeys(theirs.list.keys().collect()));
        }
        seal(&mut self.device, identity, node, &reachable, envelope)
    }

    pub fn open(&mut self, envelope: &DmEnvelope) -> Opened {
        if !is_private(&envelope.message) {
            return Opened::Plain(envelope.clone());
        }
        let Some(sender) = envelope.sender.identity else { return Opened::Unreadable };
        let Ok(sealed) = Envelope::from_bytes(&envelope.message.private_copy) else { return Opened::Unreadable };
        let list = if sender == self.me { self.own.clone() } else { self.partner_list(&sender).cloned() };
        let Some(list) = list.filter(|list| list.list.device(&sealed.from_device).is_some()) else {
            return Opened::NeedsList(sender);
        };
        match open(&mut self.device, &self.me, &list, envelope) {
            Ok(inner) => Opened::Private(inner),
            Err(_) => Opened::Unreadable,
        }
    }

    pub fn copy_targets(&self) -> Vec<DeviceKey> {
        let Some(own) = self.own.as_ref() else { return Vec::new() };
        let me = self.device_key();
        let Some(mine) = own.list.device(&me) else { return Vec::new() };
        own.list
            .devices
            .iter()
            .filter(|device| device.key != me && device.added_ms > mine.added_ms)
            .filter(|device| !self.copied_to.contains(&device.key) && self.device.has_session_with(&device.key))
            .map(|device| device.key)
            .collect()
    }

    pub fn backup(&self) -> Option<&BackupState> {
        self.backup.as_ref()
    }

    pub fn set_backup(&mut self, backup: Option<BackupState>) {
        self.backup = backup;
    }

    pub fn backup_due(&self, now_ms: i64) -> BackupDue {
        self.backup.as_ref().map_or(BackupDue::Nothing, |backup| backup.due(now_ms))
    }

    pub fn backup_written(&mut self, due: BackupDue, now_ms: i64) {
        if let Some(backup) = self.backup.as_mut() {
            backup.written(due, now_ms);
        }
    }

    pub fn mark_copied(&mut self, device: DeviceKey) {
        self.copied_to.insert(device);
    }

    pub fn seal_for_own_device(&mut self, device: DeviceKey, plain: &[u8]) -> Result<Vec<u8>, PrivacyError> {
        let own = self.own.as_ref().ok_or(PrivacyError::NoDeviceList)?;
        if own.list.device(&device).is_none() || device == self.device_key() {
            return Err(PrivacyError::Misaddressed);
        }
        let to = [Recipient { account: self.me, device }];
        self.device.seal(&self.me, &to, plain)?.to_bytes()
    }

    pub fn open_from_own_device(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let sealed = Envelope::from_bytes(bytes).ok()?;
        if sealed.from_account != self.me || sealed.from_device == self.device_key() {
            return None;
        }
        let own = self.own.clone()?;
        own.list.device(&sealed.from_device)?;
        self.device.open(&self.me, &own, &sealed).ok()
    }

    pub fn save(&self, base_key: &[u8; 32]) -> Result<Vec<u8>, PrivacyError> {
        let saved = SavedKeeper {
            me: self.me,
            device: self.device.save(base_key)?,
            own: self.own.clone(),
            partners: self.partners.iter().map(|(key, known)| (*key, known.clone())).collect(),
            left: self.left,
            published_ms: self.published_ms,
            fallback_ms: self.fallback_ms,
            wanted: self.wanted,
            copied_to: self.copied_to.clone(),
            backup: self.backup.clone(),
            group_out: self.group_out.values().map(|key| key.save(base_key)).collect::<Result<_, _>>()?,
            group_in: if self.group_in.is_empty() { Vec::new() } else { self.group_in.save(base_key)? },
        };
        commy_core::wire_layout::encode(&saved).map_err(|_| PrivacyError::Encoding)
    }

    pub fn load(bytes: &[u8], base_key: &[u8; 32]) -> Result<Self, PrivacyError> {
        let saved: SavedKeeper = commy_core::wire_layout::decode(bytes).map_err(|_| PrivacyError::BadSave)?;
        Ok(Self {
            me: saved.me,
            device: LocalDevice::load(&saved.device, base_key)?,
            own: saved.own,
            partners: saved.partners.into_iter().collect(),
            left: saved.left,
            published_ms: saved.published_ms,
            fallback_ms: saved.fallback_ms,
            wanted: saved.wanted,
            copied_to: saved.copied_to,
            backup: saved.backup,
            group_out: saved
                .group_out
                .iter()
                .filter_map(|bytes| OutboundSenderKey::load(bytes, base_key).ok())
                .map(|key| (key.group(), key))
                .collect(),
            group_in: if saved.group_in.is_empty() { InboundSenderKeys::new() } else { InboundSenderKeys::load(&saved.group_in, base_key)? },
            own_checked: false,
            publish_failures: 0,
            publish_retry_at_ms: None,
        })
    }
}

fn newest(a: Option<SignedDeviceList>, b: Option<SignedDeviceList>) -> Option<SignedDeviceList> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.list.version >= a.list.version { b } else { a }),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use commy_core::{MessageId, UserProfile};

    const NODE: &str = "abababababababababababababababababababababababababababababababab";

    struct Person {
        identity: Identity,
        profile: UserProfile,
        devices: Vec<LocalDevice>,
        list: SignedDeviceList,
    }

    impl Person {
        fn new(name: &str, devices: usize, private_dms: bool) -> Self {
            let identity = Identity::generate();
            let mut profile = UserProfile::new(name);
            profile.identity = Some(identity.public());
            let devices: Vec<LocalDevice> = (0..devices).map(|_| LocalDevice::new()).collect();
            let account = identity.public();
            let mut list = DeviceList::first(account, devices[0].record(&account, 1));
            for device in &devices[1..] {
                list = list.with_device(device.record(&account, 1));
            }
            let list = list.with_private_dms(private_dms).sign(&identity).unwrap();
            Self { identity, profile, devices, list }
        }

        fn signed(&self, to: &Person, message: DmMessage) -> DmEnvelope {
            let mut message = DmMessage { from: self.profile.id, to: to.profile.id, ..message };
            message.sign(NODE, &self.identity);
            DmEnvelope::new(message, self.profile.clone())
        }

        fn post(&self, to: &Person, text: &str) -> DmEnvelope {
            self.signed(to, DmMessage::new(self.profile.id, to.profile.id, text))
        }

        fn sessions_with(&mut self, other: &mut Person) {
            let others: Vec<_> = other.devices.iter_mut().map(|device| device.fresh_one_time_keys(1).remove(0)).collect();
            for key in &others {
                self.devices[0].start_session(&other.list, key).unwrap();
            }
        }

        fn sessions_with_own_devices(&mut self) {
            let keys: Vec<_> = self.devices[1..].iter_mut().map(|device| device.fresh_one_time_keys(1).remove(0)).collect();
            for key in &keys {
                let list = self.list.clone();
                self.devices[0].start_session(&list, key).unwrap();
            }
        }

        fn seal(&mut self, to: &Person, envelope: &DmEnvelope) -> DmEnvelope {
            let recipients = recipients(&self.list.list, &to.list.list);
            seal(&mut self.devices[0], &self.identity, NODE, &recipients, envelope).unwrap()
        }
    }

    #[test]
    fn either_persons_setting_makes_the_conversation_private() {
        let on = Person::new("on", 1, true);
        let off = Person::new("off", 1, false);
        assert_eq!(privacy(Some(&off.list.list), Some(&off.list.list)), Privacy::Plain);
        assert_eq!(privacy(Some(&on.list.list), Some(&off.list.list)), Privacy::Private);
        assert_eq!(privacy(Some(&off.list.list), Some(&on.list.list)), Privacy::Private);
        assert_eq!(privacy(Some(&on.list.list), None), Privacy::OlderApp);
        assert_eq!(privacy(None, Some(&on.list.list)), Privacy::WaitingForUs);
        assert_eq!(privacy(Some(&off.list.list), None), Privacy::Plain);
        assert_eq!(privacy(None, None), Privacy::Plain);
    }

    #[test]
    fn a_private_dm_reaches_the_partner_and_the_senders_other_devices() {
        let mut alice = Person::new("alice", 2, true);
        let mut bob = Person::new("bob", 1, false);
        alice.sessions_with(&mut bob);
        alice.sessions_with_own_devices();
        let plain = alice.post(&bob, "only for bob");
        let outer = alice.seal(&bob, &plain);

        assert!(is_private(&outer.message));
        assert_eq!(outer.message.content, PRIVATE_PLACEHOLDER);
        assert!(outer.signed_by_sender(), "older apps still accept the outer message");
        assert_eq!(outer.message.id, plain.message.id);

        let bob_key = bob.identity.public();
        let opened = open(&mut bob.devices[0], &bob_key, &alice.list, &outer).unwrap();
        assert_eq!(opened, plain);

        let alice_key = alice.identity.public();
        let alice_list = alice.list.clone();
        let mine = open(&mut alice.devices[1], &alice_key, &alice_list, &outer).unwrap();
        assert_eq!(mine.message.content, "only for bob");
    }

    #[test]
    fn a_private_dm_travels_in_the_wire_format_older_apps_read() {
        let mut alice = Person::new("alice", 1, true);
        let mut bob = Person::new("bob", 1, true);
        alice.sessions_with(&mut bob);
        let outer = alice.seal(&bob, &alice.post(&bob, "hi"));
        let bytes = crate::sync_streams::encode_dm(&outer);
        let older: DmEnvelope = commy_core::wire_layout::read_as_first_layout(&bytes).unwrap();
        assert_eq!(older.message.content, PRIVATE_PLACEHOLDER);
        assert!(older.message.private_copy.is_empty());
        assert!(older.signed_by_sender());
        let decoded = DmEnvelope::decode(&bytes).unwrap();
        assert_eq!(decoded, outer);
        let bob_key = bob.identity.public();
        assert_eq!(open(&mut bob.devices[0], &bob_key, &alice.list, &decoded).unwrap().message.content, "hi");
    }

    #[test]
    fn actions_show_older_apps_nothing_private() {
        let mut alice = Person::new("alice", 1, true);
        let mut bob = Person::new("bob", 1, true);
        alice.sessions_with(&mut bob);
        let target = MessageId::new();
        let react = alice.signed(&bob, DmMessage::acting(alice.profile.id, bob.profile.id, DmAction::React { target, emoji: "🎉".into(), active: true }, ""));
        let outer = alice.seal(&bob, &react);
        assert_eq!(outer.message.action, DmAction::React { target, emoji: HIDDEN_REACTION.into(), active: true });
        let edit = alice.signed(&bob, DmMessage::acting(alice.profile.id, bob.profile.id, DmAction::Edit { target }, "secret edit"));
        let outer_edit = alice.seal(&bob, &edit);
        assert_eq!(outer_edit.message.content, PRIVATE_PLACEHOLDER);
        assert_eq!(outer_edit.message.action, DmAction::Edit { target });
        let bob_key = bob.identity.public();
        assert_eq!(open(&mut bob.devices[0], &bob_key, &alice.list, &outer).unwrap(), react);
        assert_eq!(open(&mut bob.devices[0], &bob_key, &alice.list, &outer_edit).unwrap(), edit);
    }

    #[test]
    fn a_sealed_copy_moved_onto_another_message_is_refused() {
        let mut alice = Person::new("alice", 1, true);
        let mut bob = Person::new("bob", 1, true);
        alice.sessions_with(&mut bob);
        let first = alice.seal(&bob, &alice.post(&bob, "first"));
        let mut moved = alice.post(&bob, "other");
        moved.message.private_copy = first.message.private_copy.clone();
        let bob_key = bob.identity.public();
        assert_eq!(open(&mut bob.devices[0], &bob_key, &alice.list, &moved), Err(PrivacyError::Misaddressed));
    }

    #[test]
    fn a_copy_claimed_by_another_sender_is_refused() {
        let mut alice = Person::new("alice", 1, true);
        let mut bob = Person::new("bob", 1, true);
        let mallory = Person::new("mallory", 1, true);
        alice.sessions_with(&mut bob);
        let mut outer = alice.seal(&bob, &alice.post(&bob, "from alice"));
        outer.sender = mallory.profile.clone();
        let bob_key = bob.identity.public();
        assert_eq!(open(&mut bob.devices[0], &bob_key, &mallory.list, &outer), Err(PrivacyError::Misaddressed));
    }

    #[test]
    fn a_plain_message_is_not_private() {
        let alice = Person::new("alice", 1, false);
        let bob = Person::new("bob", 1, false);
        let plain = alice.post(&bob, "hello");
        assert!(!is_private(&plain.message));
        let mut bob = bob;
        let bob_key = bob.identity.public();
        assert!(open(&mut bob.devices[0], &bob_key, &alice.list, &plain).is_err());
    }

    #[test]
    fn talking_to_yourself_seals_once_per_own_device() {
        let me = Person::new("me", 3, true);
        let to = recipients(&me.list.list, &me.list.list);
        assert_eq!(to.len(), 3);
    }

    pub(crate) struct Directory {
        lists: HashMap<IdentityKey, SignedDeviceList>,
        keys: Vec<OneTimeKey>,
        fallbacks: HashMap<DeviceKey, OneTimeKey>,
        last_at: HashMap<DeviceKey, i64>,
    }

    impl Directory {
        pub(crate) fn new() -> Self {
            Self { lists: HashMap::new(), keys: Vec::new(), fallbacks: HashMap::new(), last_at: HashMap::new() }
        }

        pub(crate) fn publish(&mut self, upload: &KeyUpload, now: i64) -> Result<u32, PrivacyError> {
            let checked = upload.check(self.lists.get(&upload.account), self.last_at.get(&upload.device).copied(), now)?;
            if let Some(list) = checked.list {
                self.lists.insert(upload.account, list);
            }
            self.keys.retain(|key| !checked.removed_devices.contains(&key.device));
            self.keys.extend(checked.one_time_keys);
            if let Some(fallback) = checked.fallback {
                self.fallbacks.insert(upload.device, fallback);
            }
            self.last_at.insert(upload.device, upload.at);
            Ok(self.keys.iter().filter(|key| key.device == upload.device).count() as u32)
        }

        pub(crate) fn list_of(&self, account: &IdentityKey) -> Option<Vec<u8>> {
            let list = self.lists.get(account)?.clone();
            Some(ClaimedKeys { list: Some(list), keys: Vec::new() }.to_bytes().unwrap())
        }

        pub(crate) fn claim(&mut self, account: &IdentityKey) -> Option<Vec<u8>> {
            let list = self.lists.get(account)?.clone();
            let mut keys = Vec::new();
            for device in list.list.keys() {
                match self.keys.iter().position(|key| key.device == device) {
                    Some(at) => keys.push(self.keys.remove(at)),
                    None => keys.extend(self.fallbacks.get(&device).cloned()),
                }
            }
            Some(ClaimedKeys { list: Some(list), keys }.to_bytes().unwrap())
        }
    }

    pub(crate) struct Side {
        pub(crate) identity: Identity,
        pub(crate) profile: UserProfile,
        pub(crate) keeper: Keeper,
    }

    impl Side {
        pub(crate) fn new(name: &str) -> Self {
            let identity = Identity::generate();
            let mut profile = UserProfile::new(name);
            profile.identity = Some(identity.public());
            let keeper = Keeper::new(identity.public());
            Self { identity, profile, keeper }
        }

        pub(crate) fn linked(&self) -> Self {
            Self { identity: self.identity.clone(), profile: self.profile.clone(), keeper: Keeper::new(self.identity.public()) }
        }

        pub(crate) fn tend(&mut self, directory: &mut Directory, now: i64) {
            let me = self.identity.public();
            let fetched = directory.list_of(&me);
            let pending = self.keeper.upload(&self.identity, fetched.as_deref(), now).unwrap();
            let left = directory.publish(&pending.upload, now).unwrap();
            self.keeper.published(pending, left, now);
        }

        pub(crate) fn meet(&mut self, account: &IdentityKey, directory: &mut Directory, now: i64) {
            let found = directory.claim(account);
            let keys = self.keeper.note_claimed(account, found.as_deref(), now);
            self.keeper.start_sessions(account, &keys);
        }

        fn post(&self, to: &Side, text: &str) -> DmEnvelope {
            let mut message = DmMessage::new(self.profile.id, to.profile.id, text);
            message.sign(NODE, &self.identity);
            DmEnvelope::new(message, self.profile.clone())
        }
    }

    #[test]
    fn a_first_upload_publishes_a_full_set_of_keys_and_a_fallback() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        assert!(alice.keeper.publish_due(1_000));
        alice.tend(&mut directory, 1_000);
        assert_eq!(directory.keys.len(), ONE_TIME_KEYS_TO_PUBLISH);
        assert_eq!(directory.fallbacks.len(), 1);
        assert!(alice.keeper.own_list().is_some());
        assert!(!alice.keeper.publish_due(2_000));
        assert!(alice.keeper.publish_due(1_000 + REPUBLISH_EVERY_MS));
    }

    #[test]
    fn a_refused_publish_waits_longer_each_time_up_to_an_hour() {
        let mut alice = Side::new("alice");
        let mut now = 1_000;
        let mut waits = Vec::new();
        for _ in 0..9 {
            assert!(alice.keeper.publish_due(now));
            let wait = alice.keeper.publish_failed(now);
            assert!(!alice.keeper.publish_due(now + wait - 1));
            waits.push(wait / PUBLISH_RETRY_FIRST_MS);
            now += wait;
        }
        assert_eq!(waits, vec![1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn a_publish_that_lands_after_refusals_starts_the_wait_over() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        alice.keeper.publish_failed(1_000);
        alice.keeper.publish_failed(1_000);
        assert!(!alice.keeper.publish_due(2_000));
        alice.tend(&mut directory, 1_000 + 3 * PUBLISH_RETRY_FIRST_MS);
        assert!(alice.keeper.own_list().is_some());
        assert_eq!(alice.keeper.publish_failed(10_000_000), PUBLISH_RETRY_FIRST_MS);
    }

    #[test]
    fn changing_the_setting_retries_without_waiting() {
        let mut alice = Side::new("alice");
        alice.keeper.publish_failed(1_000);
        alice.keeper.publish_failed(1_000);
        assert!(!alice.keeper.publish_due(2_000));
        alice.keeper.set_private(true);
        assert!(alice.keeper.publish_due(2_000));
    }

    #[test]
    fn turning_private_on_signs_a_new_list() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        alice.tend(&mut directory, 1_000);
        assert!(!alice.keeper.private_on());
        alice.keeper.set_private(true);
        assert!(alice.keeper.private_on());
        assert!(alice.keeper.publish_due(2_000));
        alice.tend(&mut directory, 2_000);
        let me = alice.identity.public();
        assert!(directory.lists[&me].list.private_dms);
        assert_eq!(directory.lists[&me].list.version, 2);
        assert!(!alice.keeper.publish_due(3_000));
    }

    #[test]
    fn keys_are_topped_up_when_they_run_low() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        alice.tend(&mut directory, 1_000);
        let me = alice.identity.public();
        for _ in 0..(ONE_TIME_KEYS_TO_PUBLISH - REFILL_BELOW as usize + 1) {
            directory.claim(&me);
        }
        alice.tend(&mut directory, 2_000);
        assert_eq!(alice.keeper.left, Some(REFILL_BELOW - 1));
        assert!(alice.keeper.publish_due(3_000));
        alice.tend(&mut directory, 3_000);
        assert_eq!(directory.keys.len(), ONE_TIME_KEYS_TO_PUBLISH);
    }

    #[test]
    fn two_keepers_talk_privately_through_the_directory() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let bob_key = bob.identity.public();
        let alice_key = alice.identity.public();

        assert_eq!(alice.keeper.privacy_with(&bob_key), Privacy::WaitingForThem);
        alice.meet(&bob_key, &mut directory, 2_000);
        assert_eq!(alice.keeper.privacy_with(&bob_key), Privacy::Private);
        assert_eq!(alice.keeper.missing_sessions(&bob_key), (Vec::new(), Vec::new()));

        let plain = alice.post(&bob, "just us");
        let outer = alice.keeper.seal(&alice.identity, NODE, &bob_key, &plain).unwrap();
        assert!(is_private(&outer.message));

        assert_eq!(bob.keeper.open(&outer), Opened::NeedsList(alice_key));
        bob.meet(&alice_key, &mut directory, 2_000);
        assert_eq!(bob.keeper.privacy_with(&alice_key), Privacy::Private);
        assert_eq!(bob.keeper.open(&outer), Opened::Private(plain.clone()));
        assert_eq!(bob.keeper.open(&outer), Opened::Unreadable);

        let reply = bob.post(&alice, "got it");
        let sealed_reply = bob.keeper.seal(&bob.identity, NODE, &alice_key, &reply).unwrap();
        assert_eq!(alice.keeper.open(&sealed_reply), Opened::Private(reply));
    }

    #[test]
    fn a_partner_without_keys_cannot_be_sealed_to() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        let bob_key = bob.identity.public();
        alice.meet(&bob_key, &mut directory, 2_000);
        assert_eq!(alice.keeper.privacy_with(&bob_key), Privacy::OlderApp);
        assert!(alice.keeper.seal(&alice.identity, NODE, &bob_key, &alice.post(&bob, "x")).is_err());
        assert!(!alice.keeper.partner_needs_refresh(&bob_key, 2_000 + PARTNER_FRESH_MS - 1));
        assert!(alice.keeper.partner_needs_refresh(&bob_key, 2_000 + PARTNER_FRESH_MS));
    }

    #[test]
    fn a_second_device_joins_the_same_list_and_reads_what_the_first_sends() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        let mut alice_laptop = alice.linked();
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        alice_laptop.tend(&mut directory, 1_500);
        bob.tend(&mut directory, 1_000);
        let alice_key = alice.identity.public();
        let bob_key = bob.identity.public();
        assert_eq!(directory.lists[&alice_key].list.devices.len(), 2);
        assert!(directory.lists[&alice_key].list.private_dms);
        assert!(alice_laptop.keeper.private_on());

        alice.meet(&alice_key, &mut directory, 2_000);
        alice.meet(&bob_key, &mut directory, 2_000);
        let plain = alice.post(&bob, "both my devices see this");
        let outer = alice.keeper.seal(&alice.identity, NODE, &bob_key, &plain).unwrap();
        assert_eq!(Envelope::from_bytes(&outer.message.private_copy).unwrap().copies.len(), 2);
        assert_eq!(alice_laptop.keeper.open(&outer), Opened::Private(plain));
    }

    fn try_tend(side: &mut Side, directory: &mut Directory, now: i64) -> Result<u32, PrivacyError> {
        let me = side.identity.public();
        let fetched = directory.list_of(&me);
        let pending = side.keeper.upload(&side.identity, fetched.as_deref(), now)?;
        let left = directory.publish(&pending.upload, now)?;
        side.keeper.published(pending, left, now);
        Ok(left)
    }

    #[test]
    fn a_new_device_on_a_full_list_takes_the_oldest_devices_place() {
        let mut directory = Directory::new();
        let first = Side::new("alice");
        let mut devices: Vec<Side> = (0..MAX_DEVICES_PER_ACCOUNT).map(|_| first.linked()).collect();
        for (at, device) in devices.iter_mut().enumerate() {
            try_tend(device, &mut directory, 1_000 + at as i64).unwrap();
        }
        let me = first.identity.public();
        let oldest = devices[0].keeper.device_key();
        assert_eq!(directory.lists[&me].list.devices.len(), MAX_DEVICES_PER_ACCOUNT);

        let mut newcomer = first.linked();
        try_tend(&mut newcomer, &mut directory, 5_000).unwrap();
        let list = &directory.lists[&me].list;
        assert_eq!(list.devices.len(), MAX_DEVICES_PER_ACCOUNT);
        assert!(list.device(&newcomer.keeper.device_key()).is_some());
        assert!(list.device(&oldest).is_none());
    }

    #[test]
    fn a_list_rebuilt_on_the_service_at_the_same_version_is_taken_over_ours() {
        let mut old_service = Directory::new();
        let mut alice = Side::new("alice");
        try_tend(&mut alice, &mut old_service, 1_000).unwrap();

        let mut new_service = Directory::new();
        let mut laptop = alice.linked();
        try_tend(&mut laptop, &mut new_service, 2_000).unwrap();
        let me = alice.identity.public();
        assert_eq!(new_service.lists[&me].list.version, alice.keeper.own_list().unwrap().list.version);

        try_tend(&mut alice, &mut new_service, 3_000).unwrap();
        let list = &new_service.lists[&me].list;
        assert!(list.device(&alice.keeper.device_key()).is_some());
        assert!(list.device(&laptop.keeper.device_key()).is_some());
    }

    #[test]
    fn turning_it_on_before_the_list_is_out_waits_rather_than_sending_plainly() {
        let mut alice = Side::new("alice");
        let bob = Side::new("bob");
        alice.keeper.set_private(true);
        assert_eq!(alice.keeper.privacy_with(&bob.identity.public()), Privacy::WaitingForThem);
        let mut directory = Directory::new();
        let mut bob = bob;
        bob.tend(&mut directory, 1_000);
        let bob_key = bob.identity.public();
        alice.meet(&bob_key, &mut directory, 1_000);
        assert_eq!(alice.keeper.privacy_with(&bob_key), Privacy::WaitingForUs);
        alice.tend(&mut directory, 1_000);
        assert_eq!(alice.keeper.privacy_with(&bob_key), Privacy::Private);
        assert_eq!(alice.keeper.partner_checked_ms(&bob_key), Some(1_000));
    }

    #[test]
    fn nothing_goes_plainly_until_both_settings_are_known() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        let alice_key = alice.identity.public();
        let bob_key = bob.identity.public();
        let mut laptop = alice.linked();
        assert!(!laptop.keeper.own_known());
        assert_eq!(laptop.keeper.privacy_with(&bob_key), Privacy::WaitingForUs);
        laptop.meet(&alice_key, &mut directory, 2_000);
        assert!(laptop.keeper.private_on());
        assert_eq!(laptop.keeper.privacy_with(&bob_key), Privacy::WaitingForThem);

        let mut carol = Side::new("carol");
        carol.keeper.note_claimed(&carol.identity.public(), None, 1_000);
        assert_eq!(carol.keeper.privacy_with(&bob_key), Privacy::WaitingForThem);
        carol.meet(&bob_key, &mut directory, 1_000);
        assert_eq!(carol.keeper.privacy_with(&bob_key), Privacy::Plain);
        assert_eq!(carol.keeper.privacy_with(&alice_key), Privacy::WaitingForThem);
        carol.keeper.note_claimed(&alice_key, Some(b"not a list"), 1_000);
        assert_eq!(carol.keeper.privacy_with(&alice_key), Privacy::WaitingForThem);
        carol.meet(&alice_key, &mut directory, 1_000);
        assert_eq!(carol.keeper.privacy_with(&alice_key), Privacy::WaitingForUs);

        bob.keeper.note_claimed(&bob_key, Some(b"not a list"), 1_000);
        assert!(!bob.keeper.own_known());
        bob.tend(&mut directory, 1_000);
        assert!(bob.keeper.own_known());
    }

    #[test]
    fn someone_seen_with_keys_stays_private_when_the_service_forgets_them() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let bob_key = bob.identity.public();
        alice.meet(&bob_key, &mut directory, 2_000);
        assert_eq!(alice.keeper.privacy_with(&bob_key), Privacy::Private);
        alice.keeper.note_claimed(&bob_key, None, 3_000);
        assert_eq!(alice.keeper.privacy_with(&bob_key), Privacy::Private);
        assert_eq!(alice.keeper.partner_checked_ms(&bob_key), Some(3_000));
        assert!(Privacy::OlderApp.sends_plainly() && Privacy::Plain.sends_plainly());
        assert!(!Privacy::WaitingForThem.sends_plainly() && !Privacy::WaitingForUs.sends_plainly() && !Privacy::Private.sends_plainly());
    }

    #[test]
    fn a_plain_message_opens_as_plain() {
        let mut alice = Side::new("alice");
        let bob = Side::new("bob");
        let plain = alice.post(&bob, "hello");
        assert_eq!(alice.keeper.open(&plain), Opened::Plain(plain));
    }

    #[test]
    fn a_saved_keeper_keeps_its_sessions() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let alice_key = alice.identity.public();
        let bob_key = bob.identity.public();
        alice.meet(&bob_key, &mut directory, 2_000);
        bob.meet(&alice_key, &mut directory, 2_000);

        let base = [7u8; 32];
        let saved = alice.keeper.save(&base).unwrap();
        assert!(Keeper::load(&saved, &[8u8; 32]).is_err());
        let mut restored = Keeper::load(&saved, &base).unwrap();
        assert_eq!(restored.device_key(), alice.keeper.device_key());
        assert!(restored.private_on());
        assert!(!restored.publish_due(2_000));
        let plain = alice.post(&bob, "after a restart");
        let outer = restored.seal(&alice.identity, NODE, &bob_key, &plain).unwrap();
        assert_eq!(bob.keeper.open(&outer), Opened::Private(plain));
    }

    #[test]
    fn an_older_device_copies_history_to_a_newer_one_only_once() {
        let mut directory = Directory::new();
        let mut phone = Side::new("alice");
        phone.tend(&mut directory, 1_000);
        let mut laptop = phone.linked();
        laptop.tend(&mut directory, 2_000);
        let me = phone.identity.public();
        phone.meet(&me, &mut directory, 3_000);
        laptop.meet(&me, &mut directory, 3_000);

        let targets = phone.keeper.copy_targets();
        assert_eq!(targets, vec![laptop.keeper.device_key()]);
        assert!(laptop.keeper.copy_targets().is_empty(), "the newer device has nothing to give the older one");

        let sealed = phone.keeper.seal_for_own_device(targets[0], b"history").unwrap();
        assert_eq!(laptop.keeper.open_from_own_device(&sealed), Some(b"history".to_vec()));
        assert_eq!(laptop.keeper.open_from_own_device(&sealed), None);

        phone.keeper.mark_copied(targets[0]);
        assert!(phone.keeper.copy_targets().is_empty());
        let saved = phone.keeper.save(&[3; 32]).unwrap();
        assert!(Keeper::load(&saved, &[3; 32]).unwrap().copy_targets().is_empty());
    }

    #[test]
    fn history_from_someone_else_is_refused() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let bob_key = bob.identity.public();
        alice.meet(&bob_key, &mut directory, 2_000);
        assert!(alice.keeper.seal_for_own_device(bob.keeper.device_key(), b"x").is_err());
        let alice_key = alice.identity.public();
        let sealed = alice.keeper.seal(&alice.identity, NODE, &bob_key, &alice.post(&bob, "hi"));
        assert!(sealed.is_ok());
        bob.meet(&alice_key, &mut directory, 2_000);
        let envelope = sealed.unwrap();
        assert_eq!(bob.keeper.open_from_own_device(&envelope.message.private_copy), None);
    }

    #[test]
    fn a_backup_key_is_kept_with_the_device_keys() {
        use crate::private_backup::BackupKey;
        let mut alice = Side::new("alice");
        assert_eq!(alice.keeper.backup_due(1_000), BackupDue::Nothing);
        alice.keeper.set_backup(Some(BackupState::new(BackupKey([9; 32]))));
        assert_eq!(alice.keeper.backup_due(1_000), BackupDue::Full);
        alice.keeper.backup_written(BackupDue::Full, 1_000);
        let saved = alice.keeper.save(&[4; 32]).unwrap();
        let restored = Keeper::load(&saved, &[4; 32]).unwrap();
        assert_eq!(restored.backup().map(|backup| backup.key.clone()), Some(BackupKey([9; 32])));
        assert_eq!(restored.backup_due(2_000), BackupDue::Nothing);
    }
}
