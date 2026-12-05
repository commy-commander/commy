use crate::ids::{ChannelId, RoleId, UserId};
use crate::server::Server;
use serde::{Deserialize, Serialize};

pub const MAX_SCOPE_CHANNELS: usize = 100;
pub const MAX_SCOPED_BOTS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotScope {
    pub channels: Vec<ChannelId>,
    pub role: Option<RoleId>,
}

impl BotScope {
    pub fn valid(&self) -> bool {
        self.channels.len() <= MAX_SCOPE_CHANNELS
    }

    pub fn cleaned(mut self) -> Self {
        let mut seen = std::collections::BTreeSet::new();
        self.channels.retain(|c| seen.insert(*c));
        self
    }
}

pub fn limited(server: &Server, user: UserId) -> bool {
    server.bot_scopes.get(&user).is_some_and(|scope| !scope.channels.is_empty())
}

pub fn in_scope(server: &Server, user: UserId, channel: ChannelId) -> bool {
    let Some(scope) = server.bot_scopes.get(&user).filter(|s| !s.channels.is_empty()) else { return true };
    if scope.channels.contains(&channel) {
        return true;
    }
    server.channel(channel).and_then(|c| c.parent).is_some_and(|parent| scope.channels.contains(&parent))
}

pub fn may_set(server: &Server, by: UserId, bot: UserId, scope: Option<&BotScope>) -> bool {
    if bot == server.owner || bot == by || !server.permissions_for(by).can_add_bots() {
        return false;
    }
    let Some(scope) = scope else { return true };
    if !scope.valid() {
        return false;
    }
    match scope.role {
        None => true,
        Some(role) => server.roles.iter().find(|r| r.id == role).is_some_and(|r| !r.is_everyone() && server.may_hand_out(by, r)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ServerEvent;
    use crate::permissions::Permissions;
    use crate::server::Role;
    use crate::test_support::{fixture, join};

    fn role(permissions: Permissions, position: u32) -> Role {
        Role { id: RoleId::new(), name: "Orbit FM".into(), color: None, permissions, position, hoist: false, self_assignable: false, mentionable: false, tag: None, banner: None }
    }

    #[test]
    fn a_scoped_bot_sees_only_its_channels_and_their_categories() {
        let (mut state, general, owner) = fixture();
        let server = state.server.id;
        let bot = UserId::new();
        let lounge = crate::server::Channel::new("lounge", crate::server::ChannelKind::Voice, 10);
        let music = crate::server::Channel::new("music", crate::server::ChannelKind::Category, 9);
        let requests = crate::server::Channel::new("requests", crate::server::ChannelKind::Text, 11);
        let (lounge_id, music_id, requests_id) = (lounge.id, music.id, requests.id);
        state.apply(ServerEvent::ChannelCreate { server, channel: lounge }).unwrap();
        state.apply(ServerEvent::ChannelCreate { server, channel: music }).unwrap();
        state.apply(ServerEvent::ChannelCreate { server, channel: requests }).unwrap();
        state.server.channel_mut(requests_id).unwrap().parent = Some(music_id);

        let scope = BotScope { channels: vec![lounge_id, music_id, lounge_id], role: None };
        assert!(may_set(&state.server, owner, bot, Some(&scope)));
        state.apply(ServerEvent::BotScopeSet { server, bot, scope: Some(scope) }).unwrap();
        assert_eq!(state.server.bot_scopes[&bot].channels, vec![lounge_id, music_id], "repeats are dropped");
        let mut profile = crate::test_support::keyed_profile("orbit");
        profile.id = bot;
        state.apply(ServerEvent::MemberJoin { server, profile }).unwrap();
        assert!(state.server.can_view(lounge_id, bot));
        assert!(state.server.can_view(requests_id, bot), "a chosen category covers its channels");
        assert!(!state.server.can_view(general, bot));
        assert!(!state.server.can_post_in(general, bot));
        assert!(!state.server.readers_of(general).contains(&bot));
        assert!(state.server.can_view(general, owner), "people are not affected");

        state.apply(ServerEvent::BotSet { server, user: bot, bot: true }).unwrap();
        state.apply(ServerEvent::BotScopeSet { server, bot, scope: Some(BotScope { channels: vec![general], role: None }) }).unwrap();
        assert!(state.server.can_view(general, bot) && !state.server.can_view(lounge_id, bot), "a bot that is in can be given other channels");
        state.apply(ServerEvent::BotScopeSet { server, bot, scope: None }).unwrap();
        assert!(state.server.can_view(lounge_id, bot), "taking the limit away opens every channel again");
    }

    #[test]
    fn the_chosen_role_is_given_when_the_bot_joins() {
        let (mut state, general, owner) = fixture();
        let server = state.server.id;
        let bot = UserId::new();
        let fm = role(Permissions::CONNECT_VOICE | Permissions::SPEAK, 1);
        let fm_id = fm.id;
        state.apply(ServerEvent::RoleCreate { server, role: fm }).unwrap();
        state.apply(ServerEvent::BotScopeSet { server, bot, scope: Some(BotScope { channels: vec![general], role: Some(fm_id) }) }).unwrap();
        let mut profile = crate::test_support::keyed_profile("orbit");
        profile.id = bot;
        state.apply(ServerEvent::MemberJoin { server, profile }).unwrap();
        assert_eq!(state.server.member(bot).unwrap().roles, vec![fm_id]);
        assert!(may_set(&state.server, owner, bot, None));
    }

    #[test]
    fn the_chosen_role_is_given_when_the_bot_is_let_into_a_server_that_approves_joins() {
        let (mut state, general, _) = fixture();
        let server = state.server.id;
        let bot = UserId::new();
        let fm = role(Permissions::CONNECT_VOICE | Permissions::SPEAK, 1);
        let fm_id = fm.id;
        state.apply(ServerEvent::RoleCreate { server, role: fm }).unwrap();
        state.apply(ServerEvent::JoinApprovalSet { server, on: true, at: 1 }).unwrap();
        state.apply(ServerEvent::BotScopeSet { server, bot, scope: Some(BotScope { channels: vec![general], role: Some(fm_id) }) }).unwrap();
        let mut profile = crate::test_support::keyed_profile("orbit");
        profile.id = bot;
        assert_eq!(state.apply(ServerEvent::MemberJoin { server, profile: profile.clone() }), Ok(false), "nobody has let the bot in yet");
        assert_eq!(state.apply(ServerEvent::JoinAnswer { server, user: bot, admit: true }), Ok(true));
        assert_eq!(state.server.member(bot).unwrap().roles, vec![fm_id]);
        assert_eq!(state.apply(ServerEvent::MemberJoin { server, profile }), Ok(true), "the bot's own join then brings its profile");
        assert_eq!(state.server.member(bot).unwrap().roles, vec![fm_id]);
        assert!(state.profiles.contains_key(&bot));
    }

    #[test]
    fn only_someone_who_may_add_bots_sets_a_scope_and_never_on_people() {
        let (mut state, general, owner) = fixture();
        let server = state.server.id;
        let member = join(&mut state, "member");
        let bot = UserId::new();
        let scope = BotScope { channels: vec![general], role: None };
        assert!(!may_set(&state.server, member, bot, Some(&scope)), "plain members can't");
        assert!(!may_set(&state.server, owner, owner, Some(&scope)));
        assert!(!may_set(&state.server, owner, state.server.owner, Some(&scope)));
        let too_many = BotScope { channels: (0..=MAX_SCOPE_CHANNELS).map(|_| ChannelId::new()).collect(), role: None };
        assert!(!may_set(&state.server, owner, bot, Some(&too_many)));
        let admin = role(Permissions::ADMINISTRATOR, 5);
        let admin_id = admin.id;
        state.apply(ServerEvent::RoleCreate { server, role: admin }).unwrap();
        let helper = role(Permissions::ADD_BOTS, 2);
        let helper_id = helper.id;
        state.apply(ServerEvent::RoleCreate { server, role: helper }).unwrap();
        state.apply(ServerEvent::RoleAssign { server, user: member, role: helper_id }).unwrap();
        assert!(may_set(&state.server, member, bot, Some(&scope)), "Add Bots is enough");
        assert!(!may_set(&state.server, member, bot, Some(&BotScope { channels: vec![], role: Some(admin_id) })), "but not to hand out a role above theirs");

        state.apply(ServerEvent::BotScopeSet { server, bot: member, scope: Some(scope) }).unwrap();
        assert!(state.server.can_view(general, member), "a scope never lands on a person who is already here");
        assert!(!state.server.bot_scopes.contains_key(&member));
    }
}
