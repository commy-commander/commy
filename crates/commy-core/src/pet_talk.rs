use crate::identity::{Identity, IdentityKey, Signature};
use crate::ids::{ChannelId, ServerId, UserId};
use crate::letter;
use crate::permissions::Permissions;
use crate::store::ServerState;
use serde::{Deserialize, Serialize};

const REQUEST_DOMAIN: &str = "commy-pet-talk/v1";
const LETTER_DOMAIN: &[u8] = b"commy-pet-talk-letter/v1";
pub const TALKER: &str = "Buddy";
pub const MAX_LETTER_CHARS: usize = 6_000;
pub const MAX_MODEL_CHARS: usize = 100;
pub const MAX_MANNER_CHARS: usize = 1_000;
pub const GOOD_FOR_MS: i64 = 5 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkAsk {
    Look,
    Connect,
    Pause,
    Resume,
    Model(String),
    Disconnect,
    Manner(String),
    Voice(String),
    Visit(ChannelId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkRequest {
    pub server: ServerId,
    pub by: UserId,
    pub at: i64,
    pub ask: TalkAsk,
    pub sig: Signature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TalkRefused {
    #[error("the request is for another server")]
    OtherServer,
    #[error("the request is too old")]
    Stale,
    #[error("the person who asked is not a member")]
    NotMember,
    #[error("the person who asked has no identity key here")]
    NoKey,
    #[error("the request's signature does not match")]
    BadSignature,
    #[error("this needs Manage Server")]
    NotAllowed,
}

impl TalkAsk {
    pub fn named(name: &str, words: Option<&str>) -> Option<Self> {
        Some(match name {
            "look" => Self::Look,
            "connect" => Self::Connect,
            "pause" => Self::Pause,
            "resume" => Self::Resume,
            "disconnect" => Self::Disconnect,
            "model" => Self::Model(words.filter(|m| !m.is_empty() && m.len() <= MAX_MODEL_CHARS)?.to_string()),
            "voice" => Self::Voice(words.filter(|v| v.len() <= MAX_MODEL_CHARS)?.to_string()),
            "visit" => Self::Visit(words?.parse().ok()?),
            "manner" => Self::Manner(tidy_manner(words?)?),
            _ => return None,
        })
    }

    pub fn changes_something(&self) -> bool {
        *self != Self::Look
    }

    pub fn needs_manage_server(&self) -> bool {
        !matches!(self, Self::Visit(_))
    }
}

pub fn tidy_manner(text: &str) -> Option<String> {
    let tidy: String = text.trim().chars().filter(|c| !c.is_control() || *c == '\n').collect();
    (tidy.chars().count() <= MAX_MANNER_CHARS).then_some(tidy)
}

impl TalkRequest {
    pub fn sign(server: ServerId, by: UserId, at: i64, ask: TalkAsk, identity: &Identity) -> Self {
        let sig = identity.sign(&signing_bytes(server, by, at, &ask));
        Self { server, by, at, ask, sig }
    }

    pub fn check(&self, state: &ServerState, now_ms: i64) -> Result<(), TalkRefused> {
        if self.server != state.server.id {
            return Err(TalkRefused::OtherServer);
        }
        if !self.is_fresh(now_ms) {
            return Err(TalkRefused::Stale);
        }
        if !state.server.is_current_member(self.by) {
            return Err(TalkRefused::NotMember);
        }
        let key = state.profiles.get(&self.by).and_then(|p| p.identity).ok_or(TalkRefused::NoKey)?;
        if !self.is_from(&key) {
            return Err(TalkRefused::BadSignature);
        }
        if self.ask.needs_manage_server() && !state.server.permissions_for(self.by).allows(Permissions::MANAGE_SERVER) {
            return Err(TalkRefused::NotAllowed);
        }
        Ok(())
    }

    pub fn is_from(&self, key: &IdentityKey) -> bool {
        key.verify(&signing_bytes(self.server, self.by, self.at, &self.ask), &self.sig)
    }

    pub fn is_fresh(&self, now_ms: i64) -> bool {
        now_ms.checked_sub(self.at).is_some_and(|age| age.abs() <= GOOD_FOR_MS)
    }

    pub fn seal(&self, talker: &IdentityKey) -> Option<String> {
        letter::seal(LETTER_DOMAIN, &postcard::to_stdvec(self).ok()?, talker).filter(|text| text.len() <= MAX_LETTER_CHARS)
    }

    pub fn open(sealed: &str, talker: &Identity) -> Option<Self> {
        let plain = (sealed.len() <= MAX_LETTER_CHARS).then(|| letter::open(LETTER_DOMAIN, sealed, talker))??;
        postcard::from_bytes(&plain).ok()
    }
}

fn signing_bytes(server: ServerId, by: UserId, at: i64, ask: &TalkAsk) -> Vec<u8> {
    postcard::to_stdvec(&(REQUEST_DOMAIN, server, by, at, ask)).expect("postcard encodes plain tuples")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_signed_sealed_and_short_lived() {
        let (owner, talker) = (Identity::generate(), Identity::generate());
        let request = TalkRequest::sign(ServerId::new(), UserId::new(), 1_000, TalkAsk::Model("maker/model".into()), &owner);
        let sealed = request.seal(&talker.public()).unwrap();
        assert_eq!(TalkRequest::open(&sealed, &talker), Some(request.clone()));
        assert_eq!(TalkRequest::open(&sealed, &owner), None);
        assert!(request.is_from(&owner.public()) && !request.is_from(&talker.public()));
        assert!(!TalkRequest { ask: TalkAsk::Disconnect, ..request.clone() }.is_from(&owner.public()));
        assert!(!TalkRequest { server: ServerId::new(), ..request.clone() }.is_from(&owner.public()));
        assert!(request.is_fresh(1_000 + GOOD_FOR_MS) && !request.is_fresh(1_001 + GOOD_FOR_MS));
        assert!(!TalkRequest { at: i64::MIN, ..request }.is_fresh(1_000));
    }

    #[test]
    fn how_a_pet_acts_is_tidied_and_always_fits_in_a_letter() {
        assert_eq!(TalkAsk::named("manner", Some("  Be kind.\r\nBe\u{0} brief. ")), Some(TalkAsk::Manner("Be kind.\nBe brief.".into())));
        assert_eq!(TalkAsk::named("manner", Some("")), Some(TalkAsk::Manner(String::new())));
        assert_eq!(TalkAsk::named("manner", None), None);
        assert_eq!(TalkAsk::named("manner", Some(&"x".repeat(MAX_MANNER_CHARS + 1))), None);
        let longest = TalkAsk::named("manner", Some(&"\u{1f319}".repeat(MAX_MANNER_CHARS))).unwrap();
        let (owner, talker) = (Identity::generate(), Identity::generate());
        let request = TalkRequest::sign(ServerId::new(), UserId::new(), i64::MAX, longest, &owner);
        assert!(TalkRequest::open(&request.seal(&talker.public()).unwrap(), &talker).is_some());
    }

    #[test]
    fn only_someone_who_manages_the_server_is_heard() {
        use crate::test_support::{fixture, identity_for, join};
        let (mut state, _, owner) = fixture();
        let member = join(&mut state, "member");
        let (server, now) = (state.server.id, 1_800_000_000_000);
        let ask = |by, server| TalkRequest::sign(server, by, now, TalkAsk::Connect, &identity_for(by));
        assert_eq!(ask(owner, server).check(&state, now), Ok(()));
        assert_eq!(ask(member, server).check(&state, now), Err(TalkRefused::NotAllowed));
        assert_eq!(ask(owner, ServerId::new()).check(&state, now), Err(TalkRefused::OtherServer));
        assert_eq!(ask(owner, server).check(&state, now + GOOD_FOR_MS + 1), Err(TalkRefused::Stale));
        assert_eq!(ask(UserId::new(), server).check(&state, now), Err(TalkRefused::NotMember));
        assert_eq!(TalkRequest { by: owner, ..ask(member, server) }.check(&state, now), Err(TalkRefused::BadSignature));
        assert_eq!(TalkRequest { ask: TalkAsk::Disconnect, ..ask(owner, server) }.check(&state, now), Err(TalkRefused::BadSignature));
    }
}
