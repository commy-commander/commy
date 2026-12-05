use crate::bot_keys::{LaneKeys, Owed};
use crate::channel_key::KeyId;
use crate::day_chain;
use crate::identity::{Identity, IdentityKey, Signature};
use crate::ids::{ChannelId, ServerId, UserId};
use crate::store::ServerState;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use curve25519_dalek::montgomery::MontgomeryPoint;
use serde::{Deserialize, Serialize};

const INSTALL_DOMAIN: &str = "commy-bot-install/v1";
const LETTER_DOMAIN: &[u8] = b"commy-bot-install-letter/v1";
const LETTER_HEAD_BYTES: usize = 32 + 12;
pub const MAX_LETTER_CHARS: usize = 24_000;
pub const MAX_LETTER_KEY_BYTES: usize = 12_000;
pub const INSTALL_GOOD_FOR_MS: i64 = 24 * 60 * 60 * 1000;
pub const MAX_BOT_NAME_CHARS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotInstall {
    pub bot: String,
    pub server: ServerId,
    pub by: UserId,
    pub at: i64,
    pub sig: Signature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InstallRefused {
    #[error("the request is for another server")]
    OtherServer,
    #[error("the request is for another bot")]
    OtherBot,
    #[error("the request is too old")]
    Stale,
    #[error("the person who asked is not a member")]
    NotMember,
    #[error("the person who asked has no identity key here")]
    NoKey,
    #[error("the request's signature does not match")]
    BadSignature,
    #[error("adding a bot needs Add Bots")]
    NotAllowed,
}

impl BotInstall {
    pub fn sign(bot: &str, server: ServerId, by: UserId, at: i64, identity: &Identity) -> Self {
        let bot: String = bot.trim().chars().take(MAX_BOT_NAME_CHARS).collect();
        let sig = identity.sign(&signing_bytes(&bot, server, by, at));
        Self { bot, server, by, at, sig }
    }

    pub fn check(&self, bot: &str, state: &ServerState, now_ms: i64) -> Result<(), InstallRefused> {
        if self.server != state.server.id {
            return Err(InstallRefused::OtherServer);
        }
        if !self.bot.eq_ignore_ascii_case(bot.trim()) {
            return Err(InstallRefused::OtherBot);
        }
        if (now_ms - self.at).abs() > INSTALL_GOOD_FOR_MS {
            return Err(InstallRefused::Stale);
        }
        if !state.server.is_current_member(self.by) {
            return Err(InstallRefused::NotMember);
        }
        let key = state.profiles.get(&self.by).and_then(|p| p.identity).ok_or(InstallRefused::NoKey)?;
        if !key.verify(&signing_bytes(&self.bot, self.server, self.by, self.at), &self.sig) {
            return Err(InstallRefused::BadSignature);
        }
        if !state.server.permissions_for(self.by).can_add_bots() {
            return Err(InstallRefused::NotAllowed);
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LetterKey {
    pub lane: Option<ChannelId>,
    pub key: KeyId,
    pub first_day: u32,
    pub stream: [u8; 32],
    pub entries: Vec<[u8; 32]>,
}

impl std::fmt::Debug for LetterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LetterKey({:?}, {} days, ..)", self.lane, self.entries.len())
    }
}

impl LetterKey {
    pub fn keys(&self) -> LaneKeys {
        LaneKeys { stream: self.stream, first_day: self.first_day, entries: self.entries.clone() }
    }

    fn bytes(&self) -> usize {
        72 + 32 * self.entries.len()
    }
}

impl From<Owed> for LetterKey {
    fn from(owed: Owed) -> Self {
        Self { lane: owed.lane, key: owed.key, first_day: owed.keys.first_day, stream: owed.keys.stream, entries: owed.keys.entries }
    }
}

pub fn letter_keys(owed: Vec<Owed>) -> Vec<LetterKey> {
    let mut room = MAX_LETTER_KEY_BYTES;
    owed.into_iter()
        .map(LetterKey::from)
        .take_while(|key| {
            let fits = key.bytes() <= room;
            room = room.saturating_sub(key.bytes());
            fits
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallLetter {
    pub invite: String,
    pub request: BotInstall,
    pub sync: Option<String>,
    pub keys: Vec<LetterKey>,
}

fn letter_key(shared: &[u8; 32], ephemeral: &[u8; 32], point: &[u8; 32]) -> [u8; 32] {
    day_chain::derive(shared, &[LETTER_DOMAIN, ephemeral, point])
}

impl InstallLetter {
    pub fn seal(&self, bot: &IdentityKey) -> Option<String> {
        let point = bot.agreement_point()?;
        let secret: [u8; 32] = rand::random();
        let ephemeral = MontgomeryPoint::mul_base_clamped(secret).to_bytes();
        let shared = MontgomeryPoint(point).mul_clamped(secret).to_bytes();
        if shared == [0u8; 32] {
            return None;
        }
        let nonce: [u8; 12] = rand::random();
        let plain = postcard::to_stdvec(self).ok()?;
        let cipher = Aes256Gcm::new_from_slice(&letter_key(&shared, &ephemeral, &point)).expect("32 byte key");
        let sealed = cipher.encrypt(&Nonce::from(nonce), Payload { msg: &plain, aad: LETTER_DOMAIN }).ok()?;
        let mut bytes = Vec::with_capacity(LETTER_HEAD_BYTES + sealed.len());
        bytes.extend_from_slice(&ephemeral);
        bytes.extend_from_slice(&nonce);
        bytes.extend_from_slice(&sealed);
        let text = URL_SAFE_NO_PAD.encode(bytes);
        (text.len() <= MAX_LETTER_CHARS).then_some(text)
    }

    pub fn open(sealed: &str, bot: &Identity) -> Option<Self> {
        if sealed.len() > MAX_LETTER_CHARS {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(sealed.trim()).ok()?;
        if bytes.len() <= LETTER_HEAD_BYTES {
            return None;
        }
        let ephemeral: [u8; 32] = bytes[..32].try_into().ok()?;
        let nonce: [u8; 12] = bytes[32..LETTER_HEAD_BYTES].try_into().ok()?;
        let point = bot.public().agreement_point()?;
        let shared = bot.agree(ephemeral)?;
        let cipher = Aes256Gcm::new_from_slice(&letter_key(&shared, &ephemeral, &point)).expect("32 byte key");
        let plain = cipher.decrypt(&Nonce::from(nonce), Payload { msg: &bytes[LETTER_HEAD_BYTES..], aad: LETTER_DOMAIN }).ok()?;
        postcard::from_bytes(&plain).ok()
    }
}

fn signing_bytes(bot: &str, server: ServerId, by: UserId, at: i64) -> Vec<u8> {
    postcard::to_stdvec(&(INSTALL_DOMAIN, bot, server, by, at)).expect("postcard encodes plain tuples")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{fixture, identity_for, join};

    #[test]
    fn only_a_member_who_may_add_bots_can_ask_for_one() {
        let (mut state, _, owner) = fixture();
        let member = join(&mut state, "member");
        let now = 1_800_000_000_000;
        let server = state.server.id;
        let asked = BotInstall::sign("Airlock", server, owner, now, &identity_for(owner));
        assert_eq!(asked.check("airlock", &state, now + 60_000), Ok(()));
        assert_eq!(asked.check("Hatch", &state, now), Err(InstallRefused::OtherBot));
        assert_eq!(asked.check("Airlock", &state, now + INSTALL_GOOD_FOR_MS + 1), Err(InstallRefused::Stale));

        let by_member = BotInstall::sign("Airlock", server, member, now, &identity_for(member));
        assert_eq!(by_member.check("Airlock", &state, now), Err(InstallRefused::NotAllowed));
        let helper = state.server.roles.len() as u32;
        let role = crate::server::Role { id: crate::ids::RoleId::new(), name: "bot helpers".into(), color: None, permissions: crate::permissions::Permissions::ADD_BOTS, position: helper, hoist: false, self_assignable: false, mentionable: false, tag: None, banner: None };
        let role_id = role.id;
        state.apply(crate::event::ServerEvent::RoleCreate { server, role }).unwrap();
        state.apply(crate::event::ServerEvent::RoleAssign { server, user: member, role: role_id }).unwrap();
        assert_eq!(by_member.check("Airlock", &state, now), Ok(()), "Add Bots is enough without Manage Server");
        let forged = BotInstall { by: owner, ..by_member.clone() };
        assert_eq!(forged.check("Airlock", &state, now), Err(InstallRefused::BadSignature));
        let elsewhere = BotInstall::sign("Airlock", ServerId::new(), owner, now, &identity_for(owner));
        assert_eq!(elsewhere.check("Airlock", &state, now), Err(InstallRefused::OtherServer));

        let json = serde_json::to_string(&asked).unwrap();
        assert_eq!(serde_json::from_str::<BotInstall>(&json).unwrap(), asked);
    }

    #[test]
    fn only_the_bot_can_open_an_install_letter() {
        let (state, _, owner) = fixture();
        let bot = Identity::generate();
        let other = Identity::generate();
        let request = BotInstall::sign("Airlock", state.server.id, owner, 1_800_000_000_000, &identity_for(owner));
        let day_lane = LetterKey { lane: Some(ChannelId::new()), key: KeyId::random(), first_day: 3, stream: [7; 32], entries: vec![[8; 32], [9; 32]] };
        let keys = vec![LetterKey { lane: None, key: KeyId::random(), first_day: 0, stream: [6; 32], entries: Vec::new() }, day_lane.clone()];
        let letter = InstallLetter { invite: "commy-invite".into(), request, sync: Some("wss://sync.example.org/sync".into()), keys };
        assert_eq!(day_lane.keys().days(), Some((3, 4)));
        assert!(!format!("{letter:?}").contains("7, 7"), "keys are never printed");

        let sealed = letter.seal(&bot.public()).unwrap();
        assert!(sealed.len() <= MAX_LETTER_CHARS);
        assert!(!sealed.contains("invite") && !sealed.contains("Airlock"), "nothing readable is left for whoever carries it");
        assert_eq!(InstallLetter::open(&sealed, &bot), Some(letter.clone()));
        assert_eq!(InstallLetter::open(&sealed, &other), None, "another key opens nothing");
        assert_ne!(letter.seal(&bot.public()).unwrap(), sealed, "each letter is sealed afresh");

        let mut bytes = URL_SAFE_NO_PAD.decode(&sealed).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert_eq!(InstallLetter::open(&URL_SAFE_NO_PAD.encode(&bytes), &bot), None, "a changed letter is refused");
        assert_eq!(InstallLetter::open("", &bot), None);
        assert_eq!(InstallLetter::open("not a letter", &bot), None);
        assert_eq!(InstallLetter::open(&"A".repeat(MAX_LETTER_CHARS + 1), &bot), None);

        let long = InstallLetter { invite: "x".repeat(MAX_LETTER_CHARS), ..letter.clone() };
        assert_eq!(long.seal(&bot.public()), None, "an invite too long to carry is not sealed");

        let owed = |entries: usize| Owed { bot: UserId::new(), lane: Some(ChannelId::new()), key: KeyId::random(), keys: LaneKeys { stream: [1; 32], first_day: 0, entries: vec![[2; 32]; entries] } };
        let many: Vec<Owed> = (0..200).map(|_| owed(11)).collect();
        let carried = letter_keys(many);
        assert!(!carried.is_empty() && carried.len() < 200, "what does not fit comes later as grants");
        let full = InstallLetter { invite: "i".repeat(2_000), keys: carried, ..letter };
        assert!(full.seal(&bot.public()).is_some(), "a letter filled to the limit still fits");
    }
}
