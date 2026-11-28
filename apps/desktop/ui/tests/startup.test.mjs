import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const {
  STARTUP_STEPS, STARTUP_MIN_SHOWN_MS, STARTUP_STEP_GAP_MS,
  readStartup, readStartupStep, startupTitle, startupPreview, emptyStartupPace, pacedStartup,
  startupShownSteps, startupLead, startupBar, startupStarLook, STARTUP_BUSY_SHARE,
} = require("../scripts/startup.js");

const ui = join(import.meta.dirname, "..");
const page = readFileSync(join(ui, "index.html"), "utf8");
const backend = readFileSync(join(ui, "..", "src-tauri", "src", "startup.rs"), "utf8");
const app = readFileSync(join(ui, "scripts", "app.js"), "utf8");

test("no view, as in the browser, opens the app at once", () => {
  assert.equal(readStartup(null), null);
  assert.equal(readStartup("nope"), null);
});

test("a view from the backend is read step by step", () => {
  const view = readStartup({
    connection: { state: "done", detail: "You are online", progress: null },
    update: { state: "working", detail: "Downloading Commy 0.2.1", progress: 42.4 },
    sync: { state: "working", detail: "Catching up 2 servers" },
    offline: false, restarting: false, ready: false, can_skip: true,
  });
  assert.equal(view.connection.state, "done");
  assert.equal(view.update.progress, 42);
  assert.equal(view.sync.progress, null);
  assert.equal(view.canSkip, true);
  assert.equal(view.ready, false);
});

test("odd steps fall back to waiting with nothing said", () => {
  assert.deepEqual(readStartupStep({ state: "exploded", detail: 7, progress: 900 }), { state: "waiting", detail: "", progress: 100 });
  assert.deepEqual(readStartupStep(undefined), { state: "waiting", detail: "", progress: null });
});

test("the title says what is happening", () => {
  assert.equal(startupTitle(null), "Starting Commy");
  assert.equal(startupTitle(readStartup({ restarting: true })), "Restarting to finish the update");
  assert.equal(startupTitle(readStartup({ ready: true, offline: true })), "Opening Commy offline");
  assert.equal(startupTitle(readStartup({ ready: true })), "Opening Commy");
});

test("the backend sends every step the bar adds up", () => {
  for (const key of STARTUP_STEPS) assert.match(backend, new RegExp(`pub ${key}: Step`));
});

test("the page has one bar instead of a row per step", () => {
  for (const key of STARTUP_STEPS) assert.doesNotMatch(page, new RegExp(`id="startup-${key}"`));
  assert.match(page, /<div class="sync-bar" id="startup-bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"/);
  assert.doesNotMatch(readFileSync(join(ui, "styles", "styles.css"), "utf8"), /sync-step/);
});

test("the loader covers the page before any script runs and offers a way past it", () => {
  const body = page.indexOf("<body>");
  assert.ok(page.indexOf('id="startup"') > body);
  assert.ok(page.indexOf('id="startup"') < page.indexOf('id="app"'));
  assert.match(page, /id="startup-skip"/);
  assert.ok(page.indexOf("scripts/startup.js") < page.indexOf("scripts/app.js"));
});

test("the preview opens once everything is done", () => {
  assert.equal(readStartup(startupPreview(null, 0)).ready, false);
  const done = readStartup(startupPreview(null, 5000));
  assert.equal(done.ready, true);
  for (const key of STARTUP_STEPS) assert.equal(done[key].state, "done");
});

test("the offline preview still opens, and says it is offline", () => {
  const view = readStartup(startupPreview("offline", 2000));
  assert.equal(view.ready, true);
  assert.equal(view.offline, true);
  assert.equal(view.connection.state, "failed");
  assert.equal(startupTitle(view), "Opening Commy offline");
});

test("the update preview downloads with progress, then restarts instead of opening", () => {
  const downloading = readStartup(startupPreview("update", 2500));
  assert.equal(downloading.update.progress, 50);
  const restarting = readStartup(startupPreview("update", 6000));
  assert.equal(restarting.restarting, true);
  assert.equal(restarting.ready, false);
  assert.equal(restarting.canSkip, false);
});

const TICK_MS = 50;

function backendView(steps, extra = {}) {
  const raw = { offline: false, restarting: false, can_skip: false, ...extra };
  for (const key of STARTUP_STEPS) raw[key] = { state: steps[key][0], detail: steps[key][1] };
  raw.ready = STARTUP_STEPS.every(key => !["working", "waiting"].includes(steps[key][0]));
  return readStartup(raw);
}

const allDone = backendView({
  connection: ["done", "You are online"],
  update: ["done", "You have the latest version"],
  sync: ["done", "Everything is up to date"],
});

function playStartup(backendAt, until = 10000) {
  let pace = emptyStartupPace();
  const shownSettled = {};
  for (let now = 0; now <= until; now += TICK_MS) {
    const paced = pacedStartup(backendAt(now), pace, 0, now);
    pace = paced.pace;
    for (const key of STARTUP_STEPS) {
      if (shownSettled[key] == null && paced.view[key].state !== "working") shownSettled[key] = now;
    }
    if (paced.canClose) return { shownSettled, closedAt: now, last: paced.view };
  }
  return { shownSettled, closedAt: null };
}

test("the pacing waits a second per step and four seconds before closing", () => {
  assert.equal(STARTUP_STEP_GAP_MS, 1000);
  assert.equal(STARTUP_MIN_SHOWN_MS, 4000);
});

test("a backend that is ready at once still ticks each step a second apart and closes at four seconds", () => {
  const { shownSettled, closedAt, last } = playStartup(() => allDone);
  assert.deepEqual(shownSettled, { connection: 1000, update: 2000, sync: 3000 });
  assert.equal(closedAt, 4000);
  assert.equal(last.ready, true);
  assert.equal(startupTitle(last), "Opening Commy");
});

test("nothing closes and no step shows done before its turn", () => {
  const early = pacedStartup(allDone, emptyStartupPace(), 0, 0);
  assert.equal(early.canClose, false);
  assert.equal(early.view.ready, false);
  assert.equal(startupTitle(early.view), "Starting Commy");
  for (const key of STARTUP_STEPS) assert.equal(early.view[key].state, "working");
});

test("a step held back keeps saying what it was last doing", () => {
  const checking = backendView({
    connection: ["working", "Checking your connection"],
    update: ["working", "Looking for a new version"],
    sync: ["working", "Connecting to the sync service"],
  });
  const first = pacedStartup(checking, emptyStartupPace(), 0, 0);
  const held = pacedStartup(allDone, first.pace, 0, 100);
  assert.deepEqual(held.view.update, { state: "working", detail: "Looking for a new version", progress: null });
  assert.deepEqual(held.view.sync, { state: "working", detail: "Connecting to the sync service", progress: null });
});

test("a step never seen working is held with its own words", () => {
  const held = pacedStartup(allDone, emptyStartupPace(), 0, 100);
  assert.deepEqual(held.view.update, { state: "working", detail: "You have the latest version", progress: null });
});

test("a late step pushes the ones after it back so they never land together", () => {
  const lateConnection = now => backendView({
    connection: now < 1200 ? ["working", "Checking your connection"] : ["done", "You are online"],
    update: ["skipped", "Development builds do not update themselves"],
    sync: ["done", "Everything is up to date"],
  });
  const { shownSettled, closedAt } = playStartup(lateConnection);
  assert.deepEqual(shownSettled, { connection: 1200, update: 2200, sync: 3200 });
  assert.equal(closedAt, 4000);
});

test("a slow backend closes as soon as it is ready", () => {
  const slowSync = now => backendView({
    connection: ["done", "You are online"],
    update: ["done", "You have the latest version"],
    sync: now < 5000 ? ["working", "Loading 1 server"] : ["done", "Everything is up to date"],
  });
  const { shownSettled, closedAt } = playStartup(slowSync);
  assert.deepEqual(shownSettled, { connection: 1000, update: 2000, sync: 5000 });
  assert.equal(closedAt, 5000);
});

test("restarting into an update is shown as it is, and never closes", () => {
  const restarting = backendView({
    connection: ["done", "You are online"],
    update: ["working", "Restarting into Commy 0.2.4"],
    sync: ["done", "Everything is up to date"],
  }, { restarting: true });
  const paced = pacedStartup(restarting, emptyStartupPace(), 0, 0);
  assert.equal(paced.view, restarting);
  assert.equal(paced.canClose, false);
});

test("the default preview scene also lands its steps one by one", () => {
  const { shownSettled, closedAt } = playStartup(now => readStartup(startupPreview(null, now)));
  assert.ok(shownSettled.update - shownSettled.connection >= STARTUP_STEP_GAP_MS);
  assert.ok(shownSettled.sync - shownSettled.update >= STARTUP_STEP_GAP_MS);
  assert.ok(closedAt >= STARTUP_MIN_SHOWN_MS);
});

test("the loader closes from the paced view, keeps skip and the offline linger, and opens at once without a backend", () => {
  const loader = /function runStartupLoader\([^)]*\) \{[\s\S]*?\r?\n\}\r?\n/.exec(app)[0];
  assert.match(loader, /pacedStartup\(last, pace, shownAt, Date\.now\(\)\)/);
  assert.match(loader, /if \(!paced\.canClose\) return;/);
  assert.match(loader, /last\.offline \? STARTUP_OFFLINE_LINGER_MS : 0/);
  assert.match(loader, /if \(!view\) return finish\(\);/);
  assert.match(loader, /\$\("startup-skip"\)\.onclick = finish;/);
  assert.doesNotMatch(loader, /if \(view\.ready\)/);
});

test("the desktop loader keeps asking while it is open, so a missed or stale status cannot hold it", () => {
  const loader = app.slice(app.indexOf("function runStartupLoader"), app.indexOf("async function startApp"));
  assert.match(loader, /if \(open\) setTimeout\(poll, STARTUP_POLL_MS\)/);
  assert.doesNotMatch(loader, /open && !IS_TAURI/);
});

test("a loader stuck on loading the account closes once a later answer settles sync", () => {
  const shownAt = 0;
  const step = (state, detail) => ({ state, detail, progress: null });
  const stale = readStartup({
    connection: step("done", "You are online"),
    update: step("done", "You have the latest version"),
    sync: step("working", "Loading your account"),
    ready: false,
  });
  let paced = pacedStartup(stale, emptyStartupPace(), shownAt, 10_000);
  assert.equal(paced.canClose, false);
  const later = readStartup({ ...stale, sync: step("skipped", "Still catching up. Commy finishes in the background."), ready: true });
  for (const now of [10_300, 10_600, 10_900, 11_200, 11_500, 11_800, 12_100, 12_400]) {
    paced = pacedStartup(later, paced.pace, shownAt, now);
  }
  assert.equal(paced.canClose, true);
});

const step = (state, detail = "", progress = null) => ({ state, detail, progress });

test("a new device says it is setting up until it opens", () => {
  assert.equal(startupTitle(readStartup({ first_load: true })), "Setting up this device");
  assert.equal(startupTitle(readStartup({ first_load: true, ready: true })), "Opening Commy");
  assert.equal(readStartup({}).firstLoad, false);
});

test("desktop shows three parts, while phones and the browser leave out updates", () => {
  assert.deepEqual(startupShownSteps(), ["connection", "update", "sync"]);
  assert.deepEqual(startupShownSteps({ phone: true }), ["connection", "sync"]);
  assert.deepEqual(startupShownSteps({ browser: true }), ["connection", "sync"]);
});

test("the one line says what is happening now, preferring a real count", () => {
  const keys = ["connection", "update", "sync"];
  const view = readStartup({
    connection: step("done", "You are online"),
    update: step("working", "Downloading Commy 1.2.1", 40),
    sync: step("working", "Loading your account"),
  });
  assert.equal(startupLead(view, keys), "Downloading Commy 1.2.1");
  assert.equal(startupLead(view, ["connection", "sync"]), "Loading your account");
  const settled = readStartup({ connection: step("done", "You are online"), update: step("done", "You have the latest version"), sync: step("done", "Everything is up to date") });
  assert.equal(startupLead(settled, keys), "Everything is up to date");
  const offline = readStartup({ connection: step("failed", "Offline. Opening what is saved on this device."), update: step("skipped", "x"), sync: step("skipped", "y"), offline: true });
  assert.equal(startupLead(offline, keys), "Offline. Opening what is saved on this device.");
  const restarting = readStartup({ connection: step("done", "a"), update: step("working", "Restarting into Commy 1.2.1"), sync: step("working", "Loading your account", 50), restarting: true });
  assert.equal(startupLead(restarting, keys), "Restarting into Commy 1.2.1");
  const inOrder = readStartup({ connection: step("working", "Checking your connection"), update: step("working", "Looking for a new version"), sync: step("working", "Loading your account") });
  assert.equal(startupLead(inOrder, keys), "Checking your connection");
});

test("one bar adds up every step, and shimmers while a step has no number", () => {
  const keys = ["connection", "update", "sync"];
  assert.deepEqual(startupBar(readStartup({ connection: step("waiting"), update: step("waiting"), sync: step("waiting") }), keys), { percent: 0, busy: false });
  assert.deepEqual(startupBar(readStartup({ connection: step("working"), update: step("waiting"), sync: step("waiting") }), keys), { percent: 10, busy: true });
  assert.deepEqual(startupBar(readStartup({ connection: step("done"), update: step("working", "", 50), sync: step("waiting") }), keys), { percent: 50, busy: false });
  assert.deepEqual(startupBar(readStartup({ connection: step("done"), sync: step("working", "", 40) }), ["connection", "sync"]), { percent: 70, busy: false });
  assert.deepEqual(startupBar(readStartup({ connection: step("failed"), update: step("skipped"), sync: step("done") }), keys), { percent: 100, busy: false });
});

test("the bar fills slowly enough to follow and says its number to screen readers", () => {
  const css = readFileSync(join(ui, "styles", "styles.css"), "utf8");
  assert.match(css, /#startup \.sync-fill \{[^}]*transition: width 900ms var\(--ease-out\);/);
  assert.match(app, /\$\("startup-bar"\)\.setAttribute\("aria-valuenow", String\(bar\.percent\)\);/);
  assert.match(app, /\$\("startup-fill"\)\.style\.width = `\$\{bar\.percent\}%`;/);
});

test("the star warms as the parts finish, calms when done, and cools offline", () => {
  const keys = ["connection", "sync"];
  const start = startupStarLook(readStartup({ connection: step("working"), sync: step("waiting") }), keys);
  assert.equal(start.hue, STARTUP_BUSY_SHARE / 2);
  assert.equal(start.energy, 0.9);
  const half = startupStarLook(readStartup({ connection: step("done"), sync: step("working", "", 50) }), keys);
  assert.equal(half.hue, 0.75);
  const done = startupStarLook(readStartup({ connection: step("done"), sync: step("done") }), keys);
  assert.deepEqual(done, { hue: 1, energy: 0.55, dim: 0 });
  const offline = startupStarLook(readStartup({ connection: step("failed"), sync: step("skipped"), offline: true }), keys);
  assert.equal(offline.dim, 1);
  assert.ok(offline.hue < 0.2);
  assert.equal(startupStarLook(readStartup({ connection: step("done"), sync: step("working"), restarting: true }), keys).energy, 1.4);
});

test("the new device preview counts servers in with real numbers, then opens", () => {
  const counting = readStartup(startupPreview("fresh", 3000));
  assert.equal(counting.firstLoad, true);
  assert.equal(counting.sync.state, "working");
  assert.match(counting.sync.detail, /^Bringing your servers here, \d of 7$/);
  assert.ok(counting.sync.progress > 0);
  const done = readStartup(startupPreview("fresh", 6000));
  assert.equal(done.ready, true);
  assert.equal(done.sync.detail, "Everything is up to date");
});

test("the cover is the installer star with one line and one bar", () => {
  assert.match(page, /<div class="startup sync-cover" id="startup">/);
  assert.match(page, /<canvas class="sync-sky" id="startup-sky"><\/canvas>/);
  assert.match(page, /id="startup-still" src="images\/commy-star.svg"/);
  assert.match(page, /<p class="sync-lead" id="startup-lead" role="status" aria-live="polite"/);
  assert.ok(page.indexOf("scripts/sync-star.js") < page.indexOf("scripts/startup.js"));
  assert.match(page, /<span class="sync-fill" id="startup-fill"><\/span><span class="sync-shim"><\/span><\/div>/);
  const star = readFileSync(join(ui, "scripts", "sync-star.js"), "utf8");
  const installer = readFileSync(join(ui, "..", "..", "installer", "ui", "star.js"), "utf8");
  for (const part of ["const COUNT = 15000;", "const HALO_SHARE = 0.15;", "function shellSpot()", "float ripple = noise(dir * 4.0 - vec3(uTime * 0.5));"]) {
    assert.ok(star.includes(part), part);
    assert.ok(installer.includes(part), part);
  }
  assert.doesNotMatch(star, /\/\/|\/\*/);
});

test("the star holds still for people who ask for less motion, and stops once the cover closes", () => {
  assert.match(app, /startupStar\.still\(startupCalm\(\)\)/);
  assert.match(app, /window\.addEventListener\("load", \(\) => requestAnimationFrame\(lightStartupStar\), \{ once: true \}\);/);
  assert.match(app, /hasAttribute\("data-reduced-motion"\)/);
  assert.match(app, /if \(startupStar\) startupStar\.stop\(\);/);
  const css = readFileSync(join(ui, "styles", "styles.css"), "utf8");
  assert.match(css, /html\[data-reduced-motion\] #startup \.sync-shim \{ animation: none;/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{\n  \.startup \{ transition: none; \}\n  html #startup \.sync-shim \{ animation: none;/);
});

test("signing in on a new device brings the cover back to count servers in", () => {
  assert.match(app, /else await openFirstLoad\(\);/);
  assert.match(app, /if \(firstLoad\) invoke\("startup_first_load"\)\.then\(apply, finish\)\.then\(poll\);/);
  assert.match(app, /if \(startupNeedsYou\(\)\) return finish\(\);/);
  assert.match(backend, /pub fn begin_first_load\(\)/);
  assert.match(readFileSync(join(ui, "..", "src-tauri", "src", "lib.rs"), "utf8"), /startup_first_load,/);
});
