use crate::lock_or_recover::LockOrRecover;
use crate::state::App;
use commy_audio::echo::ProgramCount;
use serde::Serialize;

const MAX_SOUND_BYTES: usize = 256 * 1024;
const SILENT_DB: i32 = -100;

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SoundCopy {
    pieces: u64,
    sounding: u64,
    late: u64,
    placed: u32,
    read_ms: u64,
    ahead_ms: i64,
    depth_ms: i64,
    mic_db: i32,
    sent_db: i32,
    room: bool,
    found_ms: i64,
    moved_ms: i64,
    dialogue: u64,
    dropped: u64,
}

fn in_ms(samples: i64) -> i64 {
    samples * 1000 / i64::from(commy_audio::SAMPLE_RATE)
}

fn in_db(power: f32) -> i32 {
    if power > 0.0 && power.is_finite() {
        ((10.0 * power.log10()).round() as i32).max(SILENT_DB)
    } else {
        SILENT_DB
    }
}

fn sound_copy(count: ProgramCount) -> SoundCopy {
    SoundCopy {
        pieces: count.pieces,
        sounding: count.sounding,
        late: count.late,
        placed: count.placed,
        read_ms: count.read * 1000 / u64::from(commy_audio::SAMPLE_RATE),
        ahead_ms: in_ms(count.ahead),
        depth_ms: in_ms(count.depth),
        mic_db: in_db(count.mic_power),
        sent_db: in_db(count.sent_power),
        room: count.room,
        found_ms: in_ms(count.found),
        moved_ms: in_ms(count.moved),
        dialogue: count.dialogue,
        dropped: count.dropped,
    }
}

fn at_voice_rate(samples: Vec<f32>, rate: f32) -> Vec<f32> {
    if (rate - commy_audio::SAMPLE_RATE as f32).abs() < 1.0 {
        samples
    } else {
        commy_media::clip::resample(&samples, rate, commy_audio::SAMPLE_RATE)
    }
}

fn header(request: &tauri::ipc::Request<'_>, name: &str) -> Option<f64> {
    request
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .filter(|value: &f64| value.is_finite() && *value >= 0.0)
}

fn at_voice_place(at: f64, rate: f32) -> i64 {
    (at * f64::from(commy_audio::SAMPLE_RATE) / f64::from(rate)).round() as i64
}

fn ms_samples(ms: f64) -> i64 {
    (ms * f64::from(commy_audio::SAMPLE_RATE) / 1000.0).round() as i64
}

fn lead_samples(lead_ms: f64) -> i64 {
    ms_samples(lead_ms.min(f64::from(commy_audio::echo::PROGRAM_LEAD_MAX_MS)))
}

#[tauri::command]
pub fn watch_sound(app: tauri::State<'_, App>, request: tauri::ipc::Request<'_>) -> Result<SoundCopy, String> {
    let bytes = crate::ipc_bytes::body_bytes(request.body()).ok_or("expected the movie sound")?;
    if bytes.len() > MAX_SOUND_BYTES {
        return Err("too much movie sound at once".into());
    }
    let rate = header(&request, "x-commy-rate").filter(|rate| *rate > 0.0).ok_or("the movie sound has no sample rate")? as f32;
    let at: f64 = header(&request, "x-commy-at").ok_or("the movie sound has no place")?;
    let lead_ms: f64 = header(&request, "x-commy-lead").ok_or("the movie sound has no lead")?;
    let samples = at_voice_rate(crate::speech::pcm_samples(&bytes), rate);
    let room_ahead_ms = header(&request, "x-commy-room").filter(|ahead| *ahead > 0.0);
    let feed = app.processor.lock_or_recover().program_feed();
    feed.set_room(room_ahead_ms.is_some());
    if let Some(ahead_ms) = room_ahead_ms {
        feed.guess_room(ms_samples(ahead_ms));
    }
    feed.push(at_voice_place(at, rate), lead_samples(lead_ms), &samples);
    Ok(sound_copy(feed.count()))
}

#[tauri::command]
pub fn watch_sound_stop(app: tauri::State<'_, App>) {
    app.processor.lock_or_recover().program_feed().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movie_sound_arrives_at_the_voice_rate() {
        assert_eq!(at_voice_rate(vec![0.5; 480], 48_000.0).len(), 480);
        let halved = at_voice_rate(vec![0.5; 960], 96_000.0);
        assert!((halved.len() as i64 - 480).abs() <= 1);
    }

    #[test]
    fn the_count_of_the_copy_is_told_in_milliseconds_and_decibels() {
        let count = ProgramCount { pieces: 50, sounding: 40, late: 2, placed: 1, read: 96_000, ahead: 2640, depth: 2640, mic_power: 0.01, sent_power: 0.0, room: true, found: 43_200, moved: 41_280, dialogue: 300, dropped: 240 };
        let told = SoundCopy { pieces: 50, sounding: 40, late: 2, placed: 1, read_ms: 2000, ahead_ms: 55, depth_ms: 55, mic_db: -20, sent_db: SILENT_DB, room: true, found_ms: 900, moved_ms: 860, dialogue: 300, dropped: 240 };
        assert_eq!(sound_copy(count), told);
    }

    #[test]
    fn the_place_and_the_lead_of_the_movie_sound_are_counted_at_the_voice_rate() {
        assert_eq!(at_voice_place(960.0, 48_000.0), 960);
        assert_eq!(at_voice_place(1920.0, 96_000.0), 960);
        assert_eq!(lead_samples(80.0), 3840);
        assert_eq!(lead_samples(5000.0), 9600);
    }
}
