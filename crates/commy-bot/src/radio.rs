use anyhow::{anyhow, bail, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use tokio::sync::mpsc::Sender;

pub const MAX_URL_CHARS: usize = 500;
pub const MAX_HOPS: usize = 4;
pub const MAX_PLAYLIST_BYTES: usize = 64 * 1024;
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const FIRST_BYTE_TIMEOUT: Duration = Duration::from_secs(15);
pub const PIPE_DEPTH: usize = 64;

pub fn web_link(url: &str) -> Option<reqwest::Url> {
    let url = url.trim();
    if url.chars().count() > MAX_URL_CHARS {
        return None;
    }
    let parsed = reqwest::Url::parse(url).ok()?;
    let plain = matches!(parsed.scheme(), "http" | "https") && parsed.username().is_empty() && parsed.password().is_none();
    (plain && parsed.host_str().is_some()).then_some(parsed)
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => public_v4(v4),
            None => public_v6(v6),
        },
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (18..20).contains(&b))
        || a >= 240)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || first == 0x2001 && ip.segments()[1] == 0x0db8
        || first == 0x0064)
}

async fn public_addresses(url: &reqwest::Url) -> Result<(String, Vec<SocketAddr>)> {
    let host = url.host_str().ok_or_else(|| anyhow!("that link has no address"))?.to_string();
    let port = url.port_or_known_default().unwrap_or(80);
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<SocketAddr> = match bare.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => tokio::net::lookup_host((bare, port)).await.map_err(|_| anyhow!("could not find {host}"))?.collect(),
    };
    if addresses.is_empty() || !addresses.iter().all(|a| is_public(a.ip())) {
        bail!("only public internet addresses can be played");
    }
    Ok((bare.to_string(), addresses))
}

pub fn playlist_entry(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .map(|line| match line.split_once('=') {
            Some((key, value)) if key.to_ascii_lowercase().starts_with("file") => value.trim(),
            _ => line,
        })
        .find(|line| web_link(line).is_some())
        .map(str::to_string)
}

fn looks_like_playlist(content_type: &str, url: &reqwest::Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    content_type.contains("mpegurl") || content_type.contains("scpls") || path.ends_with(".m3u") || path.ends_with(".pls")
}

fn playable_type(content_type: &str) -> bool {
    content_type.is_empty()
        || content_type.starts_with("audio/")
        || content_type.starts_with("application/ogg")
        || content_type.starts_with("application/octet-stream")
        || content_type.starts_with("video/mp4")
}

pub fn extension_for(content_type: &str, url: &reqwest::Url) -> Option<String> {
    let from_type = match content_type {
        t if t.contains("mpeg") || t.contains("mp3") => Some("mp3"),
        t if t.contains("aac") => Some("aac"),
        t if t.contains("ogg") => Some("ogg"),
        t if t.contains("flac") => Some("flac"),
        t if t.contains("wav") => Some("wav"),
        t if t.contains("mp4") => Some("m4a"),
        _ => None,
    };
    from_type.map(str::to_string).or_else(|| crate::player::extension_of(url.path()).map(str::to_string))
}

pub async fn open(url: &str) -> Result<(reqwest::Response, Option<String>)> {
    let mut url = web_link(url).ok_or_else(|| anyhow!("that is not a web link"))?;
    for _ in 0..MAX_HOPS {
        let (host, addresses) = public_addresses(&url).await?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .resolve_to_addrs(&host, &addresses)
            .user_agent("Commy bot")
            .build()?;
        let response = tokio::time::timeout(FIRST_BYTE_TIMEOUT, client.get(url.clone()).send())
            .await
            .map_err(|_| anyhow!("the station did not answer"))?
            .map_err(|_| anyhow!("could not reach the station"))?;
        let status = response.status();
        if status.is_redirection() {
            let next = response.headers().get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok()).and_then(|l| url.join(l).ok());
            url = next.filter(|n| web_link(n.as_str()).is_some()).ok_or_else(|| anyhow!("the station sent us somewhere odd"))?;
            continue;
        }
        if !status.is_success() {
            bail!("the station answered {}", status.as_u16());
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|t| t.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if looks_like_playlist(&content_type, &url) {
            let body = read_limited(response, MAX_PLAYLIST_BYTES).await?;
            let entry = playlist_entry(&String::from_utf8_lossy(&body)).ok_or_else(|| anyhow!("that playlist has no station in it"))?;
            url = web_link(&entry).ok_or_else(|| anyhow!("that playlist has no station in it"))?;
            continue;
        }
        if !playable_type(&content_type) {
            bail!("that link is a web page, not a radio stream");
        }
        let extension = extension_for(&content_type, &url);
        return Ok((response, extension));
    }
    bail!("that link sends us around too many times")
}

async fn read_limited(mut response: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > max {
            bail!("that playlist is too large");
        }
    }
    Ok(body)
}

pub async fn pump(mut response: reqwest::Response, chunks: Sender<Vec<u8>>) {
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if chunks.send(chunk.to_vec()).await.is_err() {
                    return;
                }
            }
            Ok(None) => return,
            Err(e) => {
                tracing::info!("radio stream ended: {e}");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_web_links_count() {
        assert!(web_link("https://radio.example/stream.mp3").is_some());
        assert!(web_link("  http://radio.example:8000/live ").is_some());
        assert!(web_link("ftp://radio.example/a.mp3").is_none());
        assert!(web_link("https://user:pass@radio.example/").is_none());
        assert!(web_link("file:///etc/passwd").is_none());
        assert!(web_link(&format!("https://radio.example/{}", "a".repeat(MAX_URL_CHARS))).is_none());
    }

    #[test]
    fn private_and_local_addresses_are_refused() {
        for ip in ["127.0.0.1", "10.0.0.5", "192.168.1.1", "172.16.4.4", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:127.0.0.1", "::ffff:10.1.1.1"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn a_link_to_this_machine_never_gets_fetched() {
        let refused = open("http://127.0.0.1:9/stream").await.err().unwrap();
        assert_eq!(refused.to_string(), "only public internet addresses can be played");
        let refused = open("http://localhost:9/stream").await.err().unwrap();
        assert_eq!(refused.to_string(), "only public internet addresses can be played");
    }

    #[test]
    fn playlists_point_at_their_first_station() {
        assert_eq!(playlist_entry("#EXTM3U\n#EXTINF:-1,Jazz\nhttp://jazz.example/live\n").as_deref(), Some("http://jazz.example/live"));
        assert_eq!(playlist_entry("[playlist]\nNumberOfEntries=1\nFile1=https://pls.example/s\nTitle1=x\n").as_deref(), Some("https://pls.example/s"));
        assert_eq!(playlist_entry("#EXTM3U\n#nothing here\n"), None);
    }

    #[test]
    fn the_kind_of_stream_comes_from_its_type_or_name() {
        let url = reqwest::Url::parse("https://r.example/live").unwrap();
        assert_eq!(extension_for("audio/mpeg", &url).as_deref(), Some("mp3"));
        assert_eq!(extension_for("audio/aacp", &url).as_deref(), Some("aac"));
        let named = reqwest::Url::parse("https://r.example/live.ogg").unwrap();
        assert_eq!(extension_for("", &named).as_deref(), Some("ogg"));
        assert!(playable_type("audio/mpeg") && !playable_type("text/html; charset=utf-8"));
    }
}
