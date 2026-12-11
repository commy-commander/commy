import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";
import { PAGE_LOAD } from "./sweep.mjs";

async function openPage(browser, url, { width, height, query = "", touch = false, tall = null }) {
  const context = await browser.newContext({ viewport: { width, height }, ...(touch ? { hasTouch: true, isMobile: true } : {}) });
  const page = await context.newPage();
  if (tall) await page.addInitScript(choice => localStorage.setItem("commy.tallLayout", choice), tall);
  await page.goto(`${url}/index.html${query}`, PAGE_LOAD);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"), null, PAGE_LOAD);
  await page.evaluate(() => hideModals());
  return page;
}

function layoutNow(page) {
  return page.evaluate(() => ({
    fit: document.documentElement.dataset.fit,
    panes: document.documentElement.dataset.panes || null,
    width: innerWidth,
    note: document.getElementById("tall-layout-hint").classList.contains("hidden") ? null : document.getElementById("tall-layout-hint").textContent,
    offered: !document.getElementById("tall-layout-row").classList.contains("hidden"),
  }));
}

async function choose(page, choice) {
  await page.evaluate(value => {
    const select = document.getElementById("tall-layout-select");
    select.value = value;
    select.dispatchEvent(new Event("change"));
  }, choice);
  await page.waitForFunction(value => (value === "phone") === (document.documentElement.dataset.fit === "slim"), choice);
}

async function withUi(run) {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    await run(browser, ui.url);
  } finally {
    await browser.close();
    await ui.close();
  }
}

test("an upright tablet switches between one pane on the phone layout and two panes on the midsize layout as the choice changes", () => withUi(async (browser, url) => {
  const page = await openPage(browser, url, { width: 834, height: 1194, query: "?mobile&ios", touch: true });
  assert.deepEqual(await layoutNow(page), { fit: "compact", panes: "2", width: 834, note: null, offered: true });
  await choose(page, "phone");
  assert.deepEqual(await layoutNow(page), { fit: "slim", panes: null, width: 550, note: null, offered: true });
  await choose(page, "midsize");
  assert.deepEqual(await layoutNow(page), { fit: "compact", panes: "2", width: 834, note: null, offered: true });
}));

test("a browser on an upright tablet lays the page out 550 wide for the phone layout", () => withUi(async (browser, url) => {
  const page = await openPage(browser, url, { width: 820, height: 1180, touch: true, tall: "phone" });
  const now = await layoutNow(page);
  assert.equal(now.fit, "slim");
  assert.equal(now.width, 550);
}));

test("a tall browser window wider than 700 keeps the midsize layout whole, and the phone choice says to zoom in", () => withUi(async (browser, url) => {
  const page = await openPage(browser, url, { width: 1000, height: 2200 });
  assert.equal((await layoutNow(page)).fit, "compact");
  await page.evaluate(() => {
    const select = document.getElementById("tall-layout-select");
    select.value = "phone";
    select.dispatchEvent(new Event("change"));
  });
  const now = await layoutNow(page);
  assert.equal(now.fit, "compact");
  assert.match(now.note, /Zoom the page in/);
}));

test("a phone keeps the phone layout and does not offer the choice", () => withUi(async (browser, url) => {
  const page = await openPage(browser, url, { width: 390, height: 844, query: "?mobile&ios", touch: true, tall: "midsize" });
  const now = await layoutNow(page);
  assert.equal(now.fit, "slim");
  assert.equal(now.offered, false);
}));
