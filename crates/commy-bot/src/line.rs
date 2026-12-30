use crate::player::{to_pcm16, Resampler, FRAME, MAX_VOLUME};
use commy_audio::codec::{ArrivalOrderDecoder, VoiceEncoder};
use commy_audio::{FRAME_SIZE, SAMPLE_RATE};
use commy_net::media::TalkOver;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use tokio::sync::mpsc::{Receiver, Sender};
use tokio::time::Instant;

pub const LINE_RATE: u32 = 24_000;
pub const FRAMES_WAITING: usize = 500;
const PAUSE_AFTER: Duration = Duration::from_millis(80);
const PAUSE_STEP: Duration = Duration::from_millis(20);
const PAUSE_HEARD_FOR: Duration = Duration::from_millis(1500);
const FIRST_WORDS: usize = FRAME_SIZE * 6;
const MOST_UNSAID: usize = SAMPLE_RATE as usize * 120;

pub type Chat = Box<dyn FnOnce(VoiceLine) -> Pin<Box<dyn Future<Output = Option<TalkOver>> + Send>> + Send>;

pub type Packet = (u32, Vec<u8>);

pub struct VoiceLine {
    packets: Receiver<Packet>,
    decoder: ArrivalOrderDecoder,
    last_packet: Option<Instant>,
    next_pause: Option<Instant>,
    mouth: Arc<Mutex<Unsaid>>,
}

impl VoiceLine {
    pub fn open(send: impl FnMut(Vec<u8>) + Send + 'static) -> (Sender<Packet>, Self) {
        let (hear, packets) = tokio::sync::mpsc::channel(FRAMES_WAITING);
        let mouth = Arc::new(Mutex::new(Unsaid::default()));
        tokio::spawn(speak(Arc::downgrade(&mouth), send));
        (hear, Self { packets, decoder: ArrivalOrderDecoder::new(), last_packet: None, next_pause: None, mouth })
    }

    pub async fn hear(&mut self) -> Option<Vec<i16>> {
        let heard = match self.next_pause {
            None => self.packets.recv().await,
            Some(at) => match tokio::time::timeout_at(at, self.packets.recv()).await {
                Ok(heard) => heard,
                Err(_) => return Some(self.pause(at)),
            },
        };
        let (seq, data) = heard?;
        let now = Instant::now();
        self.last_packet = Some(now);
        self.next_pause = Some(now + PAUSE_AFTER);
        Some(self.decoder.decode(seq, &data).iter().flat_map(|frame| halved(frame)).collect())
    }

    fn pause(&mut self, at: Instant) -> Vec<i16> {
        let next = at + PAUSE_STEP;
        self.next_pause = self.last_packet.is_some_and(|last| next < last + PAUSE_HEARD_FOR).then_some(next);
        vec![0; (LINE_RATE as usize * PAUSE_STEP.as_millis() as usize) / 1000]
    }

    pub fn say(&self, pcm: &[i16]) {
        let samples: Vec<f32> = pcm.iter().map(|s| *s as f32 / i16::MAX as f32).collect();
        let mut unsaid = lock(&self.mouth);
        let Unsaid { samples: waiting, resampler, .. } = &mut *unsaid;
        if waiting.len() < MOST_UNSAID {
            resampler.push(&samples, LINE_RATE, waiting);
        }
        unsaid.added = Some(Instant::now());
    }

    pub fn hush(&self) {
        *lock(&self.mouth) = Unsaid::default();
    }

    pub fn is_speaking(&self) -> bool {
        !lock(&self.mouth).samples.is_empty()
    }
}

#[derive(Default)]
struct Unsaid {
    samples: VecDeque<f32>,
    resampler: Resampler,
    added: Option<Instant>,
    flowing: bool,
}

impl Unsaid {
    fn next_frame(&mut self, now: Instant) -> Option<Vec<f32>> {
        let settled = self.added.is_none_or(|at| now.duration_since(at) >= PAUSE_AFTER);
        if self.samples.is_empty() || (!self.flowing && !settled && self.samples.len() < FIRST_WORDS) {
            return None;
        }
        self.flowing = self.samples.len() > FRAME_SIZE;
        let mut frame: Vec<f32> = self.samples.drain(..self.samples.len().min(FRAME_SIZE)).collect();
        frame.resize(FRAME_SIZE, 0.0);
        Some(frame)
    }
}

fn lock(mouth: &Mutex<Unsaid>) -> MutexGuard<'_, Unsaid> {
    mouth.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn speak(mouth: Weak<Mutex<Unsaid>>, mut send: impl FnMut(Vec<u8>)) {
    let mut encoder = VoiceEncoder::for_stream_audio();
    let mut beat = tokio::time::interval(FRAME);
    loop {
        beat.tick().await;
        let Some(mouth) = mouth.upgrade() else { return };
        let frame = lock(&mouth).next_frame(Instant::now());
        if let Some(packet) = frame.and_then(|frame| encoder.encode(&to_pcm16(&frame, MAX_VOLUME))) {
            send(packet);
        }
    }
}

fn halved(frame: &[i16]) -> impl Iterator<Item = i16> + '_ {
    frame.chunks_exact(2).map(|pair| ((pair[0] as i32 + pair[1] as i32) / 2) as i16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(samples: usize, rate: u32) -> Vec<i16> {
        (0..samples).map(|i| ((i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 9000.0) as i16).collect()
    }

    fn loudness(pcm: &[i16]) -> i32 {
        pcm.iter().map(|s| (*s as i32).abs()).max().unwrap_or(0)
    }

    #[tokio::test(start_paused = true)]
    async fn a_voice_is_heard_at_the_line_rate_and_its_end_is_heard_as_a_short_pause() {
        let (hear, mut line) = VoiceLine::open(|_| {});
        let mut encoder = VoiceEncoder::new();
        for (seq, frame) in tone(FRAME_SIZE * 20, SAMPLE_RATE).chunks(FRAME_SIZE).enumerate() {
            hear.try_send((seq as u32, encoder.encode(frame).unwrap())).unwrap();
        }
        let mut words = Vec::new();
        for _ in 0..20 {
            words.extend(line.hear().await.unwrap());
        }
        assert_eq!(words.len(), FRAME_SIZE * 10);
        assert!(loudness(&words) > 4000);
        let mut quiet = 0;
        while let Ok(Some(pcm)) = tokio::time::timeout(Duration::from_secs(5), line.hear()).await {
            assert_eq!(loudness(&pcm), 0);
            quiet += pcm.len();
        }
        let seconds = quiet as f32 / LINE_RATE as f32;
        assert!((1.2..1.6).contains(&seconds), "a pause is long enough to end a turn and then costs nothing: {seconds}");
        drop(hear);
        assert!(line.hear().await.is_none(), "letting go of the line ends it");
    }

    #[tokio::test(start_paused = true)]
    async fn words_go_out_in_real_time_and_stop_at_once_when_hushed() {
        let said = Arc::new(Mutex::new(0usize));
        let count = said.clone();
        let (_hear, line) = VoiceLine::open(move |_| *count.lock().unwrap() += 1);
        line.say(&tone(LINE_RATE as usize, LINE_RATE));
        assert!(line.is_speaking());
        tokio::time::sleep(Duration::from_millis(505)).await;
        let so_far = *said.lock().unwrap();
        assert!((48..=52).contains(&so_far), "half a second of words takes half a second: {so_far}");
        line.hush();
        assert!(!line.is_speaking());
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(*said.lock().unwrap() <= so_far + 1);
    }
}
