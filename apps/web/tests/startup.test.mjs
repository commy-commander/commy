import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { WEB_START_SKIP_AFTER_MS, webStartupView, WEB_DEFAULTS } = require("../ui/web-commands.js");

const repo = join(import.meta.dirname, "..", "..", "..");
const read = (...path) => readFileSync(join(repo, ...path), "utf8").replace(/\r\n/g, "\n");

test("the browser shows the sync cover instead of opening blank", () => {
  assert.equal("startup_status" in WEB_DEFAULTS, false);
  assert.equal("startup_continue" in WEB_DEFAULTS, false);
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.match(bridge, /if \(cmd === "startup_status" \|\| cmd === "startup_first_load"\) return startupView\(\);/);
  assert.match(bridge, /listeners\.set\("web-servers-progress"/);
  assert.match(read("apps", "web", "src", "session.rs"), /self\.emit\("web-servers-progress", json!\(\{ "here": here, "total": total \}\)\);/);
});

test("it opens the account first, then counts servers in with real numbers", () => {
  const opening = webStartupView({ signedIn: true, unlock: null });
  assert.equal(opening.sync.state, "working");
  assert.equal(opening.sync.detail, "Opening your account");
  assert.equal(opening.sync.progress, null);
  assert.equal(opening.update.state, "skipped");
  const counting = webStartupView({ signedIn: true, unlock: "unlocked", here: 2, total: 5 });
  assert.equal(counting.sync.detail, "Bringing your servers here, 2 of 5");
  assert.equal(counting.sync.progress, 40);
  assert.equal(counting.ready, false);
  const unknown = webStartupView({ signedIn: true, unlock: "unlocked" });
  assert.equal(unknown.sync.detail, "Loading your servers");
  const loaded = webStartupView({ signedIn: true, unlock: "unlocked", here: 5, total: 5, loaded: true });
  assert.equal(loaded.sync.state, "done");
  assert.equal(loaded.ready, true);
});

test("it steps aside when the person has to do something", () => {
  assert.equal(webStartupView({ signedIn: false }), null);
  assert.equal(webStartupView({ signedIn: true, unlock: "asking" }), null);
  assert.equal(webStartupView({ signedIn: true, unlock: "locked" }), null);
  assert.equal(webStartupView({ signedIn: true, unlock: "signed_out" }), null);
});

test("offline, it says so and opens what this browser saved", () => {
  const view = webStartupView({ online: false, signedIn: true, unlock: "unlocked", total: 3 });
  assert.equal(view.offline, true);
  assert.equal(view.connection.state, "failed");
  assert.equal(view.sync.state, "skipped");
  assert.equal(view.ready, true);
});

test("a slow start offers to open Commy now", () => {
  assert.equal(webStartupView({ signedIn: true, unlock: "unlocked", waitedMs: WEB_START_SKIP_AFTER_MS - 1 }).can_skip, false);
  assert.equal(webStartupView({ signedIn: true, unlock: "unlocked", waitedMs: WEB_START_SKIP_AFTER_MS }).can_skip, true);
  assert.equal(webStartupView({ signedIn: true, unlock: "unlocked", loaded: true, waitedMs: 60_000 }).can_skip, false);
});
