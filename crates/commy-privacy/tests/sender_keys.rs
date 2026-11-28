mod support;

use commy_core::ServerId;
use commy_privacy::{
    GroupSealed, InboundSenderKeys, OutboundSenderKey, PrivacyError, SenderKeyShare, SENDER_KEY_MAX_AGE_MS,
    SENDER_KEY_MAX_MESSAGES,
};
use support::{introduce, Person, NOW_MS};

fn share_over_a_session(alice: &mut Person, bob: &mut Person, share: &SenderKeyShare) -> SenderKeyShare {
    let account = alice.account();
    let envelope = alice.devices[0].seal(&account, &bob.recipients(), &share.to_bytes().unwrap()).unwrap();
    let bob_account = bob.account();
    let opened = bob.devices[0].open(&bob_account, &alice.list, &envelope).unwrap();
    SenderKeyShare::from_bytes(&opened).unwrap()
}

#[test]
fn a_shared_sender_key_opens_group_messages() {
    let group = ServerId::new();
    let mut alice = Person::new(1);
    let mut bob = Person::new(1);
    introduce(&mut alice, 0, &mut bob);

    let mut outbound = OutboundSenderKey::new(group, NOW_MS);
    let received = share_over_a_session(&mut alice, &mut bob, &outbound.share());
    outbound.mark_shared([bob.device_key(0)]);

    let mut inbound = InboundSenderKeys::new();
    inbound.accept(&alice.account(), &alice.device_key(0), &received).unwrap();
    assert!(inbound.holds(&group, &alice.device_key(0), &outbound.session_id()));

    let sealed = outbound.seal(&alice.account(), &alice.device_key(0), b"hi all").unwrap();
    assert_eq!(inbound.open(&sealed).unwrap(), b"hi all");
    let second = outbound.seal(&alice.account(), &alice.device_key(0), b"again").unwrap();
    let decoded = GroupSealed::from_bytes(&second.to_bytes().unwrap()).unwrap();
    assert_eq!(inbound.open(&decoded).unwrap(), b"again");
}

#[test]
fn someone_given_the_key_later_cannot_read_what_came_before() {
    let group = ServerId::new();
    let alice = Person::new(1);
    let mut outbound = OutboundSenderKey::new(group, NOW_MS);
    let earlier = outbound.seal(&alice.account(), &alice.device_key(0), b"before you joined").unwrap();

    let mut newcomer = InboundSenderKeys::new();
    newcomer.accept(&alice.account(), &alice.device_key(0), &outbound.share()).unwrap();
    assert_eq!(newcomer.open(&earlier), Err(PrivacyError::Unreadable));

    let later = outbound.seal(&alice.account(), &alice.device_key(0), b"welcome").unwrap();
    assert_eq!(newcomer.open(&later).unwrap(), b"welcome");
}

#[test]
fn an_earlier_share_from_the_same_sender_reopens_older_messages() {
    let group = ServerId::new();
    let alice = Person::new(1);
    let mut outbound = OutboundSenderKey::new(group, NOW_MS);
    let first_share = outbound.share();
    let earlier = outbound.seal(&alice.account(), &alice.device_key(0), b"early").unwrap();
    let later_share = outbound.share();

    let mut inbound = InboundSenderKeys::new();
    inbound.accept(&alice.account(), &alice.device_key(0), &later_share).unwrap();
    inbound.accept(&alice.account(), &alice.device_key(0), &first_share).unwrap();
    assert_eq!(inbound.len(), 1);
    assert_eq!(inbound.open(&earlier).unwrap(), b"early");
}

#[test]
fn a_message_from_an_unknown_key_says_so() {
    let alice = Person::new(1);
    let mut outbound = OutboundSenderKey::new(ServerId::new(), NOW_MS);
    let sealed = outbound.seal(&alice.account(), &alice.device_key(0), b"hi").unwrap();
    assert_eq!(InboundSenderKeys::new().open(&sealed), Err(PrivacyError::UnknownSenderKey));
}

#[test]
fn a_key_is_bound_to_the_device_and_group_it_came_with() {
    let group = ServerId::new();
    let alice = Person::new(2);
    let mallory = Person::new(1);
    let mut outbound = OutboundSenderKey::new(group, NOW_MS);
    let mut inbound = InboundSenderKeys::new();
    inbound.accept(&alice.account(), &alice.device_key(0), &outbound.share()).unwrap();
    let sealed = outbound.seal(&alice.account(), &alice.device_key(0), b"hi").unwrap();

    let mut other_device = sealed.clone();
    other_device.from_device = alice.device_key(1);
    assert_eq!(inbound.open(&other_device), Err(PrivacyError::UnknownSenderKey));

    let mut other_group = sealed.clone();
    other_group.group = ServerId::new();
    assert_eq!(inbound.open(&other_group), Err(PrivacyError::UnknownSenderKey));

    let mut other_account = sealed;
    other_account.from_account = mallory.account();
    assert_eq!(inbound.open(&other_account), Err(PrivacyError::Misaddressed));

    assert_eq!(
        inbound.accept(&mallory.account(), &alice.device_key(0), &outbound.share()),
        Err(PrivacyError::Misaddressed)
    );
}

#[test]
fn a_sealed_message_names_the_sender_inside_the_seal() {
    let group = ServerId::new();
    let alice = Person::new(1);
    let mallory = Person::new(1);
    let mut outbound = OutboundSenderKey::new(group, NOW_MS);
    let mut inbound = InboundSenderKeys::new();
    inbound.accept(&mallory.account(), &mallory.device_key(0), &outbound.share()).unwrap();
    let mut sealed = outbound.seal(&alice.account(), &alice.device_key(0), b"from alice").unwrap();
    sealed.from_account = mallory.account();
    sealed.from_device = mallory.device_key(0);
    assert_eq!(inbound.open(&sealed), Err(PrivacyError::Misaddressed));
}

#[test]
fn a_share_with_the_wrong_id_is_refused() {
    let outbound = OutboundSenderKey::new(ServerId::new(), NOW_MS);
    let other = OutboundSenderKey::new(ServerId::new(), NOW_MS);
    let alice = Person::new(1);
    let mut mixed = outbound.share();
    mixed.session_id = other.session_id();
    assert_eq!(
        InboundSenderKeys::new().accept(&alice.account(), &alice.device_key(0), &mixed),
        Err(PrivacyError::Misaddressed)
    );
    let mut broken = outbound.share();
    broken.key.truncate(4);
    assert_eq!(
        InboundSenderKeys::new().accept(&alice.account(), &alice.device_key(0), &broken),
        Err(PrivacyError::Unreadable)
    );
}

#[test]
fn a_changed_group_message_does_not_open() {
    let alice = Person::new(1);
    let mut outbound = OutboundSenderKey::new(ServerId::new(), NOW_MS);
    let mut inbound = InboundSenderKeys::new();
    inbound.accept(&alice.account(), &alice.device_key(0), &outbound.share()).unwrap();
    let mut sealed = outbound.seal(&alice.account(), &alice.device_key(0), b"hi").unwrap();
    sealed.body[3] ^= 1;
    assert_eq!(inbound.open(&sealed), Err(PrivacyError::Unreadable));
}

#[test]
fn a_sender_key_is_replaced_after_a_week_a_thousand_messages_or_a_removal() {
    let alice = Person::new(1);
    let bob = Person::new(2);
    let members = vec![bob.device_key(0), bob.device_key(1)];
    let mut outbound = OutboundSenderKey::new(ServerId::new(), NOW_MS);
    outbound.mark_shared(members.clone());
    assert!(!outbound.must_replace(NOW_MS + 1, &members));
    assert!(outbound.must_replace(NOW_MS + SENDER_KEY_MAX_AGE_MS, &members));
    assert!(outbound.must_replace(NOW_MS + 1, &members[..1]));

    for _ in 0..SENDER_KEY_MAX_MESSAGES {
        outbound.seal(&alice.account(), &alice.device_key(0), b"x").unwrap();
    }
    assert!(outbound.is_worn_out(NOW_MS + 1));
}

#[test]
fn only_devices_without_the_key_are_listed_for_sharing() {
    let bob = Person::new(2);
    let carol = Person::new(1);
    let mut outbound = OutboundSenderKey::new(ServerId::new(), NOW_MS);
    outbound.mark_shared([bob.device_key(0)]);
    let mut expected = vec![bob.device_key(1), carol.device_key(0)];
    expected.sort();
    assert_eq!(
        outbound.not_shared_with([bob.device_key(0), bob.device_key(1), carol.device_key(0), carol.device_key(0)]),
        expected
    );
}

#[test]
fn sender_keys_survive_saving() {
    let at_rest_key = [9u8; 32];
    let group = ServerId::new();
    let alice = Person::new(1);
    let bob = Person::new(1);
    let mut outbound = OutboundSenderKey::new(group, NOW_MS);
    outbound.mark_shared([bob.device_key(0)]);
    let mut inbound = InboundSenderKeys::new();
    inbound.accept(&alice.account(), &alice.device_key(0), &outbound.share()).unwrap();
    let first = outbound.seal(&alice.account(), &alice.device_key(0), b"one").unwrap();

    let mut outbound = OutboundSenderKey::load(&outbound.save(&at_rest_key).unwrap(), &at_rest_key).unwrap();
    let mut inbound = InboundSenderKeys::load(&inbound.save(&at_rest_key).unwrap(), &at_rest_key).unwrap();
    assert_eq!(outbound.group(), group);
    assert!(outbound.not_shared_with([bob.device_key(0)]).is_empty());

    let second = outbound.seal(&alice.account(), &alice.device_key(0), b"two").unwrap();
    assert_eq!(inbound.open(&first).unwrap(), b"one");
    assert_eq!(inbound.open(&second).unwrap(), b"two");

    assert!(matches!(InboundSenderKeys::load(&inbound.save(&at_rest_key).unwrap(), &[0u8; 32]), Err(PrivacyError::BadSave)));
    assert!(matches!(OutboundSenderKey::load(b"plain", &at_rest_key), Err(PrivacyError::BadSave)));
}

#[test]
fn forgetting_a_device_or_group_drops_its_keys() {
    let group = ServerId::new();
    let other_group = ServerId::new();
    let alice = Person::new(2);
    let mut inbound = InboundSenderKeys::new();
    for (device, group) in [(0, group), (1, group), (0, other_group)] {
        let outbound = OutboundSenderKey::new(group, NOW_MS);
        inbound.accept(&alice.account(), &alice.device_key(device), &outbound.share()).unwrap();
    }
    assert_eq!(inbound.len(), 3);
    inbound.forget_device(&alice.device_key(1));
    assert_eq!(inbound.len(), 2);
    inbound.forget_group(&other_group);
    assert_eq!(inbound.len(), 1);
    inbound.forget_group(&group);
    assert!(inbound.is_empty());
}
