use super::{decode_entities, LinkPreview};
use serde::Deserialize;

pub const REDDIT_OEMBED: &str = "https://www.reddit.com/oembed";
pub const REDDIT_PICTURE: &str = "https://www.redditstatic.com/shreddit/assets/favicon/192x192.png";
const REDDIT_SITE: &str = "Reddit";
const MAX_POST_ID_CHARS: usize = 12;

pub fn is_reddit_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "reddit.com" || host.ends_with(".reddit.com") || host == "redd.it"
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedditPost {
    pub link: String,
    pub comment: bool,
}

pub fn reddit_post(host: &str, path: &str) -> Option<RedditPost> {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if host.eq_ignore_ascii_case("redd.it") {
        return match segments.as_slice() {
            [id] => post_link(id, &[]),
            _ => None,
        };
    }
    if !is_reddit_host(host) {
        return None;
    }
    let at = segments.iter().position(|s| *s == "comments" || *s == "gallery")?;
    let id = segments.get(at + 1)?;
    let after = segments.get(at + 2..).unwrap_or_default();
    match after {
        [_, comment] => post_link(id, &["comment", comment]),
        _ => post_link(id, &[]),
    }
}

fn post_link(id: &str, comment: &[&str]) -> Option<RedditPost> {
    let mut parts = std::iter::once(&id).chain(comment.get(1));
    if !parts.all(|p| is_reddit_id(p)) {
        return None;
    }
    let tail = if comment.is_empty() { String::new() } else { format!("{}/", comment.join("/")) };
    Some(RedditPost { link: format!("https://www.reddit.com/r/all/comments/{id}/{tail}"), comment: !comment.is_empty() })
}

fn is_reddit_id(id: &str) -> bool {
    (1..=MAX_POST_ID_CHARS).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

#[derive(Deserialize)]
struct RedditOembed {
    #[serde(default)]
    title: String,
    #[serde(default)]
    author_name: String,
    #[serde(default)]
    html: String,
}

pub fn reddit_preview(url: &str, post: &RedditPost, oembed_json: &str) -> Option<LinkPreview> {
    let answer: RedditOembed = serde_json::from_str(oembed_json).ok()?;
    let subreddit = subreddit_in(&answer.html);
    let author = Some(answer.author_name.trim()).filter(|a| !a.is_empty() && *a != "[deleted]");
    let byline = match (author, subreddit) {
        (Some(author), Some(sub)) => format!("u/{author} in r/{sub}"),
        (Some(author), None) => format!("u/{author}"),
        (None, Some(sub)) => format!("r/{sub}"),
        (None, None) => String::new(),
    };
    let description = match (post.comment, byline.is_empty()) {
        (true, true) => "Comment".to_string(),
        (true, false) => format!("Comment by {byline}"),
        (false, _) => byline,
    };
    LinkPreview {
        url: url.to_string(),
        site: REDDIT_SITE.to_string(),
        title: decode_entities(&answer.title),
        description,
        image: None,
    }
    .tidy()
    .filter(|p| !p.title.is_empty())
}

fn subreddit_in(html: &str) -> Option<String> {
    html.match_indices("reddit.com/r/")
        .filter_map(|(at, marker)| {
            let rest = &html[at + marker.len()..];
            let name = rest.split('/').next()?;
            let ends_link = rest[name.len()..].starts_with("/\"");
            let valid = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            (ends_link && valid).then(|| name.to_string())
        })
        .last()
}

#[cfg(test)]
mod tests {
    use super::*;

    const POST_OEMBED: &str = r#"{"author_name":"PresidentObama","html":"<blockquote class=\"reddit-embed-bq\" style=\"height:316px\" >\n<a href=\"https://www.reddit.com/r/IAmA/comments/z1c9z/i_am_barack_obama_president_of_the_united_states/\">I am Barack Obama, President of the United States -- AMA</a><br> by\n<a href=\"https://www.reddit.com/user/PresidentObama/\">u/PresidentObama</a> in\n<a href=\"https://www.reddit.com/r/IAmA/\">IAmA</a>\n</blockquote>\n<script async src=\"https://embed.reddit.com/widgets.js\" charset=\"UTF-8\"></script>","provider_name":"reddit","provider_url":"https://www.reddit.com","title":"I am Barack Obama, President of the United States -- AMA","type":"rich","height":316}"#;

    const COMMENT_OEMBED: &str = r#"{"author_name":"PresidentObama","html":"<blockquote class=\"reddit-embed-bq\" >\n<a href=\"https://www.reddit.com/r/IAmA/comments/z1c9z/comment/c60o0iw/\">Comment</a><br> by\n<a href=\"https://www.reddit.com/user/PresidentObama/\">u/PresidentObama</a> from discussion\n<a href=\"https://www.reddit.com/r/IAmA/comments/z1c9z/i_am_barack_obama_president_of_the_united_states/\"></a><br> in\n<a href=\"https://www.reddit.com/r/IAmA/\">IAmA</a>\n</blockquote>","provider_name":"reddit","provider_url":"https://www.reddit.com","title":"I am Barack Obama, President of the United States -- AMA","type":"rich"}"#;

    fn link(host: &str, path: &str) -> Option<String> {
        reddit_post(host, path).map(|p| p.link)
    }

    #[test]
    fn reddit_hosts_include_every_subdomain_and_the_short_host() {
        for host in ["reddit.com", "www.reddit.com", "old.reddit.com", "new.reddit.com", "m.reddit.com", "sh.reddit.com", "WWW.Reddit.com", "redd.it"] {
            assert!(is_reddit_host(host), "{host}");
        }
        for host in ["notreddit.com", "reddit.com.example.org", "i.redd.it.example.org", "example.org"] {
            assert!(!is_reddit_host(host), "{host}");
        }
    }

    #[test]
    fn post_links_become_one_oembed_friendly_link() {
        let want = Some("https://www.reddit.com/r/all/comments/z1c9z/".to_string());
        assert_eq!(link("www.reddit.com", "/r/IAmA/comments/z1c9z/i_am_barack_obama/"), want);
        assert_eq!(link("old.reddit.com", "/r/IAmA/comments/z1c9z/"), want);
        assert_eq!(link("www.reddit.com", "/comments/z1c9z"), want);
        assert_eq!(link("www.reddit.com", "/user/someone/comments/z1c9z/a_post/"), want);
        assert_eq!(link("www.reddit.com", "/gallery/z1c9z"), want);
        assert_eq!(link("redd.it", "/z1c9z"), want);
    }

    #[test]
    fn comment_links_keep_the_comment() {
        let want = RedditPost { link: "https://www.reddit.com/r/all/comments/z1c9z/comment/c60o0iw/".into(), comment: true };
        assert_eq!(reddit_post("www.reddit.com", "/r/IAmA/comments/z1c9z/comment/c60o0iw/"), Some(want.clone()));
        assert_eq!(reddit_post("www.reddit.com", "/r/IAmA/comments/z1c9z/i_am_barack_obama/c60o0iw/"), Some(want));
    }

    #[test]
    fn links_that_are_not_posts_are_left_alone() {
        assert_eq!(link("www.reddit.com", "/r/rust/"), None);
        assert_eq!(link("www.reddit.com", "/r/rust/s/AbCdEf123"), None);
        assert_eq!(link("www.reddit.com", "/r/rust/comments/"), None);
        assert_eq!(link("www.reddit.com", "/r/rust/comments/NOT-AN-ID/"), None);
        assert_eq!(link("redd.it", "/"), None);
        assert_eq!(link("example.org", "/r/rust/comments/z1c9z/"), None);
    }

    #[test]
    fn a_post_card_has_its_title_author_and_subreddit() {
        let url = "https://www.reddit.com/r/IAmA/comments/z1c9z/i_am_barack_obama/";
        let post = reddit_post("www.reddit.com", "/r/IAmA/comments/z1c9z/i_am_barack_obama/").unwrap();
        let card = reddit_preview(url, &post, POST_OEMBED).unwrap();
        assert_eq!(card.url, url);
        assert_eq!(card.site, "Reddit");
        assert_eq!(card.title, "I am Barack Obama, President of the United States -- AMA");
        assert_eq!(card.description, "u/PresidentObama in r/IAmA");
        assert_eq!(card.image, None);
    }

    #[test]
    fn a_comment_card_says_it_is_a_comment() {
        let url = "https://www.reddit.com/r/IAmA/comments/z1c9z/comment/c60o0iw/";
        let post = reddit_post("www.reddit.com", "/r/IAmA/comments/z1c9z/comment/c60o0iw/").unwrap();
        let card = reddit_preview(url, &post, COMMENT_OEMBED).unwrap();
        assert_eq!(card.title, "I am Barack Obama, President of the United States -- AMA");
        assert_eq!(card.description, "Comment by u/PresidentObama in r/IAmA");
    }

    #[test]
    fn deleted_authors_entities_and_bad_answers() {
        let post = reddit_post("redd.it", "/z1c9z").unwrap();
        let deleted = r#"{"author_name":"[deleted]","title":"Cats &amp; dogs","html":"<a href=\"https://www.reddit.com/r/aww/\">aww</a>"}"#;
        let card = reddit_preview("https://redd.it/z1c9z", &post, deleted).unwrap();
        assert_eq!((card.title.as_str(), card.description.as_str()), ("Cats & dogs", "r/aww"));
        assert!(reddit_preview("https://redd.it/z1c9z", &post, "invalid URL value").is_none());
        assert!(reddit_preview("https://redd.it/z1c9z", &post, r#"{"title":""}"#).is_none());
    }
}
