import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync, statSync } from "node:fs";

const require = createRequire(import.meta.url);
const {
  MAX_ALERT_SOUNDS, ADD_ALERT_SOUND, NO_SOUND,
  isAlertSound, alertSoundId, builtInSoundLabel, voiceToggleCue, alertSoundChoices, resolveAlertSound, builtInSoundFile, joinSoundToPlay,
  JOIN_CUES, joinCueChoice, joinCueToPlay,
  voiceRosterChange, cuesAfterHold, channelSharers, shareRosterCue, monoSamples, soundLevel, playAlone,
} = require("../scripts/alert-sounds.js");

test("your own sounds have their own ids that never clash with built-in ones", () => {
  assert.ok(isAlertSound("custom:boop"));
  assert.ok(!isAlertSound("custom:"));
  assert.ok(!isAlertSound("ding"));
  assert.ok(!isAlertSound(undefined));
  assert.equal(alertSoundId("Big Boop!", []), "custom:big_boop");
  assert.equal(alertSoundId("big boop", ["custom:big_boop"]), "custom:big_boop_2");
  assert.equal(alertSoundId("big boop", ["custom:big_boop", "custom:big_boop_2"]), "custom:big_boop_3");
  assert.equal(alertSoundId("!!!", []), "custom:sound");
});

test("the sound lists show built-in sounds, then yours, then add and none", () => {
  const groups = alertSoundChoices(["ding", "ring"], [{ id: "custom:boop", name: "boop" }], true);
  assert.deepEqual(groups.map(g => g.label), ["Built in", "Your sounds", ""]);
  assert.deepEqual(groups[0].options, [{ value: "ding", label: "Ding" }, { value: "ring", label: "Ring" }]);
  assert.deepEqual(groups[1].options, [{ value: "custom:boop", label: "boop" }]);
  assert.deepEqual(groups[2].options.map(o => o.value), [ADD_ALERT_SOUND, NO_SOUND]);
  const full = alertSoundChoices(["ding"], [], false);
  assert.deepEqual(full.map(g => g.label), ["Built in", ""]);
  assert.deepEqual(full[1].options.map(o => o.value), [NO_SOUND]);
  assert.equal(builtInSoundLabel("notification"), "Notification");
  assert.equal(MAX_ALERT_SOUNDS, 10);
});

test("a deleted or missing sound of your own falls back to the built-in one", () => {
  const custom = [{ id: "custom:boop", name: "boop" }];
  assert.equal(resolveAlertSound(undefined, "ring", custom), "ring");
  assert.equal(resolveAlertSound("custom:boop", "ring", custom), "custom:boop");
  assert.equal(resolveAlertSound("custom:gone", "ring", custom), "ring");
  assert.equal(resolveAlertSound("none", "ring", custom), "none");
  assert.equal(resolveAlertSound("pop", "ring", custom), "pop");
});

test("a member's join sound plays only when one person joins and both sides allow it", () => {
  const joinSounds = { a: "blob-a", b: "default:airhorn" };
  const base = { joinSounds, allowed: true, hearJoinSounds: true };
  assert.equal(joinSoundToPlay({ ...base, joined: ["a"] }), "blob-a");
  assert.equal(joinSoundToPlay({ ...base, joined: ["b"] }), "default:airhorn");
  assert.equal(joinSoundToPlay({ ...base, joined: ["c"] }), null);
  assert.equal(joinSoundToPlay({ ...base, joined: ["a", "b"] }), null);
  assert.equal(joinSoundToPlay({ ...base, joined: ["a"], allowed: false }), null);
  assert.equal(joinSoundToPlay({ ...base, joined: ["a"], hearJoinSounds: false }), null);
  assert.equal(joinSoundToPlay({ ...base, joined: ["a"], joinSounds: undefined }), null);
});

test("when someone joins keeps the old switches' meaning until a pick is made", () => {
  assert.deepEqual(JOIN_CUES, ["theirs", "chime", "none"]);
  assert.equal(joinCueChoice({}, undefined), "theirs");
  assert.equal(joinCueChoice({ joinSounds: true }, "join"), "theirs");
  assert.equal(joinCueChoice({ joinSounds: false }, undefined), "chime");
  assert.equal(joinCueChoice({ joinSounds: true }, NO_SOUND), "none");
  assert.equal(joinCueChoice({ joinSounds: false }, NO_SOUND), "none");
  assert.equal(joinCueChoice({ whenJoins: "chime", joinSounds: true }, NO_SOUND), "chime");
  assert.equal(joinCueChoice({ whenJoins: "none" }, "join"), "none");
  assert.equal(joinCueChoice({ whenJoins: "loud" }, undefined), "theirs");
  assert.equal(joinCueChoice(null, undefined), "theirs");
});

test("no sound means silence, the usual chime never plays a member's clip, and their sound falls back to the chime", () => {
  const base = { joinSounds: { a: "blob-a" }, allowed: true };
  assert.deepEqual(joinCueToPlay({ ...base, joined: ["a"], cue: "theirs" }), { kind: "clip", clip: "blob-a" });
  assert.deepEqual(joinCueToPlay({ ...base, joined: ["b"], cue: "theirs" }), { kind: "chime" });
  assert.deepEqual(joinCueToPlay({ ...base, joined: ["a", "b"], cue: "theirs" }), { kind: "chime" });
  assert.deepEqual(joinCueToPlay({ ...base, joined: ["a"], allowed: false, cue: "theirs" }), { kind: "chime" });
  assert.deepEqual(joinCueToPlay({ ...base, joined: ["a"], cue: "chime" }), { kind: "chime" });
  assert.deepEqual(joinCueToPlay({ ...base, joined: ["a"], cue: "none" }), { kind: "none" });
  assert.deepEqual(joinCueToPlay({ ...base, joined: [], cue: "theirs" }), { kind: "none" });
});

test("a voice roster change names who joined and whether anyone left", () => {
  assert.deepEqual(voiceRosterChange(new Set(["a"]), new Set(["a", "b"])), { joined: ["b"], left: false, gone: [] });
  assert.deepEqual(voiceRosterChange(new Set(["a", "b"]), new Set(["b"])), { joined: [], left: true, gone: ["a"] });
  assert.deepEqual(voiceRosterChange(new Set(["a"]), new Set(["c"])), { joined: ["c"], left: true, gone: ["a"] });
  assert.deepEqual(voiceRosterChange(new Set(), new Set()), { joined: [], left: false, gone: [] });
});

test("the sharers in your voice channel leave out you and other channels", () => {
  const shares = [{ user: "me", channel: "v1" }, { user: "a", channel: "v1" }, { user: "b", channel: "v2" }];
  assert.deepEqual([...channelSharers(shares, "v1", "me")], ["a"]);
  assert.deepEqual([...channelSharers(undefined, "v1", "me")], []);
});

test("someone in your voice channel going live or ending a share gets its own chime", () => {
  const still = voiceRosterChange(new Set(["a"]), new Set(["a"]));
  assert.equal(shareRosterCue(new Set(), new Set(["a"]), still), "someone_shares");
  assert.equal(shareRosterCue(new Set(["a"]), new Set(), still), "someone_stops_sharing");
  assert.equal(shareRosterCue(new Set(["a"]), new Set(["a"]), still), null);
  assert.equal(shareRosterCue(new Set(["a"]), new Set(["b"]), voiceRosterChange(new Set(["a", "b"]), new Set(["a", "b"]))), "someone_shares");
});

test("joining or leaving voice while sharing plays only the join or leave sound", () => {
  assert.equal(shareRosterCue(new Set(), new Set(["b"]), voiceRosterChange(new Set(["a"]), new Set(["a", "b"]))), null);
  assert.equal(shareRosterCue(new Set(["a"]), new Set(), voiceRosterChange(new Set(["a"]), new Set())), null);
});

test("someone back in voice before their leave sound plays makes no sound at all", () => {
  const held = new Map([["a", {}]]);
  const back = cuesAfterHold(voiceRosterChange(new Set(["b"]), new Set(["a", "b"])), held);
  assert.deepEqual(back, { joined: [], back: ["a"], gone: [] });
  const fresh = cuesAfterHold(voiceRosterChange(new Set(["b"]), new Set(["b", "c"])), held);
  assert.deepEqual(fresh, { joined: ["c"], back: [], gone: [] });
  const leaving = cuesAfterHold(voiceRosterChange(new Set(["a", "b"]), new Set(["a"])), held);
  assert.deepEqual(leaving, { joined: [], back: [], gone: ["b"] });
});

test("a decoded sound becomes one channel for the chosen output", () => {
  const left = Float32Array.of(0.5, 1, -1);
  const right = Float32Array.of(0.5, 0, 1, 0.25);
  assert.deepEqual(Array.from(monoSamples([left, right])), [0.5, 0.5, 0]);
  assert.deepEqual(Array.from(monoSamples([left])), [0.5, 1, -1]);
  assert.equal(monoSamples([]).length, 0);
});

test("sound levels stay between silent and full", () => {
  assert.equal(soundLevel(0.4), 0.4);
  assert.equal(soundLevel(3), 1);
  assert.equal(soundLevel(-1), 0);
  assert.equal(soundLevel(undefined), 1);
});

test("the new look has its own sounds for a new message and a direct message, and every other sound stays", () => {
  const app = readFileSync(new URL("../scripts/app.js", import.meta.url), "utf8").replace(/\r\n/g, "\n");
  const files = { notification: "sounds/notification.mp3", ding: "sounds/ding.mp3", ring: "sounds/ring.wav" };
  const studio = { notification: "sounds/studio/notification.mp3", ding: "sounds/studio/ding.mp3" };
  assert.equal(builtInSoundFile("notification", files, studio, true), "sounds/studio/notification.mp3");
  assert.equal(builtInSoundFile("ding", files, studio, true), "sounds/studio/ding.mp3");
  assert.equal(builtInSoundFile("ring", files, studio, true), "sounds/ring.wav");
  assert.equal(builtInSoundFile("notification", files, studio, false), "sounds/notification.mp3");
  assert.equal(builtInSoundFile("ding", files, studio, false), "sounds/ding.mp3");
  assert.equal(builtInSoundFile("nothing", files, studio, true), null);
  assert.match(app, /const STUDIO_SOUND_FILES = \{ notification: "sounds\/studio\/notification\.mp3", ding: "sounds\/studio\/ding\.mp3" \};/);
  assert.match(app, /return builtInSoundFile\(name, SOUND_FILES, STUDIO_SOUND_FILES, studioLook\(\)\);/);
  for (const name of ["notification", "ding"]) assert.ok(statSync(new URL(`../sounds/studio/${name}.mp3`, import.meta.url)).size > 10000);
});

function fakeSound() {
  let finish;
  const sound = { stops: 0, ended: new Promise(resolve => { finish = resolve; }) };
  sound.stop = () => {
    sound.stops++;
    finish();
  };
  sound.finish = () => finish();
  return sound;
}

test("an alert that comes again while it plays starts over instead of stacking on itself", async () => {
  const playing = new Map();
  const first = playAlone(playing, "ding", fakeSound);
  const second = playAlone(playing, "ding", fakeSound);
  assert.equal(first.stops, 1);
  assert.equal(second.stops, 0);
  assert.equal(playing.get("ding"), second);
  const other = playAlone(playing, "ring", fakeSound);
  assert.equal(second.stops, 0, "a different sound plays alongside");
  await first.ended;
  assert.equal(playing.get("ding"), second, "the stopped one does not clear the new one");
  second.finish();
  other.finish();
  await second.ended;
  await other.ended;
  assert.equal(playing.size, 0);
  assert.equal(playAlone(playing, "ding", () => null), null);
  assert.equal(playing.size, 0);
});

test("muting, deafening and their undo each pick their own sound, and deafen wins when both change", () => {
  assert.equal(voiceToggleCue({ muted: false, deafened: false }, { muted: true, deafened: false }), "mute");
  assert.equal(voiceToggleCue({ muted: true, deafened: false }, { muted: false, deafened: false }), "unmute");
  assert.equal(voiceToggleCue({ muted: false, deafened: false }, { muted: true, deafened: true }), "deafen");
  assert.equal(voiceToggleCue({ muted: true, deafened: true }, { muted: false, deafened: false }), "undeafen");
  assert.equal(voiceToggleCue({ muted: true, deafened: false }, { muted: true, deafened: false }), null);
  assert.equal(voiceToggleCue(null, { muted: true }), null);
});

test("mute, deafen and screen share have their own sounds you can change in Settings", () => {
  const app = readFileSync(new URL("../scripts/app.js", import.meta.url), "utf8").replace(/\r\n/g, "\n");
  const cues = { mute: "mute", unmute: "unmute", deafen: "deafen", undeafen: "undeafen", share_start: "share-start", share_stop: "share-stop" };
  for (const [event, file] of Object.entries(cues)) {
    assert.match(app, new RegExp(`\\{ id: "${event}", get label\\(\\) \\{ return t\\("ui\\.[a-z-]+"\\); \\}, fallback: "${file}" \\}`), event);
    assert.ok(app.includes(`"${file}": "sounds/${file}.mp3"`) || app.includes(`${file}: "sounds/${file}.mp3"`), file);
    assert.ok(statSync(new URL(`../sounds/${file}.mp3`, import.meta.url)).size > 5000, file);
  }
  assert.equal(builtInSoundLabel("share-start"), "Share start");
  assert.equal((app.match(/playVoiceCue\(before\);/g) || []).length, 5, "the mute and deafen keys, the user menu and global hotkeys all play the cue");
  assert.match(app, /if \(!wasSharing\) playSound\("share_start"\);/);
  assert.match(app, /state\.shareSource = null;\n    playSound\("share_stop"\);/);
});
