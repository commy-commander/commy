import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { meterPercent, sensitivityLabel, meterState, meterView, inputModeCopy, talkKeyTitle, voiceInputState, TALK_RELEASE_OPTIONS, noiseEngineOf, offersNoiseEngines } = require("../scripts/voice-input.js");

test("the meter maps decibels full scale onto a bar", () => {
  assert.equal(meterPercent(-100), 0);
  assert.equal(meterPercent(0), 100);
  assert.equal(meterPercent(-50), 50);
  assert.equal(meterPercent(NaN), 0);
  assert.equal(meterPercent(5), 100);
});

test("the sensitivity label reads Automatic or the threshold", () => {
  assert.equal(sensitivityLabel(true, -20), "Automatic");
  assert.equal(sensitivityLabel(false, -42.6), "-43 dB");
  assert.equal(sensitivityLabel(false, undefined), "-45 dB");
});

test("the meter colours by the gate that is in force", () => {
  assert.equal(meterState(-30, false, -40, true), "open");
  assert.equal(meterState(-50, false, -40, true), "quiet");
  assert.equal(meterState(-30, true, -40, true), "open");
  assert.equal(meterState(-70, true, -40, true), "quiet");
  assert.equal(meterState(-30, false, -40, false), "idle");
});

test("a muted mic shows an empty, dimmed meter and says why, unless a mic test runs", () => {
  const base = { db: -30, auto: true, thresholdDb: -45 };
  assert.deepEqual(meterView({ ...base, inVoice: false, testing: false, muted: false }), { state: "idle", percent: 0, note: "Start a mic test or join a voice channel to see your level." });
  assert.deepEqual(meterView({ ...base, inVoice: true, testing: false, muted: false }), { state: "open", percent: 70, note: null });
  const muted = meterView({ ...base, inVoice: true, testing: false, muted: true });
  assert.equal(muted.state, "muted");
  assert.equal(muted.percent, 0);
  assert.match(muted.note, /muted, so your mic is off/);
  const testing = meterView({ ...base, inVoice: true, testing: true, muted: true });
  assert.equal(testing.percent, 70);
  assert.match(testing.note, /nobody hears you/);
  assert.equal(meterView({ ...base, inVoice: false, testing: true, muted: true }).state, "open");
});

test("settings read with defaults for older saves", () => {
  assert.deepEqual(voiceInputState({}), { mode: "voice_activity", talkKey: "Ctrl+Shift+Space", releaseMs: 200, muteKey: "", deafenKey: "", auto: true, thresholdDb: -45 });
  const s = voiceInputState({ input_mode: "push_to_talk", talk_key: "Alt+Q", talk_release_ms: 500, mute_hotkey: "Ctrl+M", deafen_hotkey: "", auto_sensitivity: false, sensitivity_db: -30 });
  assert.deepEqual(s, { mode: "push_to_talk", talkKey: "Alt+Q", releaseMs: 500, muteKey: "Ctrl+M", deafenKey: "", auto: false, thresholdDb: -30 });
  assert.equal(TALK_RELEASE_OPTIONS.some(([ms]) => ms === 200), true);
});

test("copy follows the mode and the talk key", () => {
  assert.equal(inputModeCopy("push_to_talk").title, "Push to Talk");
  assert.equal(inputModeCopy("voice_activity").title, "Voice Activity");
  assert.match(inputModeCopy("push_to_talk").text, /talk key/);
  assert.match(inputModeCopy("push_to_talk", true).text, /Hold to talk button/);
  assert.match(inputModeCopy("push_to_talk", false, true).text, /tab you are on/);
  assert.match(inputModeCopy("push_to_talk").text, /in any app/);
  assert.equal(talkKeyTitle("push_to_talk", "Alt+Q", false), "Hold Alt+Q to talk");
  assert.equal(talkKeyTitle("push_to_talk", "Alt+Q", true), "Talking (Alt+Q)");
  assert.equal(talkKeyTitle("voice_activity", "Alt+Q", true), "");
});

test("the noise filter reads Classic unless New was picked", () => {
  assert.equal(noiseEngineOf({}), "classic");
  assert.equal(noiseEngineOf(null), "classic");
  assert.equal(noiseEngineOf({ noise_engine: "neural" }), "neural");
  assert.equal(noiseEngineOf({ noise_engine: "loud" }), "classic");
});

test("the noise filter choice shows only where the app reports one", () => {
  assert.equal(offersNoiseEngines({ noise_engine: "classic" }), true);
  assert.equal(offersNoiseEngines({ noise_cancellation: true }), false);
  assert.equal(offersNoiseEngines(null), false);
});
