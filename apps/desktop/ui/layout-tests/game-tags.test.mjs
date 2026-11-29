import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const LONG_NAME = "Final Fantasy XII: The Zodiac Age";

async function openApp(browser, url, viewport) {
  const context = await browser.newContext({ viewport });
  const page = await context.newPage();
  await page.goto(`${url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return page;
}

function overflowsParent(page, selector) {
  return page.$$eval(selector, chips => chips.filter(chip => chip.getClientRects().length > 0).some(chip => {
    const box = chip.getBoundingClientRect();
    const parent = chip.parentElement.getBoundingClientRect();
    return box.right > parent.right + 0.5;
  }));
}

test("a searched game with a long name is added and its chip stays inside the editor and the sidebar", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, { width: 1280, height: 800 });
    await page.evaluate(() => openServerSettings());
    await page.evaluate(() => {
      const games = document.getElementById("game-tag-editor");
      games.closest(".set-pane, .settings-pane, section")?.classList.remove("hidden");
      games.scrollIntoView();
    });
    await page.fill("#game-tag-input", "final fantasy");
    await page.waitForSelector("#game-search:not(.hidden) .game-hit");
    await page.dispatchEvent("#game-search .game-hit", "mousedown");
    await page.waitForFunction(name => (state.currentServer.game_tags || []).includes(name), LONG_NAME);
    const editorNames = await page.$$eval("#game-tag-chips .game-chip-name", nodes => nodes.map(node => node.textContent));
    assert.ok(editorNames.includes(LONG_NAME));
    assert.equal(await page.textContent("#toast").then(text => /up to|games not saved/i.test(text || "")), false);
    await page.evaluate(() => hideModals());
    await page.waitForSelector(".sidebar-game-tags .game-chip-name", { state: "attached" });
    assert.equal(await overflowsParent(page, ".sidebar-game-tags .game-chip"), false);
  } finally {
    await browser.close();
    await ui.close();
  }
});
