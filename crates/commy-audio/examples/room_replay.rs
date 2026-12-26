use commy_audio::echo::ProgramFeed;
use commy_audio::{NoiseEngine, VoiceProcessor, FRAME_SIZE, SAMPLE_RATE};
use realfft::RealFftPlanner;
use serde_json::Value;
use std::path::{Path, PathBuf};

const MS: i64 = SAMPLE_RATE as i64 / 1000;
const RATE: f64 = SAMPLE_RATE as f64;
const PIECE: usize = 960;
const STREAM_LEAD: i64 = 160 * MS;
const STREAM_EARLY: i64 = 80 * MS;
const COPY_AHEAD: i64 = 1000 * MS;
const TRAVEL: i64 = 60 * MS;
const SEARCH_SECONDS: f64 = 6.0;
const TEMPLATE_SECONDS: f64 = 8.0;
const FIND_LOW_HZ: f64 = 1000.0;
const FIND_HIGH_HZ: f64 = 8000.0;
const MOVIE_DROP_BAR_DB: f64 = 25.0;
const TALKER_CHANGE_BAR_DB: f64 = 3.0;
const ONSET_BAR_SECONDS: f64 = 0.3;
const ONSET_SEARCH_SECONDS: f64 = 8.0;
const SOUND_DBFS: f64 = -60.0;
const ONSET_FRAME: usize = 480;
const LONGEST_CATCH_UP_SECONDS: f64 = 3.0;
const CAUGHT_UP_CHECK_SECONDS: f64 = 6.0;
const MATCH_SECONDS: f64 = 0.5;
const LAG_STEP: usize = 48;

struct Stretch {
    name: String,
    from: f64,
    to: f64,
}

struct Run {
    label: String,
    mic: PathBuf,
    movie_hint: f64,
    movie_plays: Vec<f64>,
    talker_plays: Vec<f64>,
    stretches: Vec<Stretch>,
}

struct Options {
    tv_late_ms: i64,
    echo_cancel: bool,
    out: Option<PathBuf>,
    enrol: Option<PathBuf>,
    exact_start: bool,
    copy_early: f64,
}

fn usage() -> ! {
    eprintln!(
        "room_replay --captures DIR [options]\n\
         room_replay --mic MIC.wav --movie MOVIE.wav --movie-at SECONDS --stretch NAME:FROM:TO... [options]\n\
         options: --tv-late MS  --no-echo-cancel  --exact-start  --copy-early SECONDS  --out DIR  --enrol VOICE.wav\n\
         DIR holds MANIFEST.json: {{\"movie\": file, \"runs\": [{{\"mic\": file, \"volume\": n, \"mode\": text, \"movie_at\": s, \"stretches\": {{\"A\": [from, to], ...}}}}]}}.\n\
         movie_plays (optional, seconds from movie_at) lists every time the clip starts again.\n\
         talker_plays (optional, seconds from movie_at) lists when the talker starts; each start is checked for lost first words.\n\
         movie_at may be rough: the movie's start is found within {SEARCH_SECONDS} s of it. Stretch times count from the movie's start.\n\
         Each run is replayed with the movie copy and without it (the baseline). A is movie only, C is talker only."
    );
    std::process::exit(2)
}

fn stretch(text: &str) -> Stretch {
    let parts: Vec<&str> = text.split(':').collect();
    let [name, from, to] = parts[..] else { usage() };
    Stretch { name: name.into(), from: from.parse().unwrap_or_else(|_| usage()), to: to.parse().unwrap_or_else(|_| usage()) }
}

fn manifest_runs(dir: &Path) -> (PathBuf, Vec<Run>) {
    let path = dir.join("MANIFEST.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let manifest: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let movie = dir.join(manifest["movie"].as_str().expect("MANIFEST.json names the movie"));
    let runs = manifest["runs"]
        .as_array()
        .expect("MANIFEST.json has runs")
        .iter()
        .map(|run| {
            let mic = run["mic"].as_str().expect("each run names its mic file");
            let label = format!("{} vol {} {}", mic, run["volume"], run["mode"].as_str().unwrap_or(""));
            let stretches = run["stretches"]
                .as_object()
                .expect("each run has stretches")
                .iter()
                .map(|(name, span)| Stretch { name: name.clone(), from: span[0].as_f64().expect("a start"), to: span[1].as_f64().expect("an end") })
                .collect();
            let movie_plays = run["movie_plays"].as_array().map_or_else(|| vec![0.0], |plays| plays.iter().filter_map(Value::as_f64).collect());
            let talker_plays = run["talker_plays"].as_array().map_or_else(Vec::new, |plays| plays.iter().filter_map(Value::as_f64).collect());
            Run { label, mic: dir.join(mic), movie_hint: run["movie_at"].as_f64().expect("each run has movie_at"), movie_plays, talker_plays, stretches }
        })
        .collect();
    (movie, runs)
}

fn command_line() -> (PathBuf, Vec<Run>, Options) {
    let mut args = std::env::args().skip(1);
    let mut options = Options { tv_late_ms: 0, echo_cancel: true, out: None, enrol: None, exact_start: false, copy_early: 0.0 };
    let (mut captures, mut mic, mut movie, mut movie_at, mut stretches) = (None, None, None, None, Vec::new());
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match arg.as_str() {
            "--captures" => captures = Some(PathBuf::from(value())),
            "--mic" => mic = Some(PathBuf::from(value())),
            "--movie" => movie = Some(PathBuf::from(value())),
            "--movie-at" => movie_at = value().parse().ok(),
            "--stretch" => stretches.push(stretch(&value())),
            "--tv-late" => options.tv_late_ms = value().parse().unwrap_or_else(|_| usage()),
            "--out" => options.out = Some(PathBuf::from(value())),
            "--enrol" => options.enrol = Some(PathBuf::from(value())),
            "--no-echo-cancel" => options.echo_cancel = false,
            "--exact-start" => options.exact_start = true,
            "--copy-early" => options.copy_early = value().parse().unwrap_or_else(|_| usage()),
            _ => usage(),
        }
    }
    if let Some(dir) = captures {
        let (movie, runs) = manifest_runs(&dir);
        return (movie, runs, options);
    }
    let (Some(mic), Some(movie), Some(movie_hint)) = (mic, movie, movie_at) else { usage() };
    let label = mic.display().to_string();
    (movie, vec![Run { label, mic, movie_hint, movie_plays: vec![0.0], talker_plays: Vec::new(), stretches }], options)
}

fn chunk<'a>(bytes: &'a [u8], id: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = bytes.get(at + 8..(at + 8 + size).min(bytes.len()))?;
        if &bytes[at..at + 4] == id {
            return Some(body);
        }
        at += 8 + size + size % 2;
    }
    None
}

fn read_wav(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE", "{} is not a WAV file", path.display());
    let format = chunk(&bytes, b"fmt ").expect("a fmt chunk");
    let kind = u16::from_le_bytes([format[0], format[1]]);
    let channels = usize::from(u16::from_le_bytes([format[2], format[3]]));
    let rate = u32::from_le_bytes(format[4..8].try_into().expect("four bytes"));
    let bits = u16::from_le_bytes([format[14], format[15]]);
    assert_eq!(rate, SAMPLE_RATE, "{} is {rate} Hz; resample it to {SAMPLE_RATE} Hz first", path.display());
    let data = chunk(&bytes, b"data").expect("a data chunk");
    let samples: Vec<f32> = match (kind, bits) {
        (1, 16) => data.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect(),
        (1, 24) => data.chunks_exact(3).map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0).collect(),
        (3 | 0xFFFE, 32) => data.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(),
        _ => panic!("{}: format {kind} with {bits} bits is not supported", path.display()),
    };
    samples.chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect()
}

fn write_wav(path: &Path, samples: &[f32]) {
    let data: Vec<u8> = samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    std::fs::write(path, out).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

fn rms_db(samples: &[f32]) -> f64 {
    let power = samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len().max(1) as f64;
    10.0 * power.max(1e-12).log10()
}

fn seconds_to_samples(seconds: f64) -> usize {
    (seconds.max(0.0) * RATE) as usize
}

fn movie_start(mic: &[f32], movie: &[f32], hint: f64) -> f64 {
    let template = &movie[..seconds_to_samples(TEMPLATE_SECONDS).min(movie.len())];
    let from = seconds_to_samples(hint - SEARCH_SECONDS).min(mic.len());
    let to = (seconds_to_samples(hint + SEARCH_SECONDS) + template.len()).min(mic.len());
    let searched = &mic[from..to];
    let size = (searched.len() + template.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let spectrum = |signal: &[f32]| {
        let mut padded = signal.to_vec();
        padded.resize(size, 0.0);
        let mut out = forward.make_output_vec();
        forward.process(&mut padded, &mut out).expect("the buffers fit the plan");
        out
    };
    let a = spectrum(searched);
    let b = spectrum(template);
    let bin_hz = RATE / size as f64;
    let mut product: Vec<_> = a
        .iter()
        .zip(&b)
        .enumerate()
        .map(|(bin, (x, y))| if (FIND_LOW_HZ..FIND_HIGH_HZ).contains(&(bin as f64 * bin_hz)) { x * y.conj() } else { Default::default() })
        .collect();
    let mut lags = inverse.make_output_vec();
    inverse.process(&mut product, &mut lags).expect("the buffers fit the plan");
    let reach = searched.len().saturating_sub(template.len()).max(1);
    let best = (0..reach).max_by(|x, y| lags[*x].abs().total_cmp(&lags[*y].abs())).unwrap_or(0);
    (from + best) as f64 / RATE
}

struct Copy {
    movie: Vec<f32>,
    shift: i64,
    sent: usize,
}

fn as_the_tv_played(movie: &[f32], movie_at: f64, plays: &[f64], length: usize) -> Vec<f32> {
    let mut played = vec![0.0f32; length];
    let starts: Vec<usize> = plays.iter().map(|play| seconds_to_samples(movie_at + play)).collect();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(length).min(start + movie.len()).min(length);
        if start < end {
            played[start..end].copy_from_slice(&movie[..end - start]);
        }
    }
    played
}

impl Copy {
    fn deliver(&mut self, feed: &ProgramFeed, now: i64) {
        while self.sent * PIECE < self.movie.len() {
            let at = (self.sent * PIECE) as i64;
            if self.shift + at + PIECE as i64 + TRAVEL > now {
                return;
            }
            let end = (self.sent * PIECE + PIECE).min(self.movie.len());
            let mut piece = self.movie[self.sent * PIECE..end].to_vec();
            piece.resize(PIECE, 0.0);
            feed.push(self.shift + at, STREAM_LEAD, &piece);
            self.sent += 1;
        }
    }
}

#[cfg(feature = "your-voice")]
type Voice = commy_audio::your_voice::VoicePrint;

#[cfg(not(feature = "your-voice"))]
struct Voice;

#[cfg(feature = "your-voice")]
fn learn_voice(path: &Path) -> Option<Voice> {
    match Voice::enrol(&read_wav(path)) {
        Ok(voice) => {
            println!("enrolled the voice in {}", path.display());
            Some(voice)
        }
        Err(e) => {
            println!("enrolment from {} failed: {e}", path.display());
            None
        }
    }
}

#[cfg(not(feature = "your-voice"))]
fn learn_voice(path: &Path) -> Option<Voice> {
    println!("enrolment voice {} not used: build with --features your-voice", path.display());
    None
}

#[cfg(feature = "your-voice")]
fn keep_only(phone: &mut VoiceProcessor, voice: Option<&Voice>) {
    phone.set_your_voice(voice.map(|v| commy_audio::your_voice::YourVoiceGate::inline(v.clone())));
}

#[cfg(not(feature = "your-voice"))]
fn keep_only(_phone: &mut VoiceProcessor, _voice: Option<&Voice>) {}

#[cfg(feature = "your-voice")]
fn voice_note(phone: &VoiceProcessor) -> String {
    phone.your_voice_count().map_or_else(String::new, |c| format!("your voice: {} checks, held {} of {} speech frames, replayed {} onset frames, skipped {} pause frames", c.checks, c.held_frames, c.speech_frames, c.replayed_frames, c.skipped_pause_frames))
}

#[cfg(not(feature = "your-voice"))]
fn voice_note(_phone: &VoiceProcessor) -> String {
    String::new()
}

struct Replayed {
    voice_note: String,
    far_end: Vec<f32>,
    dialogue: u64,
    dropped: u64,
    found_ms: i64,
    moved_ms: i64,
}

fn replay(mic: &[f32], played: Option<Vec<f32>>, voice: Option<&Voice>, options: &Options) -> Replayed {
    let mut phone = VoiceProcessor::new();
    keep_only(&mut phone, voice);
    phone.set_noise_engine(NoiseEngine::Classic);
    phone.set_noise_cancellation(true);
    phone.set_echo_cancellation(options.echo_cancel);
    phone.set_auto_level(true);
    let sink = phone.far_end_sink();
    let feed = phone.program_feed();
    let shift = -STREAM_LEAD - STREAM_EARLY - COPY_AHEAD - options.tv_late_ms * MS;
    let mut copy = played.map(|movie| {
        let first = (movie.iter().position(|s| *s != 0.0).unwrap_or(0).saturating_sub(seconds_to_samples(options.copy_early))) / PIECE;
        Copy { movie, shift, sent: first }
    });
    if copy.is_some() {
        feed.set_room(true);
        feed.guess_room(COPY_AHEAD);
    }
    let silence = vec![0i16; FRAME_SIZE];
    let mut far_end = Vec::with_capacity(mic.len());
    for (n, frame) in mic.chunks_exact(FRAME_SIZE).enumerate() {
        if let Some(copy) = copy.as_mut() {
            copy.deliver(&feed, (n * FRAME_SIZE) as i64);
        }
        sink.push(&silence);
        let sent = phone.process(frame).expect("a frame is FRAME_SIZE samples");
        far_end.extend(if sent.should_transmit { sent.samples } else { vec![0.0; FRAME_SIZE] });
    }
    let count = feed.count();
    Replayed { voice_note: voice_note(&phone), far_end, dialogue: count.dialogue, dropped: count.dropped, found_ms: count.found / MS, moved_ms: count.moved / MS }
}

fn window<'a>(samples: &'a [f32], movie_at: f64, stretch: &Stretch) -> &'a [f32] {
    let at = |seconds: f64| seconds_to_samples(movie_at + seconds).min(samples.len());
    &samples[at(stretch.from)..at(stretch.to)]
}

fn verdict(passed: bool) -> &'static str {
    if passed {
        "pass"
    } else {
        "FAIL"
    }
}

fn change(run: &Run, movie_at: f64, fixed: &Replayed, baseline: &Replayed, name: &str) -> Option<f64> {
    run.stretches.iter().find(|s| s.name == name).map(|s| rms_db(window(&fixed.far_end, movie_at, s)) - rms_db(window(&baseline.far_end, movie_at, s)))
}

fn verdicts(label: &str, run: &Run, movie_at: f64, fixed: &Replayed, baseline: &Replayed) {
    if let Some(movie_change) = change(run, movie_at, fixed, baseline, "A") {
        println!("  {label}: movie only dropped {:.1} dB (bar {MOVIE_DROP_BAR_DB}): {}", -movie_change, verdict(-movie_change >= MOVIE_DROP_BAR_DB));
    }
    if let Some(talker_change) = change(run, movie_at, fixed, baseline, "C") {
        println!("  {label}: talker changed {talker_change:+.1} dB (bar {TALKER_CHANGE_BAR_DB}): {}", verdict(talker_change.abs() <= TALKER_CHANGE_BAR_DB));
    }
}

fn first_sound(samples: &[f32], from: usize) -> Option<usize> {
    let end = (from + seconds_to_samples(ONSET_SEARCH_SECONDS)).min(samples.len());
    samples.get(from..end)?.chunks_exact(ONSET_FRAME).position(|frame| rms_db(frame) > SOUND_DBFS).map(|n| from + n * ONSET_FRAME)
}

fn sent_later_by(sent: &[f32], heard: &[f32], at: usize) -> usize {
    let length = seconds_to_samples(MATCH_SECONDS);
    let Some(piece) = sent.get(at..at + length) else { return 0 };
    let piece_power: f64 = piece.iter().map(|s| f64::from(*s).powi(2)).sum();
    let likeness = |lag: usize| -> f64 {
        let Some(earlier) = at.checked_sub(lag).and_then(|from| heard.get(from..from + length)) else { return f64::MIN };
        let dot: f64 = piece.iter().zip(earlier).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum();
        let power: f64 = earlier.iter().map(|s| f64::from(*s).powi(2)).sum();
        dot / (piece_power * power).sqrt().max(1e-12)
    };
    (0..=seconds_to_samples(LONGEST_CATCH_UP_SECONDS)).step_by(LAG_STEP).min_by(|a, b| likeness(*b).total_cmp(&likeness(*a))).unwrap_or(0)
}

fn onsets(label: &str, run: &Run, movie_at: f64, fixed: &Replayed, baseline: &Replayed) {
    for start in &run.talker_plays {
        let from = seconds_to_samples(movie_at + start);
        let (Some(before), Some(after)) = (first_sound(&baseline.far_end, from), first_sound(&fixed.far_end, from)) else {
            println!("  {label}: talker at {start:.1} s: no sound found within {ONSET_SEARCH_SECONDS} s");
            continue;
        };
        let lag = sent_later_by(&fixed.far_end, &baseline.far_end, after);
        let lost = after.saturating_sub(lag).saturating_sub(before) as f64 / 48_000.0;
        let late = lag as f64 / 48_000.0;
        let later = first_sound(&fixed.far_end, after + seconds_to_samples(CAUGHT_UP_CHECK_SECONDS)).unwrap_or(after);
        let still = sent_later_by(&fixed.far_end, &baseline.far_end, later) as f64 / 48_000.0;
        println!("  {label}: talker at {start:.1} s: first words lost {lost:.2} s (bar {ONSET_BAR_SECONDS}), sent {late:.2} s late, {still:.2} s late {CAUGHT_UP_CHECK_SECONDS} s on: {}", verdict(lost <= ONSET_BAR_SECONDS));
    }
}

fn score(run: &Run, movie: &[f32], voice: Option<&Voice>, options: &Options) {
    let mic = read_wav(&run.mic);
    let movie_at = if options.exact_start { run.movie_hint } else { movie_start(&mic, movie, run.movie_hint) };
    let started = std::time::Instant::now();
    let baseline = replay(&mic, None, None, options);
    let with_copy = replay(&mic, Some(as_the_tv_played(movie, movie_at, &run.movie_plays, mic.len())), None, options);
    let with_voice = voice.map(|v| replay(&mic, None, Some(v), options));
    println!("\n{}: movie found at {movie_at:.3} s (manifest said {:.1}), replayed in {:.1} s", run.label, run.movie_hint, started.elapsed().as_secs_f64());
    println!("  tv dialogue frames {} dropped {}, tv delay found {} ms, copy moved {} ms", with_copy.dialogue, with_copy.dropped, with_copy.found_ms, with_copy.moved_ms);
    if let Some(v) = &with_voice {
        println!("  {}", v.voice_note);
    }
    println!("  {:<8} {:>8} {:>12} {:>10} {:>8} {:>10} {:>8}", "stretch", "mic dB", "baseline dB", "copy dB", "change", "voice dB", "change");
    for stretch in &run.stretches {
        let heard = rms_db(window(&mic, movie_at, stretch));
        let before = rms_db(window(&baseline.far_end, movie_at, stretch));
        let after = rms_db(window(&with_copy.far_end, movie_at, stretch));
        let mut line = format!("  {:<8} {:>8.1} {:>12.1} {:>10.1} {:>8.1}", stretch.name, heard, before, after, after - before);
        if let Some(v) = &with_voice {
            let kept = rms_db(window(&v.far_end, movie_at, stretch));
            line.push_str(&format!(" {:>10.1} {:>8.1}", kept, kept - before));
        }
        println!("{line}");
    }
    verdicts("copy", run, movie_at, &with_copy, &baseline);
    if let Some(v) = &with_voice {
        verdicts("your voice", run, movie_at, v, &baseline);
        onsets("your voice", run, movie_at, v, &baseline);
    }
    if let Some(dir) = &options.out {
        let name = run.mic.file_stem().map_or_else(|| "run".into(), |stem| stem.to_string_lossy().into_owned());
        write_wav(&dir.join(format!("{name}-baseline.wav")), &baseline.far_end);
        write_wav(&dir.join(format!("{name}-copy.wav")), &with_copy.far_end);
        if let Some(v) = &with_voice {
            write_wav(&dir.join(format!("{name}-voice.wav")), &v.far_end);
        }
    }
}

fn main() {
    let (movie, runs, options) = command_line();
    let movie = read_wav(&movie);
    let voice = options.enrol.as_deref().and_then(learn_voice);
    if let Some(dir) = &options.out {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    }
    for run in &runs {
        score(run, &movie, voice.as_ref(), &options);
    }
}
