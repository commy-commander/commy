import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const PHONE = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
const TABLET = { viewport: { width: 800, height: 1280 }, hasTouch: true, isMobile: true };
const DESKTOP = { viewport: { width: 1280, height: 800 } };

async function openSettings(browser, url, query, options) {
  const context = await browser.newContext(options);
  const page = await context.newPage();
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(async () => {
    hideModals();
    mock.update = { current: "1.3.1-rc.2", build: "261228.1712", beta: true, phase: "idle", versions: [] };
    await loadUpdateStatus();
    openUserSettings("account");
    settingsPhoneView(document.getElementById("user-settings"), "menu");
  });
  return page;
}

test("phones and tablets name the installed version and build at the end of Settings, desktop keeps it under Updates", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    for (const [query, options] of [["?mobile&ios", PHONE], ["?mobile", PHONE], ["?mobile", TABLET]]) {
      const page = await openSettings(browser, ui.url, query, options);
      const line = page.locator("#settings-version");
      await line.scrollIntoViewIfNeeded();
      assert.equal(await line.innerText(), "Commy Beta 1.3.1-rc.2\nBuild 261228.1712");
      const [version, lastTab] = [await line.boundingBox(), await page.locator('#user-settings .settings-tab[data-tab="diagnostics"]').boundingBox()];
      assert.ok(version.y >= lastTab.y + lastTab.height, "the version sits under the last row");
      assert.ok(version.y + version.height <= options.viewport.height, "the version can be scrolled fully into view");
    }
    const desktop = await openSettings(browser, ui.url, "", DESKTOP);
    assert.equal(await desktop.locator("#settings-version").isVisible(), false);
  } finally {
    await browser.close();
    await ui.close();
  }
});
