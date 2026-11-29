import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

async function openApp(browser, url, query, viewport, extra = {}) {
  const context = await browser.newContext({ viewport, ...extra });
  const page = await context.newPage();
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return page;
}

async function shownServerMenuRows(page) {
  await page.evaluate(() => openServerMenu(state.currentServer || state.servers[0], 80, 80));
  await page.waitForSelector("#sm-invite:not(.hidden)", { state: "attached" });
  return page.evaluate(() => [...document.querySelectorAll("#server-menu > *")].filter(node => node.getClientRects().length > 0).map(node => node.textContent.trim()));
}

test("the iPhone server menu has one way into notifications and no join sound entry", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, "?mobile&ios", { width: 390, height: 844 }, { hasTouch: true, isMobile: true });
    const rows = await shownServerMenuRows(page);
    assert.deepEqual(rows.filter(words => /notif/i.test(words)), ["Notification Settings"]);
    assert.equal(rows.some(words => /join sound/i.test(words)), false);
    assert.equal(rows.some(words => /mute server|only @mentions/i.test(words)), false);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("on desktop the server menu keeps its quick notification picks but no join sound entry", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, "", { width: 1280, height: 800 });
    const rows = await shownServerMenuRows(page);
    assert.ok(rows.includes("Only @mentions"));
    assert.equal(rows.some(words => /join sound/i.test(words)), false);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a member picks their join sound from Server Info and Done brings them back to it", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, "", { width: 1280, height: 800 });
    await page.evaluate(async () => {
      mock.plainMember = true;
      state.currentServer = await invoke("get_server", { serverId: state.currentServer.id });
      openServerSettings();
    });
    await page.waitForSelector("#modal-server-info:not(.hidden) #si-join-sound-wrap:not(.hidden)");
    await page.click("#si-join-sound-pick");
    await page.waitForSelector("#modal-join-sound:not(.hidden)");
    await page.click("#join-sound-list .notify-level:nth-child(2)");
    await page.waitForFunction(() => document.querySelector("#join-sound-list .notify-level:nth-child(2)").classList.contains("picked"));
    await page.click("#join-sound-done");
    await page.waitForSelector("#modal-server-info:not(.hidden)");
    const picked = await page.evaluate(() => document.querySelector("#join-sound-list .notify-level:nth-child(2) .notify-level-name").textContent);
    assert.equal(await page.textContent("#si-join-sound-name"), picked);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a moderator who cannot upload sounds still finds their join sound under Soundboard in server settings", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, "", { width: 1280, height: 800 });
    await page.evaluate(() => {
      const server = { ...state.currentServer, can_manage_expressions: false, can_manage_server: false, can_upload_sounds: false, can_kick: true, join_sounds_allowed: true, can_use_soundboard: true };
      state.currentServer = server;
      openServerSettings();
    });
    assert.equal(await page.isVisible("#tab-soundboard"), true);
    await page.click("#tab-soundboard");
    assert.equal(await page.isVisible("#my-join-sound-row"), true);
    assert.equal(await page.isVisible("#sound-upload"), false);
  } finally {
    await browser.close();
    await ui.close();
  }
});
