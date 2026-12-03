use anyhow::{Context, Result};
use iroh::{RelayConfig, RelayMap, RelayUrl};
use iroh_relay::RelayQuicConfig;
use std::sync::Arc;

pub const DEFAULT_COMMY_RELAY: &str = match option_env!("COMMY_DEFAULT_RELAY") {
    Some(url) => url,
    None => "https://relay.commy.chat:8443",
};

pub fn own_relays_from(var: Option<&str>) -> Vec<String> {
    match var.map(str::trim) {
        Some("none") => Vec::new(),
        Some(list) if !list.is_empty() => list
            .split(',')
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| s.starts_with("https://") || s.starts_with("http://localhost") || s.starts_with("http://127.0.0.1"))
            .collect(),
        _ => vec![DEFAULT_COMMY_RELAY.to_string()],
    }
}

pub fn own_relays() -> Vec<String> {
    own_relays_from(std::env::var("COMMY_RELAY_URLS").ok().as_deref())
}

pub fn address_discovery_port_from(var: Option<&str>, built: Option<&str>) -> u16 {
    [var, built]
        .into_iter()
        .flatten()
        .find_map(|port| port.trim().parse::<u16>().ok().filter(|p| *p != 0))
        .unwrap_or(iroh_relay::defaults::DEFAULT_RELAY_QUIC_PORT)
}

pub fn address_discovery_port() -> u16 {
    address_discovery_port_from(
        std::env::var("COMMY_RELAY_QAD_PORT").ok().as_deref(),
        option_env!("COMMY_RELAY_QAD_PORT"),
    )
}

pub const FALLBACK_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

pub fn relay_map(own: &[String]) -> Result<RelayMap> {
    relay_map_with(own, address_discovery_port())
}

pub fn relay_map_with(own: &[String], address_discovery_port: u16) -> Result<RelayMap> {
    let map = RelayMap::empty();
    for url in own {
        let url: RelayUrl = canonical_relay(&url.parse().with_context(|| format!("invalid relay url {url}"))?);
        let quic = RelayQuicConfig::new(address_discovery_port);
        map.insert(url.clone(), Arc::new(RelayConfig::new(url, Some(quic))));
    }
    if map.is_empty() {
        return Ok(iroh::defaults::prod::default_relay_map());
    }
    Ok(map)
}

pub fn with_ticket(own: RelayMap, ticket: Option<String>) -> RelayMap {
    match ticket {
        Some(ticket) => own.with_auth_token(ticket),
        None => own,
    }
}

pub fn fallback_relays(own: &RelayMap) -> Vec<Arc<RelayConfig>> {
    iroh::defaults::prod::default_relay_map()
        .relays::<Vec<Arc<RelayConfig>>>()
        .into_iter()
        .filter(|node| !own.contains(&node.url))
        .collect()
}

pub const FALLBACK_CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayStanding {
    Connected,
    Denied(Vec<(RelayUrl, String)>),
    Waiting,
}

pub fn standing_of(statuses: &[iroh::endpoint::RelayStatus]) -> RelayStanding {
    if statuses.iter().any(|status| status.is_connected()) {
        return RelayStanding::Connected;
    }
    let denied: Vec<(RelayUrl, String)> = statuses
        .iter()
        .filter_map(|status| status.auth_denied_reason().map(|reason| (status.url().clone(), reason.to_string())))
        .collect();
    if denied.is_empty() { RelayStanding::Waiting } else { RelayStanding::Denied(denied) }
}

pub async fn fall_back_when_unreachable(endpoint: iroh::Endpoint, fallback: Vec<Arc<RelayConfig>>) {
    fall_back_after(endpoint, fallback, FALLBACK_AFTER).await
}

async fn fall_back_after(endpoint: iroh::Endpoint, fallback: Vec<Arc<RelayConfig>>, after: std::time::Duration) {
    use iroh::Watcher;
    let mut cut_off_since: Option<n0_future::time::Instant> = None;
    loop {
        n0_future::time::sleep(FALLBACK_CHECK_EVERY).await;
        if endpoint.is_closed() {
            return;
        }
        match standing_of(&endpoint.home_relay_status().get()) {
            RelayStanding::Connected => cut_off_since = None,
            RelayStanding::Denied(denied) => {
                for (url, reason) in &denied {
                    tracing::warn!("Commy's relay at {url} turned this app away ({reason}), using the public fallback relays");
                    endpoint.remove_relay(url).await;
                }
                break;
            }
            RelayStanding::Waiting => {
                let since = *cut_off_since.get_or_insert_with(n0_future::time::Instant::now);
                if since.elapsed() >= after {
                    tracing::warn!("Commy's relay is out of reach, adding the public fallback relays");
                    break;
                }
            }
        }
    }
    for node in fallback {
        endpoint.insert_relay(node.url.clone(), node).await;
    }
}

pub const ROOM_RELAY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
pub const ROOM_RELAY_RETRY: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub fn room_relay_url(text: &str) -> Result<RelayUrl> {
    let url = url::Url::parse(text.trim()).with_context(|| format!("{text} is not a relay address"))?;
    let plain = url.scheme() == "https"
        && url.host_str().is_some_and(|h| !h.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    anyhow::ensure!(plain, "a community relay must be an https:// address with nothing after the domain");
    Ok(canonical_relay(&RelayUrl::from(url)))
}

pub fn room_relay_config(url: RelayUrl) -> Arc<RelayConfig> {
    Arc::new(RelayConfig::new(url, Some(RelayQuicConfig::new(iroh_relay::defaults::DEFAULT_RELAY_QUIC_PORT))))
}

pub fn public_relays() -> Vec<Arc<RelayConfig>> {
    iroh::defaults::prod::default_relay_map().relays::<Vec<Arc<RelayConfig>>>()
}

pub fn public_relay_urls() -> Vec<RelayUrl> {
    iroh::defaults::prod::default_relay_map().urls::<Vec<RelayUrl>>()
}

fn bare_host(url: &url::Url) -> Option<String> {
    url.host_str().map(|host| host.trim_end_matches('.').to_ascii_lowercase())
}

fn same_place(a: &url::Url, b: &url::Url) -> bool {
    a.scheme() == b.scheme() && bare_host(a) == bare_host(b) && a.port_or_known_default() == b.port_or_known_default() && a.path() == b.path()
}

pub fn canonical_relay(url: &RelayUrl) -> RelayUrl {
    if let Some(public) = public_relay_urls().into_iter().find(|public| same_place(public, url)) {
        return public;
    }
    let Some(bare) = bare_host(url) else { return url.clone() };
    if url.host_str() == Some(bare.as_str()) {
        return url.clone();
    }
    let mut plain: url::Url = (**url).clone();
    if plain.set_host(Some(&bare)).is_err() {
        return url.clone();
    }
    plain.into()
}

pub fn canonical_addr(mut addr: iroh::EndpointAddr) -> iroh::EndpointAddr {
    addr.addrs = addr
        .addrs
        .into_iter()
        .map(|a| match a {
            iroh::TransportAddr::Relay(url) => iroh::TransportAddr::Relay(canonical_relay(&url)),
            other => other,
        })
        .collect();
    addr
}

#[derive(Clone)]
pub struct Relays {
    own: Arc<Vec<RelayUrl>>,
    own_configs: Arc<Vec<Arc<RelayConfig>>>,
    ticket: Arc<std::sync::RwLock<Option<String>>>,
    rooms: Arc<std::sync::RwLock<Vec<RelayUrl>>>,
    set_aside: Arc<tokio::sync::Mutex<Vec<Arc<RelayConfig>>>>,
    failed: Arc<std::sync::Mutex<Option<(RelayUrl, n0_future::time::Instant)>>>,
    quiet_since: Arc<std::sync::Mutex<Option<n0_future::time::Instant>>>,
}

impl Relays {
    pub fn new(own: Vec<RelayUrl>) -> Self {
        Self::of(own.into_iter().map(|url| Arc::new(RelayConfig::new(url, None))).collect())
    }

    pub fn of(own: Vec<Arc<RelayConfig>>) -> Self {
        Self {
            own: Arc::new(own.iter().map(|config| config.url.clone()).collect()),
            own_configs: Arc::new(own),
            ticket: Arc::default(),
            rooms: Arc::default(),
            set_aside: Arc::default(),
            failed: Arc::default(),
            quiet_since: Arc::default(),
        }
    }

    pub fn ticket(&self) -> Option<String> {
        self.ticket.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn ticketed(&self, config: Arc<RelayConfig>) -> Arc<RelayConfig> {
        match self.ticket() {
            Some(ticket) if !public_relay_urls().contains(&config.url) => Arc::new(config.as_ref().clone().with_auth_token(ticket)),
            _ => config,
        }
    }

    pub fn present_ticket(&self, ticket: String) {
        *self.ticket.write().unwrap_or_else(|e| e.into_inner()) = Some(ticket);
    }

    pub async fn come_home_with_ticket(&self, endpoint: &iroh::Endpoint, ticket: String) -> bool {
        self.come_home_with(endpoint, ticket, public_relays(), HOME_PACE).await
    }

    async fn come_home_with(&self, endpoint: &iroh::Endpoint, ticket: String, stand_ins: Vec<Arc<RelayConfig>>, pace: HomePace) -> bool {
        self.present_ticket(ticket);
        let own: Vec<Arc<RelayConfig>> = self.own_configs.iter().filter(|config| !public_relay_urls().contains(&config.url)).map(|config| self.ticketed(config.clone())).collect();
        let stand_ins: Vec<Arc<RelayConfig>> = stand_ins.into_iter().filter(|config| !self.own.contains(&config.url)).collect();
        for attempt in 0..pace.tries {
            if attempt > 0 {
                n0_future::time::sleep(pace.between).await;
            }
            let set_aside = self.set_aside.lock().await;
            if !self.rooms().is_empty() || own.is_empty() || connected_to_one(endpoint, &self.own, std::time::Duration::ZERO).await {
                return false;
            }
            drop(set_aside);
            if self.try_own(endpoint, &own, &stand_ins, pace.wait).await {
                tracing::info!("Commy's relay took this app's ticket, so it is back on Commy's relay");
                return true;
            }
        }
        false
    }

    async fn try_own(&self, endpoint: &iroh::Endpoint, own: &[Arc<RelayConfig>], stand_ins: &[Arc<RelayConfig>], wait: std::time::Duration) -> bool {
        for config in stand_ins {
            endpoint.remove_relay(&config.url).await;
        }
        for config in own {
            endpoint.insert_relay(config.url.clone(), config.clone()).await;
        }
        if connected_to_one(endpoint, &self.own, wait).await {
            return true;
        }
        for config in own {
            endpoint.remove_relay(&config.url).await;
        }
        for config in stand_ins {
            endpoint.insert_relay(config.url.clone(), config.clone()).await;
        }
        false
    }

    pub fn room(&self) -> Option<RelayUrl> {
        self.rooms().into_iter().next()
    }

    fn rooms(&self) -> Vec<RelayUrl> {
        self.rooms.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_rooms(&self, rooms: Vec<RelayUrl>) {
        *self.rooms.write().unwrap_or_else(|e| e.into_inner()) = rooms;
        *self.quiet_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn failed_recently(&self, room: &RelayUrl) -> bool {
        self.failed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(failed, at)| failed == room && at.elapsed() < ROOM_RELAY_RETRY)
    }

    fn quiet_for(&self, endpoint: &iroh::Endpoint) -> std::time::Duration {
        use iroh::Watcher;
        let connected = endpoint.home_relay_status().get().iter().any(|status| status.is_connected());
        let mut since = self.quiet_since.lock().unwrap_or_else(|e| e.into_inner());
        if connected {
            *since = None;
            return std::time::Duration::ZERO;
        }
        since.get_or_insert_with(n0_future::time::Instant::now).elapsed()
    }

    pub fn hints(&self) -> Vec<RelayUrl> {
        let rooms = self.rooms();
        let own = self.own.iter().filter(|url| !rooms.contains(url)).cloned().collect::<Vec<_>>();
        rooms.into_iter().chain(own).collect()
    }

    pub fn dial_hints(&self) -> Vec<RelayUrl> {
        let mut hints = self.hints();
        for public in public_relay_urls() {
            if !hints.contains(&public) {
                hints.push(public);
            }
        }
        hints
    }

    pub fn uses_rooms(&self, rooms: &[RelayUrl]) -> bool {
        self.rooms() == rooms
    }

    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.rooms().is_empty()
    }

    fn others(&self) -> Vec<RelayUrl> {
        let mut urls: Vec<RelayUrl> = self.own.iter().cloned().collect();
        urls.extend(iroh::defaults::prod::default_relay_map().urls::<Vec<RelayUrl>>());
        urls
    }

    pub async fn use_room(&self, endpoint: &iroh::Endpoint, room: Option<Arc<RelayConfig>>) -> Result<bool> {
        self.use_rooms(endpoint, room.into_iter().collect()).await
    }

    pub async fn use_rooms(&self, endpoint: &iroh::Endpoint, rooms: Vec<Arc<RelayConfig>>) -> Result<bool> {
        let mut set_aside = self.set_aside.lock().await;
        let current = self.rooms();
        let wanted: Vec<RelayUrl> = rooms.iter().map(|config| config.url.clone()).collect();
        if current == wanted {
            let Some(first) = current.first().cloned() else { return Ok(false) };
            if self.quiet_for(endpoint) < ROOM_RELAY_WAIT {
                return Ok(false);
            }
            *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some((first.clone(), n0_future::time::Instant::now()));
            put_back(endpoint, &mut set_aside, &current).await;
            self.set_rooms(Vec::new());
            anyhow::bail!("the community's relay at {first} stopped answering");
        }
        let Some(first) = wanted.first().cloned() else {
            put_back(endpoint, &mut set_aside, &current).await;
            self.set_rooms(Vec::new());
            return Ok(true);
        };
        if let Some((failed, at)) = self.failed.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if *failed == first && at.elapsed() < ROOM_RELAY_RETRY {
                anyhow::bail!("the community's relay at {first} did not answer a moment ago");
            }
        }
        if current.is_empty() {
            set_aside.clear();
            for other in self.others().into_iter().filter(|other| !wanted.contains(other)) {
                if let Some(config) = endpoint.remove_relay(&other).await {
                    set_aside.push(config);
                }
            }
        }
        for room in rooms {
            let url = room.url.clone();
            if let Some(before) = endpoint.insert_relay(url.clone(), self.ticketed(room)).await {
                if current.is_empty() {
                    set_aside.push(before);
                }
            }
        }
        let mut left = Vec::new();
        for old in current.iter().filter(|old| !wanted.contains(old)) {
            if let Some(config) = endpoint.remove_relay(old).await {
                left.push(config);
            }
        }
        self.set_rooms(wanted.clone());
        if home_becomes(endpoint, &wanted, ROOM_RELAY_WAIT).await {
            return Ok(true);
        }
        *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some((first.clone(), n0_future::time::Instant::now()));
        if current.is_empty() {
            put_back(endpoint, &mut set_aside, &wanted).await;
        } else {
            for url in wanted.iter().filter(|url| !current.contains(url)) {
                endpoint.remove_relay(url).await;
            }
            for config in left {
                endpoint.insert_relay(config.url.clone(), config).await;
            }
        }
        self.set_rooms(current);
        anyhow::bail!("the community's relay at {first} did not answer")
    }
}

async fn put_back(endpoint: &iroh::Endpoint, set_aside: &mut Vec<Arc<RelayConfig>>, rooms: &[RelayUrl]) {
    for room in rooms {
        endpoint.remove_relay(room).await;
    }
    for config in set_aside.drain(..) {
        endpoint.insert_relay(config.url.clone(), config).await;
    }
}

#[derive(Debug, Clone, Copy)]
struct HomePace {
    wait: std::time::Duration,
    between: std::time::Duration,
    tries: usize,
}

const HOME_PACE: HomePace = HomePace { wait: std::time::Duration::from_secs(15), between: std::time::Duration::from_secs(75), tries: 3 };

async fn connected_to_one(endpoint: &iroh::Endpoint, urls: &[RelayUrl], wait: std::time::Duration) -> bool {
    use iroh::Watcher;
    let started = n0_future::time::Instant::now();
    let mut status = endpoint.home_relay_status();
    loop {
        if status.get().iter().any(|relay| relay.is_connected() && urls.contains(relay.url())) {
            return true;
        }
        if started.elapsed() >= wait {
            return false;
        }
        n0_future::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

async fn home_becomes(endpoint: &iroh::Endpoint, urls: &[RelayUrl], wait: std::time::Duration) -> bool {
    use iroh::Watcher;
    use n0_future::StreamExt;
    let mut addrs = endpoint.watch_addr().stream();
    let home_is_one = |addr: &iroh::EndpointAddr| addr.relay_urls().next().is_some_and(|home| urls.contains(home));
    let reached = async {
        if home_is_one(&endpoint.addr()) {
            return true;
        }
        while let Some(addr) = addrs.next().await {
            if home_is_one(&addr) {
                return true;
            }
        }
        false
    };
    n0_future::time::timeout(wait, reached).await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_the_commy_relay() {
        assert_eq!(own_relays_from(None), vec![DEFAULT_COMMY_RELAY.to_string()]);
        assert_eq!(own_relays_from(Some("  ")), vec![DEFAULT_COMMY_RELAY.to_string()]);
    }

    #[test]
    fn our_relays_tell_apps_their_public_address() {
        let map = relay_map_with(&[DEFAULT_COMMY_RELAY.to_string(), "https://other.example".to_string()], 7843).unwrap();
        for url in [DEFAULT_COMMY_RELAY, "https://other.example"] {
            let relay = map.get(&url.parse().unwrap()).unwrap();
            assert_eq!(relay.quic.as_ref().map(|q| q.port), Some(7843));
        }
    }

    #[test]
    fn address_discovery_port_prefers_the_environment_then_the_build() {
        assert_eq!(address_discovery_port_from(None, None), 7842);
        assert_eq!(address_discovery_port_from(None, Some("7843")), 7843);
        assert_eq!(address_discovery_port_from(Some(" 7844 "), Some("7843")), 7844);
        assert_eq!(address_discovery_port_from(Some("nope"), Some("0")), 7842);
    }

    #[test]
    fn env_overrides_and_filters() {
        assert!(own_relays_from(Some("none")).is_empty());
        assert_eq!(
            own_relays_from(Some("https://a.example/, http://evil.example ,http://localhost:3340")),
            vec!["https://a.example".to_string(), "http://localhost:3340".to_string()]
        );
    }

    #[test]
    fn only_commy_relays_until_they_fail() {
        let n0 = iroh::defaults::prod::default_relay_map();
        let map = relay_map(&[DEFAULT_COMMY_RELAY.to_string()]).unwrap();
        assert_eq!(map.urls::<Vec<RelayUrl>>(), vec![DEFAULT_COMMY_RELAY.parse::<RelayUrl>().unwrap()]);
        let fallback = fallback_relays(&map);
        assert_eq!(fallback.len(), n0.len());
        assert!(fallback.iter().all(|node| n0.contains(&node.url)));
        assert_eq!(relay_map(&[]).unwrap().len(), n0.len());
    }

    #[test]
    fn a_community_relay_is_a_bare_https_address() {
        assert_eq!(room_relay_url("https://sync.example.org").unwrap().to_string(), "https://sync.example.org/");
        assert!(room_relay_url(" https://sync.example.org/ ").is_ok());
        for bad in ["http://sync.example.org", "https://sync.example.org/relay", "https://u:p@sync.example.org", "https://sync.example.org/?x=1", "sync.example.org", ""] {
            assert!(room_relay_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_room_relay_is_hinted_first() {
        let own: RelayUrl = DEFAULT_COMMY_RELAY.parse().unwrap();
        let relays = Relays::new(vec![own.clone()]);
        assert_eq!(relays.hints(), vec![own.clone()]);
        let room = room_relay_url("https://sync.example.org").unwrap();
        relays.set_rooms(vec![room.clone()]);
        assert_eq!(relays.hints(), vec![room.clone(), own.clone()]);
        relays.set_rooms(vec![own.clone()]);
        assert_eq!(relays.hints(), vec![own], "a relay is hinted once");
        assert!(Relays::new(Vec::new()).is_empty());
    }

    #[test]
    fn calls_also_look_for_people_on_the_public_relays() {
        let own: RelayUrl = DEFAULT_COMMY_RELAY.parse().unwrap();
        let relays = Relays::new(vec![own.clone()]);
        let public = public_relay_urls();
        assert_eq!(relays.dial_hints()[0], own, "our relay comes first");
        assert!(public.iter().all(|url| relays.dial_hints().contains(url)), "someone from another home waits on a public relay");
        relays.set_rooms(public.clone());
        assert_eq!(relays.dial_hints().len(), public.len() + 1, "each relay is hinted once");
    }

    #[test]
    fn one_relay_has_one_address_whatever_the_spelling() {
        let public = public_relay_urls();
        let dotted = public[0].clone();
        assert!(dotted.host_str().unwrap().ends_with('.'), "iroh names its public relays with a trailing dot");
        let bare: RelayUrl = format!("https://{}/", dotted.host_str().unwrap().trim_end_matches('.').to_ascii_uppercase()).parse().unwrap();
        assert_ne!(bare, dotted);
        assert_eq!(canonical_relay(&bare), dotted, "a peer's undotted public relay meets ours");
        assert_eq!(canonical_relay(&dotted), dotted);
        let own: RelayUrl = DEFAULT_COMMY_RELAY.parse().unwrap();
        let own_dotted: RelayUrl = format!("https://{}.:{}/", own.host_str().unwrap(), own.port().unwrap()).parse().unwrap();
        assert_eq!(canonical_relay(&own_dotted), own);
        assert_eq!(canonical_relay(&own), own);
        assert_eq!(relay_map(&[format!("https://{}.:{}", own.host_str().unwrap(), own.port().unwrap())]).unwrap().urls::<Vec<RelayUrl>>(), vec![own.clone()]);
        let other_port: RelayUrl = format!("https://{}:443/", dotted.host_str().unwrap()).parse().unwrap();
        assert_eq!(canonical_relay(&other_port), dotted, "443 is the https port");
        let elsewhere: RelayUrl = format!("https://{}:8443/", dotted.host_str().unwrap()).parse().unwrap();
        assert_ne!(canonical_relay(&elsewhere), dotted);
        let id = iroh::SecretKey::from_bytes(&[4; 32]).public();
        let addr = canonical_addr(iroh::EndpointAddr::from_parts(id, [iroh::TransportAddr::Relay(bare)]));
        assert_eq!(addr.relay_urls().next(), Some(&dotted));
    }

    #[test]
    fn the_relays_in_use_are_known_per_community() {
        let own: RelayUrl = DEFAULT_COMMY_RELAY.parse().unwrap();
        let relays = Relays::new(vec![own]);
        let room = room_relay_url("https://sync.example.org").unwrap();
        assert!(relays.uses_rooms(&[]));
        relays.set_rooms(vec![room.clone()]);
        assert!(relays.uses_rooms(std::slice::from_ref(&room)));
        assert!(!relays.uses_rooms(&[]), "our own relay is not the one in use");
        assert!(!relays.uses_rooms(&public_relay_urls()));
    }

    async fn endpoint_on(relay: &Arc<RelayConfig>) -> iroh::Endpoint {
        let map = RelayMap::empty();
        map.insert(relay.url.clone(), relay.clone());
        iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Custom(map))
            .ca_tls_config(iroh::tls::CaTlsConfig::insecure_skip_verify())
            .clear_ip_transports()
            .bind()
            .await
            .unwrap()
    }

    fn only(map: &RelayMap, url: &RelayUrl) -> Arc<RelayConfig> {
        map.get(url).unwrap()
    }

    #[tokio::test]
    async fn a_room_moves_the_home_relay_there_and_back() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server().await.unwrap();
        let (room_map, room, _room) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), ROOM_RELAY_WAIT).await);
        let relays = Relays::new(vec![ours.clone()]);

        assert!(relays.use_room(&endpoint, Some(only(&room_map, &room))).await.unwrap());
        assert_eq!(endpoint.addr().relay_urls().next(), Some(&room));
        assert_eq!(relays.hints(), vec![room.clone(), ours.clone()]);
        assert!(!relays.use_room(&endpoint, Some(only(&room_map, &room))).await.unwrap(), "already there");

        assert!(relays.use_room(&endpoint, None).await.unwrap());
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), ROOM_RELAY_WAIT).await);
        assert_eq!(relays.hints(), vec![ours.clone()]);

        let unreachable = room_relay_config(room_relay_url("https://127.0.0.1:9").unwrap());
        let refused = relays.use_room(&endpoint, Some(unreachable)).await.unwrap_err();
        assert!(refused.to_string().contains("did not answer"));
        assert_eq!(relays.room(), None);
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), ROOM_RELAY_WAIT).await, "our relay comes back after a failed switch");
        let unreachable = room_relay_config(room_relay_url("https://127.0.0.1:9").unwrap());
        let started = std::time::Instant::now();
        assert!(relays.use_room(&endpoint, Some(unreachable)).await.unwrap_err().to_string().contains("a moment ago"));
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "a relay that just failed is not waited on again");
        assert_eq!(endpoint.addr().relay_urls().next(), Some(&ours));
        endpoint.close().await;
    }

    #[tokio::test]
    async fn a_set_of_public_relays_stands_in_and_a_failed_room_keeps_it() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server().await.unwrap();
        let (one_map, one, _one) = iroh::test_utils::run_relay_server().await.unwrap();
        let (two_map, two, _two) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), ROOM_RELAY_WAIT).await);
        let relays = Relays::new(vec![ours.clone()]);
        let public = vec![only(&one_map, &one), only(&two_map, &two)];

        assert!(relays.use_rooms(&endpoint, public.clone()).await.unwrap());
        assert!(home_becomes(&endpoint, &[one.clone(), two.clone()], ROOM_RELAY_WAIT).await);
        assert_eq!(relays.hints(), vec![one.clone(), two.clone(), ours.clone()]);
        assert!(!relays.use_rooms(&endpoint, public.clone()).await.unwrap(), "already there");

        let unreachable = room_relay_config(room_relay_url("https://127.0.0.1:9").unwrap());
        assert!(relays.use_room(&endpoint, Some(unreachable)).await.is_err());
        assert_eq!(relays.hints(), vec![one.clone(), two.clone(), ours.clone()], "a room that does not answer leaves the public relays in place");
        assert!(home_becomes(&endpoint, &[one.clone(), two.clone()], ROOM_RELAY_WAIT).await);

        assert!(relays.use_room(&endpoint, None).await.unwrap());
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), ROOM_RELAY_WAIT).await);
        assert_eq!(relays.hints(), vec![ours]);
        endpoint.close().await;
    }

    #[tokio::test]
    async fn a_room_relay_that_stops_answering_gives_our_relay_back() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server().await.unwrap();
        let (room_map, room, room_server) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), ROOM_RELAY_WAIT).await);
        let relays = Relays::new(vec![ours.clone()]);
        assert!(relays.use_room(&endpoint, Some(only(&room_map, &room))).await.unwrap());
        assert!(!relays.failed_recently(&room));
        drop(room_server);

        let started = std::time::Instant::now();
        let stopped = loop {
            match relays.use_room(&endpoint, Some(only(&room_map, &room))).await {
                Ok(false) => {}
                Ok(true) => panic!("the room was already in use"),
                Err(e) => break e,
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(60), "a dead room relay is noticed");
            n0_future::time::sleep(std::time::Duration::from_secs(1)).await;
        };
        assert!(stopped.to_string().contains("stopped answering"));
        assert_eq!(relays.room(), None);
        assert!(relays.failed_recently(&room));
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), ROOM_RELAY_WAIT).await, "our relay comes back");
        assert!(relays.use_room(&endpoint, Some(only(&room_map, &room))).await.unwrap_err().to_string().contains("a moment ago"));
        endpoint.close().await;
    }

    async fn connected_to(endpoint: &iroh::Endpoint, url: &RelayUrl, wait: std::time::Duration) -> bool {
        let mut status = endpoint.home_relay_status();
        let reached = async {
            loop {
                let now = iroh::Watcher::get(&mut status);
                if now.iter().any(|s| s.is_connected() && s.url() == url) {
                    return;
                }
                n0_future::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        };
        n0_future::time::timeout(wait, reached).await.is_ok()
    }

    async fn until_it_stops_answering(relays: &Relays, endpoint: &iroh::Endpoint, room: Arc<RelayConfig>) {
        let started = std::time::Instant::now();
        loop {
            match relays.use_room(endpoint, Some(room.clone())).await {
                Ok(false) => {}
                Ok(true) => panic!("the room was already in use"),
                Err(e) => {
                    assert!(e.to_string().contains("stopped answering"), "{e}");
                    return;
                }
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(60), "a dead room relay is noticed");
            n0_future::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }

    #[tokio::test]
    async fn after_a_room_relay_dies_our_relay_connects_again() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server().await.unwrap();
        let (room_map, room, room_server) = iroh::test_utils::run_relay_server().await.unwrap();
        let (public_map, public, _public) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        assert!(connected_to(&endpoint, &ours, ROOM_RELAY_WAIT).await);
        let relays = Relays::new(vec![ours.clone()]);
        assert!(relays.use_room(&endpoint, Some(only(&room_map, &room))).await.unwrap());
        assert!(connected_to(&endpoint, &room, ROOM_RELAY_WAIT).await);
        room_server.shutdown().await.ok();

        until_it_stops_answering(&relays, &endpoint, only(&room_map, &room)).await;
        assert!(relays.use_rooms(&endpoint, vec![only(&public_map, &public)]).await.unwrap(), "the public relays stand in");
        assert!(connected_to(&endpoint, &public, ROOM_RELAY_WAIT).await);

        assert!(relays.use_room(&endpoint, None).await.unwrap());
        assert!(connected_to(&endpoint, &ours, std::time::Duration::from_secs(20)).await, "our relay is connected again, not only named");
        endpoint.close().await;
    }

    #[tokio::test]
    async fn after_a_room_relay_dies_without_a_stand_in_our_relay_connects_again() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server().await.unwrap();
        let (room_map, room, room_server) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        assert!(connected_to(&endpoint, &ours, ROOM_RELAY_WAIT).await);
        let relays = Relays::new(vec![ours.clone()]);
        assert!(relays.use_room(&endpoint, Some(only(&room_map, &room))).await.unwrap());
        assert!(connected_to(&endpoint, &room, ROOM_RELAY_WAIT).await);
        room_server.shutdown().await.ok();

        until_it_stops_answering(&relays, &endpoint, only(&room_map, &room)).await;
        assert!(!relays.use_room(&endpoint, None).await.unwrap());
        assert!(connected_to(&endpoint, &ours, std::time::Duration::from_secs(20)).await, "our relay is connected again, not only named");
        endpoint.close().await;
    }

    #[derive(Debug)]
    struct TurnAway;

    impl iroh_relay::server::AccessControl for TurnAway {
        async fn on_connect(&self, _request: &iroh_relay::server::ClientRequest) -> iroh_relay::server::Access {
            iroh_relay::server::Access::Deny { reason: Some("not signed in here".into()) }
        }
    }

    #[derive(Debug)]
    struct TicketsOnly;

    impl iroh_relay::server::AccessControl for TicketsOnly {
        async fn on_connect(&self, request: &iroh_relay::server::ClientRequest) -> iroh_relay::server::Access {
            if request.auth_token().as_deref() == Some("ticket") {
                iroh_relay::server::Access::Allow
            } else {
                iroh_relay::server::Access::Deny { reason: Some("not signed in here".into()) }
            }
        }
    }

    #[tokio::test]
    async fn an_app_from_another_home_gets_onto_the_relay_with_its_ticket() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server_with_access(true, Arc::new(TicketsOnly)).await.unwrap();
        let without = endpoint_on(&only(&ours_map, &ours)).await;
        let ticketed = with_ticket(ours_map.clone(), Some("ticket".into()));
        let with = endpoint_on(&only(&ticketed, &ours)).await;
        assert!(connected_to(&with, &ours, ROOM_RELAY_WAIT).await, "the ticket gets it in");
        assert!(!connected_to(&without, &ours, std::time::Duration::from_secs(3)).await, "without one it is turned away");
        assert_eq!(only(&ticketed, &ours).auth_token.as_deref(), Some("ticket"));
        with.close().await;
        without.close().await;
    }

    #[test]
    fn tickets_go_to_commy_relays_and_never_to_the_public_ones() {
        let own: RelayUrl = DEFAULT_COMMY_RELAY.parse().unwrap();
        let relays = Relays::new(vec![own.clone()]);
        let public = public_relays().into_iter().next().unwrap();
        let room = room_relay_config(room_relay_url("https://sync.example.org").unwrap());
        assert_eq!(relays.ticketed(room.clone()).auth_token, None, "no ticket yet");
        relays.present_ticket("ticket".into());
        assert_eq!(relays.ticketed(room).auth_token.as_deref(), Some("ticket"), "a community's own relay can check it");
        assert_eq!(relays.ticketed(public).auth_token, None, "the public relays never learn a home");
    }

    #[tokio::test]
    async fn a_relay_that_turns_us_away_gives_way_to_the_public_ones_at_once() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server_with_access(true, Arc::new(TurnAway)).await.unwrap();
        let (public_map, public, _public) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        let started = std::time::Instant::now();
        let falling_back = tokio::spawn(fall_back_after(endpoint.clone(), vec![only(&public_map, &public)], std::time::Duration::from_secs(600)));
        assert!(home_becomes(&endpoint, std::slice::from_ref(&public), std::time::Duration::from_secs(30)).await);
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "a refusal does not wait out the fallback delay");
        falling_back.await.unwrap();
        let mut status = endpoint.home_relay_status();
        let connected = n0_future::time::timeout(std::time::Duration::from_secs(10), async {
            while standing_of(&iroh::Watcher::get(&mut status)) != RelayStanding::Connected {
                n0_future::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        });
        assert!(connected.await.is_ok(), "the public relay connects");
        endpoint.close().await;
    }

    #[tokio::test]
    async fn a_ticket_that_arrives_after_a_refusal_brings_the_app_back_to_its_relay() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server_with_access(true, Arc::new(TicketsOnly)).await.unwrap();
        let (public_map, public, _public) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        fall_back_after(endpoint.clone(), vec![only(&public_map, &public)], std::time::Duration::from_secs(600)).await;
        assert!(connected_to(&endpoint, &public, std::time::Duration::from_secs(30)).await, "turned away, it uses the stand-in");

        let relays = Relays::of(vec![only(&ours_map, &ours)]);
        let pace = HomePace { wait: std::time::Duration::from_secs(10), between: std::time::Duration::from_secs(65), tries: 3 };
        assert!(relays.come_home_with(&endpoint, "ticket".into(), vec![only(&public_map, &public)], pace).await);
        assert!(home_becomes(&endpoint, std::slice::from_ref(&ours), std::time::Duration::from_secs(10)).await, "members can find it on its own relay again");
        assert!(!relays.come_home_with(&endpoint, "ticket".into(), vec![only(&public_map, &public)], pace).await, "already home, nothing changes");
        endpoint.close().await;
    }

    #[tokio::test]
    async fn a_ticket_the_relay_refuses_leaves_the_stand_ins_in_place() {
        let (ours_map, ours, _ours) = iroh::test_utils::run_relay_server_with_access(true, Arc::new(TurnAway)).await.unwrap();
        let (public_map, public, _public) = iroh::test_utils::run_relay_server().await.unwrap();
        let endpoint = endpoint_on(&only(&ours_map, &ours)).await;
        fall_back_after(endpoint.clone(), vec![only(&public_map, &public)], std::time::Duration::from_secs(600)).await;
        assert!(connected_to(&endpoint, &public, std::time::Duration::from_secs(30)).await);

        let relays = Relays::of(vec![only(&ours_map, &ours)]);
        let pace = HomePace { wait: std::time::Duration::from_secs(3), between: std::time::Duration::from_secs(1), tries: 2 };
        assert!(!relays.come_home_with(&endpoint, "ticket".into(), vec![only(&public_map, &public)], pace).await);
        assert!(connected_to(&endpoint, &public, std::time::Duration::from_secs(30)).await, "the stand-in is back");
        endpoint.close().await;
    }

    #[tokio::test]
    async fn a_relay_that_never_connects_gives_way_after_the_delay() {
        let (public_map, public, _public) = iroh::test_utils::run_relay_server().await.unwrap();
        let unreachable = room_relay_config(room_relay_url("https://127.0.0.1:9").unwrap());
        let endpoint = endpoint_on(&unreachable).await;
        let started = std::time::Instant::now();
        fall_back_after(endpoint.clone(), vec![only(&public_map, &public)], std::time::Duration::from_secs(3)).await;
        assert!(started.elapsed() >= std::time::Duration::from_secs(3));
        assert!(home_becomes(&endpoint, &[public], std::time::Duration::from_secs(30)).await);
        endpoint.close().await;
    }

    #[test]
    fn no_relay_status_yet_is_waiting() {
        assert_eq!(standing_of(&[]), RelayStanding::Waiting);
    }

    #[test]
    fn duplicates_and_bad_urls() {
        let n0_url = iroh::defaults::prod::default_relay_map().urls::<Vec<RelayUrl>>()[0].to_string();
        let map = relay_map(&[n0_url.clone(), n0_url]).unwrap();
        assert_eq!(map.len(), 1);
        assert_eq!(fallback_relays(&map).len(), iroh::defaults::prod::default_relay_map().len() - 1);
        assert!(relay_map(&["not a url".to_string()]).is_err());
    }
}
