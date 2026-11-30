import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { FEATURES, runsOn } from "./ux-bench/features.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { mockNames, walk } from "./ux-bench/reach.mjs";

let ui;
let browser;

test.before(async () => {
  ui = await serveUi();
  browser = await chromium.launch();
});

test.after(async () => {
  await browser.close();
  await ui.close();
});

test("a feature that needs another device or a friend runs only when the run has one", () => {
  const twin = FEATURES.find(feature => feature.id === "twin-about-me");
  const stream = FEATURES.find(feature => feature.id === "stream-full-screen");
  assert.equal(runsOn(twin, "desktop", LAYOUTS.desktop), false);
  assert.equal(runsOn(twin, "desktop", LAYOUTS.desktop, ["web", "twin"]), true);
  assert.equal(runsOn(stream, "desktop", LAYOUTS.desktop, ["web", "friend"]), false);
  assert.equal(runsOn(stream, "desktop", LAYOUTS.desktop, ["web", "friend", "shared"]), true);
});

test("a step on another device runs there, and stops with a reason when there is no other device", async () => {
  const main = await openOn(browser, ui.url, LAYOUTS.desktop);
  const twin = await openOn(browser, ui.url, LAYOUTS.desktop);
  const names = await mockNames(main, "Reach Test");
  const steps = [{ on: "twin", tap: "Settings" }, { on: "twin", see: "Commy Account" }];
  const alone = await walk(main, LAYOUTS.desktop, steps, names);
  assert.equal(alone.ok, false);
  assert.equal(alone.kind, "needs-partner");
  const done = await walk(main, LAYOUTS.desktop, steps, names, { partners: { twin: { page: twin, layout: LAYOUTS.desktop } } });
  assert.equal(done.ok, true);
  assert.equal(await twin.evaluate(() => !document.getElementById("user-settings").classList.contains("hidden")), true);
  assert.equal(await main.evaluate(() => !document.getElementById("user-settings").classList.contains("hidden")), false);
  const missing = await walk(main, LAYOUTS.desktop, [{ on: "twin", see: "Nowhere to be found" }], names, { partners: { twin: { page: twin, layout: LAYOUTS.desktop } } });
  assert.equal(missing.ok, false);
  assert.equal(missing.partner, "twin");
  assert.match(missing.step, /^on your other device, see "Nowhere to be found"$/);
  await main.context().close();
  await twin.context().close();
});

test("a step can wait for something that arrives later, and for something to go away", async () => {
  const page = await openOn(browser, ui.url, LAYOUTS.desktop);
  const names = await mockNames(page, "Reach Test");
  await page.evaluate(() => setTimeout(() => toast("Arrived from the other device"), 3000));
  const quick = await walk(page, LAYOUTS.desktop, [{ see: "Arrived from the other device" }], names);
  assert.equal(quick.ok, false);
  const waited = await walk(page, LAYOUTS.desktop, [{ see: "Arrived from the other device", within: 8000 }], names);
  assert.equal(waited.ok, true);
  const gone = await walk(page, LAYOUTS.desktop, [{ gone: "Arrived from the other device", within: 15000 }], names);
  assert.equal(gone.ok, true);
  const stays = await walk(page, LAYOUTS.desktop, [{ gone: "Direct Messages" }], names);
  assert.equal(stays.ok, false);
  assert.equal(stays.kind, "still-shown");
  await page.context().close();
});

test("a name can be looked for inside one part of the screen, and in a field's text", async () => {
  const page = await openOn(browser, ui.url, LAYOUTS.desktop);
  const names = await mockNames(page, "Reach Test");
  const opened = await walk(page, LAYOUTS.desktop, [{ tap: "Settings" }, { see: "Commy Account", inside: "#user-settings" }], names);
  assert.equal(opened.ok, true);
  const elsewhere = await walk(page, LAYOUTS.desktop, [{ see: "Commy Account", inside: "#server-settings" }], names);
  assert.equal(elsewhere.ok, false);
  const typed = await walk(page, LAYOUTS.desktop, [{ tap: "Profile" }, { tap: "About Me" }, { type: "Reach field text" }, { see: "Reach field text" }], names);
  assert.equal(typed.ok, true);
  await page.context().close();
});
