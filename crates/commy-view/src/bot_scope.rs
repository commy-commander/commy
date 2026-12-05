use crate::act::Act;
use commy_core::bot_keys::{kept, limited_bots, Kept};
use commy_core::bot_scope::{may_set, BotScope, MAX_SCOPE_CHANNELS};
use commy_core::{ChannelId, RoleId, ServerEvent, ServerState, UserId};
use serde::Serialize;

pub fn set_bot_scope(state: &ServerState, me: UserId, bot: UserId, channels: &[ChannelId], role: Option<RoleId>) -> Act<ServerEvent> {
    let mut chosen: Vec<ChannelId> = Vec::new();
    for channel in channels.iter().filter(|c| state.server.channel(**c).is_some()) {
        if !chosen.contains(channel) {
            chosen.push(*channel);
        }
    }
    if chosen.len() > MAX_SCOPE_CHANNELS {
        return Err(format!("pick at most {MAX_SCOPE_CHANNELS} channels"));
    }
    if !channels.is_empty() && chosen.is_empty() {
        return Err("those channels are gone; pick them again".into());
    }
    let scope = (!chosen.is_empty() || role.is_some()).then_some(BotScope { channels: chosen, role });
    if !may_set(&state.server, me, bot, scope.as_ref()) {
        return Err("you do not have permission to add bots with that role".into());
    }
    Ok(ServerEvent::BotScopeSet { server: state.server.id, bot, scope })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BotLimitView {
    pub bot: String,
    pub channels: Vec<String>,
    pub kept: &'static str,
    pub older_apps: usize,
    pub given_by: Option<String>,
}

pub const KEPT_BY_KEYS: &str = "keys";
pub const KEPT_WHILE_UPDATING: &str = "updating";
pub const HOLDS_SERVER_KEY: &str = "server-key";

pub fn limits_view(state: &ServerState) -> Vec<BotLimitView> {
    let server = &state.server;
    limited_bots(server)
        .into_iter()
        .map(|bot| {
            let scope = server.bot_scopes.get(&bot);
            let channels = scope.map(|scope| scope.channels.iter().filter(|c| server.channel(**c).is_some()).map(ToString::to_string).collect()).unwrap_or_default();
            let (kept, older_apps, given_by) = match kept(state, bot) {
                Kept::HoldsServerKey { given_by } => (HOLDS_SERVER_KEY, 0, given_by.map(|by| crate::display_name(state, by))),
                Kept::ByKeys { older_apps } if older_apps > 0 => (KEPT_WHILE_UPDATING, older_apps, None),
                Kept::ByKeys { .. } | Kept::NotLimited => (KEPT_BY_KEYS, 0, None),
            };
            BotLimitView { bot: bot.to_string(), channels, kept, older_apps, given_by }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::test_support::{fixture, join, keyed_profile};

    #[test]
    fn a_limited_bots_card_says_how_its_limit_is_kept() {
        let (mut state, general, owner) = fixture();
        let server = state.server.id;
        assert!(limits_view(&state).is_empty());
        let bot = keyed_profile("Echo");
        let scope = BotScope { channels: vec![general, ChannelId::new()], role: None };
        state.apply(ServerEvent::BotScopeSet { server, bot: bot.id, scope: Some(scope) }).unwrap();
        assert!(limits_view(&state).is_empty(), "a bot that has not joined has no card");
        state.apply(ServerEvent::MemberJoin { server, profile: bot.clone() }).unwrap();
        state.apply(ServerEvent::BotSet { server, user: bot.id, bot: true }).unwrap();
        let waiting = limits_view(&state);
        assert_eq!(waiting.len(), 1);
        assert_eq!((waiting[0].bot.clone(), waiting[0].channels.clone()), (bot.id.to_string(), vec![general.to_string()]), "channels that are gone are left out");
        assert_eq!((waiting[0].kept, waiting[0].older_apps), (KEPT_WHILE_UPDATING, 1), "the owner's app has not said it keeps bot keys yet");

        let ready = commy_core::day_chain::ready_event(&state.server, owner).unwrap();
        state.apply(ready).unwrap();
        let settled = limits_view(&state);
        assert_eq!((settled[0].kept, settled[0].older_apps, settled[0].given_by.clone()), (KEPT_BY_KEYS, 0, None));

        state.apply(ServerEvent::BotScopeSet { server, bot: bot.id, scope: None }).unwrap();
        assert!(limits_view(&state).is_empty(), "a bot with no limit has no limit to report");
    }

    #[test]
    fn the_store_scopes_a_bot_to_the_channels_still_there() {
        let (state, general, owner) = fixture();
        let bot = UserId::new();
        let gone = ChannelId::new();
        let event = set_bot_scope(&state, owner, bot, &[general, gone, general], None).unwrap();
        assert!(matches!(event, ServerEvent::BotScopeSet { scope: Some(ref s), .. } if s.channels == vec![general]));
        assert!(matches!(set_bot_scope(&state, owner, bot, &[], None), Ok(ServerEvent::BotScopeSet { scope: None, .. })));
        assert!(set_bot_scope(&state, owner, bot, &[gone], None).is_err());
        let mut state = state;
        let member = join(&mut state, "member");
        assert!(set_bot_scope(&state, member, bot, &[general], None).is_err());
    }
}
