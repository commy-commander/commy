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

test("phones and tablets name the installed version and build at the end of Settings, desktop names them under Updates", async () => {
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
    await desktop.evaluate(() => openUserSettings("updates"));
    assert.equal(await desktop.locator("#update-version").innerText(), "Commy Beta 1.3.1-rc.2");
    assert.equal(await desktop.locator("#update-build").innerText(), "Build 261228.1712");
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a copy that cannot update itself shows automatic updates off and says why", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openSettings(browser, ui.url, "", DESKTOP);
    const row = async status => {
      await page.evaluate(async change => {
        mock.update = { ...mock.update, ...change };
        await loadUpdateStatus();
        openUserSettings("updates");
      }, status);
      return page.evaluate(() => {
        const toggle = document.getElementById("auto-update-toggle");
        return { on: toggle.checked, locked: toggle.disabled, note: document.getElementById("auto-update-note").textContent };
      });
    };
    const lockedKnobMatchesOrdinaryOff = () => page.waitForFunction(() => {
      const [locked, ordinary] = ["auto-update-toggle", "autostart-toggle"].map(id => getComputedStyle(document.getElementById(id), "::after").backgroundColor);
      return locked === ordinary;
    }, null, { timeout: 3000 });
    assert.deepEqual(await row({ can_install: false, reason: "package" }), { on: false, locked: true, note: "This stays off because this copy of Commy can't install updates by itself." });
    await lockedKnobMatchesOrdinaryOff();
    const own = await row({ can_install: true, reason: null });
    assert.deepEqual([own.on, own.locked], [true, false]);
    assert.match(own.note, /^Commy looks for a new version while it starts/);
  } finally {
    await browser.close();
    await ui.close();
  }
});
