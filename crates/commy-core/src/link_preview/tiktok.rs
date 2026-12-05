use super::{is_web_link, LinkPreview};
use serde::Deserialize;

const TIKTOK_SITE: &str = "TikTok";
const PAGE_DATA_MARKER: &str = "id=\"__UNIVERSAL_DATA_FOR_REHYDRATION__\"";
const SCRIPT_END: &str = "</script";

pub fn is_tiktok_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "tiktok.com" || host.ends_with(".tiktok.com")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TikTokCard {
    pub preview: LinkPreview,
    pub picture: Option<String>,
}

#[derive(Deserialize)]
struct PageData {
    #[serde(rename = "__DEFAULT_SCOPE__", default)]
    scope: Scope,
}

#[derive(Deserialize, Default)]
struct Scope {
    #[serde(rename = "webapp.video-detail")]
    detail: Option<PostDetail>,
}

#[derive(Deserialize)]
struct PostDetail {
    #[serde(rename = "statusCode", default)]
    status_code: i64,
    #[serde(rename = "itemInfo")]
    item_info: Option<ItemInfo>,
}

#[derive(Deserialize)]
struct ItemInfo {
    #[serde(rename = "itemStruct")]
    post: Post,
}

#[derive(Deserialize)]
struct Post {
    #[serde(default)]
    desc: String,
    #[serde(default)]
    author: Author,
    #[serde(default)]
    video: Video,
    #[serde(rename = "imagePost")]
    image_post: Option<ImagePost>,
}

#[derive(Deserialize, Default)]
struct Author {
    #[serde(rename = "uniqueId", default)]
    unique_id: String,
    #[serde(default)]
    nickname: String,
}

#[derive(Deserialize, Default)]
struct Video {
    #[serde(default)]
    cover: String,
}

#[derive(Deserialize)]
struct ImagePost {
    cover: Option<PostImage>,
    #[serde(default)]
    images: Vec<PostImage>,
}

#[derive(Deserialize)]
struct PostImage {
    #[serde(rename = "imageURL")]
    image_url: ImageLinks,
}

#[derive(Deserialize)]
struct ImageLinks {
    #[serde(rename = "urlList", default)]
    url_list: Vec<String>,
}

pub fn tiktok_preview(url: &str, page_html: &str) -> Option<TikTokCard> {
    let post = post_in(page_html)?;
    let handle = post.author.unique_id.trim();
    let name = post.author.nickname.trim();
    let caption = post.desc.trim();
    let byline = match (name.is_empty(), handle.is_empty()) {
        (_, true) => name.to_string(),
        (true, false) => format!("@{handle}"),
        (false, false) if name == handle => format!("@{handle}"),
        (false, false) => format!("{name} (@{handle})"),
    };
    let poster = if name.is_empty() { byline.clone() } else { name.to_string() };
    let title = match (caption.is_empty(), poster.is_empty()) {
        (false, _) => caption.to_string(),
        (true, false) => format!("{poster} on TikTok"),
        (true, true) => return None,
    };
    let preview = LinkPreview { url: url.to_string(), site: TIKTOK_SITE.to_string(), title, description: byline, image: None }.tidy()?;
    Some(TikTokCard { preview, picture: picture_of(&post) })
}

fn post_in(page_html: &str) -> Option<Post> {
    let marker = page_html.find(PAGE_DATA_MARKER)?;
    let start = marker + page_html[marker..].find('>')? + 1;
    let end = start + page_html[start..].find(SCRIPT_END)?;
    let data: PageData = serde_json::from_str(&page_html[start..end]).ok()?;
    let detail = data.scope.detail?;
    (detail.status_code == 0).then_some(detail.item_info?.post)
}

fn picture_of(post: &Post) -> Option<String> {
    let photo_links = post.image_post.iter().flat_map(|p| p.cover.iter().chain(&p.images)).flat_map(|i| &i.image_url.url_list);
    std::iter::once(&post.video.cover).chain(photo_links).find(|link| is_web_link(link)).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://www.tiktok.com/@paper.comets/video/7714095516296187138";

    fn page(data: &str) -> String {
        format!(
            "<!DOCTYPE html><html><head><title>TikTok - Make Your Day</title></head><body><script id=\"__UNIVERSAL_DATA_FOR_REHYDRATION__\" type=\"application/json\">{data}</script></body></html>"
        )
    }

    fn video_page(desc: &str, unique_id: &str, nickname: &str) -> String {
        page(&format!(
            r#"{{"__DEFAULT_SCOPE__":{{"webapp.app-context":{{"language":"en"}},"webapp.video-detail":{{"itemInfo":{{"itemStruct":{{"id":"7714095516296187138","desc":"{desc}","author":{{"id":"1","uniqueId":"{unique_id}","nickname":"{nickname}"}},"video":{{"height":1024,"width":576,"cover":"https://p16-sign.tiktokcdn-us.com/cover.image?x-expires=1796666400"}},"stats":{{"playCount":12}}}}}},"shareMeta":{{"title":"{nickname} on TikTok"}},"statusCode":0,"statusMsg":""}}}}}}"#
        ))
    }

    #[test]
    fn tiktok_hosts_include_every_subdomain() {
        for host in ["tiktok.com", "www.tiktok.com", "m.tiktok.com", "vm.tiktok.com", "vt.tiktok.com", "WWW.TikTok.com"] {
            assert!(is_tiktok_host(host), "{host}");
        }
        for host in ["nottiktok.com", "tiktok.com.example.org", "tiktokcdn.com", "example.org"] {
            assert!(!is_tiktok_host(host), "{host}");
        }
    }

    #[test]
    fn a_video_card_has_its_caption_creator_and_cover() {
        let card = tiktok_preview(URL, &video_page("first snow of the year \u{1f328} #winter", "paper.comets", "Paper Comets")).unwrap();
        assert_eq!(card.preview.url, URL);
        assert_eq!(card.preview.site, "TikTok");
        assert_eq!(card.preview.title, "first snow of the year \u{1f328} #winter");
        assert_eq!(card.preview.description, "Paper Comets (@paper.comets)");
        assert_eq!(card.picture.as_deref(), Some("https://p16-sign.tiktokcdn-us.com/cover.image?x-expires=1796666400"));
    }

    #[test]
    fn a_video_without_a_caption_is_named_after_its_creator() {
        let card = tiktok_preview(URL, &video_page("  ", "paper.comets", "")).unwrap();
        assert_eq!(card.preview.title, "@paper.comets on TikTok");
        assert_eq!(card.preview.description, "@paper.comets");
        let card = tiktok_preview(URL, &video_page("", "paper.comets", "Paper Comets")).unwrap();
        assert_eq!(card.preview.title, "Paper Comets on TikTok");
    }

    #[test]
    fn photo_posts_use_their_first_picture_when_there_is_no_cover() {
        let data = r#"{"__DEFAULT_SCOPE__":{"webapp.video-detail":{"statusCode":0,"itemInfo":{"itemStruct":{"desc":"three frames","author":{"uniqueId":"paper.comets","nickname":"paper.comets"},"video":{"cover":""},"imagePost":{"images":[{"imageURL":{"urlList":["not a link","https://p16-sign.tiktokcdn-us.com/photo-1.jpeg"]}}]}}}}}}"#;
        let card = tiktok_preview(URL, &page(data)).unwrap();
        assert_eq!(card.preview.description, "@paper.comets");
        assert_eq!(card.picture.as_deref(), Some("https://p16-sign.tiktokcdn-us.com/photo-1.jpeg"));
    }

    #[test]
    fn missing_removed_and_broken_posts_have_no_card() {
        let removed = page(r#"{"__DEFAULT_SCOPE__":{"webapp.video-detail":{"statusCode":10204,"statusMsg":"item doesn't exist"}}}"#);
        let no_post = page(r#"{"__DEFAULT_SCOPE__":{"webapp.app-context":{"language":"en"}}}"#);
        let cut_short = video_page("cut", "paper.comets", "Paper Comets").replace("</script>", "");
        let anonymous = video_page("", "", "");
        for html in [removed, no_post, cut_short, anonymous, page("not json"), "<title>TikTok - Make Your Day</title>".to_string()] {
            assert!(tiktok_preview(URL, &html).is_none(), "{html}");
        }
    }
}
