use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use commy_core::{Identity, IdentityKey};
use commy_privacy::{
    ClaimedKeys, DeviceList, LocalDevice, OneTimeKey, Recipient, SignedDeviceList, ONE_TIME_KEYS_TO_PUBLISH,
};
use commy_sync::key_directory::{self, KeyAsk, KeyDirectoryError};
use commy_sync::wire::ErrorCode;
use commy_sync_server::config::Config;
use commy_sync_server::limits::Rate;
use commy_sync_server::store::Store;
use commy_sync_server::{serve, Service};

fn roomy() -> Config {
    let mut config = Config::from_env(|_| None).unwrap();
    let roomy = Rate { burst: 1_000.0, per_second: 1_000.0 };
    config.limits.key_publishes = roomy;
    config.limits.key_claims = roomy;
    config.limits.claims_per_account = roomy;
    config
}

static CREATING_DATABASES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn store_named(database: &str) -> Store {
    match std::env::var("SYNC_POSTGRES_TEST_URL") {
        Ok(url) => {
            let _one_at_a_time = CREATING_DATABASES.lock().await;
            Store::postgres(&format!("{}/{database}", url.trim_end_matches('/'))).await.unwrap()
        }
        Err(_) => Store::memory(),
    }
}

async fn start() -> (String, Arc<Service>) {
    start_on(store_named("commy_sync_keys").await, roomy()).await
}

async fn start_on(store: Store, config: Config) -> (String, Arc<Service>) {
    let service = Service::new(store, &config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, service.clone()));
    (format!("ws://{address}/sync"), service)
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

struct Person {
    identity: Identity,
    devices: Vec<LocalDevice>,
    list: SignedDeviceList,
}

impl Person {
    fn new(count: usize) -> Self {
        let identity = Identity::generate();
        let account = identity.public();
        let devices: Vec<LocalDevice> = (0..count).map(|_| LocalDevice::new()).collect();
        let mut list = DeviceList::first(account, devices[0].record(&account, now_ms()));
        for device in &devices[1..] {
            list = list.with_device(device.record(&account, now_ms()));
        }
        let list = list.sign(&identity).unwrap();
        Self { identity, devices, list }
    }

    fn account(&self) -> IdentityKey {
        self.identity.public()
    }

    fn upload(&mut self, index: usize, list: Option<SignedDeviceList>, keys: Vec<OneTimeKey>, at: i64) -> Vec<u8> {
        let account = self.account();
        self.devices[index].upload(&account, list, keys, at).unwrap().to_bytes().unwrap()
    }

    async fn publish(&mut self, url: &str, index: usize, count: usize) -> Result<u32, KeyDirectoryError> {
        let keys = self.devices[index].fresh_one_time_keys(count);
        let list = Some(self.list.clone());
        key_directory::publish(url, self.upload(index, list, keys, now_ms())).await
    }

    fn ask(&self) -> KeyAsk {
        KeyAsk { account: self.account().0, devices: self.devices.iter().map(|device| device.key().0).collect() }
    }
}

async fn claim(url: &str, person: &Person) -> Option<(SignedDeviceList, Vec<OneTimeKey>)> {
    let answers = key_directory::claim(url, &[person.ask()]).await.unwrap();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].account, person.account().0);
    let found = answers[0].found.as_ref()?;
    Some(ClaimedKeys::from_bytes(found).unwrap().checked(&person.account(), None).unwrap())
}

#[tokio::test]
async fn a_published_key_starts_a_private_conversation() {
    let (url, _) = start().await;
    let mut bob = Person::new(2);
    assert_eq!(bob.publish(&url, 0, 3).await, Ok(3));
    assert_eq!(bob.publish(&url, 1, 2).await, Ok(2));

    let mut alice = Person::new(1);
    let (list, keys) = claim(&url, &bob).await.expect("bob's keys");
    assert_eq!(list, bob.list);
    assert_eq!(keys.len(), 2);
    for key in &keys {
        alice.devices[0].start_session(&list, key).unwrap();
    }
    let to: Vec<Recipient> = bob.devices.iter().map(|device| Recipient { account: bob.account(), device: device.key() }).collect();
    let alice_account = alice.account();
    let envelope = alice.devices[0].seal(&alice_account, &to, b"found you").unwrap();
    let bob_account = bob.account();
    for device in &mut bob.devices {
        assert_eq!(device.open(&bob_account, &alice.list, &envelope).unwrap(), b"found you");
    }
}

#[tokio::test]
async fn each_key_is_handed_out_once_then_the_fallback_key() {
    let (url, _) = start().await;
    let mut bob = Person::new(1);
    let mut keys = bob.devices[0].fresh_one_time_keys(2);
    let fallback = bob.devices[0].fresh_fallback_key();
    keys.extend(fallback.clone());
    let upload = bob.upload(0, Some(bob.list.clone()), keys.clone(), now_ms());
    assert_eq!(key_directory::publish(&url, upload).await, Ok(2));

    let mut handed = Vec::new();
    for _ in 0..4 {
        let (_, mut claimed) = claim(&url, &bob).await.unwrap();
        assert_eq!(claimed.len(), 1);
        handed.push(claimed.remove(0));
    }
    assert!(!handed[0].fallback && !handed[1].fallback);
    assert_ne!(handed[0].key, handed[1].key);
    assert_eq!(handed[2], fallback[0]);
    assert_eq!(handed[3], fallback[0]);
}

#[tokio::test]
async fn a_device_without_keys_left_gets_no_key_but_the_list_still_comes() {
    let (url, _) = start().await;
    let mut bob = Person::new(1);
    assert_eq!(bob.publish(&url, 0, 1).await, Ok(1));
    assert_eq!(claim(&url, &bob).await.unwrap().1.len(), 1);
    let (list, keys) = claim(&url, &bob).await.unwrap();
    assert_eq!(list, bob.list);
    assert!(keys.is_empty());
}

#[tokio::test]
async fn an_unknown_account_has_nothing_to_find() {
    let (url, _) = start().await;
    let stranger = Person::new(1);
    assert!(claim(&url, &stranger).await.is_none());
}

#[tokio::test]
async fn a_replayed_or_forged_upload_is_refused() {
    let (url, _) = start().await;
    let mut bob = Person::new(1);
    let at = now_ms();
    let keys = bob.devices[0].fresh_one_time_keys(1);
    let upload = bob.upload(0, Some(bob.list.clone()), keys, at);
    assert_eq!(key_directory::publish(&url, upload.clone()).await, Ok(1));
    assert_eq!(key_directory::publish(&url, upload).await, Err(KeyDirectoryError::Refused(ErrorCode::Expired)));

    let old = bob.upload(0, None, Vec::new(), at - 60 * 60 * 1000);
    assert_eq!(key_directory::publish(&url, old).await, Err(KeyDirectoryError::Refused(ErrorCode::Expired)));

    let stranger = LocalDevice::new();
    let forged = stranger.upload(&bob.account(), None, Vec::new(), now_ms()).unwrap().to_bytes().unwrap();
    assert_eq!(key_directory::publish(&url, forged).await, Err(KeyDirectoryError::Refused(ErrorCode::BadSignature)));

    assert_eq!(key_directory::publish(&url, vec![1, 2, 3]).await, Err(KeyDirectoryError::Refused(ErrorCode::BadFrame)));
}

#[tokio::test]
async fn a_removed_device_loses_its_keys() {
    let (url, _) = start().await;
    let mut bob = Person::new(2);
    bob.publish(&url, 0, 2).await.unwrap();
    bob.publish(&url, 1, 2).await.unwrap();
    let removed = bob.devices[1].key();
    bob.list = bob.list.list.without_device(&removed).sign(&bob.identity).unwrap();
    bob.publish(&url, 0, 0).await.unwrap();

    let ask = KeyAsk { account: bob.account().0, devices: vec![bob.devices[0].key().0, removed.0] };
    let answers = key_directory::claim(&url, &[ask]).await.unwrap();
    let (list, keys) = ClaimedKeys::from_bytes(answers[0].found.as_ref().unwrap()).unwrap().checked(&bob.account(), None).unwrap();
    assert_eq!(list, bob.list);
    assert_eq!(keys.iter().map(|key| key.device).collect::<Vec<_>>(), vec![bob.devices[0].key()]);

    let fresh = bob.devices[1].fresh_one_time_keys(1);
    let late = bob.upload(1, None, fresh, now_ms());
    assert_eq!(key_directory::publish(&url, late).await, Err(KeyDirectoryError::Refused(ErrorCode::BadSignature)));
}

#[tokio::test]
async fn an_older_device_list_does_not_replace_a_newer_one() {
    let (url, _) = start().await;
    let mut bob = Person::new(2);
    let first = bob.list.clone();
    bob.list = bob.list.list.without_device(&bob.devices[1].key()).sign(&bob.identity).unwrap();
    bob.publish(&url, 0, 1).await.unwrap();
    let stale = bob.upload(0, Some(first), Vec::new(), now_ms() + 1);
    assert_eq!(key_directory::publish(&url, stale).await, Err(KeyDirectoryError::Refused(ErrorCode::BadSignature)));
    assert_eq!(claim(&url, &bob).await.unwrap().0, bob.list);
}

#[tokio::test]
async fn a_device_holds_at_most_the_published_number_of_keys() {
    let (url, _) = start().await;
    let mut bob = Person::new(1);
    assert_eq!(bob.publish(&url, 0, ONE_TIME_KEYS_TO_PUBLISH).await, Ok(ONE_TIME_KEYS_TO_PUBLISH as u32));
    let more = bob.devices[0].fresh_one_time_keys(10);
    let upload = bob.upload(0, None, more, now_ms() + 1);
    assert_eq!(key_directory::publish(&url, upload).await, Ok(ONE_TIME_KEYS_TO_PUBLISH as u32));
}

#[tokio::test]
async fn a_claim_for_a_device_off_the_list_gets_nothing_for_it() {
    let (url, _) = start().await;
    let mut bob = Person::new(1);
    bob.publish(&url, 0, 2).await.unwrap();
    let ask = KeyAsk { account: bob.account().0, devices: vec![LocalDevice::new().key().0] };
    let answers = key_directory::claim(&url, &[ask]).await.unwrap();
    let (_, keys) = ClaimedKeys::from_bytes(answers[0].found.as_ref().unwrap()).unwrap().checked(&bob.account(), None).unwrap();
    assert!(keys.is_empty());
    assert_eq!(claim(&url, &bob).await.unwrap().1.len(), 1);
}

#[tokio::test]
async fn devices_not_seen_for_months_are_forgotten() {
    let (url, service) = start_on(store_named("commy_sync_keys_pruning").await, roomy()).await;
    let mut bob = Person::new(1);
    bob.publish(&url, 0, 2).await.unwrap();
    assert_eq!(service.store.prune_device_keys(now_ms() - 1_000_000).await.unwrap(), 0);
    assert_eq!(service.store.prune_device_keys(now_ms() + 1_000).await.unwrap(), 1);
    assert!(claim(&url, &bob).await.is_none());
}

#[tokio::test]
async fn claims_for_one_account_are_limited() {
    let mut config = roomy();
    config.limits.claims_per_account = Rate { burst: 2.0, per_second: 0.001 };
    let (url, _) = start_on(Store::memory(), config).await;

    let bob = Person::new(1);
    let asks = vec![bob.ask(), bob.ask(), bob.ask()];
    assert_eq!(key_directory::claim(&url, &asks).await, Err(KeyDirectoryError::Refused(ErrorCode::RateLimited)));
    let other = Person::new(1);
    assert!(key_directory::claim(&url, &[other.ask()]).await.is_ok());
}
