use crate::identity::{Identity, Signature};
use crate::ids::{ServerId, UserId};
use crate::permissions::Permissions;
use crate::store::ServerState;
use serde::{Deserialize, Serialize};

const INSTALL_DOMAIN: &str = "commy-bot-install/v1";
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
    #[error("adding a bot needs Manage Server")]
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
        if !state.server.permissions_for(self.by).allows(Permissions::MANAGE_SERVER) {
            return Err(InstallRefused::NotAllowed);
        }
        Ok(())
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
    fn only_a_member_with_manage_server_can_ask_for_a_bot() {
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
        let forged = BotInstall { by: owner, ..by_member.clone() };
        assert_eq!(forged.check("Airlock", &state, now), Err(InstallRefused::BadSignature));
        let elsewhere = BotInstall::sign("Airlock", ServerId::new(), owner, now, &identity_for(owner));
        assert_eq!(elsewhere.check("Airlock", &state, now), Err(InstallRefused::OtherServer));

        let json = serde_json::to_string(&asked).unwrap();
        assert_eq!(serde_json::from_str::<BotInstall>(&json).unwrap(), asked);
    }
}
