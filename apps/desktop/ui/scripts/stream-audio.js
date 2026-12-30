const SHARE_AUDIO_KEY = "commy.shareAudio";
const STREAM_VOLUME_MAX_PERCENT = 200;
const STREAM_VOLUME_FULL_PERCENT = 100;
const STREAM_VOLUME_BEFORE_MUTE_KEY = "commy.streamVolumeBeforeMute";

function shareAudioChoice(saved, supported) {
  if (!supported) return false;
  return saved !== "off";
}

function shareAudioSaveValue(checked) {
  return checked ? "on" : "off";
}

function streamVolumePercent(voice) {
  const gain = voice && Number.isFinite(voice.stream_volume) ? voice.stream_volume : 1;
  return Math.max(0, Math.min(STREAM_VOLUME_MAX_PERCENT, Math.round(gain * 100)));
}

function streamVolumeGain(percent) {
  const value = Number.isFinite(percent) ? percent : 100;
  return Math.max(0, Math.min(STREAM_VOLUME_MAX_PERCENT, value)) / 100;
}

function streamVolumeTitle(percent) {
  return percent === 0 ? t("ui.stream-muted") : t("ui.stream-volume-2", { percent });
}

function streamVolumeIcon(percent) {
  return percent === 0 ? "volume-x" : "volume-2";
}

function streamMuteTitle(percent) {
  return percent === 0 ? t("ui.unmute-stream") : t("ui.mute-stream");
}

function streamMuteTarget(percent, before) {
  if (percent > 0) return 0;
  const kept = Number(before);
  return kept > 0 ? Math.min(STREAM_VOLUME_MAX_PERCENT, Math.round(kept)) : STREAM_VOLUME_FULL_PERCENT;
}

function liveToastText(sourceName, audioShared) {
  return audioShared ? t("ui.you-are-live-with-audio", { sourceName }) : t("ui.you-are-live", { sourceName });
}

function liveSourceText(sourceName, audioShared) {
  return sourceName ? t("ui.streaming-2", { sourceName, value: audioShared ? " with audio" : "" }) : "";
}

function liveRateText(fps, size) {
  const rate = `${fps} fps`;
  return size && size.width > 0 && size.height > 0 ? `${rate} · ${size.width}×${size.height}` : rate;
}

function sharerFrameCounts(own) {
  const lanes = Array.isArray(own.lane_frames) ? own.lane_frames : [];
  return [own.frames, ...lanes].map(Number);
}

function sharerFps(before, after) {
  const seconds = (after.at - before.at) / 1000;
  if (!(seconds > 0) || before.counts.length !== after.counts.length) return null;
  const rates = after.counts
    .map((count, i) => count - before.counts[i])
    .filter(sent => Number.isFinite(sent) && sent >= 0)
    .map(sent => sent / seconds);
  return rates.length ? Math.round(Math.max(...rates)) : null;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { SHARE_AUDIO_KEY, STREAM_VOLUME_MAX_PERCENT, STREAM_VOLUME_BEFORE_MUTE_KEY, shareAudioChoice, shareAudioSaveValue, streamVolumePercent, streamVolumeGain, streamVolumeTitle, streamVolumeIcon, streamMuteTitle, streamMuteTarget, liveToastText, liveSourceText, liveRateText, sharerFrameCounts, sharerFps };
}
