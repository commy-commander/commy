use crate::ids::UserId;
use crate::server::Server;

pub const MAX_ADDONS: usize = 50;
pub const MAX_SLUG: usize = 32;

pub fn valid_slug(slug: &str) -> bool {
    let plain = slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    !slug.is_empty() && slug.len() <= MAX_SLUG && plain && !slug.starts_with('-') && !slug.ends_with('-')
}

pub fn is_on(server: &Server, slug: &str) -> bool {
    server.addons.contains(slug)
}

pub fn may_set(server: &Server, by: UserId, slug: &str) -> bool {
    valid_slug(slug) && server.permissions_for(by).can_add_bots()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ServerEvent;
    use crate::permissions::Permissions;
    use crate::server::Role;
    use crate::ids::RoleId;
    use crate::test_support::{fixture, join};

    #[test]
    fn an_add_on_is_turned_on_and_off_for_one_server() {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        assert!(!is_on(&state.server, "spotify"));
        assert!(may_set(&state.server, owner, "spotify"));
        assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: "spotify".into(), on: true }), Ok(true));
        assert!(is_on(&state.server, "spotify"));
        assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: "spotify".into(), on: true }), Ok(false), "already on");
        assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: "spotify".into(), on: false }), Ok(true));
        assert!(!is_on(&state.server, "spotify"));
        assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: "spotify".into(), on: false }), Ok(false), "already off");
    }

    #[test]
    fn only_someone_who_may_add_bots_turns_an_add_on_on() {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        let member = join(&mut state, "member");
        assert!(!may_set(&state.server, member, "spotify"), "plain members can't");
        let helper = Role { id: RoleId::new(), name: "Helpers".into(), color: None, permissions: Permissions::ADD_BOTS, position: 1, hoist: false, self_assignable: false, mentionable: false, tag: None, banner: None };
        let helper_id = helper.id;
        state.apply(ServerEvent::RoleCreate { server, role: helper }).unwrap();
        state.apply(ServerEvent::RoleAssign { server, user: member, role: helper_id }).unwrap();
        assert!(may_set(&state.server, member, "spotify"), "Add Bots is enough");
        assert!(may_set(&state.server, owner, "listen-2"));
    }

    #[test]
    fn odd_names_and_a_full_list_are_turned_down() {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        for bad in ["", "Spotify", "spot ify", "-spotify", "spotify-", "spotify_one", &"a".repeat(MAX_SLUG + 1)] {
            assert!(!may_set(&state.server, owner, bad), "{bad:?}");
            assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: bad.to_string(), on: true }), Ok(false), "{bad:?}");
        }
        for n in 0..MAX_ADDONS {
            assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: format!("addon-{n}"), on: true }), Ok(true));
        }
        assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: "one-more".into(), on: true }), Ok(false));
        assert_eq!(state.apply(ServerEvent::AddonSet { server, addon: "addon-0".into(), on: false }), Ok(true), "a full list can still shrink");
    }
}
