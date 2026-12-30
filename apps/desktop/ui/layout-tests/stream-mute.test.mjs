import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

const PHONE = devices["iPhone 14"];

async function openWatching(context, url) {
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  await page.goto(url);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => {
    for (const server of Object.values(mock.servers)) server.needs_rules = false;
    for (const server of state.servers) rulesPrompted.add(server.id);
    hideModals();
  });
  await page.evaluate(async () => { await watchScreen("u-ana", "Ana"); });
  return page;
}

function heard(page) {
  return page.evaluate(() => ({ gain: state.voice.stream_volume, slider: Number(document.getElementById("stage-volume-range").value), icon: document.querySelector("#stage-mute svg").dataset.icon }));
}

async function withBrowser(options, run) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const context = await browser.newContext(options);
  try {
    await run(context, ui.url);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
}

test("one click on the speaker mutes a watched stream, and the next brings its volume back", async () => {
  await withBrowser({ viewport: { width: 1280, height: 820 } }, async (context, url) => {
    const page = await openWatching(context, `${url}/index.html`);
    await page.evaluate(() => setStreamVolume(60));
    await page.hover("#stage-view");
    const mute = page.getByRole("button", { name: "Mute stream" });
    await mute.click();
    assert.deepEqual(await heard(page), { gain: 0, slider: 0, icon: "volume-x" });
    const unmute = page.getByRole("button", { name: "Unmute stream" });
    assert.equal(await unmute.getAttribute("aria-pressed"), "true");
    await unmute.press("Enter");
    assert.deepEqual(await heard(page), { gain: 0.6, slider: 60, icon: "volume-2" });
  });
});

test("the voice room's volume pop has the same mute key, and the tile key shows the stream is muted", async () => {
  await withBrowser({ viewport: { width: 1440, height: 900 } }, async (context, url) => {
    const page = await openWatching(context, `${url}/index.html?streams`);
    await page.evaluate(async () => {
      stopWatching();
      const busy = Object.values(mock.servers).find(server => (server.screen_shares || []).length > 0 || (server.channels || []).some(channel => (channel.voice_user_ids || []).length > 3));
      await selectServer(busy.id);
      const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
      await selectChannel(voice);
      await toggleVoice(voice);
      await refreshCurrentServer();
      await showCallGrid();
      const sharer = state.currentServer.screen_shares.find(share => share.user !== state.user.id);
      await watchScreen(sharer.user, sharer.name || "Ana");
    });
    const key = page.locator("#stage-view .vr-vol");
    await key.click();
    await page.locator("#vr-pop").getByRole("button", { name: "Mute stream" }).click();
    assert.equal((await heard(page)).gain, 0);
    assert.equal(await key.locator("svg").getAttribute("data-icon"), "volume-x");
    assert.equal(await page.locator("#vr-pop .vr-pop-num").textContent(), "0%");
    await page.locator("#vr-pop").getByRole("button", { name: "Unmute stream" }).click();
    assert.equal((await heard(page)).gain, 1);
    assert.equal(await key.locator("svg").getAttribute("data-icon"), "volume-2");
  });
});

test("on a phone the mute key is big enough to tap", async () => {
  await withBrowser(PHONE, async (context, url) => {
    const page = await openWatching(context, `${url}/index.html?mobile&ios`);
    await page.evaluate(() => showStreamTools(true));
    const mute = page.locator("#stage-mute");
    const box = await mute.boundingBox();
    assert.ok(box.width >= 44 && box.height >= 44, `${box.width} by ${box.height}`);
    await mute.tap();
    assert.equal((await heard(page)).gain, 0);
    assert.equal(await mute.getAttribute("aria-label"), "Unmute stream");
  });
});
