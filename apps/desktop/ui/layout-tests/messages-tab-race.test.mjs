import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

test("tapping Messages while a server is still loading shows your conversations, not the server", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ ...devices["Pixel 7"] });
    const page = await context.newPage();
    await page.goto(`${ui.url}/index.html?mobile&ios`);
    await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
    await page.evaluate(() => {
      for (const server of Object.values(mock.servers)) server.needs_rules = false;
      for (const server of state.servers) rulesPrompted.add(server.id);
      hideModals();
    });
    const slow = await page.evaluate(() => {
      const target = railServers().find(server => !state.currentServer || server.id !== state.currentServer.id);
      mock.servers[target.id].loadDelay = 1500;
      selectServer(target.id);
      return target.id;
    });
    const box = await page.locator("#horizon [data-tab=messages]").boundingBox();
    await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
    await page.waitForTimeout(2500);
    const shown = await page.evaluate(() => ({
      view: state.view,
      tab: document.getElementById("app").dataset.tab,
      current: state.currentServer && state.currentServer.id,
      threads: [...document.querySelectorAll("#channel-list .dm-thread")].filter(node => node.getClientRects().length).length,
    }));
    assert.equal(shown.tab, "messages");
    assert.equal(shown.view, "dm");
    assert.notEqual(shown.current, slow);
    assert.ok(shown.threads > 0);
  } finally {
    await browser.close();
    await ui.close();
  }
});
