use std::collections::HashMap;

use chrono::{DateTime, Utc};
use commy_core::activity::admits_call_activity;
use commy_core::ids::CALL_SERVER;
use commy_core::{Activity, CallActivity, CallNote, CallSignal, ChannelId, ServerState, UserId};
use serde::Serialize;

use crate::activities::{HeardInput, InputView, UNSUPPORTED_SOURCE};

pub const NOTHING_RUNNING_IN_THE_CALL: &str = "nothing is running in this call";

pub const START_THE_CALL_FIRST: &str = "start the call first";

pub const RING_FOR_MS: i64 = 45_000;

pub const REDIAL_EVERY_MS: i64 = 5_000;

#[derive(Debug, Clone, PartialEq)]
pub struct DmCall {
    pub partner: UserId,
    pub channel: ChannelId,
    pub node: Option<String>,
    pub outgoing: bool,
    pub active: bool,
    pub since_ms: i64,
    pub partner_camera: bool,
    pub partner_screen: bool,
    pub activity: Option<Activity>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DmCallView {
    pub state: String,
    pub user: String,
    pub name: String,
    pub outgoing: bool,
    pub seconds: u64,
    pub reason: Option<String>,
    pub partner_camera: bool,
    pub partner_screen: bool,
    pub activity: Option<Activity>,
}

impl DmCall {
    pub fn view(&self, name: String, state: &str, reason: Option<&str>, now_ms: i64) -> DmCallView {
        DmCallView {
            state: state.to_string(),
            user: self.partner.to_string(),
            name,
            outgoing: self.outgoing,
            seconds: (now_ms - self.since_ms).max(0) as u64 / 1000,
            reason: reason.map(str::to_string),
            partner_camera: self.partner_camera,
            partner_screen: self.partner_screen,
            activity: self.activity.clone(),
        }
    }

    pub fn state(&self) -> &'static str {
        if self.active {
            "active"
        } else {
            "ringing"
        }
    }

    fn is(&self, partner: UserId, channel: ChannelId) -> bool {
        self.partner == partner && self.channel == channel
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallStep {
    Nothing,
    Reply(CallSignal),
    Ringing(DmCall),
    Connect(DmCall),
    Changed(DmCall),
    Activity { call: DmCall, by: UserId, step: CallActivity },
    Ended { call: DmCall, reason: &'static str },
}

pub fn step_call_activity(running: &mut Option<Activity>, by: UserId, step: &CallActivity) -> bool {
    if !admits_call_activity(running.as_ref(), by, step) {
        return false;
    }
    if let CallActivity::Set { activity } = step {
        *running = activity.clone();
    }
    true
}

pub fn call_activity_refusal(step: &CallActivity) -> &'static str {
    match step {
        CallActivity::Set { activity: Some(_) } => UNSUPPORTED_SOURCE,
        _ => NOTHING_RUNNING_IN_THE_CALL,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CallActivitySetView {
    pub server: String,
    pub channel: String,
    pub activity: Option<Activity>,
    pub by: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallActivityHeard {
    Set(CallActivitySetView),
    Input(InputView),
}

impl CallActivityHeard {
    pub fn event(&self) -> &'static str {
        match self {
            CallActivityHeard::Set(_) => "activity-set",
            CallActivityHeard::Input(_) => "activity-input",
        }
    }

    pub fn payload(&self) -> serde_json::Value {
        match self {
            CallActivityHeard::Set(view) => serde_json::to_value(view),
            CallActivityHeard::Input(view) => serde_json::to_value(view),
        }
        .unwrap_or_default()
    }
}

pub fn heard_call_activity(channel: ChannelId, by: UserId, step: &CallActivity) -> CallActivityHeard {
    let (server, channel, by_text) = (CALL_SERVER.to_string(), channel.to_string(), by.to_string());
    match step {
        CallActivity::Set { activity } => CallActivityHeard::Set(CallActivitySetView { server, channel, activity: activity.clone(), by: by_text }),
        CallActivity::Input { seq, input, quiz } => CallActivityHeard::Input(InputView {
            server,
            channel,
            seq: *seq,
            input: HeardInput::Input(commy_core::AnyInput::of(input, quiz.as_ref())),
            by: by_text,
        }),
        CallActivity::Queue { seq, change } => {
            CallActivityHeard::Input(InputView { server, channel, seq: *seq, input: HeardInput::Queue { queue: change.clone() }, by: by_text })
        }
    }
}

#[derive(Debug, Default)]
pub struct CallBook {
    call: Option<DmCall>,
}

impl CallBook {
    pub fn current(&self) -> Option<&DmCall> {
        self.call.as_ref()
    }

    pub fn active(&self) -> Option<&DmCall> {
        self.call.as_ref().filter(|c| c.active)
    }

    pub fn start(&mut self, partner: UserId, now_ms: i64) -> Result<DmCall, String> {
        if self.call.is_some() {
            return Err("leave your current call or voice channel first".into());
        }
        let call = DmCall {
            partner,
            channel: ChannelId::new(),
            node: None,
            outgoing: true,
            active: false,
            since_ms: now_ms,
            partner_camera: false,
            partner_screen: false,
            activity: None,
        };
        self.call = Some(call.clone());
        Ok(call)
    }

    pub fn on_signal(&mut self, from: UserId, node: &str, channel: ChannelId, note: impl Into<CallNote>, now_ms: i64) -> CallStep {
        let matching = self.call.as_ref().is_some_and(|c| c.is(from, channel));
        let signal = match note.into() {
            CallNote::Signal(signal) => signal,
            CallNote::Camera { on } => {
                return match self.call.as_mut().filter(|c| c.is(from, channel)) {
                    Some(call) => {
                        call.partner_camera = on;
                        CallStep::Changed(call.clone())
                    }
                    None => CallStep::Nothing,
                }
            }
            CallNote::Screen { on } => {
                return match self.call.as_mut().filter(|c| c.active && c.is(from, channel)) {
                    Some(call) => {
                        call.partner_screen = on;
                        CallStep::Changed(call.clone())
                    }
                    None => CallStep::Nothing,
                }
            }
            CallNote::Activity(step) => {
                let Some(call) = self.call.as_mut().filter(|c| c.active && c.is(from, channel)) else { return CallStep::Nothing };
                if !step_call_activity(&mut call.activity, from, &step) {
                    return CallStep::Nothing;
                }
                return CallStep::Activity { call: call.clone(), by: from, step };
            }
        };
        match signal {
            CallSignal::Ring if matching => CallStep::Nothing,
            CallSignal::Ring if self.call.is_some() => CallStep::Reply(CallSignal::Decline),
            CallSignal::Ring => {
                let call = DmCall {
                    partner: from,
                    channel,
                    node: Some(node.to_string()),
                    outgoing: false,
                    active: false,
                    since_ms: now_ms,
                    partner_camera: false,
                    partner_screen: false,
                    activity: None,
                };
                self.call = Some(call.clone());
                CallStep::Ringing(call)
            }
            CallSignal::Accept => match self.call.as_mut().filter(|c| c.is(from, channel) && c.outgoing && !c.active) {
                Some(call) => {
                    call.node = Some(node.to_string());
                    CallStep::Connect(call.clone())
                }
                None => CallStep::Nothing,
            },
            CallSignal::Decline if matching => self.finish("declined"),
            CallSignal::HangUp if matching => {
                let active = self.call.as_ref().is_some_and(|c| c.active);
                self.finish(if active { "hung_up" } else { "missed" })
            }
            CallSignal::Decline | CallSignal::HangUp => CallStep::Nothing,
        }
    }

    pub fn local_activity(&mut self, me: UserId, step: &CallActivity) -> Result<DmCall, String> {
        let call = self.call.as_mut().filter(|c| c.active).ok_or(START_THE_CALL_FIRST)?;
        if !step_call_activity(&mut call.activity, me, step) {
            return Err(call_activity_refusal(step).into());
        }
        Ok(call.clone())
    }

    pub fn settled_elsewhere(&mut self, partner: UserId, channel: ChannelId, signal: CallSignal) -> Option<DmCall> {
        if !matches!(signal, CallSignal::Accept | CallSignal::Decline) {
            return None;
        }
        let ringing = self.call.as_ref().is_some_and(|c| c.is(partner, channel) && !c.outgoing && !c.active);
        if ringing {
            self.call.take()
        } else {
            None
        }
    }

    pub fn answer(&mut self, accept: bool) -> Result<DmCall, String> {
        let call = self.call.clone().filter(|c| !c.outgoing && !c.active).ok_or("nobody is calling")?;
        if !accept {
            self.call = None;
        }
        Ok(call)
    }

    pub fn connected(&mut self, channel: ChannelId, now_ms: i64) -> Option<DmCall> {
        let call = self.call.as_mut().filter(|c| c.channel == channel)?;
        call.active = true;
        call.partner_camera = false;
        call.partner_screen = false;
        call.activity = None;
        call.since_ms = now_ms;
        Some(call.clone())
    }

    pub fn end(&mut self) -> Option<DmCall> {
        self.call.take()
    }

    pub fn ring_out(&mut self, channel: ChannelId) -> CallStep {
        let stale = self.call.as_ref().is_some_and(|c| c.channel == channel && !c.active);
        if !stale {
            return CallStep::Nothing;
        }
        let outgoing = self.call.as_ref().is_some_and(|c| c.outgoing);
        self.finish(if outgoing { "unanswered" } else { "missed" })
    }

    pub fn admits(&self, user: UserId, channel: ChannelId, node_hex: &str) -> bool {
        self.active()
            .is_some_and(|c| c.is(user, channel) && c.node.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(node_hex)))
    }

    fn finish(&mut self, reason: &'static str) -> CallStep {
        match self.call.take() {
            Some(call) => CallStep::Ended { call, reason },
            None => CallStep::Nothing,
        }
    }
}

pub fn should_dial(our_node: &str, their_node: &str) -> bool {
    our_node < their_node
}

pub const ANSWER_GRACE_MS: i64 = 15_000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unanswered {
    since: HashMap<UserId, i64>,
}

impl Unanswered {
    pub fn dials(&mut self, user: UserId, our_node: &str, their_node: &str, linked: bool, now_ms: i64) -> bool {
        if linked {
            self.since.remove(&user);
            return false;
        }
        if should_dial(our_node, their_node) {
            return true;
        }
        let since = *self.since.entry(user).or_insert(now_ms);
        now_ms - since >= ANSWER_GRACE_MS
    }

    pub fn keep_only(&mut self, here: impl Fn(&UserId) -> bool) {
        self.since.retain(|user, _| here(user));
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VoiceGates {
    pub muted: bool,
    pub deafened: bool,
    pub audience: bool,
    pub timeouts: HashMap<UserId, i64>,
    pub afk: bool,
}

impl VoiceGates {
    pub fn of(state: &ServerState, channel: ChannelId, me: UserId, now: DateTime<Utc>) -> Self {
        Self {
            muted: state.server.server_muted.contains(&me),
            deafened: state.server.server_deafened.contains(&me),
            audience: state.server.in_audience(channel, me),
            timeouts: state.server.timed_out_members(now).into_iter().map(|(user, t)| (user, t.until.timestamp_millis())).collect(),
            afk: crate::afk::parked_in_afk(state, channel),
        }
    }

    pub fn mutes(&self) -> bool {
        self.muted || self.afk
    }

    pub fn deafens(&self) -> bool {
        self.deafened || self.afk
    }

    pub fn silenced(&self, user: UserId, now_ms: i64) -> bool {
        self.timeouts.get(&user).is_some_and(|until| *until > now_ms)
    }

    pub fn keeps_me_quiet(&self, me: UserId, now_ms: i64) -> bool {
        self.mutes() || self.deafens() || self.audience || self.silenced(me, now_ms)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeviceNeed {
    pub mic: bool,
    pub speaker: bool,
}

impl DeviceNeed {
    pub fn in_call(quiet: bool, parked_in_afk: bool, mic_test: bool) -> Self {
        Self { mic: mic_test || !(quiet || parked_in_afk), speaker: mic_test || !parked_in_afk }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_seat_keeps_the_mic_closed_unless_a_mic_test_runs() {
        assert_eq!(DeviceNeed::in_call(false, false, false), DeviceNeed { mic: true, speaker: true });
        assert_eq!(DeviceNeed::in_call(true, false, false), DeviceNeed { mic: false, speaker: true });
        assert_eq!(DeviceNeed::in_call(true, false, true), DeviceNeed { mic: true, speaker: true });
    }

    #[test]
    fn the_afk_room_lets_go_of_both_devices_so_headsets_can_sleep() {
        assert_eq!(DeviceNeed::in_call(false, true, false), DeviceNeed { mic: false, speaker: false });
        assert_eq!(DeviceNeed::in_call(true, true, false), DeviceNeed::default());
        assert_eq!(DeviceNeed::in_call(true, true, true), DeviceNeed { mic: true, speaker: true });
    }

    const THEIRS: &str = "bb";
    const OTHER: &str = "cc";

    fn ringing(book: &mut CallBook, from: UserId) -> ChannelId {
        let channel = ChannelId::new();
        assert!(matches!(book.on_signal(from, THEIRS, channel, CallSignal::Ring, 0), CallStep::Ringing(_)));
        channel
    }

    #[test]
    fn a_ring_rings_once_and_a_second_caller_is_declined() {
        let mut book = CallBook::default();
        let (alice, bob) = (UserId::new(), UserId::new());
        let channel = ringing(&mut book, alice);
        assert_eq!(book.on_signal(alice, THEIRS, channel, CallSignal::Ring, 1), CallStep::Nothing);
        assert_eq!(book.on_signal(bob, OTHER, ChannelId::new(), CallSignal::Ring, 1), CallStep::Reply(CallSignal::Decline));
        assert_eq!(book.current().map(|c| c.partner), Some(alice));
    }

    #[test]
    fn answering_connects_to_the_device_that_rang() {
        let mut book = CallBook::default();
        let alice = UserId::new();
        let channel = ringing(&mut book, alice);
        let call = book.answer(true).unwrap();
        assert_eq!(call.node.as_deref(), Some(THEIRS));
        assert!(!book.admits(alice, channel, THEIRS));
        book.connected(channel, 10).unwrap();
        assert!(book.admits(alice, channel, THEIRS));
        assert!(book.admits(alice, channel, "BB"));
        assert!(!book.admits(alice, channel, OTHER));
        assert!(!book.admits(alice, ChannelId::new(), THEIRS));
    }

    #[test]
    fn declining_clears_the_call() {
        let mut book = CallBook::default();
        ringing(&mut book, UserId::new());
        assert!(book.answer(false).is_ok());
        assert!(book.current().is_none());
        assert!(book.answer(true).is_err());
    }

    #[test]
    fn an_outgoing_call_connects_to_the_device_that_accepted() {
        let mut book = CallBook::default();
        let bob = UserId::new();
        let call = book.start(bob, 0).unwrap();
        assert!(book.start(UserId::new(), 0).is_err());
        assert_eq!(book.on_signal(UserId::new(), OTHER, call.channel, CallSignal::Accept, 1), CallStep::Nothing);
        let CallStep::Connect(accepted) = book.on_signal(bob, OTHER, call.channel, CallSignal::Accept, 1) else { panic!() };
        assert_eq!(accepted.node.as_deref(), Some(OTHER));
        book.connected(call.channel, 2);
        assert_eq!(book.on_signal(bob, OTHER, call.channel, CallSignal::Accept, 3), CallStep::Nothing);
    }

    #[test]
    fn hang_ups_and_declines_end_only_the_matching_call() {
        let mut book = CallBook::default();
        let bob = UserId::new();
        let call = book.start(bob, 0).unwrap();
        assert_eq!(book.on_signal(bob, THEIRS, ChannelId::new(), CallSignal::HangUp, 1), CallStep::Nothing);
        assert!(matches!(book.on_signal(bob, THEIRS, call.channel, CallSignal::Decline, 1), CallStep::Ended { reason: "declined", .. }));

        let call = book.start(bob, 0).unwrap();
        assert!(matches!(book.on_signal(bob, THEIRS, call.channel, CallSignal::HangUp, 1), CallStep::Ended { reason: "missed", .. }));

        let call = book.start(bob, 0).unwrap();
        book.on_signal(bob, THEIRS, call.channel, CallSignal::Accept, 1);
        book.connected(call.channel, 1);
        assert!(matches!(book.on_signal(bob, THEIRS, call.channel, CallSignal::HangUp, 2), CallStep::Ended { reason: "hung_up", .. }));
    }

    #[test]
    fn a_call_answered_on_another_device_stops_ringing_here_only_while_ringing() {
        let mut book = CallBook::default();
        let alice = UserId::new();
        let channel = ringing(&mut book, alice);
        assert!(book.settled_elsewhere(alice, channel, CallSignal::HangUp).is_none());
        assert!(book.settled_elsewhere(alice, ChannelId::new(), CallSignal::Accept).is_none());
        assert!(book.settled_elsewhere(alice, channel, CallSignal::Accept).is_some());
        assert!(book.current().is_none());

        let channel = ringing(&mut book, alice);
        book.answer(true).unwrap();
        book.connected(channel, 1);
        assert!(book.settled_elsewhere(alice, channel, CallSignal::Accept).is_none());
        assert!(book.active().is_some());
    }

    #[test]
    fn the_partner_sharing_their_screen_shows_only_on_the_matching_active_call() {
        let mut book = CallBook::default();
        let bob = UserId::new();
        let call = book.start(bob, 0).unwrap();
        assert_eq!(book.on_signal(bob, THEIRS, call.channel, CallNote::Screen { on: true }, 1), CallStep::Nothing, "not before the call is answered");
        book.on_signal(bob, THEIRS, call.channel, CallSignal::Accept, 1);
        book.connected(call.channel, 1);
        assert_eq!(book.on_signal(bob, THEIRS, ChannelId::new(), CallNote::Screen { on: true }, 2), CallStep::Nothing);
        assert_eq!(book.on_signal(UserId::new(), THEIRS, call.channel, CallNote::Screen { on: true }, 2), CallStep::Nothing);
        let CallStep::Changed(on) = book.on_signal(bob, THEIRS, call.channel, CallNote::Screen { on: true }, 2) else { panic!() };
        assert!(on.view("bob".into(), "active", None, 3).partner_screen);
        let CallStep::Changed(off) = book.on_signal(bob, THEIRS, call.channel, CallNote::Screen { on: false }, 3) else { panic!() };
        assert!(!off.partner_screen);
    }

    #[test]
    fn the_partner_turning_their_camera_on_and_off_changes_only_the_matching_call() {
        let mut book = CallBook::default();
        let bob = UserId::new();
        let call = book.start(bob, 0).unwrap();
        book.on_signal(bob, THEIRS, call.channel, CallSignal::Accept, 1);
        book.connected(call.channel, 1);
        assert_eq!(book.on_signal(bob, THEIRS, ChannelId::new(), CallNote::Camera { on: true }, 2), CallStep::Nothing);
        assert_eq!(book.on_signal(UserId::new(), THEIRS, call.channel, CallNote::Camera { on: true }, 2), CallStep::Nothing);
        let CallStep::Changed(on) = book.on_signal(bob, THEIRS, call.channel, CallNote::Camera { on: true }, 2) else { panic!() };
        assert!(on.partner_camera);
        assert!(on.view("bob".into(), "active", None, 3).partner_camera);
        let CallStep::Changed(off) = book.on_signal(bob, THEIRS, call.channel, CallNote::Camera { on: false }, 3) else { panic!() };
        assert!(!off.partner_camera);
    }

    #[test]
    fn ringing_runs_out_as_unanswered_or_missed() {
        let mut book = CallBook::default();
        let call = book.start(UserId::new(), 0).unwrap();
        assert_eq!(book.ring_out(ChannelId::new()), CallStep::Nothing);
        assert!(matches!(book.ring_out(call.channel), CallStep::Ended { reason: "unanswered", .. }));
        let channel = ringing(&mut book, UserId::new());
        assert!(matches!(book.ring_out(channel), CallStep::Ended { reason: "missed", .. }));
        let channel = ringing(&mut book, UserId::new());
        book.answer(true).unwrap();
        book.connected(channel, 1);
        assert_eq!(book.ring_out(channel), CallStep::Nothing);
    }

    #[test]
    fn exactly_one_side_dials() {
        assert!(should_dial("aa", "bb"));
        assert!(!should_dial("bb", "aa"));
        assert!(!should_dial("aa", "aa"));
    }

    #[test]
    fn a_member_who_never_dials_us_gets_dialed_after_a_grace() {
        let mut unanswered = Unanswered::default();
        let them = UserId::new();
        assert!(unanswered.dials(them, "aa", "bb", false, 0), "the lower node dials at once");
        assert!(!unanswered.dials(them, "bb", "aa", false, 1_000), "the higher node waits for that dial");
        assert!(!unanswered.dials(them, "bb", "aa", false, 1_000 + ANSWER_GRACE_MS - 1));
        assert!(unanswered.dials(them, "bb", "aa", false, 1_000 + ANSWER_GRACE_MS), "their dial never came, so we dial");
        assert!(!unanswered.dials(them, "bb", "aa", true, 1_000 + ANSWER_GRACE_MS), "a live link needs no dial");
        assert!(!unanswered.dials(them, "bb", "aa", false, 50_000), "a dropped link waits a fresh grace");
        assert!(unanswered.dials(them, "bb", "aa", false, 50_000 + ANSWER_GRACE_MS));
        unanswered.keep_only(|user| *user != them);
        assert!(!unanswered.dials(them, "bb", "aa", false, 90_000), "someone who left and came back starts over");
    }

    #[test]
    fn the_view_counts_seconds_since_the_call_started() {
        let call = DmCall { partner: UserId::new(), channel: ChannelId::new(), node: None, outgoing: true, active: true, since_ms: 1_000, partner_camera: false, partner_screen: false, activity: None };
        let view = call.view("Bob".into(), call.state(), None, 4_500);
        assert_eq!((view.state.as_str(), view.seconds, view.name.as_str()), ("active", 3, "Bob"));
    }

    #[test]
    fn gates_follow_server_mutes_stage_seats_and_timeouts() {
        use commy_core::{Channel, ChannelKind, Server, ServerEvent, UserProfile};
        let owner = UserId::new();
        let mut state = ServerState::new(Server::new("Hangout", owner));
        let member = UserProfile::new("friend");
        let (sid, them) = (state.server.id, member.id);
        state.apply(ServerEvent::MemberJoin { server: sid, profile: member }).unwrap();
        let stage = Channel::new("Town hall", ChannelKind::Stage, 20);
        let stage_id = stage.id;
        state.server.channels.push(stage);
        let general = state.server.channels.iter().find(|c| c.name == "General").unwrap().id;
        let now = Utc::now();
        assert_eq!(VoiceGates::of(&state, general, them, now), VoiceGates::default());
        assert!(VoiceGates::of(&state, stage_id, them, now).audience);
        assert!(!VoiceGates::of(&state, stage_id, owner, now).audience);
        state.apply(ServerEvent::VoiceModerate { server: sid, user: them, muted: true, deafened: false }).unwrap();
        let until = now + chrono::Duration::seconds(60);
        state.apply(ServerEvent::MemberTimeout { server: sid, user: them, until: Some(until), by: owner, at: now }).unwrap();
        let gates = VoiceGates::of(&state, general, them, now);
        assert!(gates.muted && !gates.deafened);
        assert!(gates.silenced(them, now.timestamp_millis()));
        assert!(!gates.silenced(them, until.timestamp_millis() + 1));
        assert!(gates.keeps_me_quiet(them, now.timestamp_millis()));
    }

    #[test]
    fn the_afk_room_mutes_and_deafens_without_counting_as_a_moderator() {
        use commy_core::{Server, ServerEvent, UserProfile};
        let owner = UserId::new();
        let mut state = ServerState::new(Server::new("Hangout", owner));
        let member = UserProfile::new("friend");
        let (sid, them) = (state.server.id, member.id);
        state.apply(ServerEvent::MemberJoin { server: sid, profile: member }).unwrap();
        let room = |state: &ServerState, name: &str| state.server.channels.iter().find(|c| c.name == name).unwrap().id;
        let (general, afk) = (room(&state, "General"), room(&state, "AFK"));
        let now = Utc::now();
        let parked = VoiceGates::of(&state, afk, them, now);
        assert!(parked.afk && parked.mutes() && parked.deafens());
        assert!(!parked.muted && !parked.deafened, "nobody server-muted them");
        assert!(parked.keeps_me_quiet(them, now.timestamp_millis()));
        let back = VoiceGates::of(&state, general, them, now);
        assert!(!back.afk && !back.mutes() && !back.deafens());
        assert!(!back.keeps_me_quiet(them, now.timestamp_millis()));
        state.apply(ServerEvent::AfkChannelSet { server: sid, channel: None }).unwrap();
        assert!(!VoiceGates::of(&state, afk, them, now).afk, "with AFK turned off the room is an ordinary voice room");
    }

    fn active_call(book: &mut CallBook, from: UserId) -> ChannelId {
        let channel = ringing(book, from);
        book.answer(true).unwrap();
        book.connected(channel, 0).unwrap();
        channel
    }

    fn link_watch(starter: UserId) -> Activity {
        let source = commy_core::WatchSource::Link { url: "https://example.com/clip.mp4".into() };
        Activity { id: "run-1".into(), kind: commy_core::ActivityKind::Watch { source }, starter, started_at: 1, more: None }
    }

    #[test]
    fn watch_together_in_a_call_starts_plays_and_ends_on_both_sides() {
        let mut book = CallBook::default();
        let (me, nova) = (UserId::new(), UserId::new());
        let channel = active_call(&mut book, nova);
        let start = CallActivity::Set { activity: Some(link_watch(nova)) };
        let step = book.on_signal(nova, THEIRS, channel, CallNote::Activity(start.clone()), 1);
        assert!(matches!(&step, CallStep::Activity { by, .. } if *by == nova));
        assert_eq!(book.current().unwrap().activity, Some(link_watch(nova)));
        let heard = heard_call_activity(channel, nova, &start);
        assert_eq!(heard.event(), "activity-set");
        assert_eq!(heard.payload()["server"], CALL_SERVER.to_string());
        let play = CallActivity::Input { seq: 1, input: commy_core::ActivityInput::Playback { playing: true, position: 2.0, at: 5 }, quiz: None };
        assert!(book.local_activity(me, &play).is_ok());
        assert_eq!(heard_call_activity(channel, me, &play).event(), "activity-input");
        assert!(book.local_activity(me, &CallActivity::Set { activity: None }).is_ok());
        assert_eq!(book.current().unwrap().activity, None);
        assert_eq!(book.local_activity(me, &play).unwrap_err(), NOTHING_RUNNING_IN_THE_CALL);
    }

    #[test]
    fn call_activities_need_an_active_call_with_that_partner() {
        let mut book = CallBook::default();
        let (me, nova, stranger) = (UserId::new(), UserId::new(), UserId::new());
        let channel = ringing(&mut book, nova);
        let start = CallActivity::Set { activity: Some(link_watch(nova)) };
        assert_eq!(book.on_signal(nova, THEIRS, channel, CallNote::Activity(start.clone()), 1), CallStep::Nothing);
        assert_eq!(book.local_activity(me, &CallActivity::Set { activity: Some(link_watch(me)) }).unwrap_err(), START_THE_CALL_FIRST);
        book.answer(true).unwrap();
        book.connected(channel, 0).unwrap();
        let theirs = CallActivity::Set { activity: Some(link_watch(stranger)) };
        assert_eq!(book.on_signal(stranger, THEIRS, channel, CallNote::Activity(theirs), 1), CallStep::Nothing);
        assert_eq!(book.on_signal(nova, THEIRS, ChannelId::new(), CallNote::Activity(start), 1), CallStep::Nothing);
        assert_eq!(book.current().unwrap().activity, None);
    }
}
