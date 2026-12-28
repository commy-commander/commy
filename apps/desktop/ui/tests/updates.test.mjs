import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const { agoWords, updateStatusText, updateAction, outdatedNotice, readyNotice, installedVersionLines } = createRequire(import.meta.url)("../scripts/updates.js");
const now = 1_760_000_000_000;
const ago = secs => now / 1000 - secs;

test("check times read in plain words", () => {
  assert.equal(agoWords(ago(20), now), "just now");
  assert.equal(agoWords(ago(60), now), "1 minute ago");
  assert.equal(agoWords(ago(5 * 60), now), "5 minutes ago");
  assert.equal(agoWords(ago(3 * 3600), now), "3 hours ago");
  assert.equal(agoWords(ago(2 * 86400), now), "2 days ago");
});

test("up to date says when it last looked", () => {
  assert.equal(updateStatusText({ phase: "up_to_date", checked_at: ago(120) }, now), "You have the latest version. Checked 2 minutes ago.");
});

test("a download shows its progress, then asks for a restart", () => {
  assert.equal(updateStatusText({ phase: "downloading", version: "0.2.0", progress: 45 }, now), "Downloading Commy 0.2.0, 45%...");
  assert.equal(updateStatusText({ phase: "ready", version: "0.2.0" }, now), "Commy 0.2.0 is ready. Restart to finish updating.");
  assert.deepEqual(updateAction({ phase: "ready" }), { label: "Restart Now", action: "restart", disabled: false });
});

test("busy states disable the button", () => {
  assert.equal(updateAction({ phase: "checking" }).disabled, true);
  assert.equal(updateAction({ phase: "downloading" }).disabled, true);
  assert.equal(updateAction({ phase: "up_to_date" }).action, "check");
});

test("copies that cannot install point to the download page", () => {
  const status = { phase: "available", reason: "portable", version: "0.2.0", page: "https://example.test/r" };
  assert.match(updateStatusText(status, now), /download the new version yourself/);
  assert.deepEqual(updateAction(status), { label: "Download Page", action: "page", disabled: false });
});

test("a Flatpak points to the download page for new versions", () => {
  assert.equal(updateStatusText({ reason: "flatpak", phase: "idle" }, now), "This Flatpak updates when you install the newer one from the download page.");
  const status = { phase: "available", reason: "flatpak", version: "0.2.0", page: "https://example.test/r" };
  assert.deepEqual(updateAction(status), { label: "Download Page", action: "page", disabled: false });
});

test("development builds never check", () => {
  assert.equal(updateAction({ reason: "dev", phase: "idle" }).disabled, true);
  assert.equal(updateStatusText({ reason: "dev", phase: "idle" }, now), "Development builds do not update themselves.");
});

test("a failed check shows the reason", () => {
  assert.equal(updateStatusText({ phase: "failed", error: "Could not reach the update server.", checked_at: ago(10) }, now), "Could not reach the update server. Checked just now.");
});

test("with automatic updates off, a found version waits for Update Now", () => {
  const status = { phase: "available", can_install: true, reason: null, version: "0.2.2" };
  assert.equal(updateStatusText(status, now), "Commy 0.2.2 is out. Automatic updates are off, so click Update Now to install it.");
  assert.deepEqual(updateAction(status), { label: "Update Now", action: "check", disabled: false });
});

test("an outdated copy warns that it may not connect with the newest version", () => {
  const warning = "Commy 0.2.2 is out. Until you update, you may not be able to connect with people on the newest version.";
  assert.equal(outdatedNotice({ phase: "available", can_install: true, version: "0.2.2" }), warning);
  assert.equal(outdatedNotice({ phase: "available", reason: "portable", version: "0.2.2" }), warning);
  assert.equal(outdatedNotice({ phase: "available", reason: "package", version: "0.2.2" }), warning);
  assert.equal(outdatedNotice({ phase: "available", reason: "flatpak", version: "0.2.2" }), warning);
});

test("no outdated warning when current, busy, or on a store or development build", () => {
  assert.equal(outdatedNotice(null), null);
  assert.equal(outdatedNotice({ phase: "up_to_date" }), null);
  assert.equal(outdatedNotice({ phase: "downloading", version: "0.2.2" }), null);
  assert.equal(outdatedNotice({ phase: "ready", version: "0.2.2" }), null);
  assert.equal(outdatedNotice({ phase: "available", reason: "store", version: "0.2.2" }), null);
  assert.equal(outdatedNotice({ phase: "available", reason: "dev", version: "0.2.2" }), null);
});

test("a downloaded update offers a quiet restart instead of a warning", () => {
  assert.equal(readyNotice({ phase: "ready", version: "0.3.0" }), "Commy 0.3.0 is ready. Restart to update.");
  assert.equal(readyNotice({ phase: "downloading", version: "0.3.0", progress: 40 }), null);
  assert.equal(readyNotice({ phase: "available", version: "0.3.0" }), null);
  assert.equal(readyNotice(null), null);
});

test("the channel note explains each choice and the way back from a nightly", () => {
  const { channelNote } = createRequire(import.meta.url)("../scripts/updates.js");
  assert.match(channelNote({ current: "1.0.0" }, "nightly"), /most nights/);
  assert.match(channelNote({ current: "1.0.1-nightly.20261118.42" }, "latest"), /next release/);
  assert.match(channelNote({ current: "1.0.0" }, "latest"), /^Latest release gets each tested release/);
  assert.match(channelNote({ current: "1.3.0" }, "lts"), /one release behind/);
  assert.equal(channelNote({ current: "1.3.0" }, "pin:1.2.0"), "Commy stays on 1.2.0 until you pick something else here. Your servers, messages and settings stay as they are.");
  assert.match(channelNote({ current: "1.3.0", phase: "downloading", version: "1.2.0", pauses_auto_update: true }, "pin:1.2.0"), /automatic updates turn off/);
});

test("the update policy reads from the saved settings and goes back as the backend expects", () => {
  const { updatePolicyValue, updatePolicyFromValue } = createRequire(import.meta.url)("../scripts/updates.js");
  assert.equal(updatePolicyValue({ update_channel: "stable" }), "latest");
  assert.equal(updatePolicyValue({ update_channel: "preview", update_hold: null }), "nightly");
  assert.equal(updatePolicyValue({ update_channel: "stable", update_hold: "lts" }), "lts");
  assert.equal(updatePolicyValue({ update_channel: "stable", update_hold: { pin: "1.2.0" } }), "pin:1.2.0");
  assert.equal(updatePolicyValue(null), "latest");
  assert.deepEqual(updatePolicyFromValue("pin:1.2.0"), { pin: "1.2.0" });
  assert.equal(updatePolicyFromValue("lts"), "lts");
});

test("the version picker offers the last three releases and keeps a pin that has aged out", () => {
  const { pinChoices } = createRequire(import.meta.url)("../scripts/updates.js");
  const status = { versions: ["1.3.0", "1.2.5", "1.2.0", "1.1.0"] };
  assert.deepEqual(pinChoices(status, {}).map(c => c.value), ["pin:1.3.0", "pin:1.2.5", "pin:1.2.0"]);
  assert.deepEqual(pinChoices(status, { update_hold: { pin: "1.1.0" } }).map(c => c.value), ["pin:1.3.0", "pin:1.2.5", "pin:1.2.0", "pin:1.1.0"]);
  assert.equal(pinChoices(status, {})[0].label, "Commy 1.3.0");
  assert.deepEqual(pinChoices({}, {}), []);
});

test("going back to an older version says so instead of calling it new", () => {
  assert.equal(updateStatusText({ phase: "ready", version: "1.2.0", rollback: true }, now), "Commy 1.2.0 is ready. Restart to switch to it.");
  assert.equal(readyNotice({ phase: "ready", version: "1.2.0", rollback: true }), "Commy 1.2.0 is ready. Restart to switch to it.");
  assert.equal(updateStatusText({ phase: "available", version: "1.2.0", can_install: true, rollback: true }, now), "Commy 1.2.0 is the version you picked. Click Update Now to switch to it.");
  assert.equal(outdatedNotice({ phase: "available", version: "1.2.0", rollback: true }), null);
});

test("Commy Beta offers the newest Beta or an earlier Beta, never Nightly or LTS", () => {
  const { channelChoices, channelNote, pinChoices } = createRequire(import.meta.url)("../scripts/updates.js");
  assert.deepEqual(channelChoices({ beta: true }), { showNightly: false, showLts: false, latestLabel: "Newest Beta", pinGroupLabel: "Stay on one Beta" });
  assert.deepEqual(channelChoices({ beta: false }), { showNightly: true, showLts: true, latestLabel: "Latest release", pinGroupLabel: "Stay on one version" });
  assert.match(channelNote({ beta: true, current: "1.3.0-rc.8" }, "latest"), /^Commy Beta gets each new Beta/);
  assert.deepEqual(pinChoices({ beta: true, versions: ["1.3.0-rc.8", "1.3.0-rc.7", "1.3.0-rc.6"] }, {}).map(c => c.value), ["pin:1.3.0-rc.8", "pin:1.3.0-rc.7", "pin:1.3.0-rc.6"]);
});

test("the installed version names the app and, when the build has one, its build number", () => {
  assert.deepEqual(installedVersionLines({ current: "1.3.1", build: "506418" }), ["Commy 1.3.1", "Build 506418"]);
  assert.deepEqual(installedVersionLines({ current: "1.3.1-rc.2", build: "261228.1712", beta: true }), ["Commy Beta 1.3.1-rc.2", "Build 261228.1712"]);
  assert.deepEqual(installedVersionLines({ current: "1.3.1-dev", build: null }), ["Commy 1.3.1-dev"]);
  assert.deepEqual(installedVersionLines(null), []);
});
