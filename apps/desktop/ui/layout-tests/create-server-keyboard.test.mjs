import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

for (const [name, query, device] of [["an Android phone", "?mobile&android", "Pixel 7"], ["an iPhone", "?mobile&ios", "iPhone 13"]]) {
  test(`on ${name} Create Server stays above the keyboard while the name is typed`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    try {
      const context = await browser.newContext({ ...devices[device] });
      const page = await context.newPage();
      await page.goto(`${ui.url}/index.html${query}`);
      await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
      await page.evaluate(() => hideModals());
      await page.evaluate(() => openCreateServer());
      await page.waitForSelector("#modal-create-server:not(.hidden) #create-name-input");
      const full = page.viewportSize();
      const keyboard = Math.round(full.height * 0.38);
      await page.setViewportSize({ width: full.width, height: full.height - keyboard });
      await page.evaluate(() => {
        document.documentElement.classList.add("keyboard-up");
        document.getElementById("create-name-input").focus();
      });
      await page.keyboard.type("Movie Night");
      await page.waitForTimeout(400);
      const seen = await page.evaluate(() => {
        const key = document.getElementById("create-server-save");
        const field = document.getElementById("create-name-input");
        const box = key.getBoundingClientRect();
        const at = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
        const typed = field.getBoundingClientRect();
        return { height: box.height, bottom: box.bottom, top: box.top, inner: window.innerHeight, hit: Boolean(at && key.contains(at)), fieldBottom: typed.bottom };
      });
      assert.ok(seen.height > 30, `Create Server is ${seen.height}px tall`);
      assert.ok(seen.bottom <= seen.inner, `Create Server ends at ${seen.bottom}, the screen at ${seen.inner}`);
      assert.ok(seen.hit, "Create Server can be tapped where it shows");
      assert.ok(seen.fieldBottom <= seen.top, "the name field sits above Create Server");
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}
