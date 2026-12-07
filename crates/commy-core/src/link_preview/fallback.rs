use super::{LinkPreview, PageMeta};

const BOT_CHECK_TITLES: &[&str] = &[
    "just a moment",
    "attention required",
    "robot or human",
    "are you a robot",
    "are you human",
    "access denied",
    "access to this page has been denied",
    "security check",
    "verify you are human",
    "verifying you are human",
    "pardon our interruption",
    "please verify",
    "one more step",
    "captcha",
    "error page",
    "request blocked",
    "too many requests",
    "403 forbidden",
];
const PAGE_EXTENSIONS: &[&str] = &[".html", ".htm", ".php", ".aspx", ".asp", ".jsp"];
const MIN_WORDS: usize = 2;
const MIN_LETTERS_IN_WORD: usize = 2;

pub fn is_bot_check(meta: &PageMeta, host: &str) -> bool {
    let title = meta.title.trim().to_ascii_lowercase();
    let says_it = BOT_CHECK_TITLES.iter().any(|check| title.strip_prefix(check).is_some_and(|after| !after.starts_with(|c: char| c.is_ascii_alphabetic())));
    let only_the_site_name = meta.description.trim().is_empty() && meta.image.trim().is_empty() && is_site_name(&title, host);
    says_it || only_the_site_name
}

fn is_site_name(title: &str, host: &str) -> bool {
    let host = bare_host(host).to_ascii_lowercase();
    let first_label = host.split('.').next().unwrap_or_default();
    title.is_empty() || title == host || title == first_label || (title.starts_with(first_label) && title.split_whitespace().count() == 1)
}

pub fn link_only_preview(url: &str) -> Option<LinkPreview> {
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or_default();
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let title = path.split('/').rev().find_map(words_in)?;
    LinkPreview { url: url.to_string(), site: bare_host(host).to_string(), title, description: String::new(), image: None }.tidy()
}

fn bare_host(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

fn words_in(segment: &str) -> Option<String> {
    let lower = segment.to_ascii_lowercase();
    let stem = PAGE_EXTENSIONS.iter().find_map(|ext| lower.strip_suffix(ext).map(|s| &segment[..s.len()])).unwrap_or(segment);
    if !stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'+') {
        return None;
    }
    let words: Vec<&str> = stem.split(['-', '_', '+']).filter(|w| is_word(w)).collect();
    if words.len() < MIN_WORDS {
        return None;
    }
    let joined = words.join(" ");
    let mut letters = joined.chars();
    let first = letters.next()?.to_ascii_uppercase();
    Some(std::iter::once(first).chain(letters).collect())
}

fn is_word(word: &str) -> bool {
    let letters = word.bytes().filter(u8::is_ascii_alphabetic).count();
    let digits = word.len() - letters;
    letters >= MIN_LETTERS_IN_WORD && digits <= letters / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(title: &str) -> PageMeta {
        PageMeta { title: title.into(), ..PageMeta::default() }
    }

    #[test]
    fn bot_checks_and_bare_site_names_are_not_cards() {
        for (title, host) in [
            ("Just a moment...", "www.newegg.com"),
            ("Robot or human?", "www.walmart.com"),
            ("Attention Required! | Cloudflare", "example.org"),
            ("Access Denied", "www.homedepot.com"),
            ("Error Page | eBay", "www.ebay.com"),
            ("Reddit", "www.reddit.com"),
            ("Amazon.co.uk", "www.amazon.co.uk"),
            ("etsy.com", "www.etsy.com"),
            ("", "www.imdb.com"),
        ] {
            assert!(is_bot_check(&meta(title), host), "{title}");
        }
    }

    #[test]
    fn real_pages_are_not_bot_checks() {
        for (title, host) in [
            ("Counter-Strike 2 on Steam", "store.steampowered.com"),
            ("Rust (programming language) - Wikipedia", "en.wikipedia.org"),
            ("Pinterest", "www.pinterest.com"),
            ("Error pages in React", "react.dev"),
        ] {
            let mut page = meta(title);
            page.image = "https://example.org/card.png".into();
            assert!(!is_bot_check(&page, host), "{title}");
        }
        assert!(!is_bot_check(&meta("Counter-Strike 2 on Steam"), "store.steampowered.com"));
    }

    #[test]
    fn readable_links_get_a_card_named_from_the_link() {
        let card = link_only_preview("https://www.ikea.com/us/en/p/billy-bookcase-white-00263850/?utm=1").unwrap();
        assert_eq!((card.site.as_str(), card.title.as_str()), ("ikea.com", "Billy bookcase white"));
        let card = link_only_preview("https://www.etsy.com/listing/1018356946/handmade_ceramic_mug.html").unwrap();
        assert_eq!(card.title, "Handmade ceramic mug");
        let card = link_only_preview("https://shop.example:8443/products/wool-socks#reviews").unwrap();
        assert_eq!((card.site.as_str(), card.title.as_str()), ("shop.example", "Wool socks"));
    }

    #[test]
    fn links_with_only_ids_get_no_card() {
        for url in [
            "https://www.aliexpress.com/item/1005006140539066.html",
            "https://www.ebay.com/itm/387154521367",
            "https://example.org/",
            "https://example.org/a1b2c3d4e5",
            "https://example.org/%E3%82%A2%E3%83%83",
            "https://example.org/watch?v=dQw4w9WgXcQ",
            "not a link",
        ] {
            assert_eq!(link_only_preview(url), None, "{url}");
        }
    }
}
