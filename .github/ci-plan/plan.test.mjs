import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { areasOf, checkNameMatches, globToRegExp, loadMap, overrideFrom, parseMap, planChecks } from "./plan.mjs";

const map = loadMap();
const workflowsFolder = new URL("../workflows/", import.meta.url);

function planned(files, body = "", benchGates = []) {
  return planChecks({ files, body, benchGates }, map).checks.map(check => check.name);
}

function workflowJobNames(file) {
  const text = readFileSync(new URL(file, workflowsFolder), "utf8").replace(/\r\n/g, "\n");
  const workflow = /^name: (.+)$/m.exec(text)[1].trim();
  const jobs = text.slice(text.indexOf("\njobs:\n"));
  const names = [...jobs.matchAll(/^    name: (.+)$/gm)].map(([, name]) => name.replace(/\$\{\{[^}]*\}\}/g, "*").trim());
  const called = [...jobs.matchAll(/^    uses: \.\/\.github\/workflows\/([\w.-]+)$/gm)].map(([, called]) => called);
  return { workflow, names, called };
}

function everyRealCheck() {
  const files = readdirSync(workflowsFolder).filter(file => file.endsWith(".yml"));
  const byFile = Object.fromEntries(files.map(file => [file, workflowJobNames(file)]));
  const checks = [];
  for (const { workflow, names, called } of Object.values(byFile)) {
    for (const name of names) checks.push(`${workflow} / ${name}`);
    for (const file of called) for (const name of byFile[file]?.names || []) checks.push(`${workflow} / ${name}`);
  }
  return checks;
}

test("globs match folders, single segments and any depth", () => {
  assert.ok(globToRegExp("crates/**").test("crates/commy-net/src/lib.rs"));
  assert.ok(globToRegExp("**/*.md").test("README.md"));
  assert.ok(globToRegExp("**/*.md").test("docs/developers/privacy.md"));
  assert.ok(globToRegExp("apps/desktop/ui/scripts/*.test.*").test("apps/desktop/ui/scripts/app.test.mjs"));
  assert.ok(!globToRegExp("apps/desktop/ui/scripts/*.test.*").test("apps/desktop/ui/scripts/deep/app.test.mjs"));
  assert.ok(globToRegExp("**/tests/**").test("crates/commy-net/tests/stream.rs"));
  assert.ok(!globToRegExp("Cargo.toml").test("crates/commy-net/Cargo.toml"));
});

test("check names match with wildcards and loose spaces", () => {
  assert.ok(checkNameMatches("Mobile builds / Apple TV * build", "Mobile builds / Apple TV  build"));
  assert.ok(checkNameMatches("Mobile builds / Apple TV * build", "Mobile builds / Apple TV simulator build"));
  assert.ok(checkNameMatches("Bot builds / commy-bot *", "Bot builds / commy-bot Windows x64"));
  assert.ok(!checkNameMatches("UI checks / UI tests", "UI checks / UI tests extra"));
});

test("the map reader reads nested mappings, lists and empty lists", () => {
  const parsed = parseMap('top:\n  - "a/**"\nareas:\n  one:\n    paths:\n      - "x"\n    checks: []\n');
  assert.deepEqual(parsed, { top: ["a/**"], areas: { one: { paths: ["x"], checks: [] } } });
  assert.throws(() => parseMap("areas:\n  one: [x, y\n    nope\n"));
});

test("every area in the map has paths and a list of checks", () => {
  for (const [name, area] of Object.entries(map.areas)) {
    assert.ok(Array.isArray(area.paths) && area.paths.length, `${name} has paths`);
    assert.ok(Array.isArray(area.checks), `${name} has checks`);
  }
});

test("every check in the map is a job that exists in a workflow today", () => {
  const real = everyRealCheck();
  const named = [...map.always, ...Object.values(map.bench_gates).flat(), ...Object.values(map.areas).flatMap(area => area.checks)];
  for (const check of named) {
    assert.ok(real.some(name => checkNameMatches(check, name) || checkNameMatches(name, check)), `${check} is a real job`);
  }
});

test("PR 876, one commy-net file: Rust tests and the browser client, nothing for phones or the UI", () => {
  const checks = planned(["crates/commy-net/src/community_streams.rs"]);
  assert.ok(checks.includes("Rust checks / Linux tests"));
  assert.ok(checks.includes("Web client / Browser checks"));
  assert.ok(!checks.includes("UI checks / UI tests"));
  assert.ok(!checks.some(name => name.startsWith("Mobile builds")));
  assert.ok(!checks.some(name => name.startsWith("Server images")));
});

test("PR 835, developer docs only: Rust tests read them, nothing else but the secret scan", () => {
  assert.deepEqual(planned(["docs/developers/privacy.md"]), ["Rust checks / Linux tests", "Secret scan / gitleaks"]);
});

test("a plain docs change runs only the secret scan", () => {
  assert.deepEqual(planned(["docs/self-hosting.md", "README.md"]), ["Secret scan / gitleaks"]);
});

test("PR 865, a layout test only: UI checks and layout checks, not the Rust tests", () => {
  const checks = planned(["apps/desktop/ui/layout-tests/watch-sound-copy.test.mjs"]);
  assert.ok(checks.includes("UI checks / UI tests"));
  assert.ok(checks.includes("UI checks / Call bar layout"));
  assert.ok(!checks.includes("Rust checks / Linux tests"));
});

test("a unit test under ui/tests skips the layout checks", () => {
  const checks = planned(["apps/desktop/ui/tests/app-icons.test.mjs"]);
  assert.ok(checks.includes("UI checks / UI tests"));
  assert.ok(!checks.includes("UI checks / Call bar layout"));
});

test("PR 871, Plex sign-in on the TV, web and desktop: Apple TV and Android but not the iPhone", () => {
  const checks = planned([
    "apps/desktop/src-tauri/src/plex.rs",
    "apps/tv/app/Sources/PlexLibrary.swift",
    "apps/tv/app/Sources/PlexScreen.swift",
    "apps/web/src/session.rs",
    "apps/web/src/session/plex.rs",
    "crates/commy-plex/src/lib.rs",
    "crates/commy-plex/src/pin.rs",
    "crates/commy-plex/src/view.rs",
  ]);
  assert.ok(checks.includes("Mobile builds / Apple TV * build"));
  assert.ok(checks.includes("Mobile builds / Android *"));
  assert.ok(!checks.includes("Mobile builds / iOS * build"));
  assert.ok(checks.includes("Rust checks / Linux tests"));
  assert.ok(checks.includes("Web client / Browser build"));
});

test("PR 788, link previews: the live link check runs", () => {
  const checks = planned(["crates/commy-core/src/link_preview.rs", "crates/commy-core/src/link_preview/tiktok.rs"]);
  assert.ok(checks.includes("Link previews / Popular links still expand"));
});

test("PR 760, bot store in the UI and the account server: auth tests and the VPS stack, not sync", () => {
  const checks = planned(["apps/desktop/ui/scripts/bot-store.js", "auth/src/bot-listing.js", "auth/test/bot-listing.test.js", "crates/commy-bot/README.md"]);
  assert.ok(checks.includes("Server images / Auth server tests"));
  assert.ok(checks.includes("Server images / VPS setup end to end"));
  assert.ok(!checks.includes("Server images / Sync service tests"));
  assert.deepEqual(areasOf("auth/test/bot-listing.test.js", map), ["auth"]);
});

test("a Cargo.lock change wants the sync service tests", () => {
  assert.ok(planned(["Cargo.lock"]).includes("Server images / Sync service tests"));
  assert.ok(planned(["crates/commy-core/src/lib.rs"]).includes("Server images / Sync service tests"));
  assert.ok(planned(["crates/commy-privacy/src/lib.rs"]).includes("Server images / Sync service tests"));
});

test("a change under .github turns every area on", () => {
  const plan = planChecks({ files: [".github/workflows/ui.yml"], body: "" }, map);
  assert.ok(plan.everything);
  assert.ok(plan.checks.some(check => check.name === "Mobile builds / iOS * build"));
  assert.ok(!plan.checks.some(check => check.name === "Plumbing / Sync promises on a fresh local stack"), "the fresh stack check follows the bench size, which the Plumbing workflow reads itself");
});

test("a file the map does not know turns every area on and is listed", () => {
  const plan = planChecks({ files: ["somewhere-new/thing.txt"], body: "" }, map);
  assert.ok(plan.everything);
  assert.deepEqual(plan.unmatched, ["somewhere-new/thing.txt"]);
});

test("the bench size plumbing gate adds the fresh stack check", () => {
  assert.ok(planned(["crates/commy-sync/src/lib.rs"], "", ["plumbing"]).includes("Plumbing / Sync promises on a fresh local stack"));
  assert.ok(!planned(["crates/commy-sync/src/lib.rs"]).includes("Plumbing / Sync promises on a fresh local stack"));
});

test("the PR body can ask for everything or add and drop areas", () => {
  assert.deepEqual(overrideFrom("Some text\nCI: all\n"), { all: true, add: [], remove: [] });
  assert.deepEqual(overrideFrom("CI: +ios -web"), { all: false, add: ["ios"], remove: ["web"] });
  assert.equal(overrideFrom("no override here"), null);
  const checks = planned(["crates/commy-net/src/lib.rs"], "CI: +ios -web");
  assert.ok(checks.includes("Mobile builds / iOS * build"));
  assert.ok(!checks.includes("Web client / Browser checks"));
  assert.ok(planChecks({ files: ["README.md"], body: "CI: all" }, map).everything);
});

const wants = (files, pattern) => planned(files).includes(pattern);

test("the Rust tests run for every file a Rust test reads, and skip notes and the bot's client code", () => {
  for (const file of ["docs/developers/first-bot.md", "crates/commy-bot/clients/node/examples/ping.mjs", "apps/file-store/worker.js", "apps/desktop/mobile/sounds/commy_dm.wav", "apps/desktop/ui/images/commy-star-512.png"]) {
    assert.ok(wants([file], "Rust checks / Linux tests"), `${file} runs the Linux tests`);
  }
  assert.ok(!wants(["README.md", "crates/commy-core/NOTES.md"], "Rust checks / Linux tests"));
  assert.ok(!wants(["crates/commy-bot/clients/node/index.mjs"], "Rust checks / Linux tests"));
  assert.ok(wants(["crates/commy-core/src/lib.rs"], "Rust checks / Linux tests"));
  assert.ok(wants(["apps/tv/core/src/lib.rs"], "Rust checks / Linux tests"));
});

const phoneBuilds = (...files) => ({
  android: wants(files, "Mobile builds / Android *"),
  ios: wants(files, "Mobile builds / iOS * build"),
  tvos: wants(files, "Mobile builds / Apple TV * build"),
});
const builds = (android, ios, tvos) => ({ android, ios, tvos });

test("phone builds follow the phone code a pull request touches", () => {
  for (const file of ["apps/desktop/call-pip/ios/Sources/PipView.swift", "apps/desktop/mobile/ios/notifications/NotificationService.swift", "apps/desktop/mobile/ios-build.sh", "apps/desktop/mobile/ios-entitlements.sh", "apps/desktop/src-tauri/Info.ios.plist", "apps/desktop/src-tauri/tauri.ios.conf.json"]) {
    assert.deepEqual(phoneBuilds(file), builds(true, true, false), file);
  }
  for (const file of ["apps/tv/app/Sources/HomeView.swift", "apps/tv/core/src/lib.rs", "apps/tv/build-core.sh"]) {
    assert.deepEqual(phoneBuilds(file), builds(false, false, true), file);
  }
  assert.deepEqual(phoneBuilds("apps/desktop/mobile/release-env.sh"), builds(true, true, true));
  assert.deepEqual(phoneBuilds(".github/workflows/mobile.yml"), builds(true, true, true));
  for (const file of ["apps/desktop/src-tauri/src/lib.rs", "crates/commy-media/src/capture.rs", "apps/desktop/mobile/android-build.sh"]) {
    assert.deepEqual(phoneBuilds(file), builds(true, false, false), file);
  }
  assert.deepEqual(phoneBuilds("apps/desktop/ui/scripts/app.js"), builds(false, false, false));
  assert.deepEqual(phoneBuilds("apps/tv/core/tests/session.rs", "apps/desktop/mobile/README.md"), builds(false, false, false));
  assert.deepEqual(phoneBuilds("apps/desktop/mobile/ios-project.test.mjs"), builds(true, false, false));
});

test("server checks follow the server code a pull request touches", () => {
  assert.ok(!planned(["apps/desktop/ui/scripts/app.js"]).some(check => check.startsWith("Server images")));
  for (const file of ["crates/commy-core/src/lib.rs", "crates/commy-privacy/src/lib.rs", "crates/commy-sync/src/lib.rs", "crates/commy-sync-server/src/main.rs", "Cargo.toml", "Cargo.lock"]) {
    assert.ok(wants([file], "Server images / Sync service tests"), `${file} runs the sync tests`);
  }
  assert.ok(wants(["deploy/postgres/init.sql"], "Server images / Sync host setup end to end"));
  assert.ok(wants(["deploy/edge/Caddyfile"], "Server images / Deploy agent tests"));
  assert.ok(wants(["auth/src/server.js"], "Server images / Auth server tests"));
  assert.ok(wants(["auth/src/server.js"], "Server images / VPS setup end to end"));
  assert.ok(!wants(["auth/test/server.test.js"], "Server images / VPS setup end to end"));
});

test("the outputs a workflow reads say whether the plan picked its checks", async () => {
  const { outputLines } = await import("./plan.mjs");
  const plan = planChecks({ files: ["apps/tv/app/Sources/HomeView.swift"], body: "" }, map);
  assert.deepEqual(outputLines(plan, [{ name: "tvos", pattern: "Mobile builds / Apple TV * build" }, { name: "ios", pattern: "Mobile builds / iOS * build" }]), ["tvos=true", "ios=false"]);
});

test("every pull request workflow reads the plan instead of path filters", () => {
  for (const file of readdirSync(workflowsFolder).filter(name => name.endsWith(".yml"))) {
    const text = readFileSync(new URL(file, workflowsFolder), "utf8").replace(/\r\n/g, "\n");
    const trigger = text.slice(0, text.indexOf("\njobs:\n"));
    const pullRequest = trigger.indexOf("\n  pull_request:\n");
    if (pullRequest < 0) continue;
    const next = trigger.slice(pullRequest + "\n  pull_request:\n".length).split("\n")[0];
    assert.ok(!/^\s{4}paths/.test(next), `${file} has no pull request path filter`);
    if (["secret-scan.yml", "bench-size.yml", "plumbing.yml", "gate.yml"].includes(file)) continue;
    assert.match(text, /node \.github\/ci-plan\/plan\.mjs --outputs/, `${file} picks its jobs from the plan`);
  }
});
