use serde_json::Value;

const SCRIPT_MARKER: &str = "application/ld+json";
const SCRIPT_END: &str = "</script";
const MAX_BLOCKS: usize = 16;
const MAX_DEPTH: usize = 6;
const CARD_TYPES: &[&str] = &[
    "product",
    "productgroup",
    "videoobject",
    "article",
    "newsarticle",
    "blogposting",
    "socialmediaposting",
    "discussionforumposting",
    "recipe",
    "movie",
    "tvseries",
    "book",
    "event",
    "musicrecording",
    "musicalbum",
    "podcastepisode",
    "softwareapplication",
    "videogame",
    "course",
    "localbusiness",
    "restaurant",
];

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LinkedData {
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
}

pub fn linked_data(html: &str) -> LinkedData {
    blocks(html).iter().find_map(|block| card_in(block, 0)).unwrap_or_default()
}

fn blocks(html: &str) -> Vec<Value> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while out.len() < MAX_BLOCKS {
        let Some(found) = lower[at..].find(SCRIPT_MARKER) else { break };
        let marker = at + found;
        let Some(open_end) = lower[marker..].find('>') else { break };
        let start = marker + open_end + 1;
        let Some(length) = lower[start..].find(SCRIPT_END) else { break };
        if let Ok(value) = serde_json::from_str::<Value>(html[start..start + length].trim()) {
            out.push(value);
        }
        at = start + length;
    }
    out
}

fn card_in(value: &Value, depth: usize) -> Option<LinkedData> {
    if depth > MAX_DEPTH {
        return None;
    }
    match value {
        Value::Array(items) => items.iter().find_map(|item| card_in(item, depth + 1)),
        Value::Object(map) => {
            if is_card_type(map.get("@type")) {
                if let Some(card) = card_from(value) {
                    return Some(card);
                }
            }
            map.get("@graph").and_then(|graph| card_in(graph, depth + 1))
        }
        _ => None,
    }
}

fn is_card_type(kind: Option<&Value>) -> bool {
    match kind {
        Some(Value::String(kind)) => CARD_TYPES.contains(&kind.to_ascii_lowercase().as_str()),
        Some(Value::Array(kinds)) => kinds.iter().any(|k| is_card_type(Some(k))),
        _ => false,
    }
}

fn card_from(value: &Value) -> Option<LinkedData> {
    let title = text(value.get("name")).or_else(|| text(value.get("headline")));
    let description = text(value.get("description"));
    let image = picture(value.get("image"), 0).or_else(|| picture(value.get("thumbnailUrl"), 0));
    (title.is_some() || image.is_some()).then_some(LinkedData { title, description, image })
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.trim().to_string()).filter(|t| !t.is_empty()),
        Value::Array(items) => items.iter().find_map(|item| text(Some(item))),
        _ => None,
    }
}

fn picture(value: Option<&Value>, depth: usize) -> Option<String> {
    if depth > MAX_DEPTH {
        return None;
    }
    match value? {
        Value::String(link) => Some(link.trim().to_string()).filter(|l| !l.is_empty()),
        Value::Array(items) => items.iter().find_map(|item| picture(Some(item), depth + 1)),
        Value::Object(map) => picture(map.get("url").or_else(|| map.get("contentUrl")), depth + 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_product_block_names_the_product_and_its_picture() {
        let html = r#"<html><head><title>Shop</title></head><body>
            <script type="application/ld+json">{"@context":"https://schema.org","@type":"BreadcrumbList","itemListElement":[]}</script>
            <script type="application/ld+json">{"@context":"https://schema.org","@type":"Product","name":"Billy bookcase","description":"White, 80x28x202 cm","image":["https://shop.example/billy.jpg","https://shop.example/billy-2.jpg"],"offers":{"price":"79.99"}}</script>
            </body></html>"#;
        let found = linked_data(html);
        assert_eq!(found.title.as_deref(), Some("Billy bookcase"));
        assert_eq!(found.description.as_deref(), Some("White, 80x28x202 cm"));
        assert_eq!(found.image.as_deref(), Some("https://shop.example/billy.jpg"));
    }

    #[test]
    fn graphs_type_lists_and_picture_objects_are_understood() {
        let html = r#"<script type="application/ld+json">
            {"@context":"https://schema.org","@graph":[{"@type":"WebSite","name":"News"},{"@type":["NewsArticle","Article"],"headline":"Storm hits the coast","image":{"@type":"ImageObject","url":"https://news.example/storm.jpg"}}]}
            </script>"#;
        let found = linked_data(html);
        assert_eq!(found.title.as_deref(), Some("Storm hits the coast"));
        assert_eq!(found.image.as_deref(), Some("https://news.example/storm.jpg"));
    }

    #[test]
    fn broken_and_unrelated_blocks_give_nothing() {
        for html in [
            "",
            r#"<script type="application/ld+json">{not json</script>"#,
            r#"<script type="application/ld+json">{"@type":"Organization","name":"Shop","logo":"https://shop.example/logo.png"}</script>"#,
            r#"<script type="application/ld+json">{"@type":"Product"}</script>"#,
            r#"<script type="application/ld+json">{"@type":"Product","name":"never closed""#,
        ] {
            assert_eq!(linked_data(html), LinkedData::default(), "{html}");
        }
    }
}
