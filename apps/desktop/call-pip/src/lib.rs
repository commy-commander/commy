use serde_json::Value;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime};

pub struct CallPip<R: Runtime>(
    #[cfg(target_os = "ios")] tauri::plugin::PluginHandle<R>,
    std::marker::PhantomData<fn() -> R>,
);

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_commy_call_pip);

#[cfg(target_os = "ios")]
extern "C" {
    fn commy_call_pip_partner_frame(bytes: *const u8, len: usize);
    fn commy_call_pip_set_sink(sink: extern "C" fn(*const u8, usize, u32, u32));
}

type OwnFrames = Box<dyn Fn(Vec<u8>, u32, u32) + Send + Sync>;

static OWN_FRAMES: std::sync::OnceLock<OwnFrames> = std::sync::OnceLock::new();

pub const MAX_OWN_FRAME_BYTES: usize = 400 * 1024;

pub fn own_frame_ok(jpeg: &[u8]) -> bool {
    !jpeg.is_empty() && jpeg.len() <= MAX_OWN_FRAME_BYTES && jpeg.starts_with(&[0xff, 0xd8, 0xff])
}

#[cfg(target_os = "ios")]
extern "C" fn own_frame(bytes: *const u8, len: usize, width: u32, height: u32) {
    if bytes.is_null() || len == 0 || len > MAX_OWN_FRAME_BYTES {
        return;
    }
    let jpeg = unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec();
    if !own_frame_ok(&jpeg) {
        return;
    }
    if let Some(sink) = OWN_FRAMES.get() {
        sink(jpeg, width.min(4096), height.min(4096));
    }
}

pub fn on_own_frame(sink: impl Fn(Vec<u8>, u32, u32) + Send + Sync + 'static) {
    let _ = OWN_FRAMES.set(Box::new(sink));
    #[cfg(target_os = "ios")]
    unsafe {
        commy_call_pip_set_sink(own_frame);
    }
}

pub fn partner_frame(jpeg: &[u8]) {
    #[cfg(target_os = "ios")]
    if !jpeg.is_empty() {
        unsafe { commy_call_pip_partner_frame(jpeg.as_ptr(), jpeg.len()) }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = jpeg;
}

impl<R: Runtime> CallPip<R> {
    #[cfg(target_os = "ios")]
    pub fn run(&self, command: &str, args: Value) -> Result<Value, String> {
        self.0.run_mobile_plugin(command, args).map_err(|e| e.to_string())
    }

    #[cfg(not(target_os = "ios"))]
    pub fn run(&self, _command: &str, _args: Value) -> Result<Value, String> {
        Err("The floating call window is only in the iPhone app".into())
    }
}

pub trait CallPipExt<R: Runtime> {
    fn call_pip(&self) -> &CallPip<R>;
}

impl<R: Runtime, T: Manager<R>> CallPipExt<R> for T {
    fn call_pip(&self) -> &CallPip<R> {
        self.state::<CallPip<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("commy-call-pip")
        .setup(|app, _api| {
            #[cfg(target_os = "ios")]
            app.manage(CallPip(_api.register_ios_plugin(init_plugin_commy_call_pip)?, std::marker::PhantomData));
            #[cfg(not(target_os = "ios"))]
            app.manage(CallPip::<R>(std::marker::PhantomData));
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_jpeg_under_the_cap_is_sent_on() {
        assert!(own_frame_ok(&[0xff, 0xd8, 0xff, 0xe0, 1]));
        assert!(!own_frame_ok(&[]));
        assert!(!own_frame_ok(&[0x89, 0x50, 0x4e, 0x47]));
        let mut big = vec![0xff, 0xd8, 0xff];
        big.resize(MAX_OWN_FRAME_BYTES + 1, 0);
        assert!(!own_frame_ok(&big));
    }
}
