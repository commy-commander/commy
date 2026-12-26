use crate::lock_or_recover::LockOrRecover;
use crate::state::{App, VoiceSettings};
use commy_audio::your_voice::{SpeechClock, VoicePrint, YourVoiceGate};
use commy_audio::VoiceProcessor;
use commy_media::InputHandle;
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub const PRINT_FILE: &str = "your-voice.print";
pub const LONGEST_RECORDING: Duration = Duration::from_secs(90);
const FRAMES_PER_SECOND: usize = 100;
const STOP_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct YourVoiceStatus {
    pub learned: bool,
    pub on: bool,
}

pub struct PrintRecorder {
    mic: Option<InputHandle>,
    heard: JoinHandle<Vec<f32>>,
    speech_centis: Arc<AtomicU32>,
}

impl PrintRecorder {
    pub fn start(voice: &VoiceSettings) -> anyhow::Result<Self> {
        let mut processor = VoiceProcessor::new();
        processor.set_echo_cancellation(false);
        processor.set_noise_cancellation(false);
        processor.set_auto_level(false);
        processor.set_input_gain(voice.input_gain);
        let (tx, rx) = mpsc::unbounded_channel::<Vec<i16>>();
        let mic = commy_media::start_microphone(Arc::new(Mutex::new(processor)), tx, voice.input_device.clone())?;
        let speech_centis = Arc::new(AtomicU32::new(0));
        Ok(Self { mic: Some(mic), heard: tokio::spawn(collect(rx, speech_centis.clone())), speech_centis })
    }

    pub fn speech_seconds(&self) -> f32 {
        self.speech_centis.load(Ordering::Relaxed) as f32 / 100.0
    }

    pub async fn stop(mut self) -> anyhow::Result<Vec<f32>> {
        drop(self.mic.take());
        Ok(tokio::time::timeout(STOP_GRACE, self.heard).await??)
    }
}

async fn collect(mut frames: mpsc::UnboundedReceiver<Vec<i16>>, speech_centis: Arc<AtomicU32>) -> Vec<f32> {
    let limit = LONGEST_RECORDING.as_secs() as usize * FRAMES_PER_SECOND * commy_audio::FRAME_SIZE;
    let mut heard = Vec::with_capacity(limit / 3);
    let mut clock = SpeechClock::default();
    while let Some(pcm) = frames.recv().await {
        if heard.len() < limit {
            let start = heard.len();
            heard.extend(pcm.iter().map(|s| f32::from(*s) / 32768.0));
            clock.listen(&heard[start..]);
            speech_centis.store((clock.speech_seconds() * 100.0) as u32, Ordering::Relaxed);
        }
    }
    heard
}

pub fn load(dir: &Path) -> Option<VoicePrint> {
    let bytes = commy_core::at_rest::read(&dir.join(PRINT_FILE)).ok()?;
    VoicePrint::from_bytes(&bytes)
}

pub fn save(dir: &Path, print: &VoicePrint) -> std::io::Result<()> {
    crate::persist::write_secret(&dir.join(PRINT_FILE), &print.to_bytes())
}

pub fn delete(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(dir.join(PRINT_FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn status(app: &App) -> YourVoiceStatus {
    let learned = app.data_dir().is_some_and(|dir| dir.join(PRINT_FILE).exists());
    YourVoiceStatus { learned, on: learned && app.voice.lock_or_recover().your_voice_only }
}

pub fn apply(app: &App) {
    let wanted = app.voice.lock_or_recover().your_voice_only;
    let print = wanted.then(|| app.data_dir().and_then(|dir| load(dir))).flatten();
    if wanted && print.is_none() {
        tracing::warn!("only my voice is on but no voice print is stored on this device");
    }
    app.processor.lock_or_recover().set_your_voice(print.map(YourVoiceGate::new));
}

pub fn learn(heard: &[f32]) -> Result<VoicePrint, String> {
    VoicePrint::enrol(heard).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_print_is_stored_read_back_and_deleted() {
        let dir = std::env::temp_dir().join(format!("commy-your-voice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).is_none());
        let print = VoicePrint::from_bytes(&sample_print_bytes()).unwrap();
        save(&dir, &print).unwrap();
        let stored = commy_core::at_rest::read(&dir.join(PRINT_FILE)).unwrap();
        assert_eq!(stored, print.to_bytes());
        assert!(load(&dir).is_some());
        delete(&dir).unwrap();
        assert!(load(&dir).is_none());
        delete(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_print_is_sealed_with_this_device_s_account_files() {
        assert!(crate::account_folder::SEALED_FILES.contains(&PRINT_FILE));
    }

    fn sample_print_bytes() -> Vec<u8> {
        let mut bytes = b"CVP1".to_vec();
        for i in 0..512 {
            bytes.extend_from_slice(&(((i % 7) as f32) - 3.0).to_le_bytes());
        }
        bytes
    }
}
