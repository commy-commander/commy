import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { offScreen } from "./ux-bench/screen-checks.mjs";

const SLACK = 0.5;
const TABLETS = ["androidTablet", "ipad", "duo"];

async function withBrowser(run) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    await run(browser, ui.url);
  } finally {
    await browser.close();
    await ui.close();
  }
}

async function openProfile(browser, url, name) {
  const page = await openOn(browser, url, LAYOUTS[name]);
  await page.evaluate(() => openUserSettings("account"));
  await page.waitForFunction(() => document.querySelectorAll("#account-border-grid .look-option").length > 1);
  return page;
}

function borderTilesThatSpill(page) {
  return page.evaluate(slack => [...document.querySelectorAll("#account-border-grid .look-option")].flatMap(tile => {
    const box = tile.getBoundingClientRect();
    const ring = tile.querySelector(".avatar-border") || tile.querySelector(".avatar");
    const outer = ring.getBoundingClientRect();
    const words = tile.querySelector(":scope > span:last-child");
    const found = [];
    if (outer.left < box.left - slack || outer.right > box.right + slack) found.push(`${words.textContent}: ring ${Math.round(outer.width)} px wide in a ${Math.round(box.width)} px tile`);
    if (words.scrollWidth > words.clientWidth + 1) found.push(`${words.textContent}: name cut to ${words.clientWidth} px`);
    return found;
  }), SLACK);
}

for (const name of TABLETS) {
  test(`on ${name} every avatar border tile holds its whole ring and name`, () => withBrowser(async (browser, url) => {
    const page = await openProfile(browser, url, name);
    assert.deepEqual(await borderTilesThatSpill(page), []);
  }));

  test(`on ${name} Save Changes stays in sight above the keyboard while typing a name`, () => withBrowser(async (browser, url) => {
    const page = await openProfile(browser, url, name);
    await page.tap("#account-display-name");
    await page.keyboard.type("Ana");
    await page.waitForFunction(() => document.documentElement.classList.contains("keyboard-up"));
    await page.waitForTimeout(300);
    const seen = await page.evaluate(() => {
      const save = document.getElementById("account-save").getBoundingClientRect();
      const pad = document.getElementById("ux-keyboard");
      const floor = pad ? pad.getBoundingClientRect().top : innerHeight;
      const x = (save.left + save.right) / 2, y = (save.top + save.bottom) / 2;
      const hit = y > 0 && y < floor ? document.elementFromPoint(x, y) : null;
      return { top: save.top, bottom: save.bottom, floor, onTop: Boolean(hit && hit.closest("#account-save")), typing: document.activeElement.id };
    });
    assert.equal(seen.typing, "account-display-name");
    assert.ok(seen.bottom <= seen.floor + SLACK, `Save Changes ends at ${Math.round(seen.bottom)} under a keyboard that starts at ${Math.round(seen.floor)}`);
    assert.ok(seen.top >= 0, `Save Changes starts at ${Math.round(seen.top)}`);
    assert.ok(seen.onTop, "something covers Save Changes");
  }));
}

for (const name of ["desktop", "desktopNarrow", "web"]) {
  test(`on ${name} the banner keys scroll with the page after a save and Change Avatar is reached by scrolling back`, () => withBrowser(async (browser, url) => {
    const page = await openProfile(browser, url, name);
    await page.fill("#account-display-name", "Ana 123");
    await page.click("#account-save");
    await page.waitForTimeout(600);
    assert.deepEqual(await offScreen(page), []);
    await page.evaluate(() => { document.querySelector("#user-settings .settings-content").scrollTop = 0; });
    const reached = await page.evaluate(() => {
      const key = document.getElementById("account-avatar-btn").getBoundingClientRect();
      const hit = document.elementFromPoint((key.left + key.right) / 2, (key.top + key.bottom) / 2);
      return Boolean(hit && hit.closest("#account-avatar-btn"));
    });
    assert.ok(reached, "Change Avatar cannot be reached after scrolling back up");
  }));
}
