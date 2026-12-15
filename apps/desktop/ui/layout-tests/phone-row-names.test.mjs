import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };

async function openApp(browser, url, query, options) {
  const context = await browser.newContext(options);
  const page = await context.newPage();
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return page;
}

async function voiceRowHints(page) {
  await page.evaluate(async () => {
    const withVoice = Object.values(mock.servers).find(server => !server.group && (server.channels || []).some(channel => channel.kind === "voice"));
    withVoice.needs_rules = false;
    await selectServer(withVoice.id);
  });
  await page.waitForSelector("#channel-list .voice-channel", { state: "attached" });
  return page.evaluate(() => [...document.querySelectorAll("#channel-list .voice-channel")].map(row => row.title));
}

test("on a phone voice channels are named by their names, not by a hover hint, and desktop keeps the hint", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const phone = await openApp(browser, ui.url, "?mobile&ios", PHONE);
    const phoneHints = await voiceRowHints(phone);
    assert.ok(phoneHints.length > 0, "the phone shows voice channels");
    assert.deepEqual([...new Set(phoneHints)], [""]);
    const desktop = await openApp(browser, ui.url, "", { viewport: { width: 1280, height: 800 } });
    assert.ok((await voiceRowHints(desktop)).every(hint => hint.length > 0));
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("on a phone tapping a server's name in Your servers opens that server, like tapping its picture", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, "?mobile&ios", PHONE);
    const before = await page.evaluate(() => state.currentServer.id);
    await page.evaluate(() => openServerSwitcher());
    const name = page.locator("#pt-servers-slot #server-list .rail-item > .pt-name:not(.on)").first();
    await name.waitFor({ state: "visible" });
    const wanted = (await name.textContent()).trim();
    await name.tap();
    await page.waitForFunction(id => state.currentServer && state.currentServer.id !== id, before);
    assert.equal(await page.evaluate(() => state.currentServer.name), wanted);
  } finally {
    await browser.close();
    await ui.close();
  }
});
