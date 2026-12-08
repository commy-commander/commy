import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

async function openPhone(browser, url, width) {
  const context = await browser.newContext({ viewport: { width, height: 844 }, hasTouch: true, isMobile: true });
  const page = await context.newPage();
  await page.goto(`${url}/index.html?mobile&ios`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => {
    hideModals();
    const server = state.currentServer;
    server.rules = "Be kind.";
    server.needs_rules = true;
    server.tip_jar = "https://ko-fi.com/example";
    server.roles = [...(server.roles || []), { id: "pick-me", name: "Gamer", self_assignable: true, color: null, permissions: [] }];
    renderChannels();
  });
  await page.waitForFunction(() => document.querySelectorAll("#channel-list .sidebar-link").length === 5);
  return page;
}

function boxes(page) {
  return page.$$eval("#channel-list .channel.sidebar-link", nodes => nodes.map(node => {
    const box = node.getBoundingClientRect();
    return { tip: node.classList.contains("sidebar-tip"), left: box.left, right: box.right, top: box.top, width: box.width };
  }));
}

for (const width of [320, 390, 430]) {
  test(`on a ${width}px phone Invite, Events, Rules and Roles share one even row and the tip jar sits under it`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    try {
      const page = await openPhone(browser, ui.url, width);
      const all = await boxes(page);
      const keys = all.filter(box => !box.tip);
      const tip = all.find(box => box.tip);
      assert.equal(keys.length, 4);
      for (const key of keys) {
        assert.ok(Math.abs(key.top - keys[0].top) < 1, `a key sits ${key.top - keys[0].top}px off the row`);
        assert.ok(Math.abs(key.width - keys[0].width) < 1, "the keys differ in width");
        assert.ok(key.width >= 44, `a key is only ${key.width}px wide`);
      }
      const row = await page.$eval("#channel-list .channel:not(.sidebar-link)", node => node.getBoundingClientRect());
      const leftGap = keys[0].left - row.left;
      const rightGap = row.right - keys[3].right;
      assert.ok(Math.abs(leftGap - rightGap) < 2, `the keys sit off centre under the channels: ${leftGap}px left, ${rightGap}px right`);
      assert.ok(tip.top > keys[0].top + 40);
      assert.ok(Math.abs(tip.left - keys[0].left) < 1, "the tip jar does not line up with Invite");
      assert.ok(Math.abs(tip.right - keys[3].right) < 1, "the tip jar does not line up with Roles");
      assert.equal(await page.isVisible("#channel-list .sidebar-link .sidebar-link-badge"), true);
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}
