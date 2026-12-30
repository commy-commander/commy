use chrono::Utc;
use commy_bot::installs::{self, pending, Desk, Listed, Taken};
use commy_bot::storage::DataDir;
use commy_core::bot_install::{BotInstall, InstallLetter, NOT_READY};
use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::test_support::{fixture, identity_for};
use commy_core::{ServerId, UserId};
use commy_net::ServerTicket;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn invite(server: ServerId) -> String {
    let mut ticket = ServerTicket::new(server, "test", [9; 32], vec![]);
    let owner = UserId::new();
    ticket.owner = Some((owner, identity_for(owner).public()));
    ticket.encode_with_key(Some((KeyId::random(), &ChannelSecret::random())))
}

fn sealed(dir: &std::path::Path, bot: &str, invite: String, request: &BotInstall) -> String {
    let key = DataDir::new(dir).identity().unwrap().public();
    let letter = InstallLetter { invite, request: request.clone(), sync: None, keys: Vec::new() };
    json!({ "bot": bot, "sealed": letter.seal(&key).unwrap() }).to_string()
}

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("commy-bot-installs-{}", UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn ask(addr: std::net::SocketAddr, method: &str, path: &str, body: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let status = response[9..12].parse().unwrap();
    let json = response.split("\r\n\r\n").nth(1).and_then(|b| serde_json::from_str(b).ok()).unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test]
async fn a_self_run_bot_answers_store_installs_for_its_own_name() {
    let dir = scratch();
    let data = DataDir::new(&dir);
    let profile = data.create_profile("Stellar Bot").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(installs::listen(listener, Arc::new(Desk::new(vec![Listed::new("Stellar Bot", &dir)], Vec::new()))));

    assert_eq!(ask(addr, "GET", "/healthz", "").await, (200, json!({ "ok": true })));
    let (status, roster) = ask(addr, "GET", "/bots", "").await;
    assert_eq!(status, 200);
    assert_eq!(roster, json!({ "bots": [{ "name": "Stellar Bot", "slug": "stellar-bot", "user": profile.id.to_string(), "key": profile.identity.unwrap().to_hex() }] }));

    let server = ServerId::new();
    let owner = UserId::new();
    let request = BotInstall::sign("Stellar Bot", server, owner, Utc::now().timestamp_millis(), &identity_for(owner));
    let body = sealed(&dir, "Stellar Bot", invite(server), &request);
    let (status, answer) = ask(addr, "POST", "/install", &body).await;
    assert_eq!((status, answer["status"].as_str()), (202, Some("joining")));
    assert_eq!(answer, json!({ "status": "joining", "bot": "Stellar Bot" }), "the answer does not name the server");
    assert!(data.has_server(server));
    assert_eq!(pending(&dir, server), Some(request.clone()));
    let (status, answer) = ask(addr, "POST", "/install", &body).await;
    assert_eq!((status, answer["status"].as_str()), (202, Some("joining")), "still joining until the bot has the server");
    let (_, nodes) = ask(addr, "GET", "/nodes", "").await;
    let node = nodes["nodes"][0].as_str().unwrap();
    assert_eq!(node.len(), 64);
    assert_eq!(nodes["nodes"].as_array().unwrap().len(), 1);

    let other = sealed(&dir, "Airlock", invite(server), &request);
    let (status, answer) = ask(addr, "POST", "/install", &other).await;
    assert_eq!((status, answer["error"].as_str()), (400, Some("no bot by that name")));
    let plain = json!({ "bot": "Stellar Bot", "invite": invite(server), "request": request }).to_string();
    let (status, answer) = ask(addr, "POST", "/install", &plain).await;
    assert_eq!((status, answer["error"].as_str()), (400, Some(installs::NOT_SEALED)));
    assert_eq!(ask(addr, "GET", "/nothing", "").await.0, 404);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bot_is_found_by_its_name_or_its_slug() {
    let dir = scratch();
    let bots = vec![Listed::new("Supply Drop", &dir)];
    let (state, _, _) = fixture();
    let server = state.server.id;
    let owner = UserId::new();
    let now = Utc::now().timestamp_millis();
    let request = BotInstall::sign("Supply Drop", server, owner, now, &identity_for(owner));
    let body = |bot: &str| sealed(&dir, bot, invite(server), &request);
    assert_eq!(installs::take(&bots, body("supply-drop").as_bytes(), now), Ok(Taken::Joining { bot: "Supply Drop".into(), server }));
    assert_eq!(installs::take(&bots, body(" SUPPLY DROP ").as_bytes(), now), Ok(Taken::Joining { bot: "Supply Drop".into(), server }));
    let data = DataDir::new(&dir);
    let (ticket, _) = data.server(server).unwrap();
    data.save_server(&ticket, Some(&state)).unwrap();
    assert_eq!(installs::take(&bots, body("Supply Drop").as_bytes(), now), Ok(Taken::Already { bot: "Supply Drop".into(), server }));
    assert_eq!(installs::take(&bots, body("supply").as_bytes(), now), Err("no bot by that name".into()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_invite_without_the_server_key_is_refused_instead_of_waiting_forever() {
    let dir = scratch();
    let bots = vec![Listed::new("Supply Drop", &dir)];
    let (server, owner, now) = (ServerId::new(), UserId::new(), Utc::now().timestamp_millis());
    let request = BotInstall::sign("Supply Drop", server, owner, now, &identity_for(owner));
    let locked = ServerTicket::decode(&invite(server)).unwrap().encode();
    assert_eq!(installs::take(&bots, sealed(&dir, "Supply Drop", locked, &request).as_bytes(), now), Err(NOT_READY.into()));
    assert!(!DataDir::new(&dir).has_server(server) && pending(&dir, server).is_none(), "nothing is left behind");
    assert!(installs::take(&bots, sealed(&dir, "Supply Drop", invite(server), &request).as_bytes(), now).is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}
