use wasm_bindgen::prelude::*;

use super::{Pending, Platform, StorageAnswer, Unreachable};

#[wasm_bindgen]
extern "C" {
    pub type JsHost;

    #[wasm_bindgen(method, catch)]
    async fn request(this: &JsHost, method: &str, path: &str, body: Option<String>) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = fetchBytes)]
    async fn fetch_bytes(this: &JsHost, url: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = fetchBytes)]
    async fn fetch_bytes_within(this: &JsHost, url: &str, wait_ms: u32) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = putBytes)]
    async fn put_bytes(this: &JsHost, url: &str, body: &[u8]) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = putBytes)]
    async fn put_bytes_within(this: &JsHost, url: &str, body: &[u8], wait_ms: u32) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = storageRequest)]
    async fn storage_request(this: &JsHost, method: &str, url: &str, headers: &str, body: &[u8], wait_ms: u32) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method)]
    fn load(this: &JsHost, key: &str) -> Option<String>;

    #[wasm_bindgen(method)]
    fn save(this: &JsHost, key: &str, value: &str);

    #[wasm_bindgen(method)]
    fn remove(this: &JsHost, key: &str);

    #[wasm_bindgen(method)]
    fn emit(this: &JsHost, event: &str, payload: &str);

    #[wasm_bindgen(method, catch, js_name = copyLoad)]
    async fn copy_load(this: &JsHost) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = copyWrite)]
    async fn copy_write(this: &JsHost, changes: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = copyClear)]
    async fn copy_clear(this: &JsHost) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch, js_name = startVoice)]
    async fn start_voice(this: &JsHost) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, js_name = stopVoice)]
    fn stop_voice(this: &JsHost);

    #[wasm_bindgen(method, js_name = holdDevices)]
    fn hold_devices(this: &JsHost, mic: bool, speaker: bool);

    #[wasm_bindgen(method, js_name = playVoice)]
    fn play_voice(this: &JsHost, peer: &str, pcm: &[i16]);
}

fn present(value: &JsValue) -> bool {
    !value.is_null() && !value.is_undefined()
}

fn bytes_of(value: JsValue) -> Option<Vec<u8>> {
    present(&value).then(|| js_sys::Uint8Array::new(&value).to_vec())
}

fn field(value: &JsValue, name: &str) -> JsValue {
    js_sys::Reflect::get(value, &JsValue::from_str(name)).unwrap_or(JsValue::NULL)
}

fn storage_answer_of(value: JsValue) -> Option<StorageAnswer> {
    if !present(&value) {
        return None;
    }
    let status = field(&value, "status").as_f64().unwrap_or(0.0) as u16;
    Some(StorageAnswer { status, body: bytes_of(field(&value, "body")) })
}

fn reached(answer: Result<JsValue, JsValue>) -> Result<JsValue, Unreachable> {
    answer.map_err(|_| Unreachable)
}

impl Platform for JsHost {
    fn request<'a>(&'a self, method: &'a str, path: &'a str, body: Option<String>) -> Pending<'a, Result<Option<String>, Unreachable>> {
        Box::pin(async move { reached(JsHost::request(self, method, path, body).await).map(|value| value.as_string()) })
    }

    fn fetch_bytes<'a>(&'a self, url: &'a str, wait_ms: Option<u32>) -> Pending<'a, Result<Option<Vec<u8>>, Unreachable>> {
        Box::pin(async move {
            let answer = match wait_ms {
                Some(wait_ms) => JsHost::fetch_bytes_within(self, url, wait_ms).await,
                None => JsHost::fetch_bytes(self, url).await,
            };
            reached(answer).map(bytes_of)
        })
    }

    fn put_bytes<'a>(&'a self, url: &'a str, body: &'a [u8], wait_ms: Option<u32>) -> Pending<'a, Result<bool, Unreachable>> {
        Box::pin(async move {
            let answer = match wait_ms {
                Some(wait_ms) => JsHost::put_bytes_within(self, url, body, wait_ms).await,
                None => JsHost::put_bytes(self, url, body).await,
            };
            reached(answer).map(|value| value.as_bool().unwrap_or(false))
        })
    }

    fn storage_request<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a str,
        body: &'a [u8],
        wait_ms: u32,
    ) -> Pending<'a, Result<Option<StorageAnswer>, Unreachable>> {
        Box::pin(async move { reached(JsHost::storage_request(self, method, url, headers, body, wait_ms).await).map(storage_answer_of) })
    }

    fn load(&self, key: &str) -> Option<String> {
        JsHost::load(self, key)
    }

    fn save(&self, key: &str, value: &str) {
        JsHost::save(self, key, value)
    }

    fn remove(&self, key: &str) {
        JsHost::remove(self, key)
    }

    fn emit(&self, event: &str, payload: &str) {
        JsHost::emit(self, event, payload)
    }

    fn copy_load(&self) -> Pending<'_, Result<Option<String>, Unreachable>> {
        Box::pin(async move { reached(JsHost::copy_load(self).await).map(|value| value.as_string()) })
    }

    fn copy_write<'a>(&'a self, changes: &'a str) -> Pending<'a, Result<bool, Unreachable>> {
        Box::pin(async move { reached(JsHost::copy_write(self, changes).await).map(|value| value.as_bool() == Some(true)) })
    }

    fn copy_clear(&self) -> Pending<'_, Result<(), Unreachable>> {
        Box::pin(async move { reached(JsHost::copy_clear(self).await).map(|_| ()) })
    }

    fn start_voice(&self) -> Pending<'_, Result<bool, Unreachable>> {
        Box::pin(async move { reached(JsHost::start_voice(self).await).map(|value| value.as_bool().unwrap_or(false)) })
    }

    fn stop_voice(&self) {
        JsHost::stop_voice(self)
    }

    fn hold_devices(&self, mic: bool, speaker: bool) {
        JsHost::hold_devices(self, mic, speaker)
    }

    fn play_voice(&self, peer: &str, pcm: &[i16]) {
        JsHost::play_voice(self, peer, pcm)
    }
}
