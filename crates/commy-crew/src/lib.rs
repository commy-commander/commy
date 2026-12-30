pub mod airlock;
pub mod altitude;
pub mod buddy;
pub mod cases;
pub mod doorman;
pub mod hatch;
pub mod holo;
pub mod kit;
pub mod live;
pub mod mission_control;
pub mod moonrock;
pub mod openrouter;
pub mod orbit_fm;
pub mod patches;
pub mod prices;
pub mod service;
pub mod supply_drop;
pub mod talk_book;
pub mod talk_desk;
pub mod telemetry;
pub mod visits;

use commy_bot::{Act, BotEvent, Chat, Ctx, Errand, Handler, TalkOver};
use commy_core::{MessageId, ServerId, UserId};
use std::path::Path;

pub use airlock::Airlock;

pub const CREW: &[&str] = &[airlock::NAME, hatch::NAME, patches::NAME, altitude::NAME, supply_drop::NAME, telemetry::NAME, moonrock::NAME, mission_control::NAME, holo::NAME, orbit_fm::NAME];

pub const SELF_RUN: &[&str] = &[buddy::NAME];

fn find_in(names: impl Iterator<Item = &'static str>, name: &str) -> Option<&'static str> {
    let plain = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let wanted = plain(name);
    names.into_iter().find(|known| plain(known) == wanted)
}

pub fn crew_member(name: &str) -> Option<&'static str> {
    find_in(CREW.iter().copied(), name)
}

pub fn runnable(name: &str) -> Option<&'static str> {
    find_in(runnable_names(), name)
}

pub fn runnable_names() -> impl Iterator<Item = &'static str> {
    CREW.iter().chain(SELF_RUN).copied()
}

pub fn avatar(name: &str) -> Option<&'static [u8]> {
    let bytes: &'static [u8] = match crew_member(name)? {
        airlock::NAME => include_bytes!("../avatars/airlock.png"),
        hatch::NAME => include_bytes!("../avatars/hatch.png"),
        patches::NAME => include_bytes!("../avatars/patches.png"),
        altitude::NAME => include_bytes!("../avatars/altitude.png"),
        supply_drop::NAME => include_bytes!("../avatars/supply-drop.png"),
        telemetry::NAME => include_bytes!("../avatars/telemetry.png"),
        moonrock::NAME => include_bytes!("../avatars/moonrock.png"),
        mission_control::NAME => include_bytes!("../avatars/mission-control.png"),
        holo::NAME => include_bytes!("../avatars/holo.png"),
        orbit_fm::NAME => include_bytes!("../avatars/orbit-fm.png"),
        _ => return None,
    };
    Some(bytes)
}

pub fn dress(data: &commy_bot::storage::DataDir, name: &str) -> anyhow::Result<bool> {
    let Some(bytes) = avatar(name) else { return Ok(false) };
    if data.avatar()?.is_some() {
        return Ok(false);
    }
    data.save_avatar(bytes.to_vec())?;
    Ok(true)
}

pub const KEPT_AFTER_REMOVAL_DAYS: i64 = 30;

pub type Departures = std::collections::BTreeMap<String, chrono::DateTime<chrono::Utc>>;

pub struct Crewmate {
    handler: Box<dyn Handler>,
    removed: kit::Kept<Departures>,
    forgets_at_once: bool,
}

impl Crewmate {
    pub fn removed_from(&self, server: ServerId) -> Option<chrono::DateTime<chrono::Utc>> {
        self.removed.get().get(&server.to_string()).copied()
    }

    pub fn note_removal(&mut self, server: ServerId, at: chrono::DateTime<chrono::Utc>) {
        self.removed.change().insert(server.to_string(), at);
        self.removed.save();
    }
}

impl Handler for Crewmate {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        if self.removed.get().contains_key(&ctx.server.to_string()) {
            self.removed.change().remove(&ctx.server.to_string());
            self.removed.save();
        }
        self.handler.handle(ctx, event)
    }

    fn errands(&mut self) -> Vec<(ServerId, Errand)> {
        self.handler.errands()
    }

    fn rings(&mut self) -> Vec<ServerId> {
        self.handler.rings()
    }

    fn pick_up(&mut self, ctx: &Ctx, user: UserId) -> Option<Result<Chat, TalkOver>> {
        self.handler.pick_up(ctx, user)
    }

    fn tidy(&mut self, now: chrono::DateTime<chrono::Utc>) {
        let due: Vec<String> = self.removed.get().iter().filter(|(_, at)| now - **at >= chrono::Duration::days(KEPT_AFTER_REMOVAL_DAYS)).map(|(server, _)| server.clone()).collect();
        for server in due {
            if let Ok(id) = server.parse::<ServerId>() {
                self.handler.forget(id);
            }
            self.removed.change().remove(&server);
        }
        self.removed.save();
        self.handler.tidy(now)
    }

    fn keeps(&self, server: ServerId) -> Vec<MessageId> {
        self.handler.keeps(server)
    }

    fn forget(&mut self, server: ServerId) {
        if self.forgets_at_once {
            return self.handler.forget(server);
        }
        self.note_removal(server, chrono::Utc::now());
    }
}

pub fn hire(name: &str, folder: Option<&Path>) -> anyhow::Result<Crewmate> {
    let path = |stem: &str| folder.map(|f| f.join(format!("{stem}.json")));
    let handler: Box<dyn Handler> = match runnable(name) {
        Some(airlock::NAME) => Box::new(Airlock::new(path("airlock-cases").map(kit::JsonFile::new))?),
        Some(hatch::NAME) => Box::new(hatch::Hatch::new(path("hatch").map(kit::JsonFile::new))?),
        Some(patches::NAME) => Box::new(patches::Patches::new(path("patches").map(kit::JsonFile::new))?),
        Some(altitude::NAME) => Box::new(altitude::Altitude::new(path("altitude").map(kit::JsonFile::new))?),
        Some(supply_drop::NAME) => Box::new(supply_drop::SupplyDrop::new(path("supply-drop").map(kit::JsonFile::new))?),
        Some(telemetry::NAME) => Box::new(telemetry::Telemetry::new(path("telemetry").map(kit::JsonFile::new))?),
        Some(moonrock::NAME) => Box::new(moonrock::Moonrock::new(path("moonrock").map(kit::JsonFile::new))?),
        Some(mission_control::NAME) => Box::new(mission_control::MissionControl::new(path("mission-control").map(kit::JsonFile::new))?),
        Some(holo::NAME) => Box::new(holo::Holo::new(path("holo").map(kit::JsonFile::new))?),
        Some(orbit_fm::NAME) => Box::new(orbit_fm::OrbitFm::new()),
        Some(buddy::NAME) => Box::new(buddy::Buddy::new(folder.map(openrouter::connection_in).transpose()?.flatten())),
        _ => anyhow::bail!("{name} is not one of the crew ({})", runnable_names().collect::<Vec<_>>().join(", ")),
    };
    Ok(Crewmate { handler, removed: kit::Kept::open(path("removed").map(kit::JsonFile::new))?, forgets_at_once: false })
}

pub fn hire_for_pets(book: std::sync::Arc<talk_book::TalkBook>, visits: std::sync::Arc<visits::Visits>) -> anyhow::Result<Crewmate> {
    Ok(Crewmate { handler: Box::new(buddy::Buddy::for_pets(book, visits)), removed: kit::Kept::open(None)?, forgets_at_once: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_crew_member_can_be_hired_by_a_loose_name() {
        assert_eq!(crew_member("supply-drop"), Some(supply_drop::NAME));
        assert_eq!(crew_member(" airlock "), Some(airlock::NAME));
        assert_eq!(crew_member("orbit-fm"), Some(orbit_fm::NAME));
        assert_eq!(crew_member("Pluto"), None);
        for name in CREW {
            assert!(hire(name, None).is_ok(), "{name}");
        }
        assert!(hire("nobody", None).is_err());
    }

    #[test]
    fn the_buddy_runs_only_for_someone_who_runs_it_themselves() {
        assert_eq!(runnable("buddy"), Some(buddy::NAME));
        assert!(hire("Buddy", None).is_ok());
        assert_eq!(crew_member("Buddy"), None);
        assert!(CREW.iter().all(|name| runnable(name) == Some(*name)));
    }

    #[test]
    fn every_crew_member_wears_its_own_picture_unless_one_is_set() {
        let mut seen = std::collections::HashSet::new();
        for name in CREW {
            let bytes = avatar(name).unwrap_or_else(|| panic!("{name} has no picture"));
            assert!(commy_bot::storage::is_avatar_picture(bytes) && bytes.len() <= commy_bot::storage::MAX_AVATAR_BYTES, "{name}");
            assert!(seen.insert(bytes.as_ptr()), "{name} shares a picture");
        }
        assert!(avatar("Pluto").is_none());
        let dir = std::env::temp_dir().join(format!("commy-crew-dress-{}", rand::random::<u64>()));
        let data = commy_bot::storage::DataDir::new(&dir);
        assert!(dress(&data, "Hatch").unwrap());
        assert_eq!(data.avatar().unwrap().as_deref(), avatar("Hatch"));
        data.save_avatar(avatar("Airlock").unwrap().to_vec()).unwrap();
        assert!(!dress(&data, "Hatch").unwrap(), "a picture the owner set stays");
        assert_eq!(data.avatar().unwrap().as_deref(), avatar("Airlock"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
