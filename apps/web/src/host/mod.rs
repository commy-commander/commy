use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
pub mod browser;

pub type Pending<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreachable;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StorageAnswer {
    pub status: u16,
    pub body: Option<Vec<u8>>,
}

pub trait Platform {
    fn request<'a>(&'a self, method: &'a str, path: &'a str, body: Option<String>) -> Pending<'a, Result<Option<String>, Unreachable>>;
    fn fetch_bytes<'a>(&'a self, url: &'a str, wait_ms: Option<u32>) -> Pending<'a, Result<Option<Vec<u8>>, Unreachable>>;
    fn put_bytes<'a>(&'a self, url: &'a str, body: &'a [u8], wait_ms: Option<u32>) -> Pending<'a, Result<bool, Unreachable>>;
    fn storage_request<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a str,
        body: &'a [u8],
        wait_ms: u32,
    ) -> Pending<'a, Result<Option<StorageAnswer>, Unreachable>>;
    fn load(&self, key: &str) -> Option<String>;
    fn save(&self, key: &str, value: &str);
    fn remove(&self, key: &str);
    fn emit(&self, event: &str, payload: &str);
    fn copy_load(&self) -> Pending<'_, Result<Option<String>, Unreachable>>;
    fn copy_write<'a>(&'a self, changes: &'a str) -> Pending<'a, Result<bool, Unreachable>>;
    fn copy_clear(&self) -> Pending<'_, Result<(), Unreachable>>;
    fn start_voice(&self) -> Pending<'_, Result<bool, Unreachable>>;
    fn stop_voice(&self);
    fn hold_devices(&self, mic: bool, speaker: bool);
    fn play_voice(&self, peer: &str, pcm: &[i16]);
}

#[derive(Clone)]
pub struct Host(Rc<dyn Platform>);

impl Host {
    pub fn new(platform: impl Platform + 'static) -> Host {
        Host(Rc::new(platform))
    }

    pub async fn request(&self, method: &str, path: &str, body: Option<String>) -> Result<Option<String>, Unreachable> {
        self.0.request(method, path, body).await
    }

    pub async fn fetch_bytes(&self, url: &str) -> Result<Option<Vec<u8>>, Unreachable> {
        self.0.fetch_bytes(url, None).await
    }

    pub async fn fetch_bytes_within(&self, url: &str, wait_ms: u32) -> Result<Option<Vec<u8>>, Unreachable> {
        self.0.fetch_bytes(url, Some(wait_ms)).await
    }

    pub async fn put_bytes(&self, url: &str, body: &[u8]) -> Result<bool, Unreachable> {
        self.0.put_bytes(url, body, None).await
    }

    pub async fn put_bytes_within(&self, url: &str, body: &[u8], wait_ms: u32) -> Result<bool, Unreachable> {
        self.0.put_bytes(url, body, Some(wait_ms)).await
    }

    pub async fn storage_request(
        &self,
        method: &str,
        url: &str,
        headers: &str,
        body: &[u8],
        wait_ms: u32,
    ) -> Result<Option<StorageAnswer>, Unreachable> {
        self.0.storage_request(method, url, headers, body, wait_ms).await
    }

    pub fn load(&self, key: &str) -> Option<String> {
        self.0.load(key)
    }

    pub fn save(&self, key: &str, value: &str) {
        self.0.save(key, value)
    }

    pub fn remove(&self, key: &str) {
        self.0.remove(key)
    }

    pub fn emit(&self, event: &str, payload: &str) {
        self.0.emit(event, payload)
    }

    pub async fn copy_load(&self) -> Result<Option<String>, Unreachable> {
        self.0.copy_load().await
    }

    pub async fn copy_write(&self, changes: &str) -> Result<bool, Unreachable> {
        self.0.copy_write(changes).await
    }

    pub async fn copy_clear(&self) -> Result<(), Unreachable> {
        self.0.copy_clear().await
    }

    pub async fn start_voice(&self) -> Result<bool, Unreachable> {
        self.0.start_voice().await
    }

    pub fn stop_voice(&self) {
        self.0.stop_voice()
    }

    pub fn hold_devices(&self, need: commy_view::calls::DeviceNeed) {
        self.0.hold_devices(need.mic, need.speaker)
    }

    pub fn play_voice(&self, peer: &str, pcm: &[i16]) {
        self.0.play_voice(peer, pcm)
    }
}
