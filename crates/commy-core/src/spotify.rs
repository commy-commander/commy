pub const ADDON: &str = "spotify";
pub const PROVIDER: &str = "spotify";
pub const KINDS: [&str; 5] = ["track", "album", "playlist", "episode", "show"];
pub const ID_CHARS: usize = 22;
pub const MAX_JAM_LINK_CHARS: usize = 200;
const OPEN_HOST: &str = "open.spotify.com";
const SHORT_HOST: &str = "spotify.link";
const JAM_PATH: &str = "socialsession";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub kind: String,
    pub id: String,
}

pub fn valid_item(kind: &str, id: &str) -> bool {
    KINDS.contains(&kind) && valid_id(id)
}

fn valid_id(id: &str) -> bool {
    id.len() == ID_CHARS && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn host_and_path(url: &str) -> Option<(&str, Vec<&str>)> {
    if url.chars().any(char::is_whitespace) {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let parts = path.split('/').filter(|part| !part.is_empty()).collect();
    Some((host, parts))
}

fn without_locale<'a>(parts: &'a [&'a str]) -> &'a [&'a str] {
    match parts.first() {
        Some(first) if first.starts_with("intl-") => &parts[1..],
        _ => parts,
    }
}

pub fn share_of(url: &str) -> Option<Share> {
    let (host, parts) = host_and_path(url)?;
    if !host.eq_ignore_ascii_case(OPEN_HOST) {
        return None;
    }
    match without_locale(&parts) {
        [kind, id] if valid_item(kind, id) => Some(Share { kind: kind.to_string(), id: id.to_string() }),
        _ => None,
    }
}

pub fn share_link(kind: &str, id: &str) -> Option<String> {
    valid_item(kind, id).then(|| format!("https://{OPEN_HOST}/{kind}/{id}"))
}

pub fn is_jam_link(url: &str) -> bool {
    if url.len() > MAX_JAM_LINK_CHARS {
        return false;
    }
    let Some((host, parts)) = host_and_path(url) else { return false };
    let plain = |code: &str| !code.is_empty() && code.len() <= 64 && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if host.eq_ignore_ascii_case(SHORT_HOST) {
        return matches!(parts.as_slice(), [code] if plain(code));
    }
    host.eq_ignore_ascii_case(OPEN_HOST) && matches!(without_locale(&parts), [JAM_PATH, code] if plain(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALBUM: &str = "4hT2abcdefghijklmnopqR";

    #[test]
    fn song_album_and_playlist_links_are_read() {
        let share = share_of(&format!("https://open.spotify.com/album/{ALBUM}?si=xyz")).unwrap();
        assert_eq!(share, Share { kind: "album".into(), id: ALBUM.into() });
        assert_eq!(share_of(&format!("https://open.spotify.com/intl-de/track/{ALBUM}")).unwrap().kind, "track");
        assert_eq!(share_of(&format!("https://open.spotify.com/playlist/{ALBUM}#top")).unwrap().kind, "playlist");
        assert_eq!(share_link("album", ALBUM).unwrap(), format!("https://open.spotify.com/album/{ALBUM}"));
    }

    #[test]
    fn other_links_are_not_spotify_shares() {
        for url in [
            format!("http://open.spotify.com/album/{ALBUM}"),
            format!("https://open.spotify.com.evil.example/album/{ALBUM}"),
            format!("https://open.spotify.com/artist/{ALBUM}"),
            "https://open.spotify.com/album/short".to_string(),
            format!("https://open.spotify.com/album/{ALBUM}/extra"),
            format!("https://open.spotify.com/album/{ALBUM} x"),
            "https://youtube.com/watch?v=abc".to_string(),
        ] {
            assert_eq!(share_of(&url), None, "{url}");
        }
        assert_eq!(share_link("artist", ALBUM), None);
    }

    #[test]
    fn jam_links_are_short_links_or_social_sessions() {
        assert!(is_jam_link("https://spotify.link/jT8kQ4aB"));
        assert!(is_jam_link("https://open.spotify.com/socialsession/3f0a-91bc_Z"));
        assert!(is_jam_link("https://open.spotify.com/intl-fr/socialsession/abc?si=1"));
        assert!(!is_jam_link("https://spotify.link/"));
        assert!(!is_jam_link("https://spotify.link/a/b"));
        assert!(!is_jam_link("http://spotify.link/abc"));
        assert!(!is_jam_link("https://spotify.link.evil.example/abc"));
        assert!(!is_jam_link(&format!("https://open.spotify.com/album/{ALBUM}")));
        assert!(!is_jam_link(&format!("https://spotify.link/{}", "a".repeat(250))));
    }
}
