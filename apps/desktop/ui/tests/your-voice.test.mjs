import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { YOUR_VOICE_SHORTEST_SECS, YOUR_VOICE_LONGEST_SECS, YOUR_VOICE_WALL_SECS, offersYourVoice, yourVoiceStateText, yourVoiceButtons } = require("../scripts/your-voice.js");

const read = (...parts) => readFileSync(new URL(`../${parts.join("/")}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const html = read("index.html");
const lib = read("..", "src-tauri", "src", "lib.rs");
const state = read("..", "src-tauri", "src", "state.rs");

test("only apps that can keep a voice print offer the setting", () => {
  assert.equal(offersYourVoice({ your_voice_only: false }), true);
  assert.equal(offersYourVoice({ noise_cancellation: true }), false);
  assert.equal(offersYourVoice(null), false);
});

test("the setting is off until the person turns it on", () => {
  assert.match(state, /your_voice_only: false,/);
  assert.match(html, /id="your-voice-card"[^>]*native-only hidden|class="[^"]*native-only hidden"[^>]*id="your-voice-card"/);
});

test("nothing can be switched on before the voice is learned", () => {
  const fresh = yourVoiceButtons({ learned: false, on: false }, "idle", 0);
  assert.equal(fresh.toggleEnabled, false);
  assert.equal(fresh.remove, false);
  assert.equal(fresh.learn, true);
  assert.match(yourVoiceStateText({ learned: false }, "idle", 0), /hasn't learned your voice/);
});

test("Done waits for enough reading and the recording stops by itself", () => {
  assert.ok(YOUR_VOICE_SHORTEST_SECS >= 20 && YOUR_VOICE_LONGEST_SECS > YOUR_VOICE_SHORTEST_SECS);
  const early = yourVoiceButtons(null, "recording", YOUR_VOICE_SHORTEST_SECS - 1);
  assert.equal(early.done, true);
  assert.equal(early.doneEnabled, false);
  assert.equal(early.script, true);
  assert.equal(early.toggleEnabled, false);
  assert.match(yourVoiceStateText(null, "recording", 5), new RegExp(`${YOUR_VOICE_SHORTEST_SECS - 5} more seconds`));
  assert.equal(yourVoiceButtons(null, "recording", YOUR_VOICE_SHORTEST_SECS).doneEnabled, true);
});

test("a learned voice can be deleted and learned again", () => {
  const learned = yourVoiceButtons({ learned: true, on: true }, "idle", 0);
  assert.equal(learned.remove, true);
  assert.equal(learned.toggleEnabled, true);
  assert.equal(learned.learnLabel, "Learn again");
  assert.match(yourVoiceStateText({ learned: true, on: true }, "idle", 0), /^On\./);
  assert.match(yourVoiceStateText({ learned: true, on: false }, "idle", 0), /Turn the switch on/);
});

test("the card says the print stays on this device, and the app has a delete command", () => {
  assert.match(html, /Your voice print stays on this device\./);
  assert.match(html, /id="your-voice-delete"/);
  for (const command of ["your_voice_status", "start_voice_print", "voice_print_speech_seconds", "cancel_voice_print", "finish_voice_print", "set_your_voice_only", "delete_voice_print"]) {
    assert.match(lib, new RegExp(`fn ${command}\\(`));
    assert.match(lib, new RegExp(`^\\s+${command},$`, "m"));
  }
});

test("deleting the voice asks once, in place", () => {
  const asking = yourVoiceButtons({ learned: true, on: true }, "confirm-delete", 0);
  assert.equal(asking.confirmRemove, true);
  assert.equal(asking.remove, false);
  assert.equal(asking.learn, false);
  assert.equal(asking.toggleEnabled, false);
  assert.match(yourVoiceStateText({ learned: true, on: true }, "confirm-delete", 0), /Delete your voice print from this device\?/);
  assert.match(html, /id="your-voice-yes-delete"/);
  assert.match(html, /id="your-voice-keep"/);
  assert.doesNotMatch(read("scripts", "your-voice.js"), /confirm\(/);
});

test("reading shows how far along it is", () => {
  assert.equal(yourVoiceButtons(null, "recording", 0).progress, 0);
  assert.equal(yourVoiceButtons(null, "recording", YOUR_VOICE_SHORTEST_SECS * 2).progress, 1);
});

test("the reading clock counts speech the app heard, not time since the tap", () => {
  const source = read("scripts", "your-voice.js");
  assert.match(source, /invokeFn\("voice_print_speech_seconds"\)/);
  assert.ok(YOUR_VOICE_WALL_SECS > YOUR_VOICE_LONGEST_SECS && YOUR_VOICE_WALL_SECS < 90);
  assert.match(read("..", "src-tauri", "src", "your_voice.rs"), /SpeechClock/);
});
