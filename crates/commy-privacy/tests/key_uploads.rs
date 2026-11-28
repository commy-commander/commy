mod support;

use commy_privacy::{
    ClaimedKeys, KeyUpload, LocalDevice, PrivacyError, MAX_DEVICES_PER_ACCOUNT, ONE_TIME_KEYS_TO_PUBLISH, UPLOAD_FRESH_MS,
};
use support::{Person, NOW_MS};

fn first_upload(person: &mut Person) -> KeyUpload {
    let keys = person.devices[0].fresh_one_time_keys(3);
    person.devices[0].upload(&person.account(), Some(person.list.clone()), keys, NOW_MS).unwrap()
}

#[test]
fn a_first_upload_brings_its_device_list_and_keys() {
    let mut person = Person::new(1);
    let upload = first_upload(&mut person);
    let checked = upload.check(None, None, NOW_MS).unwrap();
    assert_eq!(checked.list, Some(person.list.clone()));
    assert_eq!(checked.one_time_keys.len(), 3);
    assert_eq!(checked.fallback, None);
    assert!(checked.removed_devices.is_empty());
}

#[test]
fn an_upload_survives_encoding() {
    let mut person = Person::new(1);
    let upload = first_upload(&mut person);
    let decoded = KeyUpload::from_bytes(&upload.to_bytes().unwrap()).unwrap();
    assert_eq!(decoded, upload);
    assert!(decoded.check(None, None, NOW_MS).is_ok());
}

#[test]
fn an_upload_without_a_list_needs_one_held() {
    let person = Person::new(1);
    let upload = person.devices[0].upload(&person.account(), None, Vec::new(), NOW_MS).unwrap();
    assert_eq!(upload.check(None, None, NOW_MS), Err(PrivacyError::NoDeviceList));
    let checked = upload.check(Some(&person.list), None, NOW_MS).unwrap();
    assert_eq!(checked.list, None);
}

#[test]
fn an_old_or_replayed_upload_is_refused() {
    let mut person = Person::new(1);
    let upload = first_upload(&mut person);
    assert_eq!(upload.check(None, None, NOW_MS + UPLOAD_FRESH_MS + 1), Err(PrivacyError::StaleUpload));
    assert_eq!(upload.check(None, None, NOW_MS - UPLOAD_FRESH_MS - 1), Err(PrivacyError::StaleUpload));
    assert_eq!(upload.check(None, Some(NOW_MS), NOW_MS), Err(PrivacyError::StaleUpload));
    assert!(upload.check(None, Some(NOW_MS - 1), NOW_MS).is_ok());
}

#[test]
fn an_upload_from_a_device_off_the_list_is_refused() {
    let person = Person::new(1);
    let stranger = LocalDevice::new();
    let upload = stranger.upload(&person.account(), None, Vec::new(), NOW_MS).unwrap();
    assert_eq!(upload.check(Some(&person.list), None, NOW_MS), Err(PrivacyError::UnknownSenderDevice));
}

#[test]
fn an_upload_signed_by_another_device_is_refused() {
    let person = Person::new(2);
    let mut upload = person.devices[1].upload(&person.account(), None, Vec::new(), NOW_MS).unwrap();
    upload.device = person.device_key(0);
    assert_eq!(upload.check(Some(&person.list), None, NOW_MS), Err(PrivacyError::BadUploadSignature));

    let mut moved = person.devices[0].upload(&person.account(), None, Vec::new(), NOW_MS).unwrap();
    moved.at += 1;
    assert_eq!(moved.check(Some(&person.list), None, NOW_MS), Err(PrivacyError::BadUploadSignature));
}

#[test]
fn keys_from_another_device_are_refused() {
    let mut person = Person::new(2);
    let theirs = person.devices[1].fresh_one_time_keys(1);
    let upload = person.devices[0].upload(&person.account(), None, theirs, NOW_MS).unwrap();
    assert_eq!(upload.check(Some(&person.list), None, NOW_MS), Err(PrivacyError::BadOneTimeKey));
}

#[test]
fn too_many_keys_are_refused() {
    let mut person = Person::new(1);
    let mut keys = person.devices[0].fresh_one_time_keys(ONE_TIME_KEYS_TO_PUBLISH);
    keys.extend(person.devices[0].fresh_one_time_keys(1));
    let upload = person.devices[0].upload(&person.account(), None, keys, NOW_MS).unwrap();
    assert_eq!(upload.check(Some(&person.list), None, NOW_MS), Err(PrivacyError::TooManyKeys));

    let mut fallbacks = person.devices[0].fresh_fallback_key();
    fallbacks.extend(person.devices[0].fresh_fallback_key());
    let upload = person.devices[0].upload(&person.account(), None, fallbacks, NOW_MS).unwrap();
    assert_eq!(upload.check(Some(&person.list), None, NOW_MS), Err(PrivacyError::TooManyKeys));
}

#[test]
fn a_fallback_key_is_kept_apart() {
    let mut person = Person::new(1);
    let mut keys = person.devices[0].fresh_one_time_keys(2);
    keys.extend(person.devices[0].fresh_fallback_key());
    let upload = person.devices[0].upload(&person.account(), None, keys, NOW_MS).unwrap();
    let checked = upload.check(Some(&person.list), None, NOW_MS).unwrap();
    assert_eq!(checked.one_time_keys.len(), 2);
    assert!(checked.fallback.is_some_and(|key| key.fallback));
}

#[test]
fn a_newer_list_replaces_the_held_one_and_names_removed_devices() {
    let person = Person::new(2);
    let removed = person.device_key(1);
    let newer = person.list.list.without_device(&removed).sign(&person.identity).unwrap();
    let upload = person.devices[0].upload(&person.account(), Some(newer.clone()), Vec::new(), NOW_MS).unwrap();
    let checked = upload.check(Some(&person.list), None, NOW_MS).unwrap();
    assert_eq!(checked.list, Some(newer));
    assert_eq!(checked.removed_devices, vec![removed]);
}

#[test]
fn an_older_list_is_refused_and_the_same_list_changes_nothing() {
    let person = Person::new(2);
    let newer = person.list.list.without_device(&person.device_key(1)).sign(&person.identity).unwrap();
    let stale = person.devices[0].upload(&person.account(), Some(person.list.clone()), Vec::new(), NOW_MS).unwrap();
    assert_eq!(stale.check(Some(&newer), None, NOW_MS), Err(PrivacyError::OlderDeviceList));

    let same = person.devices[0].upload(&person.account(), Some(person.list.clone()), Vec::new(), NOW_MS).unwrap();
    let checked = same.check(Some(&person.list), None, NOW_MS).unwrap();
    assert_eq!(checked.list, None);
    assert!(checked.removed_devices.is_empty());
}

#[test]
fn a_list_for_another_account_is_refused() {
    let person = Person::new(1);
    let other = Person::new(1);
    let upload = person.devices[0].upload(&person.account(), Some(other.list.clone()), Vec::new(), NOW_MS).unwrap();
    assert_eq!(upload.check(None, None, NOW_MS), Err(PrivacyError::BadDeviceList));
}

#[test]
fn a_list_with_too_many_devices_is_refused() {
    let person = Person::new(1);
    let mut list = person.list.list.clone();
    for _ in 0..MAX_DEVICES_PER_ACCOUNT {
        list = list.with_device(LocalDevice::new().record(&person.account(), NOW_MS));
    }
    let crowded = list.sign(&person.identity).unwrap();
    let upload = person.devices[0].upload(&person.account(), Some(crowded), Vec::new(), NOW_MS).unwrap();
    assert_eq!(upload.check(None, None, NOW_MS), Err(PrivacyError::TooManyDevices));
}

#[test]
fn claimed_keys_are_checked_against_the_list() {
    let mut person = Person::new(2);
    let first = person.claim(0);
    let second = person.claim(1);
    let mut forged = person.claim(0);
    forged.key = person.claim(1).key;
    let outsider = LocalDevice::new().fresh_one_time_keys(1).remove(0);

    let claimed = ClaimedKeys { list: Some(person.list.clone()), keys: vec![first.clone(), second.clone(), forged, outsider] };
    let decoded = ClaimedKeys::from_bytes(&claimed.to_bytes().unwrap()).unwrap();
    let (list, keys) = decoded.checked(&person.account(), None).unwrap();
    assert_eq!(list, person.list);
    assert_eq!(keys, vec![first, second]);
}

#[test]
fn claimed_keys_with_a_rolled_back_or_foreign_list_are_refused() {
    let person = Person::new(2);
    let newer = person.list.list.without_device(&person.device_key(1)).sign(&person.identity).unwrap();
    let rolled_back = ClaimedKeys { list: Some(person.list.clone()), keys: Vec::new() };
    assert_eq!(rolled_back.checked(&person.account(), Some(&newer)), Err(PrivacyError::OlderDeviceList));

    let other = Person::new(1);
    let foreign = ClaimedKeys { list: Some(other.list.clone()), keys: Vec::new() };
    assert_eq!(foreign.checked(&person.account(), None), Err(PrivacyError::BadDeviceList));

    let empty = ClaimedKeys { list: None, keys: Vec::new() };
    assert_eq!(empty.checked(&person.account(), None), Err(PrivacyError::NoDeviceList));
}
