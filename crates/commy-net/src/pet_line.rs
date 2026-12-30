use crate::media::{MediaPacket, TalkOver};
use commy_core::UserId;
use serde_json::{json, Value};

pub const PET_ARRIVES_WITHIN_MS: i64 = 25 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PetLine {
    pet: Option<UserId>,
    asked_ms: Option<i64>,
    hears: Option<UserId>,
    over: Option<TalkOver>,
}

impl PetLine {
    pub fn press(&mut self, pet: UserId, now_ms: i64) {
        let hears = self.hears.filter(|_| self.pet == Some(pet));
        *self = Self { pet: Some(pet), asked_ms: Some(now_ms), hears, over: None };
    }

    pub fn let_go(&mut self) {
        self.asked_ms = None;
        self.over = None;
    }

    pub fn wish(&self, me: UserId) -> MediaPacket {
        MediaPacket::PetTalk { with: self.asked_ms.map(|_| me), over: None }
    }

    pub fn is_for(&self, user: UserId) -> bool {
        self.pet == Some(user)
    }

    pub fn linked(&mut self, pet: UserId, me: UserId, now_ms: i64) -> MediaPacket {
        let asked_ms = self.asked_ms.filter(|at| self.is_for(pet) && now_ms - at <= PET_ARRIVES_WITHIN_MS);
        *self = Self { pet: Some(pet), asked_ms, hears: None, over: None };
        self.wish(me)
    }

    pub fn told(&mut self, from: UserId, me: UserId, with: Option<UserId>, over: Option<TalkOver>) -> bool {
        if !self.is_for(from) {
            return false;
        }
        let before = *self;
        let was_mine = self.hears == Some(me);
        self.hears = with;
        if with != Some(me) && (was_mine || over.is_some()) {
            self.asked_ms = None;
            self.over = over;
        }
        *self != before
    }

    pub fn lost(&mut self, user: UserId) -> bool {
        let before = *self;
        if self.is_for(user) && self.hears.take().is_some() {
            self.asked_ms = None;
        }
        *self != before
    }

    pub fn hears_me(&self, pet: UserId, me: UserId) -> bool {
        self.is_for(pet) && self.asked_ms.is_some() && self.hears == Some(me)
    }

    pub fn view(&self, me: UserId) -> Value {
        let step = match self.asked_ms {
            None => "off",
            Some(_) if self.hears == Some(me) => "listening",
            Some(_) => "asking",
        };
        json!({ "pet": self.pet, "step": step, "with": self.hears.filter(|user| *user != me), "over": self.over })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(with: Option<UserId>) -> MediaPacket {
        MediaPacket::PetTalk { with, over: None }
    }

    #[test]
    fn my_voice_goes_out_only_between_a_press_and_a_release() {
        let (me, pet, other_bot) = (UserId::new(), UserId::new(), UserId::new());
        let mut line = PetLine::default();
        assert!(!line.hears_me(pet, me));
        assert!(!line.told(pet, me, Some(me), None), "a bot cannot open the line by itself");
        assert!(!line.hears_me(pet, me));
        line.press(pet, 0);
        assert_eq!(line.wish(me), talk(Some(me)));
        assert!(!line.hears_me(pet, me), "not until the pet says it listens");
        assert!(line.told(pet, me, Some(me), None));
        assert!(line.hears_me(pet, me) && !line.hears_me(other_bot, me));
        line.let_go();
        assert!(!line.hears_me(pet, me), "letting go works before the pet answers");
        assert_eq!(line.wish(me), talk(None));
        assert!(line.told(pet, me, None, None));
    }

    #[test]
    fn a_call_waits_for_the_pet_to_arrive_but_not_for_long() {
        let (me, pet) = (UserId::new(), UserId::new());
        let mut line = PetLine::default();
        line.press(pet, 1000);
        assert_eq!(line.linked(pet, me, 1000 + PET_ARRIVES_WITHIN_MS), talk(Some(me)));
        assert_eq!(line.view(me)["step"], "asking");
        assert_eq!(line.linked(pet, me, 1001 + PET_ARRIVES_WITHIN_MS), talk(None), "a pet that comes late starts nothing");
        line.press(pet, 1000);
        assert_eq!(line.linked(UserId::new(), me, 1000), talk(None), "nor does another pet");
    }

    #[test]
    fn every_ending_closes_the_line() {
        let (me, nova, pet) = (UserId::new(), UserId::new(), UserId::new());
        let mut line = PetLine::default();
        line.press(pet, 0);
        line.told(pet, me, Some(nova), Some(TalkOver::Busy));
        assert_eq!((line.asked_ms, line.hears, line.over), (None, Some(nova), Some(TalkOver::Busy)));
        line.press(pet, 0);
        line.told(pet, me, None, None);
        assert!(line.asked_ms.is_some(), "someone else's talk ending is not my answer");
        line.told(pet, me, Some(me), None);
        line.told(pet, me, None, Some(TalkOver::Quiet));
        assert_eq!((line.hears_me(pet, me), line.over), (false, Some(TalkOver::Quiet)));
        line.press(pet, 0);
        line.told(pet, me, Some(me), None);
        assert!(line.lost(pet) && !line.hears_me(pet, me));
        line.told(pet, me, Some(me), None);
        assert!(!line.hears_me(pet, me), "a new link needs a new press");
        assert_eq!(line.view(me)["step"], "off");
    }
}
