import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { shareAudioChoice, shareAudioSaveValue, streamVolumePercent, streamVolumeGain, streamVolumeTitle, streamVolumeIcon, streamMuteTitle, streamMuteTarget, liveToastText, liveSourceText, liveRateText, sharerFrameCounts, sharerFps } = require("../scripts/stream-audio.js");

test("share audio defaults on where it is supported and stays off where it is not", () => {
  assert.equal(shareAudioChoice(null, true), true);
  assert.equal(shareAudioChoice("on", true), true);
  assert.equal(shareAudioChoice("off", true), false);
  assert.equal(shareAudioChoice(null, false), false);
  assert.equal(shareAudioChoice("on", false), false);
  assert.equal(shareAudioSaveValue(true), "on");
  assert.equal(shareAudioSaveValue(false), "off");
});

test("the stream volume slider reads the saved gain with a full default", () => {
  assert.equal(streamVolumePercent({}), 100);
  assert.equal(streamVolumePercent(null), 100);
  assert.equal(streamVolumePercent({ stream_volume: 0.5 }), 50);
  assert.equal(streamVolumePercent({ stream_volume: 7 }), 200);
  assert.equal(streamVolumePercent({ stream_volume: -1 }), 0);
});

test("slider positions become gains the backend accepts", () => {
  assert.equal(streamVolumeGain(100), 1);
  assert.equal(streamVolumeGain(0), 0);
  assert.equal(streamVolumeGain(250), 2);
  assert.equal(streamVolumeGain(NaN), 1);
});

test("the mute key silences the stream, then brings back the volume from before", () => {
  assert.equal(streamMuteTarget(60, null), 0);
  assert.equal(streamMuteTarget(0, "60"), 60);
  assert.equal(streamMuteTarget(0, "900"), 200);
  for (const lost of [null, "", "0", "-5", "loud"]) assert.equal(streamMuteTarget(0, lost), 100, `${lost} falls back to full`);
  assert.equal(streamMuteTitle(60), "Mute stream");
  assert.equal(streamMuteTitle(0), "Unmute stream");
  assert.equal(streamVolumeIcon(1), "volume-2");
  assert.equal(streamVolumeIcon(0), "volume-x");
});

test("copy names the volume or the muted stream", () => {
  assert.equal(streamVolumeTitle(0), "Stream muted");
  assert.equal(streamVolumeTitle(80), "Stream volume 80%");
  assert.equal(liveToastText("Display 1", true), "You are live with audio: Display 1");
  assert.equal(liveToastText("Display 1", false), "You are live: Display 1");
  assert.equal(liveSourceText("Display 1", true), "Streaming Display 1 with audio");
  assert.equal(liveSourceText("Display 1", false), "Streaming Display 1");
  assert.equal(liveSourceText(null, true), "");
  assert.equal(liveRateText(60, { width: 3840, height: 2160 }), "60 fps · 3840×2160");
  assert.equal(liveRateText(30, { width: 0, height: 0 }), "30 fps");
  assert.equal(liveRateText(12), "12 fps");
});

test("the sharer's rate follows the H.264 copy when it runs faster than the JPEG copy", () => {
  const counts = own => sharerFrameCounts(own);
  const before = { counts: counts({ frames: 100, lane_frames: [200, 100] }), at: 0 };
  const after = { counts: counts({ frames: 130, lane_frames: [260, 130] }), at: 1000 };
  assert.equal(sharerFps(before, after), 60);
});

test("the sharer's rate is the JPEG copy's when no H.264 copy runs", () => {
  const before = { counts: sharerFrameCounts({ frames: 10 }), at: 0 };
  const after = { counts: sharerFrameCounts({ frames: 40, lane_frames: [] }), at: 1000 };
  assert.equal(sharerFps(before, after), 30);
});

test("the sharer's rate waits a sample when the counters start over or change shape", () => {
  const before = { counts: sharerFrameCounts({ frames: 500, lane_frames: [900] }), at: 0 };
  assert.equal(sharerFps(before, { counts: sharerFrameCounts({ frames: 5, lane_frames: [9] }), at: 1000 }), null);
  assert.equal(sharerFps(before, { counts: sharerFrameCounts({ frames: 530 }), at: 1000 }), null);
  assert.equal(sharerFps(before, { counts: before.counts, at: 0 }), null);
});
