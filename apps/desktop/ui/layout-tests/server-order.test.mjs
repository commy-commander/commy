import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const EXTRA_SERVERS = [["s-game", "Game Night"], ["s-art", "Art Corner"], ["s-study", "Study Hall"]];

async function openApp(context, url, query) {
  const page = await context.newPage();
  page.uiErrors = [];
  page.on("pageerror", error => page.uiErrors.push(error.message));
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(async extra => {
    hideModals();
    const base = Object.values(mock.servers).find(s => !s.group);
    for (const [id, name] of extra) mock.servers[id] = { ...JSON.parse(JSON.stringify(base)), id, name };
    await refreshServers();
    renderServerRail();
  }, EXTRA_SERVERS);
  return page;
}

const railIds = page => page.evaluate(() => railOrder(shownRailLayout()));
const sentPrefs = page => page.evaluate(() => mock.prefsSent || []);

async function centerOf(page, selector) {
  const node = await page.locator(selector).elementHandle();
  await node.waitForElementState("stable");
  const box = await node.boundingBox();
  return { x: box.x + box.width / 2, y: box.y + box.height / 2, box };
}

test("a chosen server opens when Commy starts and the choice is sent to the account", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const page = await openApp(context, ui.url, "");
    assert.notEqual(await page.evaluate(() => state.currentServer.id), "s-art");
    await page.evaluate(() => openServerMenu(state.servers.find(s => s.id === "s-art"), 80, 80));
    assert.equal(await page.locator("#sm-landing").isVisible(), true);
    assert.equal(await page.locator("#sm-landing").evaluate(node => node.classList.contains("checked")), false);
    await page.click("#sm-landing");
    assert.deepEqual(await sentPrefs(page), [{ "rail.landing": "s-art" }]);
    await page.evaluate(() => openFirstServer());
    assert.equal(await page.evaluate(() => state.currentServer.id), "s-art");
    await page.evaluate(() => openServerMenu(state.servers.find(s => s.id === "s-art"), 80, 80));
    assert.equal(await page.locator("#sm-landing").evaluate(node => node.classList.contains("checked")), true);
    await page.click("#sm-landing");
    assert.deepEqual((await sentPrefs(page)).at(-1), { "rail.landing": null });
    assert.deepEqual(page.uiErrors, []);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("without a chosen server the top of the rail opens, and an order from another device is used", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const page = await openApp(context, ui.url, "");
    await page.evaluate(() => applySyncedPrefs({ "rail.layout": { value: [{ type: "server", id: "s-study" }, { type: "folder", id: "f1", name: "Fun", servers: ["s-game", "s-art"] }], at: 5 } }));
    const ids = await railIds(page);
    assert.deepEqual(ids.slice(0, 3), ["s-study", "s-game", "s-art"]);
    assert.equal(await page.locator("#server-list .folder-head").count(), 1);
    await page.evaluate(() => openFirstServer());
    assert.equal(await page.evaluate(() => state.currentServer.id), "s-study");
    assert.deepEqual(await sentPrefs(page), []);
    assert.deepEqual(page.uiErrors, []);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("on a phone a held server can be dragged to a new place, and a hold without moving opens its menu", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
    const page = await openApp(context, ui.url, "?mobile&ios");
    await page.evaluate(() => openServerSwitcher());
    await page.waitForSelector("#pt-servers:not([hidden]) #server-list .server-icon[data-id=\"s-study\"]");
    const before = await railIds(page);
    const cdp = await context.newCDPSession(page);
    const touch = (type, point) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: point ? [{ x: point.x, y: point.y }] : [] });

    const from = await centerOf(page, '#server-list .server-icon[data-id="s-study"]');
    const first = await centerOf(page, `#server-list .server-icon[data-id="${before[0]}"]`);
    await touch("touchStart", from);
    await page.waitForTimeout(450);
    assert.equal(await page.locator('#server-list .server-icon[data-id="s-study"]').evaluate(node => node.classList.contains("rail-held")), true);
    const to = { x: first.box.x + 3, y: first.y };
    for (let step = 1; step <= 10; step += 1) await touch("touchMove", { x: from.x + (to.x - from.x) * step / 10, y: from.y + (to.y - from.y) * step / 10 });
    assert.equal(await page.locator(".rail-ghost").count(), 1);
    assert.equal(await page.locator("#rail-drop-bar").isVisible(), true);
    await touch("touchEnd");
    assert.equal(await page.locator(".rail-ghost").count(), 0);
    const after = await railIds(page);
    assert.deepEqual(after, ["s-study", ...before.filter(id => id !== "s-study")]);
    assert.deepEqual((await sentPrefs(page)).at(-1)["rail.layout"].map(item => item.id), after);
    assert.equal(await page.locator("#server-menu").isHidden(), true);

    const current = await page.evaluate(() => state.currentServer.id);
    const held = await centerOf(page, '#server-list .server-icon[data-id="s-game"]');
    await touch("touchStart", held);
    await page.waitForTimeout(450);
    await touch("touchEnd");
    await page.waitForSelector("#server-menu:not(.hidden)");
    assert.equal(await page.textContent("#server-menu-title"), "Game Night");
    assert.equal(await page.evaluate(() => state.currentServer.id), current);
    assert.deepEqual(page.uiErrors, []);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a chosen server that is still loading when Commy starts opens as soon as it arrives", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const page = await openApp(context, ui.url, "");
    await page.evaluate(async () => {
      chooseLanding("s-art");
      mock.loadingServer = mock.servers["s-art"];
      delete mock.servers["s-art"];
      await refreshServers();
      state.currentServer = null;
      await openFirstServer();
    });
    const top = await page.evaluate(() => state.currentServer.id);
    assert.notEqual(top, "s-art");
    await page.evaluate(async () => {
      mock.servers["s-art"] = mock.loadingServer;
      await refreshServers();
    });
    await page.waitForFunction(() => state.currentServer && state.currentServer.id === "s-art", null, { timeout: 3000 });
    assert.deepEqual(page.uiErrors, []);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a chosen server that arrives late does not pull someone away from a server they opened", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const page = await openApp(context, ui.url, "");
    await page.evaluate(async () => {
      chooseLanding("s-art");
      mock.loadingServer = mock.servers["s-art"];
      delete mock.servers["s-art"];
      await refreshServers();
      state.currentServer = null;
      await openFirstServer();
      await selectServer("s-study");
      mock.servers["s-art"] = mock.loadingServer;
      await refreshServers();
    });
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => state.currentServer.id), "s-study");
    assert.deepEqual(page.uiErrors, []);
  } finally {
    await browser.close();
    await ui.close();
  }
});
