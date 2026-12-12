import test from "node:test";
import assert from "node:assert/strict";
import { devices } from "playwright";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";

function animationsDone(page) {
  return page.waitForFunction(() => document.getAnimations().every(animation => animation.playState !== "running"));
}

function nextPaint(page) {
  return page.evaluate(() => new Promise(painted => requestAnimationFrame(() => requestAnimationFrame(painted))));
}

async function openPhoneDm(browser, url, dm) {
  const context = await browser.newContext({ ...devices["iPhone 14"] });
  const page = await context.newPage();
  await page.goto(`${url}/index.html?mobile&ios`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => {
    for (const server of Object.values(mock.servers)) server.needs_rules = false;
    for (const server of state.servers) rulesPrompted.add(server.id);
    hideModals();
  });
  const box = await page.locator("#horizon [data-tab=messages]").boundingBox();
  await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
  await page.waitForFunction(() => document.querySelectorAll("#channel-list .dm-thread").length > 0);
  await page.locator(`#channel-list .dm-thread[data-dm=${dm}]`).click();
  await page.waitForFunction(() => document.getElementById("app").dataset.pane === "chat");
  await animationsDone(page);
  return page;
}

function callKey(page) {
  return page.evaluate(() => {
    const key = document.getElementById("pt-call-key");
    const header = document.querySelector(".chat-header").getBoundingClientRect();
    const rect = key.getBoundingClientRect();
    return {
      shown: key.getClientRects().length > 0,
      label: key.getAttribute("aria-label"),
      width: rect.width,
      height: rect.height,
      right: header.right - rect.right,
      inHeader: rect.top >= header.top && rect.bottom <= header.bottom,
      chip: document.getElementById("pt-room-chip").getClientRects().length > 0,
    };
  });
}

test("a phone DM shows a call key in the header that starts the call, then gives way to the call chip", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const page = await openPhoneDm(browser, ui.url, "m3");
    await page.waitForFunction(() => document.getElementById("pt-call-key").getClientRects().length > 0);
    const before = await callKey(page);
    assert.equal(before.shown, true);
    assert.equal(before.label, "Start Voice Call");
    assert.ok(before.width >= 44 && before.height >= 44);
    assert.ok(before.inHeader);
    assert.ok(before.right < 24);
    assert.equal(before.chip, false);
    await page.locator("#pt-call-key").tap();
    await page.waitForFunction(() => state.call && state.call.user === "m3");
    await page.waitForFunction(() => document.getElementById("pt-room-chip").getClientRects().length > 0);
    const during = await callKey(page);
    assert.equal(during.shown, false);
    assert.equal(during.chip, true);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("the call key stays out of server channels", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const page = await openPhoneDm(browser, ui.url, "m3");
    await page.evaluate(() => selectServer(railServers().find(server => !server.group).id));
    await page.waitForFunction(() => state.view === "server");
    await animationsDone(page);
    await nextPaint(page);
    assert.equal((await callKey(page)).shown, false);
  } finally {
    await browser.close();
    await ui.close();
  }
});
