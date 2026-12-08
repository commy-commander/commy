import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { FEATURES, runsOn } from "./ux-bench/features.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { alertsMatching, mockNames, signInAccount, totpCode, walk, watchAlerts } from "./ux-bench/reach.mjs";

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
  await page.evaluate(() => setTimeout(() => {
    toast("Arrived from the other device");
    clearTimeout(document.getElementById("toast")._timer);
  }, 3000));
  const quick = await walk(page, LAYOUTS.desktop, [{ see: "Arrived from the other device" }], names);
  assert.equal(quick.ok, false);
  const waited = await walk(page, LAYOUTS.desktop, [{ see: "Arrived from the other device", within: 8000 }], names);
  assert.equal(waited.ok, true);
  await page.evaluate(() => setTimeout(() => document.getElementById("toast").classList.add("hidden"), 3000));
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

test("a quiet check fails on any toast, notification or sound since it started listening, or only on the ones it names", async () => {
  const page = await openOn(browser, ui.url, LAYOUTS.desktop);
  await watchAlerts(page);
  const names = await mockNames(page, "Reach Test");
  assert.equal((await walk(page, LAYOUTS.desktop, [{ listen: true }, { quiet: 300 }], names)).ok, true);
  await page.evaluate(() => { toast("Nova sent you a friend request"); new Notification("Nova wants to be friends"); });
  const loud = await walk(page, LAYOUTS.desktop, [{ quiet: 300 }], names);
  assert.equal(loud.kind, "not-quiet");
  assert.deepEqual([...loud.onScreen].sort(), ["notification: Nova wants to be friends", "toast: Nova sent you a friend request"]);
  assert.equal((await walk(page, LAYOUTS.desktop, [{ quiet: 300, of: "now friends" }], names)).ok, true);
  assert.equal((await walk(page, LAYOUTS.desktop, [{ listen: true }, { quiet: 300 }], names)).ok, true);
  assert.deepEqual(alertsMatching(["toast: You and Nova are now friends", "sound: r1.ogg"], "Now Friends"), ["toast: You and Nova are now friends"]);
  await page.context().close();
});

test("unread checks find the unread mark on a server and pass where there is none", async () => {
  const page = await openOn(browser, ui.url, LAYOUTS.desktop);
  const names = await mockNames(page, "Reach Test");
  const unreadServer = await page.evaluate(() => state.servers.find(s => serverUnreadCount(s.id) > 0)?.name);
  assert.ok(unreadServer);
  assert.equal((await walk(page, LAYOUTS.desktop, [{ unread: unreadServer, within: 3000 }], names)).ok, true);
  const shown = await walk(page, LAYOUTS.desktop, [{ noUnread: unreadServer }], names);
  assert.equal(shown.kind, "unread-shown");
  assert.equal((await walk(page, LAYOUTS.desktop, [{ noUnread: "Reach Test" }, { scrollBack: 2 }], names)).ok, true);
  await page.context().close();
});

test("signing in again uses the bench account from the environment, and a device can be closed and opened again", async () => {
  assert.equal(signInAccount({}), null);
  assert.deepEqual(signInAccount({ BENCH_SIGNIN_EMAIL: "x@example.test", BENCH_SIGNIN_PASSWORD: "pw" }), { email: "x@example.test", password: "pw", totp: null });
  assert.equal(signInAccount({ BENCH_SIGNIN_EMAIL: "x@example.test", BENCH_SIGNIN_PASSWORD: "pw", BENCH_SIGNIN_TOTP_SECRET: "GEZD" }).totp, "GEZD");
  const main = await openOn(browser, ui.url, LAYOUTS.iphone);
  const names = await mockNames(main, "Reach Test");
  let opened = 0;
  const twin = { page: null, layout: LAYOUTS.desktop, open: async () => { opened++; return openOn(browser, ui.url, LAYOUTS.desktop); } };
  const done = await walk(main, LAYOUTS.iphone, [{ on: "twin", see: "Rust Hangout" }, { on: "twin", offline: true }, { on: "twin", online: true }, { on: "twin", see: "Rust Hangout" }], names, { partners: { twin } });
  assert.equal(done.ok, true);
  assert.equal(opened, 2);
  await twin.page.context().close();
  const saved = { email: process.env.BENCH_SIGNIN_EMAIL, password: process.env.BENCH_SIGNIN_PASSWORD };
  delete process.env.BENCH_SIGNIN_EMAIL;
  assert.equal((await walk(main, LAYOUTS.iphone, [{ signIn: true }], names)).kind, "no-account");
  if (saved.email) process.env.BENCH_SIGNIN_EMAIL = saved.email;
  await main.context().close();
});

test("the two-step code matches the standard test values", () => {
  const rfcSeed = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
  assert.equal(totpCode(rfcSeed, 59000), "287082");
  assert.equal(totpCode(rfcSeed, 1111111109000), "081804");
  assert.equal(totpCode("gezd gnbv gy3t qojq gezd gnbv gy3t qojq", 1234567890000), "005924");
  assert.throws(() => totpCode("not base32!"));
});

test("a see step can accept any of several texts, and the app can be closed for a while and opened again", async () => {
  const main = await openOn(browser, ui.url, LAYOUTS.desktop);
  const names = await mockNames(main, "Reach Test");
  const either = await walk(main, LAYOUTS.desktop, [{ see: ["Nowhere to be found", "Rust Hangout"] }], names);
  assert.equal(either.ok, true, `${either.step} ${either.kind}`);
  const neither = await walk(main, LAYOUTS.desktop, [{ see: ["Nowhere to be found", "Not here either"] }], names);
  assert.equal(neither.kind, "not-shown");
  assert.match(neither.step, /^see "Nowhere to be found" or "Not here either"$/);
  const back = await walk(main, LAYOUTS.desktop, [{ away: 500 }, { see: ["Rust Hangout", "Continue"], within: 20000 }], names);
  assert.equal(back.ok, true, `${back.step} ${back.kind} ${(back.onScreen || []).slice(0, 8).join(", ")}`);
  await main.context().close();
});
