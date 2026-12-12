import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const LINK = "https://commy.chat/i/ZX7W3N4P#k7m2x9q4t8";

async function openInvite(browser, url, query, viewport, extra, pictured) {
  const context = await browser.newContext({ viewport, ...extra });
  const page = await context.newPage();
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate((pictured) => {
    hideModals();
    for (const server of Object.values(mock.servers)) delete server.icon;
    if (!pictured) return;
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 64;
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = "#3355ff";
    ctx.fillRect(0, 0, 64, 64);
    const server = Object.values(mock.servers)[0];
    server.icon = "invite-picture@mock";
    mock.serverImages = { ...(mock.serverImages || {}), [server.icon]: canvas.toDataURL("image/png") };
  }, pictured);
  await page.evaluate((link) => openInviteLink(link), LINK);
  await page.waitForFunction(() => !document.getElementById("modal-invite-link").classList.contains("hidden"));
  await page.waitForTimeout(400);
  return page;
}

for (const [where, query, viewport, extra, tile] of [
  ["desktop", "", { width: 1280, height: 800 }, {}, "#invite-link-icon"],
  ["a phone", "?mobile&android", { width: 390, height: 844 }, { hasTouch: true, isMobile: true }, "#pt-invite-tile"],
]) {
  test(`on ${where} the join card shows the server picture an invite carries, and initials without one`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    try {
      const pictured = await openInvite(browser, ui.url, query, viewport, extra, true);
      const icon = pictured.locator(tile);
      assert.equal(await icon.evaluate((node) => node.classList.contains("has-image")), true);
      assert.match(await icon.locator("img").getAttribute("src"), /^data:image\/png/);
      assert.equal(await icon.locator("img").isVisible(), true);

      const plain = await openInvite(browser, ui.url, query, viewport, extra, false);
      const initials = plain.locator(tile);
      assert.equal(await initials.evaluate((node) => node.classList.contains("has-image")), false);
      assert.equal(await initials.locator("img").count(), 0);
      assert.equal((await initials.textContent()).trim(), "PP");
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}
