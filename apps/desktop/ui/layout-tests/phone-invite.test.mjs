import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

async function openApp(browser, url, query, viewport, extra = {}) {
  const context = await browser.newContext({ viewport, ...extra });
  const page = await context.newPage();
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return page;
}

function top(page, selector) {
  return page.$eval(selector, node => node.getBoundingClientRect().top);
}

test("on an iPhone the channel list has an Invite button that opens the invite sheet with the link keys first", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, "?mobile&ios", { width: 390, height: 844 }, { hasTouch: true, isMobile: true });
    await page.click(".sidebar-invite");
    await page.waitForSelector("#modal-invite:not(.hidden) #invite-link-copy");
    await page.waitForFunction(() => new Promise(done => {
      const at = () => ["invite-link-copy", "invite-link-plain"].map(id => document.getElementById(id).getBoundingClientRect().top).join();
      const first = at();
      setTimeout(() => done(at() === first), 250);
    }));
    const keys = await top(page, "#invite-link-copy");
    const middle = selector => page.$eval(selector, node => { const box = node.getBoundingClientRect(); return box.top + box.height / 2; });
    const apart = Math.abs(await middle("#invite-link-plain") - await middle("#invite-link-copy"));
    assert.ok(apart < 3, `the plain link and the copy key sit ${apart}px apart`);
    assert.ok(keys < await top(page, ".invite-expiry"));
    assert.ok(keys < await top(page, "#invite-people"));
    assert.ok(keys + 60 < 844);
    assert.equal(await page.isVisible("#invite-text"), false);
    assert.equal(await page.isVisible("#invite-expiry .key, #invite-expiry button"), false);
    await page.click("#invite-code-toggle");
    assert.equal(await page.isVisible("#invite-text"), true);
    assert.equal(await page.isVisible("#invite-code-copy"), true);
    await page.selectOption("#invite-expiry-pick", "1d");
    assert.equal(await page.$eval('#invite-expiry [data-expires="1d"]', node => node.classList.contains("active")), true);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("the desktop invite dialog keeps its layout and the channel list has no Invite button", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url, "", { width: 1280, height: 800 });
    assert.equal(await page.isVisible(".sidebar-invite"), false);
    await page.click("#invite-btn");
    await page.waitForSelector("#modal-invite:not(.hidden) #invite-link-copy");
    assert.equal(await page.isVisible("#invite-text"), true);
    assert.equal(await page.isVisible("#invite-copy"), true);
    for (const id of ["invite-link-plain", "invite-code-toggle", "invite-code-copy", "invite-expiry-pick"]) {
      assert.equal(await page.isVisible(`#${id}`), false, id);
    }
  } finally {
    await browser.close();
    await ui.close();
  }
});
