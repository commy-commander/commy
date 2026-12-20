use std::sync::Arc;
use std::thread;

use commy_web_client::host::{Host, Pending, Platform, StorageAnswer, Unreachable};
use commy_web_client::session::Session;
use tokio::sync::{mpsc, oneshot};

uniffi::setup_scaffolding!();

const CORE_STACK: usize = 64 * 1024 * 1024;
const APPLE_TV: &str = "Apple TV";

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum TvError {
    #[error("{reason}")]
    Refused { reason: String },
    #[error("the Commy core stopped")]
    Stopped,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TvStorageAnswer {
    pub status: u16,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum TvHostError {
    #[error("unreachable")]
    Unreachable,
}

impl From<uniffi::UnexpectedUniFFICallbackError> for TvHostError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        TvHostError::Unreachable
    }
}

#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait TvHost: Send + Sync {
    async fn request(&self, method: String, path: String, body: Option<String>) -> Result<Option<String>, TvHostError>;
    async fn fetch_bytes(&self, url: String, wait_ms: Option<u32>) -> Result<Option<Vec<u8>>, TvHostError>;
    async fn put_bytes(&self, url: String, body: Vec<u8>, wait_ms: Option<u32>) -> Result<bool, TvHostError>;
    async fn storage_request(
        &self,
        method: String,
        url: String,
        headers: String,
        body: Vec<u8>,
        wait_ms: u32,
    ) -> Result<Option<TvStorageAnswer>, TvHostError>;
    fn load(&self, key: String) -> Option<String>;
    fn save(&self, key: String, value: String);
    fn remove(&self, key: String);
    fn emit(&self, event: String, payload: String);
    async fn copy_load(&self) -> Result<Option<String>, TvHostError>;
    async fn copy_write(&self, changes: String) -> Result<bool, TvHostError>;
    async fn copy_clear(&self) -> Result<(), TvHostError>;
    async fn start_voice(&self) -> Result<bool, TvHostError>;
    fn stop_voice(&self);
    fn play_voice(&self, peer: String, pcm: Vec<i16>);
}

struct Bridge(Arc<dyn TvHost>);

fn reached<T>(answer: Result<T, TvHostError>) -> Result<T, Unreachable> {
    answer.map_err(|_| Unreachable)
}

impl Platform for Bridge {
    fn request<'a>(&'a self, method: &'a str, path: &'a str, body: Option<String>) -> Pending<'a, Result<Option<String>, Unreachable>> {
        Box::pin(async move { reached(self.0.request(method.into(), path.into(), body).await) })
    }

    fn fetch_bytes<'a>(&'a self, url: &'a str, wait_ms: Option<u32>) -> Pending<'a, Result<Option<Vec<u8>>, Unreachable>> {
        Box::pin(async move { reached(self.0.fetch_bytes(url.into(), wait_ms).await) })
    }

    fn put_bytes<'a>(&'a self, url: &'a str, body: &'a [u8], wait_ms: Option<u32>) -> Pending<'a, Result<bool, Unreachable>> {
        Box::pin(async move { reached(self.0.put_bytes(url.into(), body.to_vec(), wait_ms).await) })
    }

    fn storage_request<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a str,
        body: &'a [u8],
        wait_ms: u32,
    ) -> Pending<'a, Result<Option<StorageAnswer>, Unreachable>> {
        Box::pin(async move {
            let answer = self.0.storage_request(method.into(), url.into(), headers.into(), body.to_vec(), wait_ms).await;
            reached(answer).map(|answer| answer.map(|answer| StorageAnswer { status: answer.status, body: answer.body }))
        })
    }

    fn load(&self, key: &str) -> Option<String> {
        self.0.load(key.into())
    }

    fn save(&self, key: &str, value: &str) {
        self.0.save(key.into(), value.into())
    }

    fn remove(&self, key: &str) {
        self.0.remove(key.into())
    }

    fn emit(&self, event: &str, payload: &str) {
        self.0.emit(event.into(), payload.into())
    }

    fn copy_load(&self) -> Pending<'_, Result<Option<String>, Unreachable>> {
        Box::pin(async move { reached(self.0.copy_load().await) })
    }

    fn copy_write<'a>(&'a self, changes: &'a str) -> Pending<'a, Result<bool, Unreachable>> {
        Box::pin(async move { reached(self.0.copy_write(changes.into()).await) })
    }

    fn copy_clear(&self) -> Pending<'_, Result<(), Unreachable>> {
        Box::pin(async move { reached(self.0.copy_clear().await) })
    }

    fn start_voice(&self) -> Pending<'_, Result<bool, Unreachable>> {
        Box::pin(async move { reached(self.0.start_voice().await) })
    }

    fn stop_voice(&self) {
        self.0.stop_voice()
    }

    fn hold_devices(&self, _mic: bool, _speaker: bool) {}

    fn play_voice(&self, peer: &str, pcm: &[i16]) {
        self.0.play_voice(peer.into(), pcm.to_vec())
    }
}

enum Job {
    Invoke { cmd: String, args: String, answer: oneshot::Sender<Result<String, String>> },
    VoiceFrame(Vec<i16>),
}

#[derive(uniffi::Object)]
pub struct TvClient {
    jobs: mpsc::UnboundedSender<Job>,
}

#[uniffi::export]
impl TvClient {
    #[uniffi::constructor]
    pub fn new(host: Arc<dyn TvHost>, origin: String, relays: Option<String>) -> Arc<Self> {
        Self::named(host, origin, relays, APPLE_TV.into())
    }

    #[uniffi::constructor]
    pub fn named(host: Arc<dyn TvHost>, origin: String, relays: Option<String>, device: String) -> Arc<Self> {
        let (jobs, inbox) = mpsc::unbounded_channel();
        thread::Builder::new()
            .name("commy-core".into())
            .stack_size(CORE_STACK)
            .spawn(move || run_core(Bridge(host), origin, relays, device, inbox))
            .expect("the Commy core thread starts");
        Arc::new(TvClient { jobs })
    }

    pub async fn invoke(&self, cmd: String, args: String) -> Result<String, TvError> {
        let (answer, reply) = oneshot::channel();
        self.jobs.send(Job::Invoke { cmd, args, answer }).map_err(|_| TvError::Stopped)?;
        reply.await.map_err(|_| TvError::Stopped)?.map_err(|reason| TvError::Refused { reason })
    }

    pub fn voice_frame(&self, pcm: Vec<i16>) {
        let _ = self.jobs.send(Job::VoiceFrame(pcm));
    }
}

fn run_core(bridge: Bridge, origin: String, relays: Option<String>, device: String, mut inbox: mpsc::UnboundedReceiver<Job>) {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("the Commy core runtime starts");
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async move {
        let session = Session::named(Host::new(bridge), origin, relays, &device);
        while let Some(job) = inbox.recv().await {
            match job {
                Job::Invoke { cmd, args, answer } => {
                    let session = session.clone();
                    tokio::task::spawn_local(async move {
                        let result = Box::pin(session.invoke(&cmd, &args)).await.map(|value| value.to_string());
                        let _ = answer.send(result);
                    });
                }
                Job::VoiceFrame(pcm) => session.voice_frame(&pcm),
            }
        }
    });
}
