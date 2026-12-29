use commy_audio::codec::{VoiceDecoder, VoiceEncoder};
use commy_audio::echo::{FarEndSink, ProgramFeed};
use commy_audio::{NoiseEngine, VoiceProcessor, FRAME_SIZE, SAMPLE_RATE};
use realfft::RealFftPlanner;

const MOVIE: &[u8] = include_bytes!("../testdata/movie-48k-mono.opus");
const SPEECH: &[u8] = include_bytes!("../../commy-dfn3/testdata/noisy-speech-48k-s16le.pcm");

const MS: i64 = SAMPLE_RATE as i64 / 1000;
const SECOND: usize = SAMPLE_RATE as usize;
const PIECE: usize = 960;
const STREAM_LEAD: i64 = 160 * MS;
const STREAM_EARLY: i64 = 80 * MS;
const COPY_AHEAD: i64 = 1000 * MS;
const TV_CLOCK_DRIFT: f64 = 40e-6;
const ROOM_TAIL_SECONDS: f64 = 0.45;
const ROOM_LENGTH: usize = SECOND / 2;
const MIC_FLOOR: f32 = 3e-4;
const RUN_SECONDS: usize = 30;
const FOUND_BY_SECONDS: usize = 12;
const SPOKEN_AT: [usize; 3] = [14, 20, 25];
const TV_UNDER_THE_VOICE_DB: f32 = 10.0;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    }
}

fn ogg_packets(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    let mut packet = Vec::new();
    let mut at = 0;
    while at + 27 <= bytes.len() {
        assert_eq!(&bytes[at..at + 4], b"OggS", "an Ogg page starts at byte {at}");
        let segments = usize::from(bytes[at + 26]);
        let mut body = at + 27 + segments;
        for &length in &bytes[at + 27..at + 27 + segments] {
            let length = usize::from(length);
            packet.extend_from_slice(&bytes[body..body + length]);
            body += length;
            if length < 255 {
                packets.push(std::mem::take(&mut packet));
            }
        }
        at = body;
    }
    packets
}

fn movie() -> Vec<f32> {
    let packets = ogg_packets(MOVIE);
    let head = &packets[0];
    assert_eq!(&head[..8], b"OpusHead");
    let pre_skip = usize::from(u16::from_le_bytes([head[10], head[11]]));
    let mut decoder = VoiceDecoder::new();
    let samples: Vec<f32> = packets[2..]
        .iter()
        .flat_map(|packet| decoder.decode(packet))
        .map(|s| f32::from(s) / 32768.0)
        .collect();
    samples[pre_skip..].to_vec()
}

fn looped(clip: &[f32], length: usize) -> Vec<f32> {
    clip.iter().copied().cycle().take(length).collect()
}

fn copy_on_the_phone(movie: &[f32]) -> Vec<f32> {
    let mut encoder = VoiceEncoder::for_stream_audio();
    let mut decoder = VoiceDecoder::new();
    movie
        .chunks(FRAME_SIZE)
        .flat_map(|frame| {
            let mut pcm: Vec<i16> = frame.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
            pcm.resize(FRAME_SIZE, 0);
            match encoder.encode(&pcm) {
                Some(packet) => decoder.decode(&packet),
                None => decoder.conceal(),
            }
        })
        .map(|s| f32::from(s) / 32768.0)
        .collect()
}

fn living_room() -> Vec<f32> {
    let mut room = vec![0.0f32; ROOM_LENGTH];
    let at = |ms: f64| (ms * SAMPLE_RATE as f64 / 1000.0) as usize;
    room[at(9.0)] = 1.0;
    for (ms, gain) in [(12.5, 0.55), (16.0, -0.4), (21.0, 0.35), (27.5, -0.3), (34.0, 0.25)] {
        room[at(ms)] += gain;
    }
    let mut noise = Lcg(7);
    let decay = 6.9 / (ROOM_TAIL_SECONDS * SAMPLE_RATE as f64);
    for (n, tap) in room.iter_mut().enumerate().skip(at(20.0)) {
        *tap += 0.12 * noise.next() * (-decay * n as f64).exp() as f32;
    }
    room
}

fn small_tv_speaker(movie: &[f32]) -> Vec<f32> {
    let pole = (-2.0 * std::f32::consts::PI * 150.0 / SAMPLE_RATE as f32).exp();
    let mut last_in = 0.0;
    let mut last_out = 0.0;
    movie
        .iter()
        .map(|&x| {
            let y = pole * (last_out + x - last_in);
            last_in = x;
            last_out = y;
            y
        })
        .collect()
}

fn convolve(signal: &[f32], response: &[f32]) -> Vec<f32> {
    let size = (signal.len() + response.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let spectrum = |samples: &[f32]| {
        let mut padded = samples.to_vec();
        padded.resize(size, 0.0);
        let mut out = forward.make_output_vec();
        forward.process(&mut padded, &mut out).expect("the buffers fit the plan");
        out
    };
    let a = spectrum(signal);
    let b = spectrum(response);
    let mut product: Vec<_> = a.iter().zip(&b).map(|(x, y)| x * y).collect();
    let mut out = inverse.make_output_vec();
    inverse.process(&mut product, &mut out).expect("the buffers fit the plan");
    out.truncate(signal.len());
    out.iter().map(|s| s / size as f32).collect()
}

fn rms_db(samples: &[f32]) -> f32 {
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
    10.0 * power.max(1e-12).log10()
}

struct TvRoom {
    heard: Vec<f32>,
    copy: Vec<f32>,
    offset: i64,
    gain: f32,
}

impl TvRoom {
    fn new(movie: &[f32], tv_ms: i64, tv_db: f32) -> Self {
        let length = (RUN_SECONDS + 4) * SECOND;
        let played = looped(movie, length);
        let heard = convolve(&small_tv_speaker(&played), &living_room());
        let gain = 10f32.powf((tv_db - rms_db(&heard)) / 20.0);
        Self { heard, copy: copy_on_the_phone(&played), offset: STREAM_LEAD + STREAM_EARLY + COPY_AHEAD + tv_ms * MS, gain }
    }

    fn at_the_mic(&self, n: usize) -> f32 {
        let place = (n as f64 - self.offset as f64) * (1.0 + TV_CLOCK_DRIFT);
        if place < 0.0 {
            return 0.0;
        }
        let k = place as usize;
        let frac = (place - k as f64) as f32;
        let at = |i: usize| self.heard.get(i).copied().unwrap_or(0.0);
        self.gain * (at(k) + (at(k + 1) - at(k)) * frac)
    }
}

struct PhoneCopy<'a> {
    feed: ProgramFeed,
    copy: &'a [f32],
    sent: i64,
}

impl PhoneCopy<'_> {
    fn travel(piece: i64) -> i64 {
        (5 + (piece * 37) % 110) * MS
    }

    fn deliver(&mut self, now: i64) {
        while (self.sent + 1) * PIECE as i64 + Self::travel(self.sent) <= now {
            let at = self.sent * PIECE as i64;
            let start = at as usize;
            let piece: Vec<f32> = (start..start + PIECE).map(|i| self.copy.get(i).copied().unwrap_or(0.0)).collect();
            self.feed.push(at, STREAM_LEAD, &piece);
            self.sent += 1;
        }
    }
}

struct Heard {
    mic_movie: Vec<f32>,
    far_end: Vec<f32>,
    dialogue_frames: u64,
    dropped_frames: u64,
}

fn sit_by_the_tv(tv: Option<&TvRoom>, voice: &[f32], echo_cancel: bool) -> Heard {
    let mut phone = VoiceProcessor::new();
    phone.set_noise_engine(engine_under_test());
    assert_eq!(phone.noise_engine(), engine_under_test());
    phone.set_echo_cancellation(echo_cancel);
    let sink: FarEndSink = phone.far_end_sink();
    let feed = phone.program_feed();
    feed.set_room(true);
    feed.guess_room(COPY_AHEAD);
    let mut copy = tv.map(|tv| PhoneCopy { feed, copy: &tv.copy, sent: 0 });
    let mut floor = Lcg(99);
    let silence = vec![0i16; FRAME_SIZE];
    let mut heard = Heard { mic_movie: Vec::new(), far_end: Vec::new(), dialogue_frames: 0, dropped_frames: 0 };
    for frame in 0..RUN_SECONDS * SECOND / FRAME_SIZE {
        let start = frame * FRAME_SIZE;
        if let Some(copy) = copy.as_mut() {
            copy.deliver(start as i64);
        }
        sink.push(&silence);
        let movie: Vec<f32> = (start..start + FRAME_SIZE).map(|n| tv.map_or(0.0, |tv| tv.at_the_mic(n))).collect();
        let mic: Vec<f32> = movie
            .iter()
            .enumerate()
            .map(|(i, m)| m + voice.get(start + i).copied().unwrap_or(0.0) + MIC_FLOOR * floor.next())
            .collect();
        let sent = phone.process(&mic).expect("a frame is FRAME_SIZE samples");
        heard.mic_movie.extend(movie);
        heard.far_end.extend(if sent.should_transmit { sent.samples } else { vec![0.0; FRAME_SIZE] });
    }
    let count = phone.program_feed().count();
    heard.dialogue_frames = count.dialogue;
    heard.dropped_frames = count.dropped;
    heard
}

fn speech() -> Vec<f32> {
    SPEECH.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0).collect()
}

fn spoken_db(speech: &[f32]) -> f32 {
    let whole = rms_db(speech);
    let spoken: Vec<f32> = speech.chunks(FRAME_SIZE).filter(|frame| rms_db(frame) > whole - 10.0).flatten().copied().collect();
    rms_db(&spoken)
}

fn voice_at(level_db: f32) -> Vec<f32> {
    let speech = speech();
    let gain = 10f32.powf((level_db - spoken_db(&speech)) / 20.0);
    let mut voice = vec![0.0f32; RUN_SECONDS * SECOND];
    for second in SPOKEN_AT {
        for (i, s) in speech.iter().enumerate() {
            voice[second * SECOND + i] = gain * s;
        }
    }
    voice
}

fn while_speaking(samples: &[f32]) -> Vec<f32> {
    let spoken = SPEECH.len() / 2;
    SPOKEN_AT.iter().flat_map(|&second| samples[second * SECOND..second * SECOND + spoken].iter().copied()).collect()
}

fn after_the_tv_is_found(samples: &[f32]) -> &[f32] {
    &samples[FOUND_BY_SECONDS * SECOND..]
}

fn movie_removed_db(heard: &Heard) -> f32 {
    rms_db(after_the_tv_is_found(&heard.mic_movie)) - rms_db(after_the_tv_is_found(&heard.far_end))
}

fn engine_under_test() -> NoiseEngine {
    if cfg!(feature = "neural-noise") {
        NoiseEngine::Neural
    } else {
        NoiseEngine::Classic
    }
}

#[test]
fn the_phone_takes_the_movie_from_a_tv_across_the_room_out_of_its_mic() {
    let movie = movie();
    for tv_ms in [120, 500, 1300] {
        let tv = TvRoom::new(&movie, tv_ms, -30.0);
        let removed = movie_removed_db(&sit_by_the_tv(Some(&tv), &[], true));
        assert!(removed > 25.0, "only {removed:.1} dB of the movie left the mic with the TV {tv_ms} ms late");
    }
}

#[test]
fn without_echo_cancel_the_far_end_hears_the_movie_from_the_tv() {
    let tv = TvRoom::new(&movie(), 500, -30.0);
    let removed = movie_removed_db(&sit_by_the_tv(Some(&tv), &[], false));
    assert!(removed < 15.0, "the noise filter alone removed {removed:.1} dB, so this room would not test the echo canceller");
}

const QUIETEST_VOICE_ALLOWED_DB: f32 = if cfg!(feature = "neural-noise") { 10.0 } else { 8.0 };

#[test]
fn a_voice_keeps_its_level_at_the_far_end_while_the_tv_plays() {
    let movie = movie();
    for (level_db, allowed_db) in [(-12.0, 4.0), (-40.0, 2.0), (-60.0, QUIETEST_VOICE_ALLOWED_DB)] {
        let voice = voice_at(level_db);
        let alone = rms_db(&while_speaking(&sit_by_the_tv(None, &voice, true).far_end));
        let tv = TvRoom::new(&movie, 500, level_db - TV_UNDER_THE_VOICE_DB);
        let with_tv = rms_db(&while_speaking(&sit_by_the_tv(Some(&tv), &voice, true).far_end));
        assert!(alone > -60.0, "a {level_db} dBFS voice reached the far end at only {alone:.1} dB");
        assert!(
            (with_tv - alone).abs() <= allowed_db,
            "a {level_db} dBFS voice reached the far end at {with_tv:.1} dB with the TV and {alone:.1} dB without it"
        );
    }
}

const DIALOGUE_AT: [usize; 2] = [13, 21];
const TALK_ALONE_AT: usize = 19;
const TALK_ALONE_SECONDS: f64 = 2.0;
const TALK_OVER_AT: usize = 23;
const DIALOGUE_OVER_MUSIC_DB: f32 = 6.0;
const LEARNING_SECONDS: f64 = 1.0;
const OVER_A_LINE_ALLOWED_DB: f64 = if cfg!(feature = "neural-noise") { 8.0 } else { 6.0 };
const QUIETER_THAN_THE_TV_DB: f32 = 3.0;

fn with_dialogue(movie: &[f32]) -> Vec<f32> {
    let length = (RUN_SECONDS + 4) * SECOND;
    let mut mixed = looped(movie, length);
    let speech = speech();
    let gain = 10f32.powf((rms_db(movie) + DIALOGUE_OVER_MUSIC_DB - spoken_db(&speech)) / 20.0);
    let lead = (STREAM_LEAD + STREAM_EARLY + COPY_AHEAD) as usize;
    for second in DIALOGUE_AT {
        let start = second * SECOND - lead;
        for (i, s) in speech.iter().enumerate() {
            mixed[start + i] += gain * s;
        }
    }
    mixed
}

fn tv_dialogue_boost(movie: &[f32]) -> Vec<f32> {
    let low = (-2.0 * std::f32::consts::PI * 1000.0 / SAMPLE_RATE as f32).exp();
    let mut smooth = 0.0;
    movie
        .iter()
        .map(|&x| {
            smooth = low * smooth + (1.0 - low) * x;
            x + 1.0 * (x - smooth)
        })
        .collect()
}

fn tv_loudness_squash(movie: &[f32]) -> Vec<f32> {
    let attack = (-1.0 / (0.005 * SAMPLE_RATE as f32)).exp();
    let release = (-1.0 / (0.15 * SAMPLE_RATE as f32)).exp();
    let mut envelope = 0.0f32;
    movie
        .iter()
        .map(|&x| {
            let level = x.abs();
            let keep = if level > envelope { attack } else { release };
            envelope = keep * envelope + (1.0 - keep) * level;
            let squash = if envelope > 0.05 { (0.05 / envelope).powf(0.6) } else { 1.0 };
            (3.0 * x * squash).tanh() / 3.0
        })
        .collect()
}

struct HarshTv {
    room: TvRoom,
}

impl HarshTv {
    fn new(movie: &[f32], tv_ms: i64, tv_db: f32) -> Self {
        let length = (RUN_SECONDS + 4) * SECOND;
        let played = looped(movie, length);
        let speaker = small_tv_speaker(&tv_loudness_squash(&tv_dialogue_boost(&played)));
        let heard = wandering(&convolve(&speaker, &living_room()));
        let gain = 10f32.powf((tv_db - rms_db(&heard)) / 20.0);
        Self { room: TvRoom { heard, copy: copy_on_the_phone(&played), offset: STREAM_LEAD + STREAM_EARLY + COPY_AHEAD + tv_ms * MS, gain } }
    }
}

const WANDER_MS: f64 = 3.0;
const WANDER_HZ: f64 = 0.15;

fn wandering(heard: &[f32]) -> Vec<f32> {
    (0..heard.len())
        .map(|n| {
            let late = WANDER_MS * SAMPLE_RATE as f64 / 1000.0 * (1.0 + (2.0 * std::f64::consts::PI * WANDER_HZ * n as f64 / SAMPLE_RATE as f64).sin());
            let place = n as f64 - late;
            if place < 0.0 {
                return 0.0;
            }
            let k = place as usize;
            let frac = (place - k as f64) as f32;
            let at = |i: usize| heard.get(i).copied().unwrap_or(0.0);
            at(k) + (at(k + 1) - at(k)) * frac
        })
        .collect()
}

fn voice_at_seconds(level_db: f32, seconds: &[usize]) -> Vec<f32> {
    let speech = speech();
    let gain = 10f32.powf((level_db - spoken_db(&speech)) / 20.0);
    let mut voice = vec![0.0f32; RUN_SECONDS * SECOND];
    for &second in seconds {
        for (i, s) in speech.iter().rev().enumerate() {
            voice[second * SECOND + i] = gain * s;
        }
    }
    voice
}

fn span(samples: &[f32], from: f64, to: f64) -> &[f32] {
    &samples[(from * SECOND as f64) as usize..(to * SECOND as f64) as usize]
}

#[test]
fn a_voice_a_bit_quieter_than_the_tv_still_gets_through_over_the_movies_dialogue() {
    let movie = with_dialogue(&movie());
    for (tv_ms, tv_db) in [(120, -30.0), (500, -40.0), (1300, -30.0)] {
        let tv = HarshTv::new(&movie, tv_ms, tv_db);
        let voice = voice_at_seconds(tv_db - QUIETER_THAN_THE_TV_DB, &[TALK_OVER_AT]);
        let alone = sit_by_the_tv(None, &voice, true);
        let with_tv = sit_by_the_tv(Some(&tv.room), &voice, true);
        let talk_over = (TALK_OVER_AT as f64, TALK_OVER_AT as f64 + 2.0);
        let lost = rms_db(span(&alone.far_end, talk_over.0, talk_over.1)) - rms_db(span(&with_tv.far_end, talk_over.0, talk_over.1));
        assert!(lost < OVER_A_LINE_ALLOWED_DB as f32, "a voice a bit quieter than the TV lost {lost:.1} dB over a line of dialogue with the TV {tv_ms} ms late");
    }
}

#[test]
fn movie_dialogue_from_a_tv_that_reshapes_its_sound_is_dropped_but_a_voice_still_gets_through() {
    let movie = with_dialogue(&movie());
    for (tv_ms, tv_db) in [(120, -30.0), (500, -40.0), (1300, -30.0)] {
        let tv = HarshTv::new(&movie, tv_ms, tv_db);
        let only_tv = sit_by_the_tv(Some(&tv.room), &[], true);
        let heard_at = DIALOGUE_AT[0] as f64 + tv_ms as f64 / 1000.0;
        let line_after_learning = (heard_at + LEARNING_SECONDS, heard_at + 3.0);
        let removed = rms_db(span(&only_tv.mic_movie, line_after_learning.0, line_after_learning.1))
            - rms_db(span(&only_tv.far_end, line_after_learning.0, line_after_learning.1));
        assert!(removed > 30.0, "only {removed:.1} dB of the movie's dialogue left the mic with the TV {tv_ms} ms late at {tv_db} dB");
        assert!(only_tv.dropped_frames > 0 && only_tv.dropped_frames <= only_tv.dialogue_frames);

        let voice = voice_at_seconds(tv_db + 6.0, &[TALK_ALONE_AT, TALK_OVER_AT]);
        let alone = sit_by_the_tv(None, &voice, true);
        let with_tv = sit_by_the_tv(Some(&tv.room), &voice, true);
        let talk_alone = (TALK_ALONE_AT as f64, TALK_ALONE_AT as f64 + TALK_ALONE_SECONDS);
        let talk_over = (TALK_OVER_AT as f64, TALK_OVER_AT as f64 + 2.0);
        let level = |heard: &Heard, (from, to): (f64, f64)| rms_db(span(&heard.far_end, from, to)) as f64;
        let between_lines = level(&with_tv, talk_alone) - level(&alone, talk_alone);
        let over_a_line = level(&with_tv, talk_over) - level(&alone, talk_over);
        assert!(between_lines > -3.0, "a voice between lines of dialogue lost {:.1} dB with the TV {tv_ms} ms late", -between_lines);
        assert!(over_a_line > -OVER_A_LINE_ALLOWED_DB, "a voice talking over the movie's dialogue lost {:.1} dB with the TV {tv_ms} ms late", -over_a_line);
    }
}
