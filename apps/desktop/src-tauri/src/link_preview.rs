use crate::lock_or_recover::LockOrRecover;
use commy_core::link_preview::amazon::{amazon_preview, amazon_product, is_amazon_host, is_amazon_short_host, is_product_page, AmazonProduct};
use commy_core::link_preview::reddit::{is_reddit_host, reddit_post, reddit_preview, RedditPost, REDDIT_OEMBED, REDDIT_PICTURE};
use commy_core::link_preview::tiktok::{is_tiktok_host, tiktok_preview};
use commy_core::link_preview::fallback::{is_bot_check, link_only_preview};
use commy_core::link_preview::oembed::{known_endpoint, read_oembed, OembedAnswer};
use commy_core::link_preview::{names_a_picture, read_page_meta, LinkPreview, PageMeta, PreviewImage};
use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat};
use reqwest::header::{ACCEPT, LOCATION};
use reqwest::{StatusCode, Url};
use serde::Serialize;
use std::io::Cursor;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_OEMBED_BYTES: usize = 256 * 1024;
const MAX_IMAGE_BYTES: usize = 6 * 1024 * 1024;
const MAX_REDIRECTS: usize = 8;
const AMAZON_PAGE_TRIES: usize = 2;
const AMAZON_PAGE_BUDGET: Duration = Duration::from_secs(6);
const MIN_PICTURE_SIDE: u32 = 32;
const WEB_PAGE: &str = "text/html,application/xhtml+xml";
const JSON: &str = "application/json";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(6);
const PREPARE_TIMEOUT: Duration = Duration::from_secs(10);
const THUMBNAIL_SIDES: [u32; 3] = [640, 400, 240];
const MAX_THUMBNAIL_BYTES: usize = 200 * 1024;
const MAX_LINKED_PICTURE_BYTES: usize = 15 * 1024 * 1024;
const LINKED_PICTURE_SIDES: [u32; 5] = [1600, 1280, 960, 640, 400];
const MAX_STILL_BYTES: usize = 250 * 1024;
const MAX_SEE_THROUGH_BYTES: usize = 1000 * 1024;
const MAX_MOVING_BYTES: usize = 1000 * 1024;
const PICTURE: &str = "image/*";
const MAX_DECODED_SIDE: u32 = 8192;
const MAX_DECODE_ALLOCATION: u64 = 160 * 1024 * 1024;
const REMEMBERED_PREVIEWS: usize = 24;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; Commy/1.0; +https://commy.chat)";

#[derive(Clone)]
pub struct Prepared {
    pub preview: LinkPreview,
    pub picture: Option<Vec<u8>>,
}

static PREPARED: Mutex<Vec<(String, Prepared)>> = Mutex::new(Vec::new());

pub fn prepared(url: &str) -> Option<Prepared> {
    PREPARED.lock_or_recover().iter().find(|(u, _)| u == url).map(|(_, p)| p.clone())
}

fn remember(url: &str, prepared: Prepared) {
    let mut all = PREPARED.lock_or_recover();
    all.retain(|(u, _)| u != url);
    all.push((url.to_string(), prepared));
    let extra = all.len().saturating_sub(REMEMBERED_PREVIEWS);
    all.drain(..extra);
}

#[derive(Debug, Serialize)]
pub struct DraftPreview {
    pub url: String,
    pub site: String,
    pub title: String,
    pub description: String,
    pub image: Option<String>,
    pub width: u32,
    pub height: u32,
}

fn draft(prepared: &Prepared) -> DraftPreview {
    let p = &prepared.preview;
    let image = p.image.as_ref().zip(prepared.picture.as_ref());
    DraftPreview {
        url: p.url.clone(),
        site: p.site.clone(),
        title: p.title.clone(),
        description: p.description.clone(),
        image: image.map(|(i, bytes)| crate::data_url(&i.mime, bytes)),
        width: image.map_or(0, |(i, _)| i.width),
        height: image.map_or(0, |(i, _)| i.height),
    }
}

#[tauri::command]
pub async fn prepare_link_preview(url: String) -> Result<DraftPreview, String> {
    if let Some(known) = prepared(&url) {
        return Ok(draft(&known));
    }
    let built = tokio::time::timeout(PREPARE_TIMEOUT, build(&url))
        .await
        .map_err(|_| "the site took too long to answer".to_string())??;
    remember(&url, built.clone());
    Ok(draft(&built))
}

async fn build(raw: &str) -> Result<Prepared, String> {
    let url = Url::parse(raw).map_err(|_| "not a link".to_string())?;
    if names_a_picture(url.path()) {
        if let Ok(picture) = build_picture(raw, &url).await {
            return Ok(picture);
        }
    }
    if url.host_str().is_some_and(is_reddit_host) {
        return build_reddit(raw, &url).await;
    }
    if url.host_str().is_some_and(is_tiktok_host) {
        return build_tiktok(raw, &url).await;
    }
    if url.host_str().is_some_and(is_amazon_host) {
        if let Some(product) = amazon_product_behind(&url).await? {
            return build_amazon(raw, &product).await;
        }
    }
    build_page(raw, &url).await
}

async fn build_picture(raw: &str, url: &Url) -> Result<Prepared, String> {
    picture_behind(raw, fetch(url, PICTURE, MAX_LINKED_PICTURE_BYTES).await?).await
}

async fn picture_behind(raw: &str, fetched: Fetched) -> Result<Prepared, String> {
    if fetched.cut_short {
        return Err("that picture is too large".into());
    }
    let picture = tokio::task::spawn_blocking(move || linked_picture(fetched.body)).await.map_err(|e| e.to_string())??;
    let preview = LinkPreview {
        url: raw.to_string(),
        site: String::new(),
        title: String::new(),
        description: String::new(),
        image: Some(picture.described()),
    };
    let preview = preview.tidy().ok_or_else(|| "that link is too long to carry a picture".to_string())?;
    Ok(Prepared { preview, picture: Some(picture.bytes) })
}

async fn build_page(raw: &str, url: &Url) -> Result<Prepared, String> {
    let (landed, response) = respond(url, WEB_PAGE).await?;
    if response.status().is_success() && content_type(&response).starts_with("image/") {
        return picture_behind(raw, read(landed, response, MAX_LINKED_PICTURE_BYTES).await?).await;
    }
    if matches!(response.status(), StatusCode::NOT_FOUND | StatusCode::GONE) {
        return Err(format!("the site answered {}", response.status()));
    }
    let page = if response.status().is_success() { Some(read(landed.clone(), response, MAX_PAGE_BYTES).await?) } else { None };
    if page.as_ref().is_some_and(|p| !is_web_page(&p.content_type)) {
        return Err("that link is not a web page".into());
    }
    let host = landed.host_str().unwrap_or_default().to_string();
    let meta = page
        .map(|p| read_page_meta(&String::from_utf8_lossy(&p.body)))
        .filter(|meta| !is_bot_check(meta, &host))
        .unwrap_or_default();
    let meta = with_oembed(raw, &landed, meta).await;
    let picture = match landed.join(&meta.image) {
        Ok(image_url) if !meta.image.is_empty() => real_picture(&image_url).await,
        _ => None,
    };
    let site = if meta.site.is_empty() { site_from_host(&landed) } else { meta.site };
    let preview = LinkPreview {
        url: raw.to_string(),
        site,
        title: meta.title,
        description: meta.description,
        image: picture.as_ref().map(Thumbnail::described),
    }
    .tidy();
    match preview {
        Some(preview) => {
            let picture = picture.filter(|_| preview.image.is_some()).map(|t| t.bytes);
            Ok(Prepared { preview, picture })
        }
        None => link_only_preview(landed.as_str())
            .map(|preview| Prepared { preview: LinkPreview { url: raw.to_string(), ..preview }, picture: None })
            .ok_or_else(|| "that page has nothing to preview".to_string()),
    }
}

async fn with_oembed(raw: &str, landed: &Url, mut meta: PageMeta) -> PageMeta {
    if !meta.title.is_empty() && !meta.image.is_empty() {
        return meta;
    }
    let Some(answer) = oembed_answer(raw, landed, &meta.oembed).await else { return meta };
    let fill = |slot: &mut String, value: String| {
        if slot.is_empty() {
            *slot = value;
        }
    };
    fill(&mut meta.title, answer.title);
    fill(&mut meta.description, answer.author);
    fill(&mut meta.site, answer.provider);
    fill(&mut meta.image, answer.thumbnail);
    meta
}

async fn oembed_answer(raw: &str, landed: &Url, discovered: &str) -> Option<OembedAnswer> {
    let endpoint = if discovered.is_empty() {
        let known = known_endpoint(landed.host_str()?).or_else(|| Url::parse(raw).ok()?.host_str().and_then(known_endpoint))?;
        Url::parse_with_params(known, &[("url", raw), ("format", "json")]).ok()?
    } else {
        landed.join(discovered).ok()?
    };
    let answer = fetch(&endpoint, JSON, MAX_OEMBED_BYTES).await.ok()?;
    read_oembed(&String::from_utf8_lossy(&answer.body))
}

async fn build_reddit(raw: &str, url: &Url) -> Result<Prepared, String> {
    let post = match reddit_post_at(url) {
        Some(post) => post,
        None => {
            let page = fetch(url, WEB_PAGE, MAX_PAGE_BYTES).await?;
            reddit_post_at(&page.url).ok_or_else(|| "only Reddit posts get previews".to_string())?
        }
    };
    let oembed = Url::parse_with_params(REDDIT_OEMBED, &[("url", post.link.as_str())]).map_err(|e| e.to_string())?;
    let picture_url = Url::parse(REDDIT_PICTURE).map_err(|e| e.to_string())?;
    let (answer, picture) = tokio::join!(fetch(&oembed, "application/json", MAX_PAGE_BYTES), thumbnail(&picture_url));
    let mut preview = reddit_preview(raw, &post, &String::from_utf8_lossy(&answer?.body)).ok_or_else(|| "Reddit sent nothing to preview".to_string())?;
    let picture = picture.ok();
    preview.image = picture.as_ref().map(Thumbnail::described);
    Ok(Prepared { preview, picture: picture.map(|t| t.bytes) })
}

async fn build_tiktok(raw: &str, url: &Url) -> Result<Prepared, String> {
    let page = fetch(url, WEB_PAGE, MAX_PAGE_BYTES).await?;
    let card = tiktok_preview(raw, &String::from_utf8_lossy(&page.body)).ok_or_else(|| "TikTok sent nothing to preview".to_string())?;
    let picture = match card.picture.as_deref().map(Url::parse) {
        Some(Ok(cover)) => thumbnail(&cover).await.ok(),
        _ => None,
    };
    let mut preview = card.preview;
    preview.image = picture.as_ref().map(Thumbnail::described);
    Ok(Prepared { preview, picture: picture.map(|t| t.bytes) })
}

async fn amazon_product_behind(url: &Url) -> Result<Option<AmazonProduct>, String> {
    if let Some(product) = amazon_product_at(url) {
        return Ok(Some(product));
    }
    if !url.host_str().is_some_and(is_amazon_short_host) {
        return Ok(None);
    }
    Ok(amazon_product_at(&landing(url).await?))
}

fn amazon_product_at(url: &Url) -> Option<AmazonProduct> {
    amazon_product(url.host_str()?, url.path())
}

async fn build_amazon(raw: &str, product: &AmazonProduct) -> Result<Prepared, String> {
    let catalog = Url::parse(&product.catalog_picture_link()).map_err(|e| e.to_string())?;
    let (page, catalog_picture) = tokio::join!(amazon_product_page(product), real_picture(&catalog));
    let card = amazon_preview(raw, product, page.as_deref()).ok_or_else(|| "Amazon sent nothing to preview".to_string())?;
    let picture = match catalog_picture {
        Some(picture) => Some(picture),
        None => first_real_picture(card.pictures.iter().skip(1)).await,
    };
    let mut preview = card.preview;
    preview.image = picture.as_ref().map(Thumbnail::described);
    Ok(Prepared { preview, picture: picture.map(|t| t.bytes) })
}

async fn amazon_product_page(product: &AmazonProduct) -> Option<String> {
    let link = Url::parse(&product.page_link()).ok()?;
    let tries = async {
        for _ in 0..AMAZON_PAGE_TRIES {
            let Ok(page) = fetch(&link, WEB_PAGE, MAX_PAGE_BYTES).await else { continue };
            let html = String::from_utf8_lossy(&page.body).into_owned();
            if is_product_page(&html) {
                return Some(html);
            }
        }
        None
    };
    tokio::time::timeout(AMAZON_PAGE_BUDGET, tries).await.ok().flatten()
}

async fn first_real_picture(links: impl Iterator<Item = &String>) -> Option<Thumbnail> {
    for link in links {
        let Ok(url) = Url::parse(link) else { continue };
        if let Some(picture) = real_picture(&url).await {
            return Some(picture);
        }
    }
    None
}

async fn real_picture(url: &Url) -> Option<Thumbnail> {
    thumbnail(url).await.ok().filter(|t| t.width >= MIN_PICTURE_SIDE && t.height >= MIN_PICTURE_SIDE)
}

fn reddit_post_at(url: &Url) -> Option<RedditPost> {
    reddit_post(url.host_str()?, url.path())
}

fn is_web_page(content_type: &str) -> bool {
    content_type.starts_with("text/html") || content_type.starts_with("application/xhtml")
}

fn site_from_host(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

struct Fetched {
    url: Url,
    content_type: String,
    body: Vec<u8>,
    cut_short: bool,
}

async fn fetch(start: &Url, accept: &str, max: usize) -> Result<Fetched, String> {
    let (url, response) = respond(start, accept).await?;
    if !response.status().is_success() {
        return Err(format!("the site answered {}", response.status()));
    }
    read(url, response, max).await
}

async fn landing(start: &Url) -> Result<Url, String> {
    Ok(respond(start, WEB_PAGE).await?.0)
}

async fn respond(start: &Url, accept: &str) -> Result<(Url, reqwest::Response), String> {
    let mut url = start.clone();
    let cookies = Arc::new(reqwest::cookie::Jar::default());
    for _ in 0..=MAX_REDIRECTS {
        let client = client_for(&url, &cookies).await?;
        let response = client.get(url.clone()).header(ACCEPT, accept).send().await.map_err(|e| e.to_string())?;
        if !response.status().is_redirection() {
            return Ok((url, response));
        }
        let location = response
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| "the site redirected nowhere".to_string())?;
        url = url.join(location).map_err(|_| "the site redirected to a broken link".to_string())?;
    }
    Err("the site redirected too many times".into())
}

fn content_type(response: &reqwest::Response) -> String {
    let header = response.headers().get(reqwest::header::CONTENT_TYPE);
    header.and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase()
}

async fn read(url: Url, mut response: reqwest::Response, max: usize) -> Result<Fetched, String> {
    let content_type = content_type(&response);
    let mut body = Vec::new();
    let mut cut_short = false;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        let room = max - body.len();
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if chunk.len() >= room {
            cut_short = chunk.len() > room || response.chunk().await.ok().flatten().is_some();
            break;
        }
    }
    Ok(Fetched { url, content_type, body, cut_short })
}

async fn client_for(url: &Url, cookies: &Arc<reqwest::cookie::Jar>) -> Result<reqwest::Client, String> {
    if !matches!(url.scheme(), "https" | "http") {
        return Err("only web links get previews".into());
    }
    let port = url.port_or_known_default().ok_or_else(|| "that link has no port".to_string())?;
    let addresses: Vec<SocketAddr> = match url.host() {
        Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(ip.into(), port)],
        Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(ip.into(), port)],
        Some(url::Host::Domain(domain)) => tokio::net::lookup_host((domain, port)).await.map_err(|e| e.to_string())?.collect(),
        None => return Err("that link has no host".into()),
    };
    if addresses.is_empty() || !addresses.iter().all(|a| is_public(a.ip())) {
        return Err("that link points inside a private network".into());
    }
    let mut builder = client_builder().cookie_provider(cookies.clone());
    if let Some(url::Host::Domain(domain)) = url.host() {
        builder = builder.resolve_to_addrs(domain, &addresses);
    }
    builder.build().map_err(|e| e.to_string())
}

fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(REQUEST_TIMEOUT).user_agent(USER_AGENT)
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            let shared = a == 100 && (b & 0xc0) == 64;
            let benchmarking = a == 198 && (b & 0xfe) == 18;
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || a == 0
                || a >= 240
                || shared
                || benchmarking)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let [first, second, ..] = v6.segments();
            let unique_local = (first & 0xfe00) == 0xfc00;
            let link_local = (first & 0xffc0) == 0xfe80;
            let documentation = first == 0x2001 && second == 0x0db8;
            !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || unique_local || link_local || documentation)
        }
    }
}

struct Thumbnail {
    bytes: Vec<u8>,
    mime: &'static str,
    width: u32,
    height: u32,
    first_frame_only: bool,
}

impl Thumbnail {
    fn described(&self) -> PreviewImage {
        PreviewImage { mime: self.mime.to_string(), width: self.width, height: self.height, first_frame_only: self.first_frame_only }
    }
}

async fn thumbnail(url: &Url) -> Result<Thumbnail, String> {
    let picture = fetch(url, PICTURE, MAX_IMAGE_BYTES).await?;
    if picture.cut_short {
        return Err("that picture is too large".into());
    }
    tokio::task::spawn_blocking(move || shrink(&picture.body)).await.map_err(|e| e.to_string())?
}

fn shrink(bytes: &[u8]) -> Result<Thumbnail, String> {
    fit(&decoded(bytes)?, &THUMBNAIL_SIDES, |_| MAX_THUMBNAIL_BYTES)
}

fn linked_picture(bytes: Vec<u8>) -> Result<Thumbnail, String> {
    let full = decoded(&bytes)?;
    let moving = moving_mime(&bytes);
    if let Some(mime) = moving.filter(|_| bytes.len() <= MAX_MOVING_BYTES) {
        return Ok(Thumbnail { width: full.width(), height: full.height(), bytes, mime, first_frame_only: false });
    }
    let still = fit(&without_unused_alpha(full), &LINKED_PICTURE_SIDES, |mime| if mime == "image/png" { MAX_SEE_THROUGH_BYTES } else { MAX_STILL_BYTES })?;
    Ok(Thumbnail { first_frame_only: moving.is_some(), ..still })
}

fn moving_mime(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes).ok()? {
        ImageFormat::Gif => {
            let frames = GifDecoder::new(Cursor::new(bytes)).ok()?.into_frames();
            (frames.take(2).filter(|frame| frame.is_ok()).count() > 1).then_some("image/gif")
        }
        ImageFormat::WebP => WebPDecoder::new(Cursor::new(bytes)).ok()?.has_animation().then_some("image/webp"),
        _ => None,
    }
}

fn without_unused_alpha(image: DynamicImage) -> DynamicImage {
    if !image.color().has_alpha() {
        return image;
    }
    let pixels = image.to_rgba8();
    match pixels.pixels().all(|pixel| pixel[3] == u8::MAX) {
        true => DynamicImage::ImageRgb8(image.to_rgb8()),
        false => image,
    }
}

fn decoded(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODED_SIDE);
    limits.max_image_height = Some(MAX_DECODED_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOCATION);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let turned = decoder.orientation().map_err(|e| e.to_string())?;
    let mut full = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    full.apply_orientation(turned);
    Ok(full)
}

fn fit(full: &DynamicImage, sides: &[u32], most_bytes: impl Fn(&str) -> usize) -> Result<Thumbnail, String> {
    for &side in sides {
        let small = if full.width() > side || full.height() > side { full.thumbnail(side, side) } else { full.clone() };
        let (bytes, mime) = encode(&small)?;
        if bytes.len() <= most_bytes(mime) {
            return Ok(Thumbnail { bytes, mime, width: small.width(), height: small.height(), first_frame_only: false });
        }
    }
    Err("that picture does not shrink small enough".into())
}

fn encode(image: &DynamicImage) -> Result<(Vec<u8>, &'static str), String> {
    let mut out = Vec::new();
    if image.color().has_alpha() {
        image.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).map_err(|e| e.to_string())?;
        return Ok((out, "image/png"));
    }
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
        .encode_image(&image.to_rgb8())
        .map_err(|e| e.to_string())?;
    Ok((out, "image/jpeg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_and_special_addresses_are_never_fetched() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "255.255.255.255", "198.18.0.1", "::1", "fd00::1", "fe80::1", "::ffff:192.168.0.1", "::"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "93.184.216.34", "2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn site_names_drop_the_www() {
        assert_eq!(site_from_host(&Url::parse("https://www.example.org/a").unwrap()), "example.org");
        assert_eq!(site_from_host(&Url::parse("https://news.example.org").unwrap()), "news.example.org");
    }

    #[test]
    fn pictures_shrink_to_a_small_jpeg_or_png() {
        let photo = DynamicImage::new_rgb8(1600, 900);
        let mut source = Vec::new();
        photo.write_to(&mut Cursor::new(&mut source), ImageFormat::Png).unwrap();
        let thumb = shrink(&source).unwrap();
        assert_eq!((thumb.width, thumb.height, thumb.mime), (640, 360, "image/jpeg"));
        assert!(thumb.bytes.len() <= MAX_THUMBNAIL_BYTES);

        let logo = DynamicImage::new_rgba8(64, 64);
        let mut source = Vec::new();
        logo.write_to(&mut Cursor::new(&mut source), ImageFormat::Png).unwrap();
        let thumb = shrink(&source).unwrap();
        assert_eq!((thumb.width, thumb.height, thumb.mime), (64, 64, "image/png"));
    }

    #[tokio::test]
    async fn pages_sent_compressed_without_being_asked_are_unpacked() {
        let html = "<html><head><title>Wireless Earbuds</title></head><body></body></html>";
        let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut packer, html.as_bytes()).unwrap();
        let packed = packer.finish().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let _ = socket.read(&mut request).await;
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html;charset=UTF-8\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                packed.len()
            );
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&packed).await.unwrap();
        });
        let url = Url::parse(&format!("http://{address}/dp/B0D1XD1ZV3")).unwrap();
        let response = client_builder().build().unwrap().get(url.clone()).header(ACCEPT, WEB_PAGE).send().await.unwrap();
        let page = read(url, response, MAX_PAGE_BYTES).await.unwrap();
        assert_eq!(read_page_meta(&String::from_utf8_lossy(&page.body)).title, "Wireless Earbuds");
    }

    const LIVE_LINKS: &[(&str, bool)] = &[
        ("https://www.amazon.com/dp/B0D1XD1ZV3", true),
        ("https://www.amazon.co.uk/dp/B0D1XD1ZV3", true),
        ("https://www.youtube.com/watch?v=dQw4w9WgXcQ", true),
        ("https://youtu.be/dQw4w9WgXcQ", true),
        ("https://www.reddit.com/r/ultimate/comments/1abc12/what_should_i_wear_for_an_outdoor_tournament_in/", true),
        ("https://www.tiktok.com/@scout2015/video/6718335390845095173", true),
        ("https://github.com/rust-lang/rust", true),
        ("https://en.wikipedia.org/wiki/Rust_(programming_language)", true),
        ("https://store.steampowered.com/app/730/", true),
        ("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT", true),
        ("https://www.aliexpress.us/item/3256805150235683.html", true),
        ("https://www.ikea.com/us/en/p/billy-bookcase-white-00263850/", true),
    ];

    #[tokio::test]
    #[ignore = "reaches real sites; the scheduled Link previews workflow runs it"]
    async fn popular_links_expand_into_cards() {
        let mut missing = Vec::new();
        for (link, needs_picture) in LIVE_LINKS {
            let mut built = Err(String::new());
            for _ in 0..2 {
                built = tokio::time::timeout(PREPARE_TIMEOUT, build(link)).await.unwrap_or_else(|_| Err("timed out".into()));
                if built.is_ok() {
                    break;
                }
            }
            match built {
                Ok(card) if !card.preview.title.is_empty() && (!needs_picture || card.picture.is_some()) => {
                    println!("{link}: {} | {} | picture {}", card.preview.title, card.preview.site, card.picture.is_some())
                }
                Ok(card) => missing.push(format!("{link}: no {}", if card.preview.title.is_empty() { "title" } else { "picture" })),
                Err(why) => missing.push(format!("{link}: {why}")),
            }
        }
        assert!(missing.is_empty(), "these links no longer expand:\n{}", missing.join("\n"));
    }

    const LIVE_PICTURES: &[&str] = &[
        "https://cdn.shopify.com/s/files/1/0533/2089/files/placeholder-images-product-1_large.png",
        "https://upload.wikimedia.org/wikipedia/commons/4/47/PNG_transparency_demonstration_1.png",
        "https://images.unsplash.com/photo-1501594907352-04cda38ebc29?w=800",
    ];

    #[tokio::test]
    #[ignore = "reaches real sites; the scheduled Link previews workflow runs it"]
    async fn picture_links_from_any_site_carry_their_picture() {
        for link in LIVE_PICTURES {
            let built = tokio::time::timeout(PREPARE_TIMEOUT, build(link)).await.unwrap_or_else(|_| Err("timed out".into()));
            let card = built.unwrap_or_else(|why| panic!("{link}: {why}"));
            assert!(card.preview.is_only_a_picture() && card.picture.is_some(), "{link}");
        }
    }

    fn png(image: &DynamicImage) -> Vec<u8> {
        let mut out = Vec::new();
        image.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    fn noise(side: u32) -> image::RgbaImage {
        let mut seed = 1u32;
        image::RgbaImage::from_fn(side, side, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_le_bytes();
            image::Rgba([a, b, c, u8::MAX])
        })
    }

    fn gif(frames: usize, side: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
        for _ in 0..frames {
            encoder.encode_frame(image::Frame::new(noise(side))).unwrap();
        }
        drop(encoder);
        out
    }

    #[test]
    fn linked_pictures_stay_sharp_but_small_enough_to_sync() {
        let photo = linked_picture(png(&DynamicImage::new_rgb8(3200, 1800))).unwrap();
        assert_eq!((photo.width, photo.height, photo.mime, photo.first_frame_only), (1600, 900, "image/jpeg", false));
        let busy = linked_picture(png(&DynamicImage::ImageRgba8(noise(1200)))).unwrap();
        assert_eq!(busy.mime, "image/jpeg", "alpha nobody uses does not force a PNG");
        assert!(busy.bytes.len() <= MAX_STILL_BYTES);
        let logo = linked_picture(png(&DynamicImage::new_rgba8(64, 64))).unwrap();
        assert_eq!((logo.width, logo.mime), (64, "image/png"));
    }

    #[test]
    fn small_moving_pictures_keep_moving_and_big_ones_say_they_stopped() {
        let small = gif(3, 40);
        let kept = linked_picture(small.clone()).unwrap();
        assert_eq!((kept.mime, kept.first_frame_only, kept.bytes == small), ("image/gif", false, true));
        let big = gif(8, 500);
        assert!(big.len() > MAX_MOVING_BYTES);
        let stopped = linked_picture(big).unwrap();
        assert!(stopped.first_frame_only && stopped.mime == "image/jpeg" && stopped.bytes.len() <= MAX_STILL_BYTES);
        let one_frame = linked_picture(gif(1, 40)).unwrap();
        assert!(!one_frame.first_frame_only && one_frame.mime != "image/gif");
    }

    #[test]
    fn junk_is_not_a_picture() {
        assert!(shrink(b"<html>not a picture</html>").is_err());
        assert!(linked_picture(b"<html>not a picture</html>".to_vec()).is_err());
    }

    #[test]
    fn prepared_previews_are_remembered_newest_last_and_capped() {
        let make = |n: usize| Prepared {
            preview: LinkPreview { url: format!("https://e.org/{n}"), site: String::new(), title: "t".into(), description: String::new(), image: None },
            picture: None,
        };
        for n in 0..REMEMBERED_PREVIEWS + 5 {
            remember(&format!("https://e.org/{n}"), make(n));
        }
        assert!(prepared("https://e.org/0").is_none());
        assert!(prepared(&format!("https://e.org/{}", REMEMBERED_PREVIEWS + 4)).is_some());
        assert_eq!(PREPARED.lock().unwrap().len(), REMEMBERED_PREVIEWS);
    }
}
