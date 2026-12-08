use serde::Deserialize;

use crate::device::{Device, Request};
use crate::encode::{component, query};
use crate::{PlexError, PlexResult};

const PINS: &str = "https://plex.tv/api/v2/pins";
const AUTH_APP: &str = "https://app.plex.tv/auth#?";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub id: u64,
    pub code: String,
    #[serde(default)]
    pub auth_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
}

impl Pin {
    pub fn claimed_token(&self) -> Option<&str> {
        self.auth_token.as_deref().filter(|token| !token.is_empty())
    }
}

pub fn create_pin(device: &Device) -> Request {
    device.post(format!("{PINS}?strong=true"))
}

pub fn create_short_pin(device: &Device) -> Request {
    device.post(PINS.to_string())
}

pub fn check_pin(device: &Device, id: u64) -> Request {
    device.get(format!("{PINS}/{id}"), None)
}

pub fn parse_pin(body: &str) -> PlexResult<Pin> {
    serde_json::from_str(body).map_err(|_| PlexError::Unreadable)
}

pub fn auth_url(device: &Device, code: &str) -> String {
    let pairs = [("clientID", device.client_id.as_str()), ("code", code), ("context[device][product]", device.product.as_str())];
    format!("{AUTH_APP}{}", query(&pairs))
}

pub fn short_code_url(code: &str) -> String {
    format!("https://plex.tv/link/?pin={}", component(code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{sample, Method};

    #[test]
    fn a_strong_pin_is_asked_for_and_checked_by_id() {
        let request = create_pin(&sample());
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.url, "https://plex.tv/api/v2/pins?strong=true");
        assert_eq!(check_pin(&sample(), 99).url, "https://plex.tv/api/v2/pins/99");
    }

    #[test]
    fn a_short_pin_fits_the_plex_link_page() {
        let request = create_short_pin(&sample());
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.url, "https://plex.tv/api/v2/pins");
    }

    #[test]
    fn the_token_appears_only_once_the_pin_is_claimed() {
        let waiting = parse_pin(r#"{"id":7,"code":"abcd1234","authToken":null,"expiresIn":1800}"#).unwrap();
        assert_eq!(waiting.claimed_token(), None);
        assert_eq!(waiting.expires_in, Some(1800));
        let claimed = parse_pin(r#"{"id":7,"code":"abcd1234","authToken":"tok"}"#).unwrap();
        assert_eq!(claimed.claimed_token(), Some("tok"));
        assert_eq!(parse_pin(r#"{"id":7,"code":"x","authToken":""}"#).unwrap().claimed_token(), None);
        assert_eq!(parse_pin("<html>"), Err(PlexError::Unreadable));
    }

    #[test]
    fn the_sign_in_page_names_the_app_and_the_code() {
        let url = auth_url(&sample(), "abcd1234");
        assert!(url.starts_with("https://app.plex.tv/auth#?clientID=c0ffee00-1111-2222-3333-444455556666&code=abcd1234"));
        assert!(url.ends_with("context%5Bdevice%5D%5Bproduct%5D=Commy"));
        assert_eq!(short_code_url("AB12"), "https://plex.tv/link/?pin=AB12");
    }
}
