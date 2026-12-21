use serde::{Deserialize, Serialize};

use crate::ids::UserId;
use crate::permissions::Permissions;
use crate::server::Server;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionSwitch {
    Soundboard,
    OutsideSounds,
    OutsideEmojis,
    OutsideStickers,
    OutsideEmoticons,
}

impl ExpressionSwitch {
    pub const ALL: [ExpressionSwitch; 5] = [Self::Soundboard, Self::OutsideSounds, Self::OutsideEmojis, Self::OutsideStickers, Self::OutsideEmoticons];

    pub fn name(self) -> &'static str {
        match self {
            Self::Soundboard => "soundboard",
            Self::OutsideSounds => "outside_sounds",
            Self::OutsideEmojis => "outside_emojis",
            Self::OutsideStickers => "outside_stickers",
            Self::OutsideEmoticons => "outside_emoticons",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|switch| switch.name() == name)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpressionSwitches {
    pub off: Vec<ExpressionSwitch>,
}

impl ExpressionSwitches {
    pub fn allows(&self, switch: ExpressionSwitch) -> bool {
        !self.off.contains(&switch)
    }

    pub fn set(&mut self, switch: ExpressionSwitch, on: bool) -> bool {
        if on == self.allows(switch) {
            return false;
        }
        if on {
            self.off.retain(|off| *off != switch);
        } else {
            self.off.push(switch);
            self.off.sort();
        }
        true
    }
}

pub fn soundboard_on(server: &Server) -> bool {
    server.expression_switches.allows(ExpressionSwitch::Soundboard)
}

pub fn may_use_soundboard(server: &Server, user: UserId) -> bool {
    soundboard_on(server) && server.permissions_for(user).allows(Permissions::USE_SOUNDBOARD)
}

pub fn outside_allowed(server: &Server, switch: ExpressionSwitch) -> bool {
    switch != ExpressionSwitch::Soundboard && server.expression_switches.allows(switch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ServerEvent;
    use crate::test_support::fixture;

    #[test]
    fn every_switch_starts_on_and_turns_off_and_on_again() {
        let (mut state, _, _owner) = fixture();
        let server = state.server.id;
        for switch in ExpressionSwitch::ALL {
            assert!(state.server.expression_switches.allows(switch));
        }
        let off = ServerEvent::ExpressionSwitchSet { server, switch: ExpressionSwitch::OutsideEmojis, on: false };
        assert_eq!(state.apply(off.clone()), Ok(true));
        assert_eq!(state.apply(off), Ok(false), "already off");
        assert!(!outside_allowed(&state.server, ExpressionSwitch::OutsideEmojis));
        assert!(outside_allowed(&state.server, ExpressionSwitch::OutsideStickers), "the other kinds stay on");
        assert_eq!(state.apply(ServerEvent::ExpressionSwitchSet { server, switch: ExpressionSwitch::OutsideEmojis, on: true }), Ok(true));
        assert!(state.server.expression_switches.off.is_empty());
    }

    #[test]
    fn soundboard_off_wins_over_the_role_permission() {
        let (mut state, _, owner) = fixture();
        let server = state.server.id;
        assert!(may_use_soundboard(&state.server, owner));
        state.apply(ServerEvent::ExpressionSwitchSet { server, switch: ExpressionSwitch::Soundboard, on: false }).unwrap();
        assert!(!may_use_soundboard(&state.server, owner));
    }

    #[test]
    fn switches_round_trip_by_name() {
        for switch in ExpressionSwitch::ALL {
            assert_eq!(ExpressionSwitch::from_name(switch.name()), Some(switch));
        }
        assert_eq!(ExpressionSwitch::from_name("everything"), None);
    }

    #[test]
    fn a_server_with_switches_off_reads_with_them_on_in_an_older_build() {
        let (mut state, _, _) = fixture();
        state.server.expression_switches.set(ExpressionSwitch::OutsideSounds, false);
        let bytes = crate::wire_layout::encode(&state.server).unwrap();
        let older: Server = crate::wire_layout::read_as_first_layout(&bytes).unwrap();
        assert!(older.expression_switches.off.is_empty());
        let newer: Server = crate::wire_layout::decode(&bytes).unwrap();
        assert_eq!(newer.expression_switches.off, vec![ExpressionSwitch::OutsideSounds]);
    }
}
