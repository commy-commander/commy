import assert from "node:assert/strict";
import { test } from "node:test";
import { areaOf, changeType, globToRegExp, loadMap, overrideFrom, pickSize } from "./size.mjs";

const map = loadMap();

test("globs match the way the map means them", () => {
  assert.ok(globToRegExp("docs/**").test("docs/ui-rules.md"));
  assert.ok(globToRegExp("**/*.md").test("README.md"));
  assert.ok(globToRegExp("**/*.md").test("deploy/FORGE.md"));
  assert.ok(globToRegExp("crates/*/tests/**").test("crates/commy-sync/tests/join.rs"));
  assert.ok(!globToRegExp("crates/*/tests/**").test("crates/commy-sync/src/tests.rs"));
  assert.ok(globToRegExp("apps/desktop/ui/scripts/sync-*.js").test("apps/desktop/ui/scripts/sync-host.js"));
});

test("titles give the change type", () => {
  assert.equal(changeType("feat(store): add bots"), "Feature");
  assert.equal(changeType("fix: keep the bar inside"), "Fix");
  assert.equal(changeType("style(ui): rounder corners"), "Tweak");
  assert.equal(changeType("docs: rules page"), "Skip");
  assert.equal(changeType("no prefix at all"), "Tweak");
});

test("a body line sets the size", () => {
  assert.equal(overrideFrom("Some text\nBench size: feature\n"), "Feature");
  assert.equal(overrideFrom("bench size: Skip"), "Skip");
  assert.equal(overrideFrom("nothing here"), null);
});

test("docs, tests and CI files skip every gate", () => {
  const result = pickSize({ files: ["docs/features.md", "apps/desktop/ui/layout-tests/call-bar.test.mjs", ".github/workflows/ui.yml"], title: "fix: tidy" }, map);
  assert.equal(result.size, "Skip");
  assert.deepEqual(result.gates, []);
});

test("a screen tweak gets the design gate only", () => {
  const result = pickSize({ files: ["apps/desktop/ui/styles/app.css"], title: "style(ui): softer shadow" }, map);
  assert.equal(result.size, "Tweak");
  assert.deepEqual(result.gates, ["design"]);
});

test("a screen fix wants a test that failed before", () => {
  const result = pickSize({ files: ["apps/desktop/ui/scripts/app.js"], title: "fix(ui): menu closes" }, map);
  assert.equal(result.size, "Fix");
  assert.deepEqual(result.gates, ["design", "test-first"]);
});

test("a screen feature gets design, sheet, works and the phones that night", () => {
  const result = pickSize({ files: ["apps/desktop/ui/scripts/store.js"], title: "feat(store): add-on page" }, map);
  assert.equal(result.size, "Feature");
  assert.deepEqual(result.gates, ["design", "sheet", "works", "devices-nightly"]);
});

test("a feature that syncs also gets the plumbing gate", () => {
  const result = pickSize({ files: ["apps/desktop/ui/scripts/store.js", "crates/commy-sync/src/lib.rs"], title: "feat(store): synced picks" }, map);
  assert.equal(result.size, "Plumbing");
  assert.deepEqual(result.gates, ["design", "sheet", "works", "plumbing", "devices-nightly", "test-first"]);
});

test("native phone fixes go to the real devices", () => {
  const result = pickSize({ files: ["apps/desktop/mobile/ios/Sources/Push.swift"], title: "fix(ios): push sound" }, map);
  assert.equal(result.size, "Fix");
  assert.deepEqual(result.gates, ["devices", "test-first"]);
});

test("files outside the map count as Plumbing", () => {
  const result = pickSize({ files: ["somewhere/new/thing.rs"], title: "fix: x" }, map);
  assert.equal(result.size, "Plumbing");
  assert.ok(result.unsure);
  assert.equal(areaOf("somewhere/new/thing.rs", map).name, "not in the map");
});

test("the body line can lower a size", () => {
  const result = pickSize({ files: ["crates/commy-sync/src/lib.rs"], title: "fix(sync): rename a field", body: "Bench size: Fix" }, map);
  assert.equal(result.size, "Fix");
  assert.deepEqual(result.gates, ["test-first"]);
});

test("the body line can raise a size", () => {
  const result = pickSize({ files: ["apps/desktop/ui/styles/app.css"], title: "style: new menu look", body: "Bench size: Feature" }, map);
  assert.equal(result.size, "Feature");
  assert.ok(result.gates.includes("works"));
});

test("Skip in the body clears every gate", () => {
  const result = pickSize({ files: ["apps/desktop/ui/scripts/app.js"], title: "fix: x", body: "Bench size: Skip" }, map);
  assert.equal(result.size, "Skip");
  assert.deepEqual(result.gates, []);
});

test("every top-level folder in the repo is in the map", () => {
  const folders = ["apps/desktop/ui/x", "apps/desktop/src-tauri/src/main.rs", "apps/desktop/mobile/x", "apps/desktop/tools/x", "apps/file-store/x", "apps/installer/x", "apps/streamdeck/x", "apps/tv/x", "apps/web/x", "auth/src/x", "crates/commy-audio/src/x", "deploy/x", "docs/x", "Cargo.toml"];
  for (const file of folders) assert.notEqual(areaOf(file, map).name, "not in the map", file);
});

test("release, backup and forge files are ops, not plumbing", () => {
  const result = pickSize({ files: ["deploy/releases/prune.mjs", "deploy/backup/run.sh"], title: "fix(releases): keep files" }, map);
  assert.equal(result.size, "Fix");
  assert.deepEqual(result.gates, ["test-first"]);
});

test("the web client's sync session is plumbing", () => {
  const result = pickSize({ files: ["apps/web/src/session/sync.rs"], title: "fix(web): apply entries early" }, map);
  assert.equal(result.size, "Plumbing");
});
