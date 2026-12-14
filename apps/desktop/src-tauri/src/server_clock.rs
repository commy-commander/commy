use serde_json::{json, Value};

#[tauri::command]
pub fn server_clock() -> Value {
    json!({ "offset": commy_sync::server_clock::offset_from(chrono::Utc::now().timestamp_millis()) })
}
