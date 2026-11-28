use commy_plex as plex;
use serde_json::{Map, Value};

pub const TOKEN_KEY: &str = "commy.plex.token";
pub const DEVICE_KEY: &str = "commy.plex.device";
pub const DEVICE_ID_CHARS: usize = 32;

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
