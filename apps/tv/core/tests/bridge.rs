use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use commy_tv::{TvClient, TvError, TvHost, TvHostError, TvStorageAnswer};

#[derive(Default)]
struct OfflineTv {
    saved: Mutex<HashMap<String, String>>,
    asked: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl TvHost for OfflineTv {
    async fn request(&self, method: String, path: String, _body: Option<String>) -> Result<Option<String>, TvHostError> {
        self.asked.lock().unwrap().push(format!("{method} {path}"));
        Err(TvHostError::Unreachable)
    }

    async fn fetch_bytes(&self, _url: String, _wait_ms: Option<u32>) -> Result<Option<Vec<u8>>, TvHostError> {
        Err(TvHostError::Unreachable)
    }

    async fn put_bytes(&self, _url: String, _body: Vec<u8>, _wait_ms: Option<u32>) -> Result<bool, TvHostError> {
        Err(TvHostError::Unreachable)
    }

    async fn storage_request(
        &self,
        _method: String,
        _url: String,
        _headers: String,
        _body: Vec<u8>,
        _wait_ms: u32,
    ) -> Result<Option<TvStorageAnswer>, TvHostError> {
        Err(TvHostError::Unreachable)
    }

    fn load(&self, key: String) -> Option<String> {
        self.saved.lock().unwrap().get(&key).cloned()
    }

    fn save(&self, key: String, value: String) {
        self.saved.lock().unwrap().insert(key, value);
    }

    fn remove(&self, key: String) {
        self.saved.lock().unwrap().remove(&key);
    }

    fn emit(&self, _event: String, _payload: String) {}

    async fn copy_load(&self) -> Result<Option<String>, TvHostError> {
        Ok(None)
    }

    async fn copy_write(&self, _changes: String) -> Result<bool, TvHostError> {
        Ok(false)
    }

    async fn copy_clear(&self) -> Result<(), TvHostError> {
        Ok(())
    }

    async fn start_voice(&self) -> Result<bool, TvHostError> {
        Ok(false)
    }

    fn stop_voice(&self) {}

    fn play_voice(&self, _peer: String, _pcm: Vec<i16>) {}
}

fn client_with(host: Arc<OfflineTv>) -> Arc<TvClient> {
    TvClient::new(host, "https://commy.example".into(), None)
}

#[tokio::test]
async fn an_unreachable_account_server_is_reported_not_hung() {
    let host = Arc::new(OfflineTv::default());
    let client = client_with(host.clone());
    let answer = client.invoke("account_status".into(), "{}".into()).await;
    match answer {
        Err(TvError::Refused { message }) => assert!(message.contains("account server"), "{message}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(host.asked.lock().unwrap().iter().any(|asked| asked.starts_with("GET ")));
}

#[tokio::test]
async fn a_signed_out_tv_lists_no_servers() {
    let client = client_with(Arc::new(OfflineTv::default()));
    let listed = client.invoke("list_servers".into(), "{}".into()).await.expect("listing works offline");
    assert_eq!(listed, "[]");
}

#[tokio::test]
async fn unknown_commands_are_refused_by_the_core() {
    let client = client_with(Arc::new(OfflineTv::default()));
    assert!(matches!(client.invoke("no_such_command".into(), "{}".into()).await, Err(TvError::Refused { .. })));
}
