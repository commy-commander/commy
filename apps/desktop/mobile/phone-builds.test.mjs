import { test } from "node:test";
import assert from "node:assert/strict";
import { pickPhoneBuilds, lastFinalRelease } from "./phone-builds.mjs";

test("an rc tag puts its own staging build on the test iPhone and tablet without sending it to Play and walks the journeys new since the last release", () => {
  assert.deepEqual(pickPhoneBuilds({ event: "push", refType: "tag", refName: "v1.3.0-rc.1" }), {
    android_mode: "play",
    ios_mode: "device",
    version: "1.3.0-rc.1",
    play_testing: "none",
    devices: "journeys",
    journeys_since: "",
  });
  assert.equal(pickPhoneBuilds({ event: "push", refType: "tag", refName: "v1.3.0-rc.2", lastRelease: "1.2.5" }).journeys_since, "v1.2.5");
});

test("the morning schedule puts a nightly test build on the phones and walks every journey", () => {
  const picked = pickPhoneBuilds({ event: "schedule", now: new Date("2026-12-10T10:24:00Z"), lastRelease: "1.2.5" });
  assert.equal(picked.version, "1.2.5-nightly.20261210");
  assert.equal(picked.ios_mode, "device");
  assert.equal(picked.devices, "journeys");
  assert.equal(picked.journeys_since, "");
  assert.equal(picked.play_testing, "none");
});

test("the evening schedule only builds the Android debug app", () => {
  const picked = pickPhoneBuilds({ event: "schedule", now: new Date("2026-12-10T19:48:00Z"), lastRelease: "1.2.5" });
  assert.deepEqual(picked, { android_mode: "debug", ios_mode: "none", version: "", play_testing: "none", devices: "none", journeys_since: "" });
});

test("a dispatch keeps what was asked for and the old defaults", () => {
  assert.deepEqual(pickPhoneBuilds({ event: "workflow_dispatch", android: "play", ios: "testflight", version: "1.3.0-rc.1", playTesting: "internal", devices: "none" }), {
    android_mode: "play",
    ios_mode: "testflight",
    version: "1.3.0-rc.1",
    play_testing: "internal",
    devices: "none",
    journeys_since: "",
  });
  assert.deepEqual(pickPhoneBuilds({ event: "workflow_dispatch" }), {
    android_mode: "debug",
    ios_mode: "simulator",
    version: "",
    play_testing: "internal",
    devices: "none",
    journeys_since: "",
  });
  assert.equal(pickPhoneBuilds({ event: "workflow_dispatch", devices: "journeys" }).devices, "journeys");
});

test("pull requests build the simulator app and merges to main build no iPhone app", () => {
  assert.equal(pickPhoneBuilds({ event: "pull_request" }).ios_mode, "simulator");
  assert.equal(pickPhoneBuilds({ event: "push", refType: "branch", refName: "main" }).ios_mode, "none");
  assert.equal(pickPhoneBuilds({ event: "push", refType: "branch", refName: "main" }).devices, "none");
});

test("the last final release skips rc tags", () => {
  assert.equal(lastFinalRelease(() => "v1.2.5\n"), "1.2.5");
  assert.equal(lastFinalRelease(() => { throw new Error("no tags"); }), "");
});
