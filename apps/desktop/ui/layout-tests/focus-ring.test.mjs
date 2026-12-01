import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { chromium, webkit } from "playwright";
import { serveUi } from "./serve.mjs";

const LINK = "https://commy.chat/i/KQ7M3N4P";
const ENGINES = [
  ["Chromium", () => chromium.launch(), false],
  ["WebKit", () => webkit.launch(), existsSync(webkit.executablePath()) ? false : "WebKit is not installed here (npx playwright install webkit)"],
];

async function openJoinDialog(launch) {
  const ui = await serveUi();
  const browser = await launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.goto(`${ui.url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => { hideModals(); showModal("modal-add-server"); });
  await page.locator("#join-ticket-input").fill(LINK);
  return { page, close: async () => { await browser.close(); await ui.close(); } };
}

function focusNow(page) {
  return page.evaluate(() => {
    const active = document.activeElement;
    const style = getComputedStyle(active);
    return { id: active.id, outline: style.outlineStyle === "none" ? "none" : `${style.outlineWidth} ${style.outlineStyle}` };
  });
}

async function invitePromptShown(page) {
  await page.waitForFunction(() => !document.getElementById("modal-invite-link").classList.contains("hidden"));
  await page.waitForTimeout(300);
}

for (const [name, launch, skip] of ENGINES) {
  test(`in ${name}, an invite opened from the keyboard puts a visible ring on Join`, { skip }, async () => {
    const { page, close } = await openJoinDialog(launch);
    try {
      await page.locator("#join-ticket-input").focus();
      await page.keyboard.press("Tab");
      assert.equal((await focusNow(page)).id, "join-server-save");
      await page.keyboard.press("Enter");
      await invitePromptShown(page);
      assert.deepEqual(await focusNow(page), { id: "invite-link-join", outline: "2px solid" });
      await page.keyboard.press("Tab");
      assert.equal(await page.evaluate(() => document.getElementById("invite-link-join").classList.contains("ring-now")), false);
    } finally {
      await close();
    }
  });

  test(`in ${name}, an invite opened with a click puts the focus on Join without a ring`, { skip }, async () => {
    const { page, close } = await openJoinDialog(launch);
    try {
      await page.locator("#join-server-save").click();
      await invitePromptShown(page);
      assert.deepEqual(await focusNow(page), { id: "invite-link-join", outline: "none" });
    } finally {
      await close();
    }
  });
}
