import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const USED = "This invite was already used. Ask for a new link.";

async function pasteDeadLink(browser, url, query, viewport, extra = {}) {
  const context = await browser.newContext({ viewport, ...extra });
  const page = await context.newPage();
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  await page.evaluate(() => showModal("modal-add-server"));
  await page.fill("#join-ticket-input", "https://staging.commy.chat/i/abcd2345#k3yk3yk3yk");
  await page.click("#join-server-save");
  await page.waitForFunction(() => !document.getElementById("join-ticket-error").classList.contains("hidden"));
  return page;
}

for (const [where, query, viewport, extra] of [
  ["desktop", "?invitegone", { width: 1280, height: 800 }, {}],
  ["a phone", "?mobile&ios&invitegone", { width: 390, height: 844 }, { hasTouch: true, isMobile: true }],
]) {
  test(`on ${where} a used-up link in Join Server says so in the dialog and keeps the link`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    try {
      const page = await pasteDeadLink(browser, ui.url, query, viewport, extra);
      const error = page.locator("#join-ticket-error");
      assert.equal(await error.textContent(), USED);
      assert.equal(await error.isVisible(), true);
      assert.equal(await page.locator("#modal-add-server").isVisible(), true);
      assert.match(await page.inputValue("#join-ticket-input"), /abcd2345/);
      await page.fill("#join-ticket-input", "");
      assert.equal(await error.isVisible(), false);
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}
