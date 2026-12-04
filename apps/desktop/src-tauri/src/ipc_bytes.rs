use base64::Engine;
use std::borrow::Cow;

pub fn body_bytes(body: &tauri::ipc::InvokeBody) -> Option<Cow<'_, [u8]>> {
    match body {
        tauri::ipc::InvokeBody::Raw(bytes) => Some(Cow::Borrowed(bytes.as_slice())),
        tauri::ipc::InvokeBody::Json(serde_json::Value::String(text)) => base64::engine::general_purpose::STANDARD.decode(text).ok().map(Cow::Owned),
        tauri::ipc::InvokeBody::Json(serde_json::Value::Array(numbers)) => numbers
            .iter()
            .map(|number| number.as_u64().and_then(|byte| u8::try_from(byte).ok()))
            .collect::<Option<Vec<u8>>>()
            .map(Cow::Owned),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::ipc::InvokeBody;

    const ONE: [u8; 4] = [0, 0, 128, 63];

    #[test]
    fn bytes_are_read_whether_they_come_whole_as_text_or_as_a_list_of_numbers() {
        assert_eq!(body_bytes(&InvokeBody::Raw(ONE.to_vec())).as_deref(), Some(&ONE[..]));
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!("AACAPw=="))).as_deref(), Some(&ONE[..]));
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!(ONE))).as_deref(), Some(&ONE[..]));
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!(""))).as_deref(), Some(&[][..]));
    }

    #[test]
    fn anything_else_is_refused() {
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!("not base64!"))), None);
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!([0, 256]))), None);
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!([0.5]))), None);
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!({ "sound": [0] }))), None);
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::Value::Null)), None);
    }
}
