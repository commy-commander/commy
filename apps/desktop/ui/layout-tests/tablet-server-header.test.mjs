import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { settle } from "./sweep.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { controlsOverlap } from "./ux-bench/screen-checks.mjs";

async function headerClash(name, serverName) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openOn(browser, ui.url, LAYOUTS[name]);
    await page.evaluate(async serverName => {
      const server = Object.values(mock.servers).find(s => s.name === serverName);
      server.needs_rules = false;
      await selectServer(server.id);
      hideModals();
    }, serverName);
    await settle(page, 400);
    const keys = await page.evaluate(() => {
      const box = node => node.getBoundingClientRect();
      const first = [...document.querySelectorAll("#channel-list > *")].find(node => node.getClientRects().length);
      const shown = [...document.querySelectorAll("#server-name-header .header-btns .icon-btn")].filter(node => node.getClientRects().length);
      return { keysBottom: Math.max(...shown.map(node => box(node).bottom)), listTop: box(first).top, count: shown.length };
    });
    const overlaps = (await controlsOverlap(page)).filter(item => /Invite People|Server Settings/.test(item.what));
    return { ...keys, overlaps };
  } finally {
    await browser.close();
    await ui.close();
  }
}

for (const name of ["duo", "ipad"]) {
  for (const serverName of ["Pixel Club", "Rust Hangout"]) {
    test(`on ${name} the server header keys stay above the channel list in ${serverName}`, async () => {
      const found = await headerClash(name, serverName);
      assert.ok(found.count > 0);
      assert.ok(found.keysBottom <= found.listTop, `keys end at ${found.keysBottom}, list starts at ${found.listTop}`);
      assert.deepEqual(found.overlaps, []);
    });
  }
}
