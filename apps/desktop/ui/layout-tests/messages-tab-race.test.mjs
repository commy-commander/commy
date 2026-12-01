import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

async function openPhone(browser, url) {
  const context = await browser.newContext({ ...devices["Pixel 7"] });
  const page = await context.newPage();
  await page.goto(`${url}/index.html?mobile&ios`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => {
    for (const server of Object.values(mock.servers)) server.needs_rules = false;
    for (const server of state.servers) rulesPrompted.add(server.id);
    hideModals();
  });
  return page;
}

async function tapTab(page, tab) {
  const box = await page.locator(`#horizon [data-tab=${tab}]`).boundingBox();
  await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
}

function shownList(page) {
  return page.evaluate(() => ({
    view: state.view,
    tab: document.getElementById("app").dataset.tab,
    current: state.currentServer && state.currentServer.id,
    threads: [...document.querySelectorAll("#channel-list .dm-thread")].filter(node => node.getClientRects().length).length,
  }));
}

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

test("going Home to a slow server and back to Messages before it loads keeps your conversations", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openPhone(browser, ui.url);
    await tapTab(page, "messages");
    await page.waitForFunction(() => state.view === "dm" && document.querySelectorAll("#channel-list .dm-thread").length > 0);
    const slow = await page.evaluate(() => {
      for (const server of Object.values(mock.servers)) server.loadDelay = 1500;
      return studioRailServer().id;
    });
    await tapTab(page, "home");
    await page.waitForTimeout(200);
    await tapTab(page, "messages");
    await page.waitForTimeout(2500);
    const shown = await shownList(page);
    assert.equal(shown.tab, "messages");
    assert.equal(shown.view, "dm");
    assert.notEqual(shown.current, slow);
    assert.ok(shown.threads > 0);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("the Messages tab shows conversations even when a server opened while it was the chosen tab", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openPhone(browser, ui.url);
    await tapTab(page, "messages");
    await page.waitForFunction(() => state.view === "dm");
    await page.evaluate(() => selectServer(studioRailServer().id));
    await page.waitForFunction(() => state.view === "server");
    await tapTab(page, "messages");
    await page.waitForTimeout(1000);
    const shown = await shownList(page);
    assert.equal(shown.tab, "messages");
    assert.equal(shown.view, "dm");
    assert.ok(shown.threads > 0);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a server going away while you read Messages leaves you in Messages", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openPhone(browser, ui.url);
    await tapTab(page, "messages");
    await page.waitForFunction(() => state.view === "dm" && document.querySelectorAll("#channel-list .dm-thread").length > 0);
    await page.evaluate(async () => {
      const gone = railServers()[0].id;
      delete mock.servers[gone];
      await leaveServerView(gone);
    });
    const shown = await shownList(page);
    assert.equal(shown.tab, "messages");
    assert.equal(shown.view, "dm");
    assert.equal(shown.current, null);
    assert.ok(shown.threads > 0);
  } finally {
    await browser.close();
    await ui.close();
  }
});
