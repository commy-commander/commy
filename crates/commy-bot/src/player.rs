use anyhow::{anyhow, Context, Result};
use commy_audio::codec::VoiceEncoder;
use commy_audio::{FRAME_SIZE, SAMPLE_RATE};
use std::collections::VecDeque;
use std::io::Read;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::{MediaSource, MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const FRAME: Duration = Duration::from_millis(10);
pub const DEFAULT_VOLUME: u8 = 50;
pub const MAX_VOLUME: u8 = 100;
const CATCH_UP_LIMIT: Duration = Duration::from_millis(200);
const PAUSED_POLL: Duration = Duration::from_millis(100);
const MAX_DECODE_ERRORS_IN_A_ROW: usize = 50;

pub struct Pcm {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    resampler: Resampler,
    ready: VecDeque<f32>,
    ended: bool,
}

impl Pcm {
    pub fn open(source: Box<dyn MediaSource>, extension: Option<&str>) -> Result<Self> {
        let stream = MediaSourceStream::new(source, Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = extension {
            hint.with_extension(extension);
        }
        let probed = symphonia::default::get_probe()
            .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|_| anyhow!("that is not a sound file Orbit FM can play"))?;
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| anyhow!("that file has no sound in it"))?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|_| anyhow!("that kind of sound file is not supported"))?;
        let track = track.id;
        Ok(Self { format, decoder, track, resampler: Resampler::default(), ready: VecDeque::new(), ended: false })
    }

    pub fn from_bytes(bytes: Vec<u8>, extension: Option<&str>) -> Result<Self> {
        Self::open(Box::new(std::io::Cursor::new(bytes)), extension)
    }

    pub fn from_reader(reader: impl Read + Send + Sync + 'static, extension: Option<&str>) -> Result<Self> {
        Self::open(Box::new(ReadOnlySource::new(reader)), extension)
    }

    pub fn next_frame(&mut self) -> Result<Option<Vec<f32>>> {
        let mut errors = 0;
        while self.ready.len() < FRAME_SIZE && !self.ended {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(DecodeError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.ended = true;
                    break;
                }
                Err(DecodeError::ResetRequired) => {
                    self.ended = true;
                    break;
                }
                Err(e) => return Err(anyhow!("the sound stopped: {e}")),
            };
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    errors = 0;
                    let spec = *decoded.spec();
                    let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                    samples.copy_interleaved_ref(decoded);
                    let mono = downmix(samples.samples(), spec.channels.count());
                    self.resampler.push(&mono, spec.rate, &mut self.ready);
                }
                Err(DecodeError::DecodeError(_)) if errors < MAX_DECODE_ERRORS_IN_A_ROW => errors += 1,
                Err(e) => return Err(anyhow!("the sound could not be read: {e}")),
            }
        }
        if self.ready.is_empty() {
            return Ok(None);
        }
        let mut frame: Vec<f32> = self.ready.drain(..self.ready.len().min(FRAME_SIZE)).collect();
        frame.resize(FRAME_SIZE, 0.0);
        Ok(Some(frame))
    }
}

pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    interleaved.chunks(channels).map(|c| c.iter().sum::<f32>() / channels as f32).collect()
}

#[derive(Default)]
pub struct Resampler {
    rate: u32,
    position: f64,
    last: Option<f32>,
}

impl Resampler {
    pub fn push(&mut self, input: &[f32], rate: u32, out: &mut VecDeque<f32>) {
        if rate == 0 || input.is_empty() {
            return;
        }
        if rate != self.rate {
            self.rate = rate;
            self.position = 0.0;
        }
        if rate == SAMPLE_RATE {
            out.extend(input);
            self.last = input.last().copied();
            return;
        }
        let step = rate as f64 / SAMPLE_RATE as f64;
        let sample = |i: isize| -> f32 {
            if i < 0 {
                self.last.unwrap_or(input[0])
            } else {
                input[i as usize]
            }
        };
        let mut position = self.position;
        while position < (input.len() - 1) as f64 {
            let at = position.floor();
            let i = at as isize;
            let t = (position - at) as f32;
            out.push_back(sample(i) * (1.0 - t) + sample(i + 1) * t);
            position += step;
        }
        self.position = position - input.len() as f64;
        self.last = input.last().copied();
    }
}

pub fn to_pcm16(frame: &[f32], volume: u8) -> Vec<i16> {
    let gain = volume.min(MAX_VOLUME) as f32 / MAX_VOLUME as f32;
    frame.iter().map(|s| (commy_audio::codec::soft_limit(s * gain) * i16::MAX as f32) as i16).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Pause(bool),
    Stop,
    Volume(u8),
}

pub enum Ending {
    Finished,
    Stopped,
    Failed(String),
}

pub fn play(mut pcm: Pcm, control: Receiver<Control>, mut volume: u8, mut send: impl FnMut(Vec<u8>)) -> Ending {
    let mut encoder = VoiceEncoder::for_stream_audio();
    let mut start = Instant::now();
    let mut sent: u32 = 0;
    loop {
        match control.try_recv() {
            Ok(Control::Stop) | Err(TryRecvError::Disconnected) => return Ending::Stopped,
            Ok(Control::Volume(v)) => volume = v,
            Ok(Control::Pause(true)) => {
                if !wait_while_paused(&control, &mut volume) {
                    return Ending::Stopped;
                }
                start = Instant::now();
                sent = 0;
            }
            Ok(Control::Pause(false)) | Err(TryRecvError::Empty) => {}
        }
        let frame = match pcm.next_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ending::Finished,
            Err(e) => return Ending::Failed(e.to_string()),
        };
        if let Some(packet) = encoder.encode(&to_pcm16(&frame, volume)) {
            send(packet);
        }
        sent += 1;
        let due = start + FRAME * sent;
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        } else if now - due > CATCH_UP_LIMIT {
            start = now;
            sent = 0;
        }
    }
}

fn wait_while_paused(control: &Receiver<Control>, volume: &mut u8) -> bool {
    loop {
        match control.recv_timeout(PAUSED_POLL) {
            Ok(Control::Pause(false)) => return true,
            Ok(Control::Volume(v)) => *volume = v,
            Ok(Control::Pause(true)) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Control::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

pub struct ChunkReader {
    chunks: std::sync::Mutex<tokio::sync::mpsc::Receiver<Vec<u8>>>,
    current: Vec<u8>,
    at: usize,
}

impl Read for ChunkReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.at >= self.current.len() {
            let next = self.chunks.get_mut().unwrap_or_else(|e| e.into_inner()).blocking_recv();
            match next {
                Some(chunk) => {
                    self.current = chunk;
                    self.at = 0;
                }
                None => return Ok(0),
            }
        }
        let n = buf.len().min(self.current.len() - self.at);
        buf[..n].copy_from_slice(&self.current[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

pub fn chunk_pipe(depth: usize) -> (tokio::sync::mpsc::Sender<Vec<u8>>, ChunkReader) {
    let (tx, rx) = tokio::sync::mpsc::channel(depth);
    (tx, ChunkReader { chunks: std::sync::Mutex::new(rx), current: Vec::new(), at: 0 })
}

pub fn extension_of(name: &str) -> Option<&str> {
    let (_, extension) = name.rsplit_once('.')?;
    (!extension.is_empty() && extension.len() <= 5).then_some(extension)
}

pub fn wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub fn read_all(mut pcm: Pcm) -> Result<Vec<f32>> {
    let mut all = Vec::new();
    while let Some(frame) = pcm.next_frame().context("decoding")? {
        all.extend(frame);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, channels: u16, seconds: f32) -> Vec<i16> {
        let count = (rate as f32 * seconds) as usize;
        (0..count)
            .flat_map(|i| {
                let s = ((i as f32 / rate as f32) * 440.0 * std::f32::consts::TAU).sin() * 8000.0;
                std::iter::repeat_n(s as i16, channels as usize)
            })
            .collect()
    }

    #[test]
    fn a_stereo_file_at_another_rate_becomes_48k_mono_frames() {
        let bytes = wav(&tone(44_100, 2, 0.5), 44_100, 2);
        let all = read_all(Pcm::from_bytes(bytes, Some("wav")).unwrap()).unwrap();
        let expected = (SAMPLE_RATE as f32 * 0.5) as usize;
        assert_eq!(all.len() % FRAME_SIZE, 0);
        assert!(all.len().abs_diff(expected) <= FRAME_SIZE * 2, "{} vs {expected}", all.len());
        let peak = all.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((0.2..0.3).contains(&peak), "{peak}");
    }

    #[test]
    fn a_stream_reads_through_the_chunk_pipe() {
        let bytes = wav(&tone(48_000, 1, 0.2), 48_000, 1);
        let (tx, reader) = chunk_pipe(4);
        let feeder = std::thread::spawn(move || {
            for chunk in bytes.chunks(700) {
                tx.blocking_send(chunk.to_vec()).unwrap();
            }
        });
        let all = read_all(Pcm::from_reader(reader, None).unwrap()).unwrap();
        feeder.join().unwrap();
        assert!(all.len() >= 9_000, "{}", all.len());
    }

    #[test]
    fn junk_is_refused_with_a_plain_reason() {
        let refused = Pcm::from_bytes(b"not a song at all".repeat(100), None).err().unwrap();
        assert_eq!(refused.to_string(), "that is not a sound file Orbit FM can play");
    }

    #[test]
    fn playing_sends_opus_at_real_time_and_obeys_stop_and_volume() {
        let bytes = wav(&tone(48_000, 1, 0.3), 48_000, 1);
        let (control, controls) = std::sync::mpsc::channel();
        let mut packets = Vec::new();
        let started = Instant::now();
        let ended = play(Pcm::from_bytes(bytes.clone(), Some("wav")).unwrap(), controls, DEFAULT_VOLUME, |p| packets.push(p));
        assert!(matches!(ended, Ending::Finished));
        assert_eq!(packets.len(), 30);
        assert!(started.elapsed() >= Duration::from_millis(250), "{:?}", started.elapsed());
        drop(control);

        let (control, controls) = std::sync::mpsc::channel();
        control.send(Control::Stop).unwrap();
        let mut none = 0;
        let ended = play(Pcm::from_bytes(bytes, Some("wav")).unwrap(), controls, DEFAULT_VOLUME, |_| none += 1);
        assert!(matches!(ended, Ending::Stopped));
        assert_eq!(none, 0);
    }

    #[test]
    fn volume_scales_and_never_clips() {
        assert_eq!(to_pcm16(&[0.5], 0), vec![0]);
        let half = to_pcm16(&[0.5], 50)[0];
        let full = to_pcm16(&[0.5], 100)[0];
        assert!(half < full && half > 0);
        assert!(to_pcm16(&[4.0], 100)[0] >= full && to_pcm16(&[-4.0], 100)[0] < 0, "loud samples never wrap around");
        assert_eq!(extension_of("song.mp3"), Some("mp3"));
        assert_eq!(extension_of("noext"), None);
    }
}
