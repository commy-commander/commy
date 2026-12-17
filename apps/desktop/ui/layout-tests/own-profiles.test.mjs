import test from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { launchWithOwnProfiles, turnOffPasswordManager } from "./browser.mjs";

const prefsOf = folder => JSON.parse(readFileSync(join(folder, "Default", "Preferences"), "utf8"));

test("a fresh profile starts with the password manager and autofill off", () => {
  const prefs = prefsOf(turnOffPasswordManager(mkdtempSync(join(tmpdir(), "prefs-"))));
  assert.equal(prefs.credentials_enable_service, false);
  assert.equal(prefs.credentials_enable_autosignin, false);
  assert.equal(prefs.profile.password_manager_enabled, false);
  assert.equal(prefs.autofill.profile_enabled, false);
});

test("an existing profile keeps its other settings when the password manager is turned off", () => {
  const folder = mkdtempSync(join(tmpdir(), "prefs-"));
  mkdirSync(join(folder, "Default"));
  writeFileSync(join(folder, "Default", "Preferences"), JSON.stringify({ profile: { name: "Bench", password_manager_enabled: true }, intl: { accept_languages: "en-US" } }));
  const prefs = prefsOf(turnOffPasswordManager(folder));
  assert.equal(prefs.profile.name, "Bench");
  assert.equal(prefs.profile.password_manager_enabled, false);
  assert.equal(prefs.intl.accept_languages, "en-US");
  assert.equal(prefs.credentials_enable_service, false);
});

test("each context gets its own profile folder, and every one is removed on close", async () => {
  const before = new Set(readdirSync(tmpdir()).filter(name => name.startsWith("commy-ui-profile-")));
  const browser = launchWithOwnProfiles();
  const first = await browser.newContext({ viewport: { width: 800, height: 600 }, locale: "en-US" });
  const second = (await browser.newPage()).context();
  try {
    assert.notEqual(first, second);
    const made = readdirSync(tmpdir()).filter(name => name.startsWith("commy-ui-profile-") && !before.has(name));
    assert.equal(made.length, 2);
    for (const name of made) assert.equal(prefsOf(join(tmpdir(), name)).credentials_enable_service, false);
  } finally {
    await browser.close();
  }
  assert.deepEqual(readdirSync(tmpdir()).filter(name => name.startsWith("commy-ui-profile-") && !before.has(name)), []);
});
