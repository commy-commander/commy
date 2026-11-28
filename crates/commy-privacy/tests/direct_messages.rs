mod support;

use commy_privacy::{Envelope, LocalDevice, PrivacyError, Recipient};
use support::{everyone, introduce, introduce_own_devices, Person};

fn send(from: &mut Person, index: usize, to: &[Recipient], body: &[u8]) -> Envelope {
    let account = from.account();
    from.devices[index].seal(&account, to, body).expect("sessions are ready")
}

fn read(reader: &mut Person, index: usize, sender: &Person, envelope: &Envelope) -> Result<Vec<u8>, PrivacyError> {
    let account = reader.account();
    reader.devices[index].open(&account, &sender.list, envelope)
}

fn without_device(recipients: Vec<Recipient>, device: commy_privacy::DeviceKey) -> Vec<Recipient> {
    recipients.into_iter().filter(|recipient| recipient.device != device).collect()
}

#[test]
fn a_message_reaches_every_device_of_both_people_except_the_sender() {
    let mut alice = Person::new(2);
    let mut bob = Person::new(2);
    introduce(&mut alice, 0, &mut bob);
    introduce_own_devices(&mut alice, 0);

    let to = everyone(&[&alice, &bob]);
    let envelope = send(&mut alice, 0, &to, b"hello bob");
    assert_eq!(envelope.copies.len(), 3);
    assert!(envelope.copy_for(&alice.device_key(0)).is_none());
    assert!(envelope.copies.iter().all(|copy| copy.prekey));

    assert_eq!(read(&mut bob, 0, &alice, &envelope).unwrap(), b"hello bob");
    assert_eq!(read(&mut bob, 1, &alice, &envelope).unwrap(), b"hello bob");
    let (account, own_list) = (alice.account(), alice.list.clone());
    assert_eq!(alice.devices[1].open(&account, &own_list, &envelope).unwrap(), b"hello bob");
}

#[test]
fn a_reply_moves_both_sides_past_the_first_message_kind() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);

    let first = send(&mut alice, 0, &bob.recipients(), b"one");
    assert_eq!(read(&mut bob, 0, &alice, &first).unwrap(), b"one");

    let reply = send(&mut bob, 0, &alice.recipients(), b"two");
    assert!(!reply.copies[0].prekey);
    assert_eq!(read(&mut alice, 0, &bob, &reply).unwrap(), b"two");

    let next = send(&mut alice, 0, &bob.recipients(), b"three");
    assert!(!next.copies[0].prekey);
    assert_eq!(read(&mut bob, 0, &alice, &next).unwrap(), b"three");
}

#[test]
fn messages_open_out_of_order() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let first = send(&mut alice, 0, &bob.recipients(), b"first");
    let second = send(&mut alice, 0, &bob.recipients(), b"second");
    let third = send(&mut alice, 0, &bob.recipients(), b"third");
    assert_eq!(read(&mut bob, 0, &alice, &third).unwrap(), b"third");
    assert_eq!(read(&mut bob, 0, &alice, &first).unwrap(), b"first");
    assert_eq!(read(&mut bob, 0, &alice, &second).unwrap(), b"second");
}

#[test]
fn a_message_opens_only_once() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let first = send(&mut alice, 0, &bob.recipients(), b"first");
    read(&mut bob, 0, &alice, &first).unwrap();
    let reply = send(&mut bob, 0, &alice.recipients(), b"reply");
    read(&mut alice, 0, &bob, &reply).unwrap();
    let normal = send(&mut alice, 0, &bob.recipients(), b"normal");
    read(&mut bob, 0, &alice, &normal).unwrap();
    assert_eq!(read(&mut bob, 0, &alice, &normal), Err(PrivacyError::Unreadable));
}

#[test]
fn sealing_without_a_session_names_the_devices_that_need_a_key() {
    let mut alice = Person::new(1);
    let bob = Person::new(2);
    let account = alice.account();
    let result = alice.devices[0].seal(&account, &bob.recipients(), b"hi");
    let mut expected = vec![bob.device_key(0), bob.device_key(1)];
    expected.sort();
    assert_eq!(result.unwrap_err(), PrivacyError::NeedsKeys(expected.clone()));
    assert_eq!(alice.devices[0].needs_keys(&bob.recipients()), expected);
}

#[test]
fn a_one_time_key_starts_only_one_session() {
    let mut alice = Person::new(1);
    let mut carol = Person::new(1);
    let mut bob = Person::new(1);
    let key = bob.claim(0);
    alice.devices[0].start_session(&bob.list, &key).unwrap();
    carol.devices[0].start_session(&bob.list, &key).unwrap();

    let from_alice = send(&mut alice, 0, &bob.recipients(), b"alice");
    let from_carol = send(&mut carol, 0, &bob.recipients(), b"carol");
    assert_eq!(read(&mut bob, 0, &alice, &from_alice).unwrap(), b"alice");
    assert_eq!(read(&mut bob, 0, &carol, &from_carol), Err(PrivacyError::Unreadable));
}

#[test]
fn the_fallback_key_works_when_one_time_keys_run_out() {
    let mut alice = Person::new(1);
    let mut carol = Person::new(1);
    let mut bob = Person::new(1);
    let fallback = bob.devices[0].fresh_fallback_key().remove(0);
    alice.devices[0].start_session(&bob.list, &fallback).unwrap();
    carol.devices[0].start_session(&bob.list, &fallback).unwrap();
    let from_alice = send(&mut alice, 0, &bob.recipients(), b"alice");
    let from_carol = send(&mut carol, 0, &bob.recipients(), b"carol");
    assert_eq!(read(&mut bob, 0, &alice, &from_alice).unwrap(), b"alice");
    assert_eq!(read(&mut bob, 0, &carol, &from_carol).unwrap(), b"carol");
}

#[test]
fn a_key_from_a_device_off_the_list_is_refused() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    let mut mallory = Person::new(1);
    let key = mallory.claim(0);
    assert_eq!(alice.devices[0].start_session(&bob.list, &key), Err(PrivacyError::UnknownSenderDevice));

    let mut forged = bob.claim(0);
    forged.key = mallory.claim(0).key;
    assert_eq!(alice.devices[0].start_session(&bob.list, &forged), Err(PrivacyError::BadOneTimeKey));
}

#[test]
fn both_sides_starting_at_once_still_talk() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    introduce(&mut bob, 0, &mut alice);
    let from_alice = send(&mut alice, 0, &bob.recipients(), b"from alice");
    let from_bob = send(&mut bob, 0, &alice.recipients(), b"from bob");
    assert_eq!(read(&mut bob, 0, &alice, &from_alice).unwrap(), b"from alice");
    assert_eq!(read(&mut alice, 0, &bob, &from_bob).unwrap(), b"from bob");

    for round in 0..3u8 {
        let a = send(&mut alice, 0, &bob.recipients(), &[round]);
        assert_eq!(read(&mut bob, 0, &alice, &a).unwrap(), vec![round]);
        let b = send(&mut bob, 0, &alice.recipients(), &[round, round]);
        assert_eq!(read(&mut alice, 0, &bob, &b).unwrap(), vec![round, round]);
    }
}

#[test]
fn an_envelope_claiming_another_sender_is_refused() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    let carol = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let envelope = send(&mut alice, 0, &bob.recipients(), b"hi");

    let mut as_carol = envelope.clone();
    as_carol.from_account = carol.account();
    assert_eq!(read(&mut bob, 0, &carol, &as_carol), Err(PrivacyError::UnknownSenderDevice));

    let mut wrong_list = envelope.clone();
    wrong_list.from_account = carol.account();
    assert_eq!(read(&mut bob, 0, &alice, &wrong_list), Err(PrivacyError::BadDeviceList));

    let mut other_device = envelope;
    other_device.from_device = carol.device_key(0);
    assert_eq!(read(&mut bob, 0, &alice, &other_device), Err(PrivacyError::UnknownSenderDevice));
}

#[test]
fn a_copy_is_opened_only_by_the_account_it_was_sealed_for() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    let mallory = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let envelope = send(&mut alice, 0, &bob.recipients(), b"hi");
    let mallory_account = mallory.account();
    assert_eq!(bob.devices[0].open(&mallory_account, &alice.list, &envelope), Err(PrivacyError::Misaddressed));
}

#[test]
fn a_device_left_out_has_no_copy() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(2);
    let key = bob.claim(0);
    alice.devices[0].start_session(&bob.list, &key).unwrap();
    let only_first = without_device(bob.recipients(), bob.device_key(1));
    let envelope = send(&mut alice, 0, &only_first, b"hi");
    assert_eq!(read(&mut bob, 1, &alice, &envelope), Err(PrivacyError::NoCopyForThisDevice));
}

#[test]
fn a_changed_copy_does_not_open() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let mut envelope = send(&mut alice, 0, &bob.recipients(), b"hi");
    let last = envelope.copies[0].body.len() - 1;
    envelope.copies[0].body[last] ^= 1;
    assert_eq!(read(&mut bob, 0, &alice, &envelope), Err(PrivacyError::Unreadable));
}

#[test]
fn an_envelope_survives_encoding() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let envelope = send(&mut alice, 0, &bob.recipients(), b"over the wire");
    let decoded = Envelope::from_bytes(&envelope.to_bytes().unwrap()).unwrap();
    assert_eq!(decoded, envelope);
    assert_eq!(read(&mut bob, 0, &alice, &decoded).unwrap(), b"over the wire");
}

#[test]
fn a_saved_device_picks_up_the_conversation() {
    let at_rest_key = [7u8; 32];
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let first = send(&mut alice, 0, &bob.recipients(), b"before saving");
    read(&mut bob, 0, &alice, &first).unwrap();

    let saved_bob = bob.devices[0].save(&at_rest_key).unwrap();
    let saved_alice = alice.devices[0].save(&at_rest_key).unwrap();
    bob.devices[0] = LocalDevice::load(&saved_bob, &at_rest_key).unwrap();
    alice.devices[0] = LocalDevice::load(&saved_alice, &at_rest_key).unwrap();
    assert!(alice.devices[0].has_session_with(&bob.device_key(0)));

    let reply = send(&mut bob, 0, &alice.recipients(), b"after loading");
    assert_eq!(read(&mut alice, 0, &bob, &reply).unwrap(), b"after loading");
}

#[test]
fn a_saved_device_keeps_its_unused_one_time_keys() {
    let at_rest_key = [3u8; 32];
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    let key = bob.claim(0);
    let saved = bob.devices[0].save(&at_rest_key).unwrap();
    bob.devices[0] = LocalDevice::load(&saved, &at_rest_key).unwrap();
    alice.devices[0].start_session(&bob.list, &key).unwrap();
    let envelope = send(&mut alice, 0, &bob.recipients(), b"to the reloaded device");
    assert_eq!(read(&mut bob, 0, &alice, &envelope).unwrap(), b"to the reloaded device");
}

#[test]
fn a_save_opens_only_with_its_key() {
    let device = LocalDevice::new();
    let saved = device.save(&[1u8; 32]).unwrap();
    assert!(commy_core::at_rest::is_sealed(&saved));
    assert!(matches!(LocalDevice::load(&saved, &[2u8; 32]), Err(PrivacyError::BadSave)));
    assert!(matches!(LocalDevice::load(b"plain bytes", &[1u8; 32]), Err(PrivacyError::BadSave)));
    assert_eq!(LocalDevice::load(&saved, &[1u8; 32]).unwrap().key(), device.key());
}

#[test]
fn a_forgotten_device_needs_a_new_key() {
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);
    let bob_device = bob.device_key(0);
    alice.devices[0].forget_device(&bob_device);
    assert_eq!(alice.devices[0].needs_keys(&bob.recipients()), vec![bob_device]);
}
