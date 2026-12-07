use super::{decode_entities, is_web_link, read_page_meta, LinkPreview};

const AMAZON_SITE: &str = "Amazon";
const UNNAMED_PRODUCT: &str = "Amazon product";
const ASIN_CHARS: usize = 10;
const STOREFRONT_SUFFIXES: &[&str] = &[
    "com", "ca", "com.mx", "com.br", "co.uk", "de", "fr", "it", "es", "nl", "se", "pl", "com.be", "ie", "com.tr", "ae", "sa", "eg", "in", "co.jp", "sg",
    "com.au", "cn",
];
const SHORT_LINK_HOSTS: &[&str] = &["a.co", "amzn.to", "amzn.eu", "amzn.asia", "amzn.com"];
const STOREFRONT_PREFIXES: &[&str] = &["www.", "smile.", "m."];
const PRODUCT_TITLE_MARKER: &str = "id=\"productTitle\"";
const HIRES_PICTURE_MARKERS: &[&str] = &["data-old-hires=\"", "\"hiRes\":\""];

pub fn is_amazon_host(host: &str) -> bool {
    is_amazon_short_host(host) || storefront_of(host).is_some()
}

pub fn is_amazon_short_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    SHORT_LINK_HOSTS.contains(&host.as_str())
}

fn storefront_of(host: &str) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let bare = STOREFRONT_PREFIXES.iter().find_map(|p| host.strip_prefix(p)).unwrap_or(&host);
    let suffix = bare.strip_prefix("amazon.")?;
    STOREFRONT_SUFFIXES.contains(&suffix).then(|| format!("www.amazon.{suffix}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmazonProduct {
    pub store: String,
    pub asin: String,
    pub name_in_link: String,
}

impl AmazonProduct {
    pub fn page_link(&self) -> String {
        format!("https://{}/gp/aw/d/{}", self.store, self.asin)
    }

    pub fn catalog_picture_link(&self) -> String {
        format!("https://m.media-amazon.com/images/P/{}.01._SCLZZZZZZZ_.jpg", self.asin)
    }
}

pub fn amazon_product(host: &str, path: &str) -> Option<AmazonProduct> {
    let store = storefront_of(host)?;
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let (at, asin) = segments.iter().enumerate().find_map(|(i, _)| asin_after(&segments, i).map(|asin| (i, asin)))?;
    let name_in_link = at.checked_sub(1).and_then(|i| segments.get(i)).map_or_else(String::new, |s| name_from_slug(s));
    Some(AmazonProduct { store, asin, name_in_link })
}

fn asin_after(segments: &[&str], at: usize) -> Option<String> {
    let rest = &segments[at..];
    let candidate = match rest {
        ["dp", asin, ..] | ["o", asin, ..] => asin,
        ["gp", "product", asin, ..] | ["gp", "aw", "d", asin, ..] | ["gp", "offer-listing", asin, ..] | ["product-reviews", asin, ..] => asin,
        ["exec", "obidos", "asin", asin, ..] | ["exec", "obidos", "ASIN", asin, ..] => asin,
        _ => return None,
    };
    is_asin(candidate).then(|| candidate.to_ascii_uppercase())
}

fn is_asin(text: &str) -> bool {
    text.len() == ASIN_CHARS && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn name_from_slug(slug: &str) -> String {
    let readable = slug.contains('-') && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !readable || ["dp", "gp", "exec"].contains(&slug) {
        return String::new();
    }
    slug.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmazonCard {
    pub preview: LinkPreview,
    pub pictures: Vec<String>,
}

pub fn amazon_preview(url: &str, product: &AmazonProduct, page_html: Option<&str>) -> Option<AmazonCard> {
    let from_page = page_html.and_then(product_name_in);
    let title = from_page
        .or_else(|| Some(product.name_in_link.clone()).filter(|n| !n.is_empty()))
        .unwrap_or_else(|| UNNAMED_PRODUCT.to_string());
    let pictures = std::iter::once(product.catalog_picture_link()).chain(page_html.and_then(hires_picture_in)).collect();
    let preview = LinkPreview { url: url.to_string(), site: AMAZON_SITE.to_string(), title, description: String::new(), image: None }.tidy()?;
    Some(AmazonCard { preview, pictures })
}

pub fn is_product_page(page_html: &str) -> bool {
    product_name_in(page_html).is_some()
}

fn product_name_in(page_html: &str) -> Option<String> {
    product_title_text(page_html).or_else(|| name_from_page_title(&read_page_meta(page_html).title))
}

fn product_title_text(page_html: &str) -> Option<String> {
    let marker = page_html.find(PRODUCT_TITLE_MARKER)?;
    let start = marker + page_html[marker..].find('>')? + 1;
    let end = start + page_html[start..].find('<')?;
    let text = squash(&decode_entities(&page_html[start..end]));
    (!text.is_empty()).then_some(text)
}

fn name_from_page_title(title: &str) -> Option<String> {
    let title = squash(title);
    let lower = title.to_ascii_lowercase();
    let without_store = if lower.starts_with("amazon.") {
        let (_, rest) = title.split_once(": ")?;
        rest.rsplit_once(" : ").map_or(rest, |(name, _)| name)
    } else {
        lower.find(" : amazon.").map_or(title.as_str(), |at| &title[..at])
    };
    let name = without_store.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn hires_picture_in(page_html: &str) -> Option<String> {
    HIRES_PICTURE_MARKERS.iter().find_map(|marker| {
        page_html.match_indices(marker).find_map(|(at, _)| {
            let start = at + marker.len();
            let end = start + page_html[start..].find('"')?;
            let link = decode_entities(&page_html[start..end]);
            is_web_link(&link).then_some(link)
        })
    })
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://www.amazon.com/Apple-Generation-Cancelling-Transparency-Personalized/dp/B0D1XD1ZV3/ref=sr_1_1?crid=2X&th=1";
    const PRODUCT_PAGE: &str = r#"<!doctype html><html lang="en-us"><head>
        <meta charset="utf-8">
        <title>Amazon.com: Apple AirPods Pro 2 Wireless Earbuds, Active Noise Cancellation : Electronics</title>
        <meta name="description" content="Amazon.com: Apple AirPods Pro 2 Wireless Earbuds, Active Noise Cancellation : Electronics"/>
        <meta name="title" content="Amazon.com: Apple AirPods Pro 2 Wireless Earbuds, Active Noise Cancellation : Electronics"/>
        </head><body>
        <span id="productTitle" class="a-size-large product-title-word-break">        Apple AirPods Pro 2 Wireless Earbuds, Active Noise Cancellation &amp; Hearing Aid Feature       </span>
        <div id="main-image-container"><img alt="AirPods" src="https://m.media-amazon.com/images/I/61SUj2aKoEL._AC_SX342_.jpg" data-old-hires="https://m.media-amazon.com/images/I/61SUj2aKoEL._AC_SL1500_.jpg" id="landingImage"></div>
        </body></html>"#;
    const BOT_CHECK_PAGE: &str = r#"<!DOCTYPE html>
        <html class="a-no-js" lang="en-us"><!--<![endif]--><head>
        <meta http-equiv="content-type" content="text/html; charset=UTF-8">
        <title dir="ltr">Amazon.co.uk</title>
        </head><body>
        <!--
                To discuss automated access to Amazon data please contact api-services-support@amazon.com.
        -->
        <form method="get" action="/errors/validateCaptcha" name="">
        <h4>Enter the characters you see below</h4>
        </form></body></html>"#;

    fn product(url: &str) -> Option<AmazonProduct> {
        let rest = url.split_once("://").unwrap().1;
        let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
        amazon_product(host, &format!("/{}", path.split(['?', '#']).next().unwrap()))
    }

    #[test]
    fn storefronts_and_short_links_are_amazon() {
        for host in ["amazon.com", "www.amazon.com", "smile.amazon.com", "WWW.Amazon.co.uk", "www.amazon.de", "www.amazon.co.jp", "m.amazon.in", "www.amazon.com.au"] {
            assert!(is_amazon_host(host), "{host}");
            assert!(!is_amazon_short_host(host), "{host}");
        }
        for host in ["a.co", "amzn.to", "AMZN.eu", "amzn.asia"] {
            assert!(is_amazon_host(host), "{host}");
            assert!(is_amazon_short_host(host), "{host}");
        }
        for host in ["amazon.example.org", "notamazon.com", "amazon.com.evil.example", "media-amazon.com", "aws.amazon.com", "example.org"] {
            assert!(!is_amazon_host(host), "{host}");
        }
    }

    #[test]
    fn every_product_link_shape_finds_its_asin() {
        let cases = [
            (URL, "www.amazon.com", "B0D1XD1ZV3", "Apple Generation Cancelling Transparency Personalized"),
            ("https://amazon.com/dp/b0d1xd1zv3", "www.amazon.com", "B0D1XD1ZV3", ""),
            ("https://www.amazon.co.uk/gp/product/B0D1XD1ZV3?psc=1", "www.amazon.co.uk", "B0D1XD1ZV3", ""),
            ("https://www.amazon.de/gp/aw/d/B0D1XD1ZV3/", "www.amazon.de", "B0D1XD1ZV3", ""),
            ("https://smile.amazon.com/exec/obidos/ASIN/0596004478/", "www.amazon.com", "0596004478", ""),
            ("https://www.amazon.co.jp/%E3%82%A2%E3%83%83%E3%83%97%E3%83%AB/dp/B0D1XD1ZV3", "www.amazon.co.jp", "B0D1XD1ZV3", ""),
            ("https://www.amazon.com/product-reviews/B0D1XD1ZV3/ref=cm_cr", "www.amazon.com", "B0D1XD1ZV3", ""),
        ];
        for (url, store, asin, name) in cases {
            let found = product(url).unwrap_or_else(|| panic!("{url}"));
            assert_eq!((found.store.as_str(), found.asin.as_str(), found.name_in_link.as_str()), (store, asin, name), "{url}");
        }
    }

    #[test]
    fn links_that_are_not_one_product_have_none() {
        for url in [
            "https://www.amazon.com/",
            "https://www.amazon.com/s?k=earbuds",
            "https://www.amazon.com/dp/TOO-SHORT",
            "https://www.amazon.com/dp/B0D1XD1ZV3X",
            "https://a.co/d/7Xk2pQz",
            "https://amzn.to/4dZQ3Zz",
            "https://example.org/dp/B0D1XD1ZV3",
        ] {
            assert!(product(url).is_none(), "{url}");
        }
    }

    #[test]
    fn product_pages_are_read_through_the_mobile_page_and_catalog_picture() {
        let found = product(URL).unwrap();
        assert_eq!(found.page_link(), "https://www.amazon.com/gp/aw/d/B0D1XD1ZV3");
        assert_eq!(found.catalog_picture_link(), "https://m.media-amazon.com/images/P/B0D1XD1ZV3.01._SCLZZZZZZZ_.jpg");
    }

    #[test]
    fn a_product_page_card_has_the_product_name_and_its_large_picture() {
        let card = amazon_preview(URL, &product(URL).unwrap(), Some(PRODUCT_PAGE)).unwrap();
        assert_eq!(card.preview.url, URL);
        assert_eq!(card.preview.site, "Amazon");
        assert_eq!(card.preview.title, "Apple AirPods Pro 2 Wireless Earbuds, Active Noise Cancellation & Hearing Aid Feature");
        assert_eq!(
            card.pictures,
            ["https://m.media-amazon.com/images/P/B0D1XD1ZV3.01._SCLZZZZZZZ_.jpg", "https://m.media-amazon.com/images/I/61SUj2aKoEL._AC_SL1500_.jpg"]
        );
        assert!(is_product_page(PRODUCT_PAGE));
    }

    #[test]
    fn the_page_title_names_the_product_when_the_title_span_is_missing() {
        let page = PRODUCT_PAGE.replace(PRODUCT_TITLE_MARKER, "id=\"renamedTitle\"");
        let card = amazon_preview(URL, &product(URL).unwrap(), Some(&page)).unwrap();
        assert_eq!(card.preview.title, "Apple AirPods Pro 2 Wireless Earbuds, Active Noise Cancellation");
        assert_eq!(name_from_page_title("Apple AirPods Pro 2 : Amazon.de: Elektronik & Foto").as_deref(), Some("Apple AirPods Pro 2"));
        assert_eq!(name_from_page_title("Amazon.co.jp: Apple AirPods Pro 2 : 家電＆カメラ").as_deref(), Some("Apple AirPods Pro 2"));
        assert_eq!(name_from_page_title("Amazon.co.uk"), None);
    }

    #[test]
    fn a_bot_check_page_still_gets_a_card_from_the_link_and_catalog_picture() {
        assert!(!is_product_page(BOT_CHECK_PAGE));
        let card = amazon_preview(URL, &product(URL).unwrap(), Some(BOT_CHECK_PAGE)).unwrap();
        assert_eq!(card.preview.title, "Apple Generation Cancelling Transparency Personalized");
        assert_eq!(card.pictures, ["https://m.media-amazon.com/images/P/B0D1XD1ZV3.01._SCLZZZZZZZ_.jpg"]);

        let bare = "https://www.amazon.co.uk/dp/B0D1XD1ZV3";
        let card = amazon_preview(bare, &product(bare).unwrap(), None).unwrap();
        assert_eq!(card.preview.title, "Amazon product");
        assert_eq!(card.pictures, ["https://m.media-amazon.com/images/P/B0D1XD1ZV3.01._SCLZZZZZZZ_.jpg"]);
    }
}
