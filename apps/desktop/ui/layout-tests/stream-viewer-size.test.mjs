import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

async function openDesktop(context, url) {
  const page = await context.newPage();
  await page.goto(`${url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  await page.evaluate(async () => { await watchScreen("u-ana", "Ana"); });
  return page;
}

function stageHeight(page) {
  return page.evaluate(() => document.getElementById("video-pane").getBoundingClientRect().height);
}

test("dragging the bar under a watched stream resizes it, and the size is kept next time", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1280, height: 820 } });
  try {
    const page = await openDesktop(context, ui.url);
    const before = await stageHeight(page);
    const grip = await page.locator("#stage-grip").boundingBox();
    assert.ok(grip.height >= 14, "the bar has a grab area");
    await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
    await page.mouse.down();
    await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2 + 120, { steps: 6 });
    await page.mouse.up();
    const after = await stageHeight(page);
    assert.ok(after > before + 80, `the stream grew (${before} -> ${after})`);
    const again = await openDesktop(context, ui.url);
    assert.ok(Math.abs((await stageHeight(again)) - after) < 12, "the size is remembered");
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("the bar works from the keyboard: arrows resize, Enter switches Focus Mode", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1280, height: 820 } });
  try {
    const page = await openDesktop(context, ui.url);
    const grip = page.locator("#stage-grip");
    assert.equal(await grip.getAttribute("role"), "separator");
    const before = await stageHeight(page);
    await grip.focus();
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("ArrowUp");
    assert.ok((await stageHeight(page)) < before - 40, "two steps up make it smaller");
    assert.ok(Number(await grip.getAttribute("aria-valuenow")) > 0);
    await page.keyboard.press("Enter");
    assert.equal(await page.evaluate(() => document.querySelector(".main").classList.contains("stage-focus")), true);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("on a phone the Fullscreen key turns the stream sideways, and Clear only shows while drawing", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const context = await browser.newContext({ ...devices["iPhone 14"] });
  try {
    const page = await context.newPage();
    await page.goto(`${ui.url}/index.html?mobile&ios`);
    await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
    await page.evaluate(() => { for (const server of Object.values(mock.servers)) server.needs_rules = false; for (const server of state.servers) rulesPrompted.add(server.id); hideModals(); });
    await page.evaluate(async () => { await watchScreen("u-ana", "Ana"); ink.allowed.set("u-ana", true); renderStageInkTools(); showStreamTools(true); });
    assert.equal(await page.locator("#stage-grip").isVisible(), false, "no grab bar on phones");
    const key = page.locator("#stage-fullscreen");
    assert.equal(await key.isVisible(), true);
    const box = await key.boundingBox();
    assert.ok(box.width >= 44 && box.height >= 44);
    assert.equal(await page.locator("#stage-ink-clear").isVisible(), false, "Clear waits until drawing");
    await page.evaluate(() => setInkTool("pen"));
    assert.equal(await page.locator("#stage-ink-clear").isVisible(), true, "Clear shows while drawing");
    await page.evaluate(() => { setInkTool(null); showStreamTools(true); });
    await key.tap();
    assert.equal(await page.evaluate(() => document.getElementById("app").classList.contains("pt-stream-turned")), true, "turned after a tap");
    assert.equal(await key.getAttribute("aria-pressed"), "true");
    const stage = await page.evaluate(() => getComputedStyle(document.getElementById("video-pane")).transform);
    assert.notEqual(stage, "none", "the stage is turned");
    await page.evaluate(() => showStreamTools(true));
    await key.tap();
    assert.equal(await page.evaluate(() => document.getElementById("app").classList.contains("pt-stream-turned")), false);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});
