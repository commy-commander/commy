mod common;

use chrono::{Duration, Utc};
use commy_bot::{Act, BotEvent};
use commy_bot::installs::{CANNOT_OPEN, NOT_SEALED};
use commy_bot::storage::DataDir;
use commy_core::bot_install::{BotInstall, InstallLetter};
use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::test_support::identity_for;
use commy_core::{Permissions, ServerId, UserId};
use commy_crew::doorman::{bot_folder, pending, take, Doorman, Taken};
use commy_crew::service::{desk, prepare, INSTALLS_PER_MINUTE};
use commy_net::ServerTicket;
use common::Room;
use hyper::StatusCode;
use serde_json::json;

fn invite(server: ServerId) -> String {
    let mut ticket = ServerTicket::new(server, "test", [9; 32], vec![]);
    let owner = UserId::new();
    ticket.owner = Some((owner, identity_for(owner).public()));
    ticket.encode_with_key(Some((KeyId::random(), &ChannelSecret::random())))
}

fn sealed(root: &std::path::Path, bot: &str, invite: String, request: &BotInstall) -> String {
    let key = DataDir::new(bot_folder(root, bot)).identity().unwrap().public();
    let letter = InstallLetter { invite, request: request.clone(), sync: None, keys: Vec::new() };
    json!({ "bot": bot, "sealed": letter.seal(&key).unwrap() }).to_string()
}

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("commy-crew-install-{}", UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn install_requests_join_once_and_are_checked_before_joining() {
    let room = Room::new("airlock", Permissions::NONE, Permissions::NONE);
    let root = scratch();
    let (server, owner) = (room.state.server.id, room.owner);
    let now = Utc::now().timestamp_millis();
    let request = BotInstall::sign("Airlock", server, owner, now, &identity_for(owner));
    let body = |bot: &str, invite: String, request: &BotInstall| sealed(&root, bot, invite, request);

    assert_eq!(take(&root, body("Airlock", invite(server), &request).as_bytes(), now), Ok(Taken::Joining { bot: "Airlock".into(), server }));
    assert_eq!(pending(&bot_folder(&root, "Airlock"), server), Some(request.clone()));
    assert_eq!(take(&root, body("airlock", invite(server), &request).as_bytes(), now), Ok(Taken::Joining { bot: "Airlock".into(), server }), "asking again while it joins is fine");
    let data = commy_bot::storage::DataDir::new(bot_folder(&root, "Airlock"));
    let (ticket, _) = data.server(server).unwrap();
    data.save_server(&ticket, Some(&room.state)).unwrap();
    assert_eq!(take(&root, body("airlock", invite(server), &request).as_bytes(), now), Ok(Taken::Already { bot: "Airlock".into(), server }));
    assert_eq!(take(&root, body("Hatch", invite(server), &request).as_bytes(), now), Err("the request is for another bot".into()));
    assert_eq!(take(&root, body("Airlock", invite(ServerId::new()), &request).as_bytes(), now), Err("the invite is for another server".into()));
    let late = now + Duration::days(2).num_milliseconds();
    assert_eq!(take(&root, body("Airlock", invite(server), &request).as_bytes(), late), Err("the request is too old".into()));
    assert_eq!(take(&root, b"hello", now), Err("that isn't an install request".into()));
    let plain = json!({ "bot": "Airlock", "invite": invite(server), "request": request }).to_string();
    assert_eq!(take(&root, plain.as_bytes(), now), Err(NOT_SEALED.into()), "an invite anyone on the way could read is refused");
    let for_hatch: serde_json::Value = serde_json::from_str(&body("Hatch", invite(server), &request)).unwrap();
    let misdirected = json!({ "bot": "Airlock", "sealed": for_hatch["sealed"] }).to_string();
    assert_eq!(take(&root, misdirected.as_bytes(), now), Err(CANNOT_OPEN.into()), "a request locked for another bot stays shut");
    assert_eq!(take(&root, body("Pluto", invite(server), &request).as_bytes(), now), Err("no bot by that name".into()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_doorman_leaves_when_the_asker_may_not_add_bots() {
    let room = Room::new("airlock", Permissions::NONE, Permissions::NONE);
    let root = scratch();
    let (server, owner, member) = (room.state.server.id, room.owner, room.member);
    let now = Utc::now().timestamp_millis();
    let folder = bot_folder(&root, "Airlock");
    let mut doorman = Doorman::new("Airlock", &folder);

    let by_member = BotInstall::sign("Airlock", server, member, now, &identity_for(member));
    take(&root, sealed(&root, "Airlock", invite(server), &by_member).as_bytes(), now).unwrap();
    assert_eq!(room.event(&mut doorman, BotEvent::Ready), vec![Act::Leave]);
    assert_eq!(pending(&folder, server), None);

    let stranger = UserId::new();
    let unknown = BotInstall::sign("Airlock", server, stranger, now, &identity_for(stranger));
    std::fs::remove_file(folder.join("servers").join(format!("{server}.json"))).unwrap();
    take(&root, sealed(&root, "Airlock", invite(server), &unknown).as_bytes(), now).unwrap();
    assert!(room.event(&mut doorman, BotEvent::Tick).is_empty(), "waits for someone it doesn't know yet");
    assert!(pending(&folder, server).is_some());

    let by_owner = BotInstall::sign("Airlock", server, owner, now, &identity_for(owner));
    std::fs::remove_file(folder.join("servers").join(format!("{server}.json"))).unwrap();
    take(&root, sealed(&root, "Airlock", invite(server), &by_owner).as_bytes(), now).unwrap();
    assert!(room.event(&mut doorman, BotEvent::Ready).is_empty());
    assert_eq!(pending(&folder, server), None, "an approved request is cleared");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_desk_lists_the_crew_and_limits_requests() {
    let root = scratch();
    prepare(&root, false).unwrap();
    let desk = desk(&root, vec!["https://app.commy.chat".into()], None);
    let roster = desk.roster();
    let bots = roster["bots"].as_array().unwrap();
    assert_eq!(bots.len(), commy_crew::CREW.len());
    assert_eq!(bots[4]["slug"], "supply-drop");
    assert!(bots.iter().all(|b| b["user"].is_string()));
    for bot in bots {
        let key = DataDir::new(bot_folder(&root, bot["name"].as_str().unwrap())).identity().unwrap().public();
        assert_eq!(bot["key"], key.to_hex(), "the roster gives the key an invite is locked with");
    }
    for _ in 0..INSTALLS_PER_MINUTE {
        assert_eq!(desk.install(b"{}", 0).0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(desk.install(b"{}", 0).0, StatusCode::TOO_MANY_REQUESTS);
    std::fs::remove_dir_all(root).unwrap();
}
