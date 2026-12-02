import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { parkedInAfk, ownVoiceFlags, voiceKeyTitles, joinedVoiceWords } = require("../scripts/afk-voice.js");
const read = path => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const app = read("../scripts/app.js");
const html = read("../index.html");

const server = { id: "s1", name: "Hangout", afkChannel: "afk" };

test("sitting in the server's AFK room counts as parked", () => {
  assert.equal(parkedInAfk({ voiceChannelId: "afk", voiceServer: server }), true);
  assert.equal(parkedInAfk({ voiceChannelId: "general", voiceServer: server }), false);
  assert.equal(parkedInAfk({ voiceChannelId: null, voiceServer: server }), false);
  assert.equal(parkedInAfk({ voiceChannelId: "afk", voiceServer: { ...server, afkChannel: null } }), false);
  assert.equal(parkedInAfk({ voiceChannelId: "afk", voiceServer: { ...server, call: "friend" } }), false, "a call is never AFK");
});

test("the app's own word about the room wins over what the server looked like at join time", () => {
  assert.equal(parkedInAfk({ voiceChannelId: "afk", voiceServer: server, afkSignal: { channel: "afk", afk: false } }), false, "AFK turned off while sitting there");
  assert.equal(parkedInAfk({ voiceChannelId: "lounge", voiceServer: server, afkSignal: { channel: "lounge", afk: true } }), true, "a room made the AFK room while sitting there");
  assert.equal(parkedInAfk({ voiceChannelId: "general", voiceServer: server, afkSignal: { channel: "afk", afk: true } }), false, "an old word about another room is ignored");
});

test("AFK shows muted and deafened and leaves your own choice alone underneath", () => {
  assert.deepEqual(ownVoiceFlags({ muted: false, deafened: false }, true), { afk: true, muted: true, deafened: true });
  assert.deepEqual(ownVoiceFlags({ muted: true, deafened: false }, false), { afk: false, muted: true, deafened: false });
  assert.deepEqual(ownVoiceFlags({ muted: false, deafened: false }, false), { afk: false, muted: false, deafened: false });
  assert.deepEqual(ownVoiceFlags(null, false), { afk: false, muted: false, deafened: false });
});

test("the mute and deafen keys say why they are off while AFK", () => {
  assert.deepEqual(voiceKeyTitles(ownVoiceFlags({}, true), "Hold V to talk"), { mute: "Muted while AFK", deafen: "Deafened while AFK" });
  assert.deepEqual(voiceKeyTitles(ownVoiceFlags({ muted: true }, false), "Hold V to talk"), { mute: "Unmute", deafen: "Deafen" });
  assert.deepEqual(voiceKeyTitles(ownVoiceFlags({}, false), "Hold V to talk"), { mute: "Hold V to talk", deafen: "Deafen" });
  assert.deepEqual(voiceKeyTitles(ownVoiceFlags({ muted: true, deafened: true }, false), ""), { mute: "Unmute", deafen: "Undeafen" });
});

test("joining the AFK room says you are muted and deafened there", () => {
  assert.equal(joinedVoiceWords("AFK", true), "Joined AFK. You're muted and deafened here.");
  assert.equal(joinedVoiceWords("General", false), "Joined voice: General");
});

test("every way to toggle your mic or headset refuses while AFK and every key and row paints from the AFK-aware flags", () => {
  assert.match(html, /<script src="scripts\/afk-voice\.js"><\/script>/);
  assert.match(app, /\$\("mute-btn"\)\.onclick = async \(\) => \{\n    if \(afkHoldsVoiceKeys\(\)\) return;/);
  assert.match(app, /\$\("deafen-btn"\)\.onclick = async \(\) => \{\n    if \(afkHoldsVoiceKeys\(\)\) return;/);
  assert.match(app, /listen\("voice-afk"/);
  assert.doesNotMatch(app, /setIcon\(\$\("(?:phone-voice|mute|deafen)-(?:mute|deafen|btn)"\), state\.voice\./);
  assert.match(app, /afkChannel: state\.currentServer\.afk_channel \|\| null/);
});

test("the camera turns off on reaching the AFK room by any road and can't be turned on there", () => {
  assert.match(app, /async function startCamera\(\) \{\n  if \(!state\.voiceServer \|\| cam\.pipe\) return;\n  if \(myVoice\(\)\.afk\) \{/);
  assert.match(app, /async function turnCameraOffForAfk\(\) \{\n  if \(!state\.cameraOn \|\| !myVoice\(\)\.afk\) return;\n  await stopCamera\(\);/);
  for (const road of ['listen("voice-afk"', 'listen("afk-moved"', 'listen("voice-moved"']) {
    const from = app.indexOf(road);
    assert.ok(from > 0, road);
    assert.ok(app.slice(from, app.indexOf("});", app.indexOf("turnCameraOffForAfk", from)) + 3).includes("turnCameraOffForAfk()"), road);
  }
  assert.match(app, /playJoinCue\(state\.currentServer, \[state\.user\.id\]\);\n    await turnCameraOffForAfk\(\);/);
  assert.match(app, /listen\("camera-off-afk"/);
});
