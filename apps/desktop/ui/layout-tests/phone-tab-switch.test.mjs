import test from "node:test";
import assert from "node:assert/strict";
import { devices } from "playwright";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";

async function withPhone(run) {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const context = await browser.newContext({ ...devices["iPhone 14"] });
    const page = await context.newPage();
    await page.goto(`${ui.url}/index.html?mobile&ios`);
    await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && document.getElementById("startup").classList.contains("hidden"));
    await page.evaluate(() => {
      for (const server of Object.values(mock.servers)) server.needs_rules = false;
      for (const server of state.servers) rulesPrompted.add(server.id);
      hideModals();
    });
    await run(page);
  } finally {
    await browser.close();
    await ui.close();
  }
}

async function openTab(page, tab) {
  await page.evaluate(next => setPhoneTab(next), tab);
  await page.waitForFunction(next => {
    const app = document.getElementById("app");
    const list = document.getElementById("channel-list");
    const rows = next === "home" ? list.querySelector("[data-channel]") : list.querySelector(".dm-thread, .saved-row, [data-dm]");
    return app.dataset.tab === next && Boolean(rows) && !studioPhone.tabWait;
  }, tab);
  await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
}

function slowDmLoad(page) {
  return page.evaluate(() => {
    const quick = refreshPeople;
    window.refreshPeople = async () => {
      await new Promise(done => setTimeout(done, 150));
      return quick();
    };
  });
}

function recordFrames(page) {
  return page.evaluate(() => {
    window.tabFrames = [];
    const sample = () => {
      const app = document.getElementById("app");
      const list = document.getElementById("channel-list");
      const find = document.getElementById("pt-find");
      const findShown = find.getClientRects().length > 0;
      window.tabFrames.push({
        tab: app.dataset.tab,
        title: document.getElementById("pt-title-text").textContent,
        dmMode: app.classList.contains("dm-mode"),
        channels: list.querySelectorAll("[data-channel]").length,
        findShadow: findShown ? getComputedStyle(find).boxShadow : "none",
        findMoving: findShown ? find.getAnimations().map(run => run.transitionProperty || run.animationName) : [],
      });
      if (window.tabFrames.length < 40) requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  });
}

async function framesAfter(page, tab) {
  await recordFrames(page);
  await page.evaluate(next => { setPhoneTab(next); }, tab);
  await page.waitForFunction(() => window.tabFrames.length >= 40);
  return page.evaluate(() => window.tabFrames);
}

test("switching to Messages on a phone never paints the server's channels under the Messages title", () => withPhone(async page => {
  await openTab(page, "home");
  await openTab(page, "messages");
  await openTab(page, "home");
  await slowDmLoad(page);
  const frames = await framesAfter(page, "messages");
  const mixed = frames.filter(frame => (frame.tab === "messages" || frame.dmMode) && frame.channels > 0);
  assert.deepEqual(mixed, [], "a frame showed the old channel list on the Messages tab");
}));

test("switching back to Home on a phone does not flash a shadow around the server search", () => withPhone(async page => {
  await openTab(page, "home");
  await openTab(page, "messages");
  const frames = await framesAfter(page, "home");
  const flashing = frames.filter(frame => frame.findShadow !== "none" || frame.findMoving.length);
  assert.deepEqual(flashing, [], "the search key animated or showed a shadow while Home appeared");
}));
