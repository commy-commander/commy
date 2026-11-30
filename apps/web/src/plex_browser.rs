use commy_plex as plex;
use serde_json::{Map, Value};

pub const TOKEN_KEY: &str = "commy.plex.token";
pub const DEVICE_KEY: &str = "commy.plex.device";
pub const DEVICE_ID_CHARS: usize = 32;
pub const LINK_AT_KEY: &str = "commy.plex.at";
pub const LINK_SHARED_KEY: &str = "commy.plex.shared";

pub fn stored_at(value: Option<String>) -> i64 {
    value.and_then(|v| v.parse().ok()).unwrap_or(0)
}

pub fn link_to_share(token: Option<&str>, at: i64, shared: i64, now: i64) -> Option<(Option<String>, i64)> {
    let token = token.filter(|t| !t.is_empty()).map(str::to_string);
    match (token, at) {
        (Some(token), 0) if shared == 0 => Some((Some(token), now)),
        (token, at) if at > shared && at > 0 => Some((token, at)),
        _ => None,
    }
}

pub fn link_to_adopt(local_at: i64, at: i64) -> bool {
    at > local_at
}

pub fn browser_connections(server: &plex::Server) -> Vec<&plex::Connection> {
    server.connection_order().into_iter().filter(|c| c.uri.starts_with("https://")).collect()
}

pub fn headers_json(headers: &[(String, String)]) -> String {
    Value::Object(headers.iter().map(|(name, value)| (name.clone(), Value::String(value.clone()))).collect::<Map<_, _>>()).to_string()
}

pub fn usable_device_id(id: Option<String>) -> Option<String> {
    id.filter(|id| id.len() == DEVICE_ID_CHARS && id.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_browser_shares_its_plex_sign_in_once_and_the_newest_one_wins() {
        assert_eq!(link_to_share(None, 0, 0, 99), None);
        assert_eq!(link_to_share(Some("tok"), 0, 0, 99), Some((Some("tok".into()), 99)), "a sign-in from before sync goes out once");
        assert_eq!(link_to_share(Some("tok"), 0, 7, 99), None, "another device already shared one");
        assert_eq!(link_to_share(Some("tok"), 8, 7, 99), Some((Some("tok".into()), 8)));
        assert_eq!(link_to_share(None, 8, 7, 99), Some((None, 8)), "a sign-out goes out too");
        assert_eq!(link_to_share(Some("tok"), 7, 7, 99), None);
        assert!(link_to_adopt(4, 5));
        assert!(!link_to_adopt(5, 5));
        assert_eq!(stored_at(Some("42".into())), 42);
        assert_eq!(stored_at(Some("x".into())), 0);
        assert_eq!(stored_at(None), 0);
    }

    const SERVERS: &str = r#"[{"name":"Den","clientIdentifier":"abc","provides":"server","owned":true,"connections":[
      {"uri":"http://192.168.1.5:32400","protocol":"http","local":true},
      {"uri":"https://192-168-1-5.abc.plex.direct:32400","protocol":"https","local":true},
      {"uri":"https://203-0-113-9.abc.plex.direct:32400","protocol":"https","local":false},
      {"uri":"https://relay.abc.plex.direct:8443","protocol":"https","local":false,"relay":true}]}]"#;

    #[test]
    fn a_browser_only_tries_secure_connections_in_plex_order() {
        let servers = plex::parse_servers(SERVERS).unwrap();
        let uris: Vec<&str> = browser_connections(&servers[0]).iter().map(|c| c.uri.as_str()).collect();
        assert_eq!(uris, vec!["https://192-168-1-5.abc.plex.direct:32400", "https://203-0-113-9.abc.plex.direct:32400", "https://relay.abc.plex.direct:8443"]);
    }

    #[test]
    fn request_headers_cross_to_the_page_as_json() {
        let json = headers_json(&[("X-Plex-Product".into(), "Commy".into()), ("Accept".into(), "application/json".into())]);
        let back: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(back["X-Plex-Product"], "Commy");
        assert_eq!(back["Accept"], "application/json");
    }

    #[test]
    fn only_a_well_formed_device_id_is_reused() {
        let good = "0123456789abcdef0123456789abcdef".to_string();
        assert_eq!(usable_device_id(Some(good.clone())), Some(good));
        assert_eq!(usable_device_id(Some("short".into())), None);
        assert_eq!(usable_device_id(Some("z".repeat(DEVICE_ID_CHARS))), None);
        assert_eq!(usable_device_id(None), None);
    }
}
