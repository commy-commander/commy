use commy_core::pet::{self, Care, Pet, PetLook, CARE_COOLDOWN_MS};
use commy_core::pet_talk::{TalkAsk, TalkRequest};
use commy_core::{Identity, IdentityKey, Permissions, ServerEvent, ServerId, ServerState, UserId};
use serde::Serialize;
use serde_json::{json, Value};

use crate::act::Act;
use crate::manage::need;

pub const PET_INVALID: &str = "Give your pet a name of up to 24 characters";
pub const NO_PET: &str = "This server has no pet yet";
pub const NOT_HERE_YET: &str = "Your pet is still joining. Try again in a moment";
pub const NOT_ANSWERING: &str = "The pet service isn't answering right now. Try again in a minute.";

pub const NO_VOICE: &str = "This server's pet doesn't talk out loud";
pub const NOT_IN_CALL: &str = "Join a voice channel in this server first";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct CareTimes {
    pub fed: i64,
    pub patted: i64,
    pub played: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PetView {
    pub name: String,
    pub suit: String,
    pub look: PetLook,
    pub voice: Option<UserId>,
    pub out_loud: bool,
    pub adopted: i64,
    pub last: CareTimes,
    pub mine: CareTimes,
    pub xp: u32,
    pub level: u32,
    pub next_level_xp: u32,
    pub cooldown_ms: i64,
}

pub fn level_for(xp: u32) -> u32 {
    let mut level = 1;
    while xp_for(level + 1) <= xp {
        level += 1;
    }
    level
}

pub fn xp_for(level: u32) -> u32 {
    let step = level.saturating_sub(1);
    step.saturating_mul(step).saturating_mul(3)
}

pub const TALK_COMMAND: &str = "talk";

fn voice(state: &ServerState) -> Option<UserId> {
    state.server.pet_voice.filter(|bot| state.server.is_current_member(*bot) && state.is_bot(*bot))
}

pub fn out_loud(state: &ServerState) -> Option<UserId> {
    state.server.pet.as_ref()?;
    voice(state).filter(|bot| state.commands_of(*bot).iter().any(|command| command.name == TALK_COMMAND))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caller {
    pub joined: Option<i64>,
    pub bot: bool,
    pub pet: bool,
}

impl Caller {
    pub fn of(state: &ServerState, user: UserId) -> Self {
        Self { joined: state.voice_device_since(user), bot: state.is_bot(user), pet: out_loud(state) == Some(user) }
    }
}

pub fn view(state: &ServerState, viewer: Option<UserId>) -> Option<PetView> {
    let pet = state.server.pet.as_ref()?;
    let care = &state.server.pet_care;
    let latest = |kind| care.values().map(|log| log.last(kind)).max().unwrap_or(0);
    let mine = viewer.and_then(|v| care.get(&v)).map(|log| CareTimes { fed: log.fed, patted: log.patted, played: log.played }).unwrap_or_default();
    let xp = pet::xp(care);
    let level = level_for(xp);
    Some(PetView {
        name: pet.name.clone(),
        suit: pet.suit.clone(),
        look: state.server.pet_look,
        voice: voice(state),
        out_loud: out_loud(state).is_some(),
        adopted: pet.adopted,
        last: CareTimes { fed: latest(Care::Feed), patted: latest(Care::Pat), played: latest(Care::Play) },
        mine,
        xp,
        level,
        next_level_xp: xp_for(level + 1),
        cooldown_ms: CARE_COOLDOWN_MS,
    })
}

pub fn adopt(state: &ServerState, perms: Permissions, name: &str, suit: &str, now: i64) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "look after the server pet")?;
    let adopted = state.server.pet.as_ref().map_or(now, |p| p.adopted);
    let pet = Pet::new(name, suit, adopted).ok_or(PET_INVALID)?;
    Ok(ServerEvent::PetSet { server: state.server.id, pet: Some(pet) })
}

pub fn set_look(state: &ServerState, perms: Permissions, look: PetLook) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "look after the server pet")?;
    Ok(ServerEvent::PetLookSet { server: state.server.id, look })
}

pub fn set_voice(state: &ServerState, perms: Permissions, bot: Option<UserId>) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "look after the server pet")?;
    if let Some(bot) = bot {
        state.server.pet.as_ref().ok_or(NO_PET)?;
        if !state.server.is_current_member(bot) || !state.is_bot(bot) {
            return Err(NOT_HERE_YET.into());
        }
    }
    Ok(ServerEvent::PetVoiceSet { server: state.server.id, bot })
}

pub fn ask_talker(server: ServerId, me: UserId, identity: &Identity, talker_key: &str, ask: TalkAsk, now: i64) -> Act<Value> {
    let key = IdentityKey::from_hex(talker_key.trim()).ok_or(NOT_ANSWERING)?;
    let sealed = TalkRequest::sign(server, me, now, ask, identity).seal(&key).ok_or(NOT_ANSWERING)?;
    Ok(json!({ "sealed": sealed }))
}

pub fn talker_said(ok: bool, text: &str) -> Act<Value> {
    let body: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    match body.get("status").and_then(Value::as_str) {
        Some("joining") => Ok(body),
        Some("ok") if ok => Ok(body),
        _ => Err(body.get("error").or_else(|| body.get("message")).and_then(Value::as_str).unwrap_or(NOT_ANSWERING).to_string()),
    }
}

pub fn release(state: &ServerState, perms: Permissions) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "look after the server pet")?;
    state.server.pet.as_ref().ok_or(NO_PET)?;
    Ok(ServerEvent::PetSet { server: state.server.id, pet: None })
}

pub fn care(state: &ServerState, me: UserId, kind: Care, at: i64) -> Act<ServerEvent> {
    let pet = state.server.pet.as_ref().ok_or(NO_PET)?;
    if !state.server.is_current_member(me) {
        return Err("You are not in this server".into());
    }
    let last = state.server.pet_care.get(&me).map_or(0, |log| log.last(kind));
    let wait = if last == 0 { 0 } else { last.saturating_add(CARE_COOLDOWN_MS) - at };
    if wait > 0 {
        let minutes = (wait + 59_999) / 60_000;
        return Err(format!("{} needs a little break. Try again in {minutes} minute{}", pet.name, if minutes == 1 { "" } else { "s" }));
    }
    Ok(ServerEvent::PetCare { server: state.server.id, user: me, care: kind, at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::{Server, UserProfile};

    fn fixture() -> (ServerState, UserId) {
        let owner = UserProfile::new("owner");
        let mut state = ServerState::new(Server::new("test", owner.id));
        state.profiles.insert(owner.id, owner.clone());
        (state, owner.id)
    }

    #[test]
    fn levels_get_further_apart() {
        assert_eq!((level_for(0), level_for(2), level_for(3), level_for(11), level_for(12), level_for(27)), (1, 1, 2, 2, 3, 4));
        assert_eq!(xp_for(2), 3);
        assert_eq!(xp_for(5), 48);
    }

    #[test]
    fn owners_adopt_and_rename_and_members_take_turns() {
        let (mut state, owner) = fixture();
        assert!(view(&state, Some(owner)).is_none());
        assert_eq!(care(&state, owner, Care::Feed, 1).unwrap_err(), NO_PET);
        state.apply(adopt(&state, Permissions::all(), "Cosmo", "orange", 50).unwrap()).unwrap();
        let ServerEvent::PetSet { pet: Some(renamed), .. } = adopt(&state, Permissions::all(), "Nova", "blue", 900).unwrap() else { panic!() };
        assert_eq!(renamed.adopted, 50);
        assert!(adopt(&state, Permissions::default_member(), "Nova", "blue", 900).is_err());
        assert_eq!(adopt(&state, Permissions::all(), "", "blue", 900).unwrap_err(), PET_INVALID);
        state.apply(care(&state, owner, Care::Feed, 1_000).unwrap()).unwrap();
        let wait = care(&state, owner, Care::Feed, 1_000 + 60_000).unwrap_err();
        assert!(wait.starts_with("Cosmo needs a little break. Try again in 9 minutes"), "{wait}");
        assert!(care(&state, owner, Care::Play, 1_000 + 60_000).is_ok());
        let shown = view(&state, Some(owner)).unwrap();
        assert_eq!((shown.last.fed, shown.mine.fed, shown.xp, shown.level), (1_000, 1_000, 1, 1));
        assert_eq!(shown.look, PetLook::Astronaut);
        assert!(set_look(&state, Permissions::default_member(), PetLook::Moon).is_err());
        state.apply(set_look(&state, Permissions::all(), PetLook::Moon).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(view(&state, None).unwrap()).unwrap()["look"], "moon");
        assert_eq!(view(&state, None).unwrap().mine, CareTimes::default());
        assert!(release(&state, Permissions::all()).is_ok());
    }

    #[test]
    fn a_managers_bot_can_speak_as_the_pet() {
        let (mut state, _, _) = commy_core::test_support::fixture();
        let join = commy_core::test_support::join;
        let bot = join(&mut state, "buddy");
        let person = join(&mut state, "friend");
        let server = state.server.id;
        assert!(set_voice(&state, Permissions::all(), Some(bot)).is_err(), "there is no pet yet");
        state.apply(adopt(&state, Permissions::all(), "Cosmo", "orange", 5).unwrap()).unwrap();
        assert_eq!(set_voice(&state, Permissions::all(), Some(bot)), Err(NOT_HERE_YET.into()), "nobody says it is a bot yet");
        state.apply(ServerEvent::BotSet { server, user: bot, bot: true }).unwrap();
        assert!(set_voice(&state, Permissions::default_member(), Some(bot)).is_err());
        assert!(set_voice(&state, Permissions::all(), Some(person)).is_err());
        state.apply(set_voice(&state, Permissions::all(), Some(bot)).unwrap()).unwrap();
        assert_eq!(view(&state, None).unwrap().voice, Some(bot));
        state.apply(ServerEvent::MemberLeave { server, user: bot }).unwrap();
        assert_eq!(view(&state, None).unwrap().voice, None);
    }

    #[test]
    fn asks_are_locked_for_the_talker_and_its_answers_are_read() {
        let (owner, talker) = (Identity::generate(), Identity::generate());
        let (server, me) = (ServerId::new(), UserId::new());
        let sent = ask_talker(server, me, &owner, &talker.public().to_hex(), TalkAsk::Look, 5).unwrap();
        let opened = TalkRequest::open(sent["sealed"].as_str().unwrap(), &talker).unwrap();
        assert!(opened.is_from(&owner.public()) && opened.server == server);
        assert_eq!(ask_talker(server, me, &owner, "nonsense", TalkAsk::Look, 5), Err(NOT_ANSWERING.into()));
        assert_eq!(talker_said(false, r#"{"status":"joining"}"#).unwrap()["status"], "joining");
        assert!(talker_said(true, r#"{"status":"ok","connected":true}"#).is_ok());
        assert_eq!(talker_said(false, r#"{"error":"this needs Manage Server"}"#), Err("this needs Manage Server".into()));
        assert_eq!(talker_said(false, "<html>"), Err(NOT_ANSWERING.into()));
    }
}
