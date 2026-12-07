use super::{decode_entities, is_web_link};
use serde::Deserialize;

const KNOWN_ENDPOINTS: &[(&[&str], &str)] = &[
    (&["youtube.com", "youtu.be"], "https://www.youtube.com/oembed"),
    (&["vimeo.com"], "https://vimeo.com/api/oembed.json"),
    (&["open.spotify.com"], "https://open.spotify.com/oembed"),
    (&["soundcloud.com"], "https://soundcloud.com/oembed"),
    (&["x.com", "twitter.com"], "https://publish.twitter.com/oembed"),
    (&["flickr.com", "flic.kr"], "https://www.flickr.com/services/oembed/"),
    (&["bsky.app"], "https://embed.bsky.app/oembed"),
    (&["dailymotion.com", "dai.ly"], "https://www.dailymotion.com/services/oembed"),
];

pub fn known_endpoint(host: &str) -> Option<&'static str> {
    let host = host.to_ascii_lowercase();
    KNOWN_ENDPOINTS
        .iter()
        .find(|(hosts, _)| hosts.iter().any(|known| host == *known || host.ends_with(&format!(".{known}"))))
        .map(|(_, endpoint)| *endpoint)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OembedAnswer {
    pub title: String,
    pub author: String,
    pub provider: String,
    pub thumbnail: String,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    author_name: Option<String>,
    #[serde(default)]
    provider_name: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
}

pub fn read_oembed(json: &str) -> Option<OembedAnswer> {
    let answer: Answer = serde_json::from_str(json).ok()?;
    let clean = |text: Option<String>| decode_entities(text.unwrap_or_default().trim());
    let thumbnail = answer.thumbnail_url.filter(|t| is_web_link(t)).unwrap_or_default();
    let found = OembedAnswer { title: clean(answer.title), author: clean(answer.author_name), provider: clean(answer.provider_name), thumbnail };
    (!found.title.is_empty() || !found.thumbnail.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_media_sites_have_a_known_endpoint() {
        assert_eq!(known_endpoint("www.youtube.com"), Some("https://www.youtube.com/oembed"));
        assert_eq!(known_endpoint("m.youtube.com"), Some("https://www.youtube.com/oembed"));
        assert_eq!(known_endpoint("youtu.be"), Some("https://www.youtube.com/oembed"));
        assert_eq!(known_endpoint("X.com"), Some("https://publish.twitter.com/oembed"));
        assert_eq!(known_endpoint("open.spotify.com"), Some("https://open.spotify.com/oembed"));
        for host in ["notyoutube.com", "youtube.com.example.org", "spotify.com", "example.org"] {
            assert_eq!(known_endpoint(host), None, "{host}");
        }
    }

    #[test]
    fn an_answer_gives_title_author_provider_and_thumbnail() {
        let json = r#"{"title":"Never Gonna Give You Up &amp; more","author_name":"Rick Astley","type":"video","provider_name":"YouTube","thumbnail_url":"https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg","html":"<iframe></iframe>"}"#;
        let answer = read_oembed(json).unwrap();
        assert_eq!(answer.title, "Never Gonna Give You Up & more");
        assert_eq!(answer.author, "Rick Astley");
        assert_eq!(answer.provider, "YouTube");
        assert_eq!(answer.thumbnail, "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg");
    }

    #[test]
    fn empty_broken_and_iframe_only_answers_give_nothing() {
        for json in ["", "not json", "{}", r#"{"html":"<iframe></iframe>","provider_name":"TikTok"}"#, r#"{"title":"  ","thumbnail_url":"javascript:alert(1)"}"#] {
            assert_eq!(read_oembed(json), None, "{json}");
        }
    }
}
