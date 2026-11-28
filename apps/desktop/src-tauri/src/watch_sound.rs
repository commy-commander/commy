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

#[tauri::command]
pub fn watch_sound(app: tauri::State<'_, App>, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected the movie sound".into());
    };
    if bytes.len() > MAX_SOUND_BYTES {
        return Err("too much movie sound at once".into());
    }
    let rate: f32 = request
        .headers()
        .get("x-commy-rate")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .filter(|rate: &f32| rate.is_finite() && *rate > 0.0)
        .ok_or("the movie sound has no sample rate")?;
    let samples = at_voice_rate(crate::speech::pcm_samples(bytes), rate);
    app.processor.lock_or_recover().program_feed().push(&samples);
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
}
