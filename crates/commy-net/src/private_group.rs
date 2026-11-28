use std::collections::BTreeSet;

use commy_core::{channel_key, Attachment, ChannelId, IdentityKey, Message, MessageId, ServerId, ServerState, UserId};
use commy_privacy::{DeviceKey, Envelope, GroupSealed, OutboundSenderKey, PrivacyError, Recipient, SenderKeyShare};
use serde::{Deserialize, Serialize};

use crate::private_dm::{Keeper, Privacy};

const SHARE_MARK: &[u8] = b"commy-sender-key-share/v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PrivateBody {
    server: ServerId,
    channel: ChannelId,
    message: MessageId,
    author: UserId,
    content: String,
    attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupOpened {
    Opened { content: String, attachments: Vec<Attachment> },
    MissingKey,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailboxItem {
    History(Vec<u8>),
    SenderKey(ServerId),
    NeedsList(IdentityKey),
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupShape {
    pub owner: (UserId, IdentityKey),
    pub members: Vec<(UserId, IdentityKey)>,
    pub missing_identity: bool,
}

impl GroupShape {
    pub fn of(state: &ServerState) -> Option<Self> {
        if !state.server.group {
            return None;
        }
        let owner = (state.server.owner, state.identity_of(state.server.owner)?);
        let mut members = Vec::new();
        let mut missing_identity = false;
        for member in state.server.members.iter().filter(|member| state.server.is_current_member(member.user)) {
            match state.identity_of(member.user) {
                Some(key) => members.push((member.user, key)),
                None => missing_identity = true,
            }
        }
        Some(Self { owner, members, missing_identity })
    }

    pub fn accounts(&self) -> Vec<IdentityKey> {
        self.members.iter().map(|(_, key)| *key).collect()
    }

    pub fn user_of(&self, account: &IdentityKey) -> Option<UserId> {
        self.members.iter().chain(std::iter::once(&self.owner)).find(|(_, key)| key == account).map(|(user, _)| *user)
    }
}

pub fn is_private(message: &Message) -> bool {
    channel_key::is_private_body(&message.content)
}

fn sealed_of(message: &Message) -> Option<GroupSealed> {
    GroupSealed::from_bytes(&channel_key::private_body(&message.content)?).ok()
}

impl Keeper {
    fn wants_private(&self, account: &IdentityKey) -> Option<bool> {
        if *account == self.me {
            return self.own_setting();
        }
        self.partner_known(account).then(|| self.partner_list(account).is_some_and(|list| list.list.private_dms))
    }

    pub fn group_privacy(&self, owner: &IdentityKey, members: &[IdentityKey]) -> Privacy {
        match self.wants_private(owner) {
            Some(false) => return Privacy::Plain,
            Some(true) => {}
            None if *owner == self.me => return Privacy::WaitingForUs,
            None => return Privacy::WaitingForThem,
        }
        if self.own.is_none() {
            return Privacy::WaitingForUs;
        }
        let without_keys = self.group_waiting_for(members);
        if without_keys.iter().any(|member| !self.partner_known(member)) {
            return Privacy::WaitingForThem;
        }
        if !without_keys.is_empty() {
            return Privacy::OlderApp;
        }
        Privacy::Private
    }

    pub fn privacy_of(&self, shape: &GroupShape) -> Privacy {
        match self.group_privacy(&shape.owner.1, &shape.accounts()) {
            Privacy::Private if shape.missing_identity => Privacy::OlderApp,
            privacy => privacy,
        }
    }

    pub fn group_waiting_for(&self, members: &[IdentityKey]) -> Vec<IdentityKey> {
        let mut waiting: Vec<IdentityKey> = members.iter().copied().filter(|member| *member != self.me && self.partner_list(member).is_none()).collect();
        waiting.sort();
        waiting.dedup();
        waiting
    }

    fn group_recipients(&self, members: &[IdentityKey]) -> Vec<Recipient> {
        let mut accounts: Vec<IdentityKey> = members.iter().copied().filter(|member| *member != self.me).collect();
        accounts.sort();
        accounts.dedup();
        let lists = self.own.iter().chain(accounts.iter().filter_map(|account| self.partner_list(account)));
        let mine = self.device_key();
        lists
            .flat_map(|list| list.list.devices.iter().map(|device| Recipient { account: list.list.account, device: device.key }))
            .filter(|recipient| recipient.device != mine)
            .collect()
    }

    pub fn group_missing_sessions(&self, members: &[IdentityKey]) -> Vec<IdentityKey> {
        let mut accounts: Vec<IdentityKey> = self
            .group_recipients(members)
            .into_iter()
            .filter(|recipient| !self.device.has_session_with(&recipient.device))
            .map(|recipient| recipient.account)
            .collect();
        accounts.sort();
        accounts.dedup();
        accounts
    }

    fn fresh_sender_key(&mut self, group: ServerId, now_ms: i64) -> Result<(), PrivacyError> {
        let outbound = OutboundSenderKey::new(group, now_ms);
        let (me, mine) = (self.me, self.device_key());
        self.group_in.accept(&me, &mine, &outbound.share())?;
        self.group_out.insert(group, outbound);
        Ok(())
    }

    pub fn group_shares(&mut self, group: ServerId, members: &[IdentityKey], now_ms: i64) -> Result<Vec<(IdentityKey, DeviceKey, Vec<u8>)>, PrivacyError> {
        let recipients = self.group_recipients(members);
        let devices: Vec<DeviceKey> = recipients.iter().map(|recipient| recipient.device).collect();
        let replace = self.group_out.get(&group).is_none_or(|outbound| outbound.must_replace(now_ms, &devices));
        if replace {
            self.fresh_sender_key(group, now_ms)?;
        }
        let outbound = self.group_out.get(&group).ok_or(PrivacyError::UnknownSenderKey)?;
        let missing: BTreeSet<DeviceKey> = outbound.not_shared_with(devices.iter().copied()).into_iter().collect();
        let share = outbound.share();
        let reached: BTreeSet<IdentityKey> = recipients
            .iter()
            .filter(|recipient| !missing.contains(&recipient.device) || self.device.has_session_with(&recipient.device))
            .map(|recipient| recipient.account)
            .collect();
        let unreached: Vec<DeviceKey> = recipients
            .iter()
            .filter(|recipient| recipient.account != self.me && !reached.contains(&recipient.account))
            .map(|recipient| recipient.device)
            .collect();
        if !unreached.is_empty() {
            return Err(PrivacyError::NeedsKeys(unreached));
        }
        let mut plain = SHARE_MARK.to_vec();
        plain.extend(share.to_bytes()?);
        let me = self.me;
        let mut out = Vec::new();
        let ready: Vec<Recipient> = recipients
            .into_iter()
            .filter(|recipient| missing.contains(&recipient.device) && self.device.has_session_with(&recipient.device))
            .collect();
        for recipient in &ready {
            let sealed = self.device.seal(&me, std::slice::from_ref(recipient), &plain)?;
            out.push((recipient.account, recipient.device, sealed.to_bytes()?));
        }
        Ok(out)
    }

    pub fn shares_delivered(&mut self, group: ServerId, devices: &[DeviceKey]) {
        if let Some(outbound) = self.group_out.get_mut(&group) {
            outbound.mark_shared(devices.iter().copied());
        }
    }

    pub fn seal_group(&mut self, group: ServerId, message: &Message, content: &str, attachments: &[Attachment]) -> Result<String, PrivacyError> {
        let body = PrivateBody {
            server: group,
            channel: message.channel,
            message: message.id,
            author: message.author,
            content: content.to_string(),
            attachments: attachments.to_vec(),
        };
        let plain = commy_core::wire_layout::encode(&body).map_err(|_| PrivacyError::Encoding)?;
        let (me, mine) = (self.me, self.device_key());
        let outbound = self.group_out.get_mut(&group).ok_or(PrivacyError::UnknownSenderKey)?;
        let sealed = outbound.seal(&me, &mine, &plain)?;
        Ok(channel_key::wrap_private_body(&sealed.to_bytes()?))
    }

    pub fn open_group(&mut self, group: ServerId, message: &Message, author: Option<IdentityKey>) -> GroupOpened {
        let Some(sealed) = sealed_of(message) else { return GroupOpened::Unreadable };
        if sealed.group != group || Some(sealed.from_account) != author {
            return GroupOpened::Unreadable;
        }
        let plain = match self.group_in.open(&sealed) {
            Ok(plain) => plain,
            Err(PrivacyError::UnknownSenderKey) => return GroupOpened::MissingKey,
            Err(_) => return GroupOpened::Unreadable,
        };
        let Ok(body) = commy_core::wire_layout::decode::<PrivateBody>(&plain) else { return GroupOpened::Unreadable };
        let matches = body.server == group && body.channel == message.channel && body.message == message.id && body.author == message.author;
        if !matches {
            return GroupOpened::Unreadable;
        }
        GroupOpened::Opened { content: body.content, attachments: body.attachments }
    }

    pub fn open_mailbox(&mut self, bytes: &[u8]) -> MailboxItem {
        let Ok(sealed) = Envelope::from_bytes(bytes) else { return MailboxItem::Nothing };
        if sealed.from_device == self.device_key() {
            return MailboxItem::Nothing;
        }
        let from_me = sealed.from_account == self.me;
        let list = if from_me { self.own.clone() } else { self.partner_list(&sealed.from_account).cloned() };
        let Some(list) = list.filter(|list| list.list.device(&sealed.from_device).is_some()) else {
            return MailboxItem::NeedsList(sealed.from_account);
        };
        let me = self.me;
        let Ok(plain) = self.device.open(&me, &list, &sealed) else { return MailboxItem::Nothing };
        match plain.strip_prefix(SHARE_MARK) {
            Some(share) => {
                let Ok(share) = SenderKeyShare::from_bytes(share) else { return MailboxItem::Nothing };
                match self.group_in.accept(&sealed.from_account, &sealed.from_device, &share) {
                    Ok(()) => MailboxItem::SenderKey(share.group),
                    Err(_) => MailboxItem::Nothing,
                }
            }
            None if from_me => MailboxItem::History(plain),
            None => MailboxItem::Nothing,
        }
    }

    pub fn forget_group(&mut self, group: &ServerId) {
        self.group_out.remove(group);
        self.group_in.forget_group(group);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::private_dm::tests::{Directory, Side};

    struct Group {
        id: ServerId,
        channel: ChannelId,
        owner: IdentityKey,
        members: Vec<IdentityKey>,
    }

    impl Group {
        fn of(sides: &[&Side]) -> Self {
            Self {
                id: ServerId::new(),
                channel: ChannelId::new(),
                owner: sides[0].identity.public(),
                members: sides.iter().map(|side| side.identity.public()).collect(),
            }
        }
    }

    fn meet_all(side: &mut Side, group: &Group, directory: &mut Directory, now: i64) {
        for member in &group.members {
            side.meet(member, directory, now);
        }
    }

    fn deliver(from: &mut Side, group: &Group, now: i64, to: &mut [&mut Side]) {
        let shares = from.keeper.group_shares(group.id, &group.members, now).unwrap();
        let devices: Vec<DeviceKey> = shares.iter().map(|(_, device, _)| *device).collect();
        for (_, device, bytes) in &shares {
            for side in to.iter_mut().filter(|side| side.keeper.device_key() == *device) {
                assert!(matches!(side.keeper.open_mailbox(bytes), MailboxItem::SenderKey(id) if id == group.id));
            }
        }
        from.keeper.shares_delivered(group.id, &devices);
    }

    fn send(from: &mut Side, group: &Group, text: &str) -> Message {
        let mut message = Message::new(group.channel, from.profile.id, "");
        message.content = from.keeper.seal_group(group.id, &message, text, &[]).unwrap();
        message
    }

    fn read(side: &mut Side, group: &Group, message: &Message, author: IdentityKey) -> GroupOpened {
        side.keeper.open_group(group.id, message, Some(author))
    }

    fn opened(text: &str) -> GroupOpened {
        GroupOpened::Opened { content: text.into(), attachments: Vec::new() }
    }

    #[test]
    fn the_owners_setting_makes_a_group_private_and_goes_plainly_while_a_member_is_on_an_older_app() {
        let mut directory = Directory::new();
        let mut owner = Side::new("owner");
        let mut member = Side::new("member");
        let late = Side::new("late");
        owner.keeper.set_private(true);
        owner.tend(&mut directory, 1_000);
        member.tend(&mut directory, 1_000);
        let group = Group::of(&[&owner, &member, &late]);
        assert_eq!(member.keeper.group_privacy(&group.owner, &group.members), Privacy::WaitingForThem);
        meet_all(&mut member, &group, &mut directory, 2_000);
        assert_eq!(member.keeper.group_privacy(&group.owner, &group.members), Privacy::OlderApp);
        assert_eq!(member.keeper.group_waiting_for(&group.members), vec![late.identity.public()]);
        meet_all(&mut owner, &group, &mut directory, 2_000);
        assert_eq!(owner.keeper.group_privacy(&group.owner, &group.members), Privacy::OlderApp);
        let two = Group { members: group.members[..2].to_vec(), ..Group::of(&[&owner, &member]) };
        assert_eq!(owner.keeper.group_privacy(&two.owner, &two.members), Privacy::Private);
        assert_eq!(member.keeper.group_privacy(&owner.identity.public(), &two.members), Privacy::Private);
    }

    #[test]
    fn a_group_waits_until_the_owners_setting_is_known() {
        let mut directory = Directory::new();
        let mut owner = Side::new("owner");
        let mut member = Side::new("member");
        owner.tend(&mut directory, 1_000);
        member.tend(&mut directory, 1_000);
        let group = Group::of(&[&owner, &member]);
        assert_eq!(member.keeper.group_privacy(&group.owner, &group.members), Privacy::WaitingForThem);
        meet_all(&mut member, &group, &mut directory, 2_000);
        assert_eq!(member.keeper.group_privacy(&group.owner, &group.members), Privacy::Plain);
        let fresh = owner.linked();
        assert_eq!(fresh.keeper.group_privacy(&group.owner, &group.members), Privacy::WaitingForUs);
    }

    #[test]
    fn every_member_reads_a_private_group_message_once_the_key_reaches_them() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        let mut carol = Side::new("carol");
        alice.keeper.set_private(true);
        for side in [&mut alice, &mut bob, &mut carol] {
            side.tend(&mut directory, 1_000);
        }
        let group = Group::of(&[&alice, &bob, &carol]);
        for side in [&mut alice, &mut bob, &mut carol] {
            meet_all(side, &group, &mut directory, 2_000);
        }
        let shares = alice.keeper.group_shares(group.id, &group.members, 3_000).unwrap();
        assert_eq!(shares.len(), 2);
        let for_carol = shares.iter().find(|(_, device, _)| *device == carol.keeper.device_key()).unwrap().2.clone();
        let for_bob = shares.iter().find(|(_, device, _)| *device == bob.keeper.device_key()).unwrap().2.clone();
        assert!(shares.iter().all(|(account, _, _)| *account != alice.identity.public()));
        alice.keeper.shares_delivered(group.id, &shares.iter().map(|(_, device, _)| *device).collect::<Vec<_>>());
        assert_eq!(bob.keeper.open_mailbox(&for_bob), MailboxItem::SenderKey(group.id));
        let message = send(&mut alice, &group, "plans for friday");
        assert!(is_private(&message));
        assert!(!message.content.contains("friday"));
        assert_eq!(read(&mut bob, &group, &message, alice.identity.public()), opened("plans for friday"));
        assert_eq!(read(&mut bob, &group, &message, alice.identity.public()), opened("plans for friday"), "a message opens again later");
        let alice_key = alice.identity.public();
        assert_eq!(read(&mut alice, &group, &message, alice_key), opened("plans for friday"), "the sender reads its own message");
        assert_eq!(read(&mut carol, &group, &message, alice_key), GroupOpened::MissingKey);
        assert_eq!(carol.keeper.open_mailbox(&for_carol), MailboxItem::SenderKey(group.id));
        assert_eq!(read(&mut carol, &group, &message, alice_key), opened("plans for friday"));
    }

    #[test]
    fn a_key_is_shared_once_and_replaced_when_a_member_leaves() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        let mut carol = Side::new("carol");
        alice.keeper.set_private(true);
        for side in [&mut alice, &mut bob, &mut carol] {
            side.tend(&mut directory, 1_000);
        }
        let group = Group::of(&[&alice, &bob, &carol]);
        meet_all(&mut alice, &group, &mut directory, 2_000);
        for side in [&mut bob, &mut carol] {
            side.meet(&alice.identity.public(), &mut directory, 2_000);
        }
        deliver(&mut alice, &group, 3_000, &mut [&mut bob, &mut carol]);
        assert!(alice.keeper.group_shares(group.id, &group.members, 3_100).unwrap().is_empty());
        let before = send(&mut alice, &group, "before");

        let smaller = Group { members: group.members[..2].to_vec(), ..group };
        deliver(&mut alice, &smaller, 4_000, &mut [&mut bob]);
        let after = send(&mut alice, &smaller, "after carol left");
        assert_eq!(read(&mut carol, &smaller, &before, alice.identity.public()), opened("before"));
        assert_eq!(read(&mut carol, &smaller, &after, alice.identity.public()), GroupOpened::MissingKey);
        assert_eq!(read(&mut bob, &smaller, &after, alice.identity.public()), opened("after carol left"));
    }

    #[test]
    fn a_key_wears_out_after_a_week() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let group = Group::of(&[&alice, &bob]);
        meet_all(&mut alice, &group, &mut directory, 2_000);
        assert_eq!(alice.keeper.group_shares(group.id, &group.members, 3_000).unwrap().len(), 1);
        alice.keeper.shares_delivered(group.id, &[bob.keeper.device_key()]);
        assert!(alice.keeper.group_shares(group.id, &group.members, 4_000).unwrap().is_empty());
        let week = commy_privacy::SENDER_KEY_MAX_AGE_MS;
        assert_eq!(alice.keeper.group_shares(group.id, &group.members, 3_000 + week).unwrap().len(), 1);
    }

    #[test]
    fn a_member_without_any_session_holds_the_message_back() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let group = Group::of(&[&alice, &bob]);
        let lists = directory.list_of(&bob.identity.public());
        alice.keeper.note_claimed(&bob.identity.public(), lists.as_deref(), 2_000);
        assert_eq!(alice.keeper.group_missing_sessions(&group.members), vec![bob.identity.public()]);
        assert!(matches!(alice.keeper.group_shares(group.id, &group.members, 3_000), Err(PrivacyError::NeedsKeys(_))));
    }

    #[test]
    fn a_message_moved_to_another_group_or_author_is_refused() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let group = Group::of(&[&alice, &bob]);
        meet_all(&mut alice, &group, &mut directory, 2_000);
        bob.meet(&alice.identity.public(), &mut directory, 2_000);
        deliver(&mut alice, &group, 3_000, &mut [&mut bob]);
        let message = send(&mut alice, &group, "real");
        let mut moved = Message::new(group.channel, alice.profile.id, "");
        moved.content = message.content.clone();
        assert_eq!(read(&mut bob, &group, &moved, alice.identity.public()), GroupOpened::Unreadable);
        assert_eq!(bob.keeper.open_group(group.id, &message, Some(bob.identity.public())), GroupOpened::Unreadable);
        assert_eq!(bob.keeper.open_group(ServerId::new(), &message, Some(alice.identity.public())), GroupOpened::Unreadable);
    }

    #[test]
    fn a_share_from_someone_unknown_asks_for_their_list_first() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let group = Group::of(&[&alice, &bob]);
        meet_all(&mut alice, &group, &mut directory, 2_000);
        let shares = alice.keeper.group_shares(group.id, &group.members, 3_000).unwrap();
        let alice_key = alice.identity.public();
        assert_eq!(bob.keeper.open_mailbox(&shares[0].2), MailboxItem::NeedsList(alice_key));
        let list = directory.list_of(&alice_key);
        bob.keeper.note_claimed(&alice_key, list.as_deref(), 3_100);
        assert_eq!(bob.keeper.open_mailbox(&shares[0].2), MailboxItem::SenderKey(group.id));
        assert_eq!(bob.keeper.open_mailbox(&shares[0].2), MailboxItem::Nothing, "a replayed share is refused");
    }

    #[test]
    fn sender_keys_survive_a_save() {
        let mut directory = Directory::new();
        let mut alice = Side::new("alice");
        let mut bob = Side::new("bob");
        alice.keeper.set_private(true);
        alice.tend(&mut directory, 1_000);
        bob.tend(&mut directory, 1_000);
        let group = Group::of(&[&alice, &bob]);
        meet_all(&mut alice, &group, &mut directory, 2_000);
        bob.meet(&alice.identity.public(), &mut directory, 2_000);
        deliver(&mut alice, &group, 3_000, &mut [&mut bob]);
        let key = [9u8; 32];
        alice.keeper = Keeper::load(&alice.keeper.save(&key).unwrap(), &key).unwrap();
        bob.keeper = Keeper::load(&bob.keeper.save(&key).unwrap(), &key).unwrap();
        assert!(alice.keeper.group_shares(group.id, &group.members, 3_100).unwrap().is_empty());
        let message = send(&mut alice, &group, "still here");
        assert_eq!(read(&mut bob, &group, &message, alice.identity.public()), opened("still here"));
    }

    #[test]
    fn history_still_comes_through_the_same_mailbox() {
        let mut directory = Directory::new();
        let mut phone = Side::new("alice");
        let mut laptop = phone.linked();
        phone.tend(&mut directory, 1_000);
        laptop.tend(&mut directory, 1_500);
        let me = phone.identity.public();
        phone.meet(&me, &mut directory, 2_000);
        laptop.meet(&me, &mut directory, 2_000);
        let sealed = phone.keeper.seal_for_own_device(laptop.keeper.device_key(), b"history part").unwrap();
        assert_eq!(laptop.keeper.open_mailbox(&sealed), MailboxItem::History(b"history part".to_vec()));
    }
}
