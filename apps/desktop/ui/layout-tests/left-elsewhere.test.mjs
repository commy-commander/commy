import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

async function openOnServer(browser, url, viewport) {
  const context = await browser.newContext({ viewport, hasTouch: viewport.width < 900 });
  const page = await context.newPage();
  await page.goto(`${url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
  const open = await page.evaluate(async () => {
    hideModals();
    const pick = state.servers.find(s => !s.group);
    await selectServer(pick.id);
    return { id: state.currentServer.id, name: state.currentServer.name };
  });
  return { context, page, open };
}

for (const [layout, viewport] of [["tablet", { width: 800, height: 1340 }], ["desktop", { width: 1280, height: 800 }]]) {
  test(`${layout}: a server left on another device closes here when the server list changes`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    try {
      const { page, open } = await openOnServer(browser, ui.url, viewport);
      const after = await page.evaluate(async gone => {
        delete mock.servers[gone];
        await followServerList();
        return { current: state.currentServer && state.currentServer.id, listed: state.servers.some(s => s.id === gone), rail: Boolean(document.querySelector(`.server-icon[data-id="${gone}"]`)) };
      }, open.id);
      assert.notEqual(after.current, open.id);
      assert.equal(after.listed, false);
      assert.equal(after.rail, false);
      assert.notEqual((await page.locator("#server-name").textContent()).trim(), open.name);
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}

test("Leave Server on a server that is already gone closes it instead of doing nothing", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const { page, open } = await openOnServer(browser, ui.url, { width: 800, height: 1340 });
    const after = await page.evaluate(async gone => {
      delete mock.servers[gone];
      state.servers = state.servers.filter(s => s.id !== gone);
      await openLeaveServer(gone);
      return { current: state.currentServer && state.currentServer.id, dialog: !document.getElementById("modal-leave-server").classList.contains("hidden") };
    }, open.id);
    assert.notEqual(after.current, open.id);
    assert.equal(after.dialog, false);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a server list change that keeps the open server leaves it open", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const { page, open } = await openOnServer(browser, ui.url, { width: 1280, height: 800 });
    const current = await page.evaluate(async () => {
      await followServerList();
      return state.currentServer && state.currentServer.id;
    });
    assert.equal(current, open.id);
  } finally {
    await browser.close();
    await ui.close();
  }
});
