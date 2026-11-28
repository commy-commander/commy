const UNRESERVED: &[u8] = b"-_.~";

pub fn component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || UNRESERVED.contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn query(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(name, value)| format!("{}={}", component(name), component(value))).collect::<Vec<_>>().join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_keep_only_unreserved_characters() {
        assert_eq!(component("Night Train/2"), "Night%20Train%2F2");
        assert_eq!(component("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(component("é"), "%C3%A9");
    }

    #[test]
    fn queries_join_encoded_pairs() {
        assert_eq!(query(&[("path", "/library/metadata/7"), ("x", "1 2")]), "path=%2Flibrary%2Fmetadata%2F7&x=1%202");
        assert_eq!(query(&[]), "");
    }
}
