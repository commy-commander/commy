use crate::lock_or_recover::LockOrRecover;
use crate::state::App;

const MAX_SOUND_BYTES: usize = 256 * 1024;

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

fn lead_samples(lead_ms: f64) -> i64 {
    let lead_ms = lead_ms.min(f64::from(commy_audio::echo::PROGRAM_LEAD_MAX_MS));
    (lead_ms * f64::from(commy_audio::SAMPLE_RATE) / 1000.0).round() as i64
}

#[tauri::command]
pub fn watch_sound(app: tauri::State<'_, App>, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected the movie sound".into());
    };
    if bytes.len() > MAX_SOUND_BYTES {
        return Err("too much movie sound at once".into());
    }
    let rate = header(&request, "x-commy-rate").filter(|rate| *rate > 0.0).ok_or("the movie sound has no sample rate")? as f32;
    let at: f64 = header(&request, "x-commy-at").ok_or("the movie sound has no place")?;
    let lead_ms: f64 = header(&request, "x-commy-lead").ok_or("the movie sound has no lead")?;
    let samples = at_voice_rate(crate::speech::pcm_samples(bytes), rate);
    app.processor.lock_or_recover().program_feed().push(at_voice_place(at, rate), lead_samples(lead_ms), &samples);
    Ok(())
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
    fn the_place_and_the_lead_of_the_movie_sound_are_counted_at_the_voice_rate() {
        assert_eq!(at_voice_place(960.0, 48_000.0), 960);
        assert_eq!(at_voice_place(1920.0, 96_000.0), 960);
        assert_eq!(lead_samples(80.0), 3840);
        assert_eq!(lead_samples(5000.0), 9600);
    }
}
