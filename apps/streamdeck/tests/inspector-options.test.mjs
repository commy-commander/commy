import assert from "node:assert/strict";
import test from "node:test";

import {
  fileStem,
  findSound,
  matchingGroups,
  preferredUploadServer,
  serverOptions,
  settingsFor,
  soundEmoji,
  soundGroups,
  UPLOAD_PART_CHARS,
  uploadParts,
  uploadServers,
  VOICE_SERVER,
  whereKeyPlays,
} from "../chat.commy.soundboard.sdPlugin/ui/inspector-options.js";

const list = {
  voice_server: null,
  defaults: [{ name: "default:airhorn", label: "Airhorn", emoji: null }],
  servers: [
    { id: "s1", name: "Friends", can_play: true, sounds: [{ name: "boom", label: "boom", emoji: "💥" }] },
    { id: "s2", name: "Work", can_play: false, sounds: [] },
  ],
};

test("the voice server comes first and servers without access are disabled", () => {
  const options = serverOptions(list, "");
  assert.equal(options[0].value, VOICE_SERVER);
  assert.deepEqual(options.map(o => o.disabled), [false, false, true]);
});

test("a server the user left stays visible so the key keeps its setting", () => {
  const options = serverOptions(list, "gone");
  assert.equal(options.at(-1)?.value, "gone");
  assert.equal(options.at(-1)?.disabled, true);
});

test("server sounds come before the built in ones", () => {
  assert.deepEqual(soundGroups(list, "s1").map(g => g.label), ["Friends", "Built in"]);
  assert.deepEqual(soundGroups(list, "").map(g => g.label), ["Built in"]);
  assert.deepEqual(soundGroups(list, "s2").map(g => g.label), ["Built in"]);
});

test("saved settings carry the label and emoji the key shows", () => {
  const groups = soundGroups(list, "s1");
  assert.deepEqual(settingsFor("s1", findSound(groups, "boom")), { server: "s1", sound: "boom", label: "boom", emoji: "💥" });
  assert.deepEqual(settingsFor("s1", findSound(groups, "missing")), { server: "s1" });
});

test("only servers that let you add sounds are offered for uploads, voice server first", () => {
  const upload = {
    voice_server: "s3",
    defaults: [],
    servers: [
      { id: "s1", name: "Friends", can_play: true, can_add: true, sounds: [] },
      { id: "s2", name: "Work", can_play: true, can_add: false, sounds: [] },
      { id: "s3", name: "Zoo", can_play: true, can_add: true, sounds: [] },
    ],
  };
  const options = uploadServers(upload);
  assert.deepEqual(options, [{ value: "s3", label: "Zoo" }, { value: "s1", label: "Friends" }]);
  assert.equal(preferredUploadServer(options, { server: "s1" }), "s1");
  assert.equal(preferredUploadServer(options, { server: "s2" }), "s3");
  assert.equal(preferredUploadServer([], { server: "s1" }), "");
});

test("uploads are split into parts that join back to the same data", () => {
  const data = "x".repeat(UPLOAD_PART_CHARS * 2 + 5);
  const parts = uploadParts(data);
  assert.equal(parts.length, 3);
  assert.equal(parts.join(""), data);
  assert.deepEqual(uploadParts(""), [""]);
});

test("file names become a starting sound name and empty emoji is left out", () => {
  assert.equal(fileStem("C:\\fakepath\\Big Boom.mp3"), "Big Boom");
  assert.equal(fileStem("/Users/me/clip.final.wav"), "clip.final");
  assert.equal(fileStem(".hidden"), ".hidden");
  assert.equal(soundEmoji("  "), null);
  assert.equal(soundEmoji(" 💥 "), "💥");
});

const sharing = {
  voice_server: null,
  defaults: [],
  servers: [
    { id: "s1", name: "Friends", can_play: true, shared: true, sounds: [] },
    { id: "s2", name: "Work", can_play: true, shared: false, sounds: [] },
    { id: "s3", name: "Old app", can_play: true, sounds: [] },
    { id: "s4", name: "Muted", can_play: false, shared: true, sounds: [] },
  ],
};

test("servers that share their sounds say the key plays in any server", () => {
  const labels = serverOptions(sharing, "").map(o => o.label);
  assert.deepEqual(labels.slice(1), ["Friends (plays in any server)", "Work", "Old app", "Muted (no soundboard access)"]);
});

test("the inspector says where a key plays", () => {
  assert.match(whereKeyPlays(sharing, VOICE_SERVER), /voice channel you are in/);
  assert.match(whereKeyPlays(sharing, "s1"), /Friends shares its sounds/);
  assert.match(whereKeyPlays(sharing, "s2"), /only while you are in voice in Work/);
  assert.match(whereKeyPlays(sharing, "s3"), /only while you are in voice in Old app/);
  assert.equal(whereKeyPlays(sharing, "s4"), "");
  assert.equal(whereKeyPlays(sharing, "gone"), "");
});

const many = [
  { label: "Friends", sounds: [{ name: "sad_trombone", label: "sad_trombone", emoji: null }, { name: "boom", label: "boom", emoji: "💥" }] },
  { label: "Built in", sounds: [{ name: "default:airhorn", label: "Airhorn", emoji: null }] },
];

test("sound search keeps matching sounds and drops empty groups", () => {
  assert.deepEqual(matchingGroups(many, "", undefined), many);
  const found = matchingGroups(many, "SAD trom", undefined);
  assert.deepEqual(found.map(g => g.label), ["Friends"]);
  assert.deepEqual(found[0].sounds.map(s => s.name), ["sad_trombone"]);
  assert.deepEqual(matchingGroups(many, "built", undefined).map(g => g.label), ["Built in"]);
  assert.deepEqual(matchingGroups(many, "nothing", undefined), []);
});

test("the key's chosen sound stays listed while searching", () => {
  const found = matchingGroups(many, "airhorn", "boom");
  assert.deepEqual(found.map(g => g.sounds.map(s => s.name)), [["boom"], ["default:airhorn"]]);
});
