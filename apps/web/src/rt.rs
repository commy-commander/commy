use std::future::Future;

pub fn spawn_local(task: impl Future<Output = ()> + 'static) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(task);
    #[cfg(not(target_arch = "wasm32"))]
    drop(tokio::task::spawn_local(task));
}

pub fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|since| since.as_millis() as i64).unwrap_or(0)
}

pub fn random() -> f64 {
    rand::random::<f64>()
}
