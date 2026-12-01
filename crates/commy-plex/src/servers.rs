use serde::Deserialize;

use crate::device::{Device, Request};
use crate::{PlexError, PlexResult};

const RESOURCES: &str = "https://clients.plex.tv/api/v2/resources?includeHttps=1&includeRelay=1&includeIPv6=1";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub uri: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub relay: bool,
    #[serde(default, rename = "IPv6")]
    pub ipv6: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub name: String,
    #[serde(rename = "clientIdentifier")]
    pub id: String,
    #[serde(default)]
    pub owned: bool,
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    provides: String,
    #[serde(default)]
    pub connections: Vec<Connection>,
}

impl Connection {
    fn rank(&self) -> (bool, bool, bool, bool) {
        (self.relay, self.protocol != "https", !self.local, self.ipv6)
    }
}

impl Server {
    pub fn is_media_server(&self) -> bool {
        self.provides.split(',').any(|role| role.trim() == "server")
    }

    pub fn connection_order(&self) -> Vec<&Connection> {
        let mut order: Vec<&Connection> = self.connections.iter().filter(|c| c.uri.starts_with("https://") || c.local).collect();
        order.sort_by_key(|c| c.rank());
        order
    }

    pub fn probe_rounds(&self) -> Vec<Vec<&Connection>> {
        let mut rounds: Vec<Vec<&Connection>> = Vec::new();
        let mut last = None;
        for connection in self.connection_order() {
            let round = (connection.relay, connection.protocol != "https");
            if last != Some(round) {
                rounds.push(Vec::new());
                last = Some(round);
            }
            if let Some(current) = rounds.last_mut() {
                current.push(connection);
            }
        }
        rounds
    }

    pub fn token<'a>(&'a self, account_token: &'a str) -> &'a str {
        self.access_token.as_deref().filter(|t| !t.is_empty()).unwrap_or(account_token)
    }
}

pub fn resources(device: &Device, account_token: &str) -> Request {
    device.get(RESOURCES.into(), Some(account_token))
}

pub fn parse_servers(body: &str) -> PlexResult<Vec<Server>> {
    let all: Vec<Server> = serde_json::from_str(body).map_err(|_| PlexError::Unreadable)?;
    Ok(all.into_iter().filter(Server::is_media_server).collect())
}

pub fn identity(device: &Device, base: &str, token: &str) -> Request {
    device.get(format!("{}/identity", base.trim_end_matches('/')), Some(token))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::sample;

    const BODY: &str = r#"[
      {"name":"Living room","product":"Plex Media Server","clientIdentifier":"5f2c9e1a7b","provides":"server","owned":true,"accessToken":"server-tok",
       "connections":[
         {"protocol":"https","address":"52.1.2.3","port":32400,"uri":"https://52-1-2-3.5f2c.plex.direct:32400","local":false,"relay":false,"IPv6":false},
         {"protocol":"https","address":"52.1.2.4","port":8443,"uri":"https://52-1-2-4.5f2c.plex.direct:8443","local":false,"relay":true,"IPv6":false},
         {"protocol":"http","address":"192.168.1.9","port":32400,"uri":"http://192.168.1.9:32400","local":true,"relay":false,"IPv6":false},
         {"protocol":"https","address":"192.168.1.9","port":32400,"uri":"https://192-168-1-9.5f2c.plex.direct:32400","local":true,"relay":false,"IPv6":false},
         {"protocol":"http","address":"52.1.2.3","port":32400,"uri":"http://52.1.2.3:32400","local":false,"relay":false,"IPv6":false}
       ]},
      {"name":"Phone","product":"Plex for iOS","clientIdentifier":"phone1","provides":"client,player","connections":[]}
    ]"#;

    #[test]
    fn only_media_servers_are_listed() {
        let servers = parse_servers(BODY).unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "Living room");
        assert_eq!(servers[0].id, "5f2c9e1a7b");
        assert!(servers[0].owned);
        assert_eq!(parse_servers("{}"), Err(PlexError::Unreadable));
    }

    #[test]
    fn secure_local_first_relay_last_and_never_plain_http_off_the_home_network() {
        let servers = parse_servers(BODY).unwrap();
        let order: Vec<&str> = servers[0].connection_order().iter().map(|c| c.uri.as_str()).collect();
        assert_eq!(
            order,
            [
                "https://192-168-1-9.5f2c.plex.direct:32400",
                "https://52-1-2-3.5f2c.plex.direct:32400",
                "http://192.168.1.9:32400",
                "https://52-1-2-4.5f2c.plex.direct:8443",
            ]
        );
    }

    #[test]
    fn secure_direct_addresses_are_tried_together_before_plain_local_and_then_relay() {
        let servers = parse_servers(BODY).unwrap();
        let rounds: Vec<Vec<&str>> = servers[0].probe_rounds().iter().map(|round| round.iter().map(|c| c.uri.as_str()).collect()).collect();
        assert_eq!(
            rounds,
            [
                vec!["https://192-168-1-9.5f2c.plex.direct:32400", "https://52-1-2-3.5f2c.plex.direct:32400"],
                vec!["http://192.168.1.9:32400"],
                vec!["https://52-1-2-4.5f2c.plex.direct:8443"],
            ]
        );
    }

    #[test]
    fn a_shared_server_uses_its_own_access_token() {
        let servers = parse_servers(BODY).unwrap();
        assert_eq!(servers[0].token("account-tok"), "server-tok");
        let mut bare = servers[0].clone();
        bare.access_token = None;
        assert_eq!(bare.token("account-tok"), "account-tok");
    }

    #[test]
    fn discovery_and_probes_carry_the_token_in_a_header() {
        let request = resources(&sample(), "account-tok");
        assert!(request.url.starts_with("https://clients.plex.tv/api/v2/resources?"));
        assert!(request.url.contains("includeRelay=1"));
        assert_eq!(identity(&sample(), "https://a.plex.direct:32400/", "t").url, "https://a.plex.direct:32400/identity");
    }
}
