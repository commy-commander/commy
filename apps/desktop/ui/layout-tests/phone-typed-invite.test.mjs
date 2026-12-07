import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const shown = page => page.evaluate(() => ({
  card: document.getElementById("pt-invite").classList.contains("on"),
  backdrop: !document.getElementById("modal-backdrop").classList.contains("hidden"),
}));

test("an invite link typed into Join Server on a phone opens the invite card that screen readers see, and Back closes it", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
    const page = await context.newPage();
    await page.goto(`${ui.url}/index.html?mobile&android`);
    await page.waitForFunction(() => typeof state !== "undefined" && state.user && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
    await page.evaluate(() => hideModals());
    await page.evaluate(() => showModal("modal-add-server"));
    await page.waitForFunction(() => history.state && history.state.ptDialog);
    await page.fill("#join-ticket-input", "staging.commy.chat/i/abcd2345#k3yk3yk3yk");
    await page.click("#join-server-save");
    await page.waitForFunction(() => document.getElementById("pt-invite").classList.contains("on"));
    await page.waitForTimeout(800);
    assert.deepEqual(await shown(page), { card: true, backdrop: true });
    assert.equal(await page.getByRole("button", { name: "Join Server" }).count(), 0);
    assert.equal(await page.getByRole("button", { name: "Cancel" }).count(), 0);
    assert.equal(await page.getByRole("button", { name: "Join", exact: true }).isVisible(), true);
    await page.goBack();
    await page.waitForFunction(() => !document.getElementById("pt-invite").classList.contains("on"));
    assert.deepEqual(await shown(page), { card: false, backdrop: false });
    assert.equal(await page.evaluate(() => document.getElementById("modal-invite-link").inert || document.getElementById("modal-invite-link").hasAttribute("aria-hidden")), false);
  } finally {
    await browser.close();
    await ui.close();
  }
});
