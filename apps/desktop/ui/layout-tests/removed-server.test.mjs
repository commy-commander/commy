import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

async function openWithRemovedFirst(browser, url, keepOthers) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  await page.goto(`${url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(async keep => {
    hideModals();
    const others = Object.values(mock.servers).filter(s => keep || s.group);
    const gone = { ...Object.values(mock.servers).find(s => !s.group), id: "removed-server", name: "", host_removed: true };
    mock.servers = Object.fromEntries([gone, ...others].map(s => [s.id, s]));
    state.currentServer = null;
    await refreshServers();
    await openFirstServer();
  }, keepOthers);
  return { context, page };
}

test("opening Commy skips a server its sync server removed and opens the next one", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const { page } = await openWithRemovedFirst(browser, ui.url, true);
    const opened = await page.evaluate(() => ({ first: railServers()[0].id, current: state.currentServer && state.currentServer.id, view: state.view }));
    assert.equal(opened.first, "removed-server");
    assert.equal(opened.view, "server");
    assert.notEqual(opened.current, "removed-server");
    assert.ok(opened.current);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("with only a removed server, Commy opens on messages and the server keeps a name", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const { page } = await openWithRemovedFirst(browser, ui.url, false);
    assert.equal(await page.evaluate(() => state.view), "dm");
    const title = await page.locator('.server-icon[data-id="removed-server"]').getAttribute("title");
    assert.match(title, /^A server: /);
    await page.evaluate(() => selectServer("removed-server"));
    assert.equal((await page.locator("#server-name").textContent()).trim(), "A server");
    await page.waitForFunction(() => !document.getElementById("awaited-bar").classList.contains("hidden"));
    assert.match(await page.locator("#awaited-text").textContent(), /removed it/);
  } finally {
    await browser.close();
    await ui.close();
  }
});
