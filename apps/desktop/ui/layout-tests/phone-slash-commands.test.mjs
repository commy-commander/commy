import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";

const PHONE = { width: 390, height: 844 };
const KEYBOARD = 336;

async function openChannel(browser, url, platform) {
  const context = await browser.newContext({ viewport: PHONE, hasTouch: true, isMobile: true });
  const page = await context.newPage();
  await page.goto(`${url}/index.html?mobile&${platform}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  await page.tap(".channel.active");
  await page.waitForSelector("#message-input", { state: "visible" });
  return page;
}

async function raiseKeyboard(page, shift) {
  await page.evaluate(({ visible, shift, keyboard }) => {
    const root = document.documentElement;
    document.body.classList.add("mobile-app");
    root.style.setProperty("--app-height", `${visible}px`);
    root.style.setProperty("--app-top", `${shift}px`);
    root.style.setProperty("--keyboard-height", `${keyboard}px`);
    root.classList.add("keyboard-up");
    root.classList.toggle("viewport-shifted", shift > 0);
  }, { visible: PHONE.height - KEYBOARD, shift, keyboard: KEYBOARD });
}

async function typeSlash(page) {
  await page.$eval("#message-input", node => node.focus());
  await page.keyboard.type("/");
  await page.waitForSelector("#mention-pop:not(.hidden) .mention-row");
  return page.evaluate(() => {
    const pop = document.getElementById("mention-pop").getBoundingClientRect();
    const composer = document.getElementById("message-input").closest(".composer").getBoundingClientRect();
    return { popTop: pop.top, popBottom: pop.bottom, composerTop: composer.top };
  });
}

function assertJustAbove(spot, label) {
  const gap = spot.composerTop - spot.popBottom;
  assert.ok(gap >= 0 && gap <= 12, `${label}: the command list ends ${gap}px above the composer`);
  assert.ok(spot.popBottom <= PHONE.height, `${label}: the command list ends at ${spot.popBottom}px, below the ${PHONE.height}px screen`);
}

for (const shift of [0, 120, KEYBOARD]) {
  test(`on an iPhone with the keyboard up and the page shifted ${shift}px, / opens the command list right above the composer`, async () => {
    const ui = await serveUi();
    const browser = await launchBrowser();
    try {
      const page = await openChannel(browser, ui.url, "ios");
      await raiseKeyboard(page, shift);
      assertJustAbove(await typeSlash(page), `shift ${shift}`);
      await page.tap("#mention-pop .mention-row");
      assert.equal(await page.inputValue("#message-input"), "/gif ");
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}

test("on an Android phone, / opens the command list right above the composer and a tap picks the command", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const page = await openChannel(browser, ui.url, "android");
    assertJustAbove(await typeSlash(page), "android");
    await page.tap("#mention-pop .mention-row");
    assert.equal(await page.inputValue("#message-input"), "/gif ");
  } finally {
    await browser.close();
    await ui.close();
  }
});
