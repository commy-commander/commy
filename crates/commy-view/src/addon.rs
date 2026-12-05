use crate::act::Act;
use commy_core::addon::{is_on, may_set, valid_slug, MAX_ADDONS};
use commy_core::{ServerEvent, ServerState, UserId};

pub fn set_addon(state: &ServerState, me: UserId, slug: &str, on: bool) -> Act<ServerEvent> {
    if !valid_slug(slug) {
        return Err("unknown add-on".into());
    }
    if !may_set(&state.server, me, slug) {
        return Err("you need Add Bots or Manage Server to change add-ons here".into());
    }
    if on && !is_on(&state.server, slug) && state.server.addons.len() >= MAX_ADDONS {
        return Err(format!("this server already has {MAX_ADDONS} add-ons on; turn one off first"));
    }
    Ok(ServerEvent::AddonSet { server: state.server.id, addon: slug.to_string(), on })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::test_support::{fixture, join};

    #[test]
    fn a_manager_turns_an_add_on_on_and_a_member_is_told_why_not() {
        let (mut state, _, owner) = fixture();
        let member = join(&mut state, "member");
        let event = set_addon(&state, owner, "spotify", true).unwrap();
        assert!(matches!(&event, ServerEvent::AddonSet { addon, on: true, .. } if addon == "spotify"));
        state.apply(event).unwrap();
        assert!(is_on(&state.server, "spotify"));
        assert!(set_addon(&state, member, "spotify", false).unwrap_err().contains("Add Bots"));
        assert_eq!(set_addon(&state, owner, "Not A Slug", true).unwrap_err(), "unknown add-on");
        state.apply(set_addon(&state, owner, "spotify", false).unwrap()).unwrap();
        assert!(!is_on(&state.server, "spotify"));
    }
}
