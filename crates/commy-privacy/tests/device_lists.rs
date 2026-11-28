mod support;

use commy_core::{Identity, Signature};
use commy_privacy::{DeviceList, LocalDevice, PrivacyError, SignedDeviceList};
use support::{Person, NOW_MS};

#[test]
fn a_signed_device_list_verifies_for_its_account() {
    let person = Person::new(2);
    let list = person.list.verified_for(&person.account()).expect("verifies");
    assert_eq!(list.devices.len(), 2);
    assert!(list.device(&person.device_key(1)).is_some());
}

#[test]
fn a_list_does_not_verify_for_another_account() {
    let person = Person::new(1);
    let other = Identity::generate();
    assert!(person.list.verified_for(&other.public()).is_none());
}

#[test]
fn a_changed_list_no_longer_verifies() {
    let person = Person::new(1);
    let mut tampered = person.list.clone();
    tampered.list.devices.push(LocalDevice::new().record(&person.account(), NOW_MS));
    assert!(tampered.verified().is_none());

    let mut bumped = person.list.clone();
    bumped.list.version += 1;
    assert!(bumped.verified().is_none());
}

#[test]
fn a_list_signed_by_someone_else_does_not_verify() {
    let person = Person::new(1);
    let stranger = Identity::generate();
    let forged = SignedDeviceList { list: person.list.list.clone(), sig: stranger.sign(b"anything") };
    assert!(forged.verified().is_none());
    assert!(matches!(person.list.list.clone().sign(&stranger), Err(PrivacyError::BadDeviceList)));
}

#[test]
fn a_device_that_joined_another_account_cannot_be_listed() {
    let owner = Identity::generate();
    let thief = Identity::generate();
    let device = LocalDevice::new();
    let joined_owner = device.record(&owner.public(), NOW_MS);
    assert!(joined_owner.joined(&owner.public()));
    assert!(!joined_owner.joined(&thief.public()));

    let stolen = DeviceList::first(thief.public(), joined_owner);
    assert!(matches!(stolen.clone().sign(&thief), Err(PrivacyError::BadDeviceList)));

    let sig = thief.sign(b"not the list");
    let pushed = SignedDeviceList { list: stolen, sig: Signature(sig.0) };
    assert!(pushed.verified().is_none());
}

#[test]
fn only_a_newer_list_from_the_same_account_replaces_the_held_one() {
    let person = Person::new(1);
    let added = LocalDevice::new();
    let newer = person.list.list.with_device(added.record(&person.account(), NOW_MS)).sign(&person.identity).unwrap();
    assert_eq!(newer.list.version, person.list.list.version + 1);
    assert!(newer.replaces(Some(&person.list)));
    assert!(!person.list.replaces(Some(&newer)));
    assert!(!person.list.replaces(Some(&person.list)));
    assert!(person.list.replaces(None));

    let other = Person::new(1);
    let mut far_ahead = other.list.list.clone();
    far_ahead.version = 99;
    let far_ahead = far_ahead.sign(&other.identity).unwrap();
    assert!(!far_ahead.replaces(Some(&person.list)));
}

#[test]
fn removing_a_device_drops_it_and_raises_the_version() {
    let person = Person::new(2);
    let removed = person.list.list.without_device(&person.device_key(1)).sign(&person.identity).unwrap();
    let list = removed.verified().unwrap();
    assert_eq!(list.keys().collect::<Vec<_>>(), vec![person.device_key(0)]);
    assert!(removed.replaces(Some(&person.list)));
}

#[test]
fn adding_a_device_twice_keeps_one_record() {
    let person = Person::new(1);
    let again = person.devices[0].record(&person.account(), NOW_MS + 5);
    let list = person.list.list.with_device(again);
    assert_eq!(list.devices.len(), 1);
    assert_eq!(list.devices[0].added_ms, NOW_MS + 5);
}

#[test]
fn a_signed_list_survives_encoding() {
    let person = Person::new(2);
    let bytes = person.list.to_bytes().unwrap();
    let decoded = SignedDeviceList::from_bytes(&bytes).unwrap();
    assert_eq!(decoded, person.list);
    assert!(decoded.verified().is_some());
}

#[test]
fn one_time_keys_are_signed_by_their_device() {
    let mut person = Person::new(2);
    let first = person.list.list.devices[0].clone();
    let second = person.list.list.devices[1].clone();
    let key = person.claim(0);
    assert!(key.offered_by(&first));
    assert!(!key.offered_by(&second));

    let mut swapped = key.clone();
    swapped.key = person.claim(0).key;
    assert!(!swapped.offered_by(&first));

    let mut relabelled = key.clone();
    relabelled.fallback = true;
    assert!(!relabelled.offered_by(&first));
}

#[test]
fn fresh_keys_include_a_new_fallback_key_once() {
    let mut device = LocalDevice::new();
    let first = device.fresh_one_time_keys(3);
    assert_eq!(first.len(), 3);
    assert!(first.iter().all(|key| !key.fallback));

    let fallback = device.fresh_fallback_key();
    assert_eq!(fallback.len(), 1);
    assert!(fallback[0].fallback);

    assert!(device.fresh_one_time_keys(0).is_empty());
    let capped = device.fresh_one_time_keys(10_000);
    assert_eq!(capped.len(), commy_privacy::ONE_TIME_KEYS_TO_PUBLISH);
}
