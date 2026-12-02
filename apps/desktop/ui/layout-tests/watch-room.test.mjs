import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

const CLIP_URL = "https://media.example/clip.webm";

async function recordClip(page) {
  return page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 180;
    const paint = canvas.getContext("2d");
    const recorder = new MediaRecorder(canvas.captureStream(30), { mimeType: "video/webm" });
    const parts = [];
    recorder.ondataavailable = e => parts.push(e.data);
    recorder.start();
    for (let frame = 0; frame < 30; frame++) {
      paint.fillStyle = `hsl(${frame * 12}, 80%, 50%)`;
      paint.fillRect(0, 0, 320, 180);
      await new Promise(resolve => setTimeout(resolve, 33));
    }
    recorder.stop();
    await new Promise(resolve => (recorder.onstop = resolve));
    const bytes = new Uint8Array(await new Blob(parts).arrayBuffer());
    return btoa(String.fromCharCode(...bytes));
  });
}

async function openWatchRoom(browser, url, layout) {
  const page = await openLayout(browser, url, layout, "moviechannel");
  const clip = Buffer.from(await recordClip(page), "base64");
  await page.route("https://media.example/**", route => route.fulfill({ status: 200, contentType: "video/webm", body: clip }));
  await page.evaluate(async link => {
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    home.channels.find(channel => channel.name === "Movie Night").activity_channel = { kind: "watch", plex: null, autoplay_off: false };
    await selectServer(home.id);
    const room = state.currentServer.channels.find(channel => channel.name === "Movie Night");
    await selectChannel(room);
    await toggleVoice(room);
    await refreshCurrentServer();
    await startActivity(makeActivity("watch", activityMe(), Date.now(), crypto.randomUUID(), watchLinkSource(link)));
    document.querySelectorAll(".toast").forEach(node => node.remove());
  }, CLIP_URL);
  await page.waitForFunction(() => document.getElementById("activity-screen").classList.contains("drawn"));
  await settle(page, 600);
  return page;
}

const shownKeys = (page, root) => page.evaluate(selector => {
  const screen = document.getElementById("activity-screen").getBoundingClientRect();
  return [...document.querySelectorAll(`${selector} button`)].filter(key => key.getClientRects().length > 0 && getComputedStyle(key).visibility !== "hidden").map(key => {
    const box = key.getBoundingClientRect();
    const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    return { id: key.id || key.dataset.roomKey, width: Math.round(box.width), height: Math.round(box.height), inScreen: box.left >= screen.left - 1 && box.right <= screen.right + 1 && box.top >= screen.top - 1 && box.bottom <= screen.bottom + 1, onTop: Boolean(top) && (top === key || key.contains(top)) };
  });
}, root);

const panelState = page => page.evaluate(() => ({
  panel: [...document.getElementById("activity-panel").classList],
  app: [...document.getElementById("app").classList],
  playing: Boolean(activityUi.run && activityUi.run.playback.playing),
  playLabel: document.getElementById("watch-play").getAttribute("aria-label"),
  screen: (({ left, top, width, height }) => ({ left: Math.round(left), top: Math.round(top), width: Math.round(width), height: Math.round(height) }))(document.getElementById("activity-screen").getBoundingClientRect()),
  spill: document.documentElement.scrollWidth - window.innerWidth,
}));

async function openWhileStartupWaitsOnAFont(browser, url, layout) {
  const touch = layout.phone ? { hasTouch: true, isMobile: true } : {};
  const context = await browser.newContext({ viewport: layout.viewport, ...touch });
  await context.addInitScript(() => {
    new MutationObserver((_, watcher) => {
      if (!document.documentElement) return;
      document.documentElement.classList.add("emoji-flag-font");
      watcher.disconnect();
    }).observe(document, { childList: true });
  });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.goto(`${url}/index.html${layout.query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await settle(page, 600);
  page.uiErrors = errors;
  return page;
}

for (const name of ["desktop", "iphone"]) {
  test(`on ${name} every player key has one icon even when startup waits on the flag font`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openWhileStartupWaitsOnAFont(browser, url, LAYOUTS[name]);
      assert.equal(await page.evaluate(() => document.documentElement.classList.contains("emoji-flag-font")), true);
      const keys = await page.evaluate(() => [...document.querySelectorAll("#activity-watch button")].filter(key => key.querySelector(".i, [data-i]")).map(key => ({ id: key.id, icons: key.querySelectorAll("svg.i").length, waiting: key.querySelectorAll("[data-i]").length })));
      assert.ok(keys.length >= 15, `only ${keys.length} keys carry an icon`);
      assert.deepEqual(keys.filter(key => key.icons !== 1 || key.waiting !== 0), []);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("on a phone the video is pinned on top with thumb-sized keys and the room's voice keys under it", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatchRoom(browser, url, LAYOUTS.iphone);
    const now = await panelState(page);
    assert.deepEqual(now.screen, { left: 0, top: 0, width: 390, height: 219 });
    assert.ok(now.app.includes("pt-watch-docked"), now.app.join(" "));
    assert.ok(now.spill <= 0, `the page spills ${now.spill}px sideways`);

    const onVideo = await shownKeys(page, "#watch-tools");
    assert.deepEqual(onVideo.map(key => key.id), ["watch-shrink", "watch-settings", "watch-back", "watch-play", "watch-forward", "activity-full"]);
    for (const key of onVideo) {
      assert.ok(key.width >= 44 && key.height >= 44, `${key.id} is ${key.width}x${key.height}`);
      assert.ok(key.inScreen, `${key.id} leaves the video`);
      assert.ok(key.onTop, `${key.id} is covered`);
    }

    const actions = await shownKeys(page, ".watch-actions");
    assert.deepEqual(actions.map(key => key.id), ["watch-add", "activity-queue-skip", "watch-more"]);
    for (const key of actions) assert.ok(key.height >= 44 && key.onTop, `${key.id} is ${key.width}x${key.height}`);

    const dock = await shownKeys(page, ".hzn-room");
    assert.ok(dock.length >= 4 && dock.length <= 5, dock.map(key => key.id).join(", "));
    for (const id of ["more", "mic", "leave"]) assert.ok(dock.some(key => key.id === id && key.onTop), `the ${id} key is missing or covered`);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("on a phone play is for everyone, full screen turns the player and shrinking leaves a small card", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatchRoom(browser, url, LAYOUTS.iphone);
    await page.locator("#watch-play").tap();
    await settle(page, 300);
    const played = await panelState(page);
    assert.equal(played.playing, true);
    assert.equal(played.playLabel, "Pause for everyone");

    await page.evaluate(() => showWatchTools(true));
    await page.locator("#activity-full").tap();
    await settle(page, 400);
    const turned = await panelState(page);
    assert.ok(turned.panel.includes("pt-watch-turned"), turned.panel.join(" "));
    assert.ok(!turned.app.includes("pt-watch-docked"), turned.app.join(" "));
    assert.deepEqual(turned.screen, { left: 0, top: 0, width: 390, height: 844 });

    await page.evaluate(() => showWatchTools(true));
    await page.locator("#watch-shrink").tap();
    await settle(page, 400);
    const upright = await panelState(page);
    assert.ok(!upright.panel.includes("pt-watch-turned") && upright.app.includes("pt-watch-docked"), `${upright.panel.join(" ")} | ${upright.app.join(" ")}`);

    await page.evaluate(() => showWatchTools(true));
    await page.locator("#watch-shrink").tap();
    await settle(page, 400);
    const small = await panelState(page);
    assert.ok(small.panel.includes("mini"), small.panel.join(" "));
    assert.ok(!small.app.includes("pt-voice-open"), small.app.join(" "));
    assert.deepEqual([small.screen.width, small.screen.height], [128, 72]);
    assert.deepEqual((await shownKeys(page, "#watch-mini")).map(key => key.id), ["watch-mini-play", "activity-expand"]);

    await page.locator("#activity-expand").tap();
    await settle(page, 400);
    const back = await panelState(page);
    assert.ok(!back.panel.includes("mini") && back.app.includes("pt-watch-docked"), `${back.panel.join(" ")} | ${back.app.join(" ")}`);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("on desktop the player keys sit in one bar inside the video and step aside for the small player", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatchRoom(browser, url, LAYOUTS.desktop);
    await page.mouse.move(640, 300);
    await settle(page, 300);
    const keys = await shownKeys(page, "#watch-tools");
    assert.deepEqual(keys.map(key => key.id).sort(), ["activity-full", "watch-back", "watch-forward", "watch-play", "watch-settings"].concat(keys.some(key => key.id === "watch-pip") ? ["watch-pip"] : []).sort());
    for (const key of keys) assert.ok(key.inScreen && key.onTop && key.width >= 40, `${key.id} is ${key.width}x${key.height}, inside ${key.inScreen}, on top ${key.onTop}`);
    const tops = await page.evaluate(() => [...document.querySelectorAll("#watch-tools button")].filter(key => key.getClientRects().length > 0).map(key => Math.round(key.getBoundingClientRect().top)));
    assert.equal(new Set(tops).size, 1, `the keys sit on ${new Set(tops).size} rows`);

    await page.locator("#watch-settings").click();
    await settle(page, 300);
    assert.equal(await page.locator("#watch-sheet-card").isVisible(), true);
    await page.mouse.click(640, 700);
    await settle(page, 300);
    assert.equal(await page.locator("#watch-sheet-card").isVisible(), false);

    await page.evaluate(() => toggleActivityPanel(false));
    await settle(page, 400);
    assert.deepEqual(await shownKeys(page, "#watch-tools"), []);
    assert.deepEqual((await shownKeys(page, "#watch-mini")).map(key => key.id), ["watch-mini-play", "activity-expand"]);
    assert.deepEqual(page.uiErrors, []);
  });
});
