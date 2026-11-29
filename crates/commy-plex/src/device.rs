#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub client_id: String,
    pub product: String,
    pub version: String,
    pub platform: String,
    pub device_name: String,
}

impl Device {
    pub fn headers(&self) -> Vec<(String, String)> {
        [
            ("Accept", "application/json"),
            ("X-Plex-Product", self.product.as_str()),
            ("X-Plex-Version", self.version.as_str()),
            ("X-Plex-Client-Identifier", self.client_id.as_str()),
            ("X-Plex-Platform", self.platform.as_str()),
            ("X-Plex-Device-Name", self.device_name.as_str()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
    }

    pub fn signed_headers(&self, token: &str) -> Vec<(String, String)> {
        let mut headers = self.headers();
        headers.push(("X-Plex-Token".into(), token.into()));
        headers
    }

    pub fn get(&self, url: String, token: Option<&str>) -> Request {
        let headers = token.map_or_else(|| self.headers(), |token| self.signed_headers(token));
        Request { method: Method::Get, url, headers }
    }

    pub fn put(&self, url: String, token: &str) -> Request {
        Request { method: Method::Put, url, headers: self.signed_headers(token) }
    }

    pub fn post(&self, url: String) -> Request {
        Request { method: Method::Post, url, headers: self.headers() }
    }
}

#[cfg(test)]
pub fn sample() -> Device {
    Device {
        client_id: "c0ffee00-1111-2222-3333-444455556666".into(),
        product: "Commy".into(),
        version: "1.2.0".into(),
        platform: "Windows".into(),
        device_name: "Commy on Windows".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_request_names_the_app_and_asks_for_json() {
        let headers = sample().headers();
        let value = |name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        assert_eq!(value("Accept"), Some("application/json"));
        assert_eq!(value("X-Plex-Product"), Some("Commy"));
        assert_eq!(value("X-Plex-Client-Identifier"), Some("c0ffee00-1111-2222-3333-444455556666"));
        assert_eq!(value("X-Plex-Token"), None);
    }

    #[test]
    fn the_token_rides_in_a_header_only_when_given() {
        let device = sample();
        assert!(device.get("https://plex.tv/x".into(), Some("secret")).headers.contains(&("X-Plex-Token".into(), "secret".into())));
        assert!(!device.get("https://plex.tv/x".into(), None).headers.iter().any(|(n, _)| n == "X-Plex-Token"));
        assert!(!device.get("https://plex.tv/x".into(), Some("secret")).url.contains("secret"));
        assert_eq!(device.post("https://plex.tv/y".into()).method, Method::Post);
    }
}
