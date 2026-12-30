import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { messagesStill, settle } from "./ux-bench/settle.mjs";

function pageAnswering(delays) {
  let call = 0;
  return { evaluate: () => new Promise(done => setTimeout(done, delays[Math.min(call++, delays.length - 1)])) };
}

test("a page that answers at once settles after the quiet time", async () => {
  const opened = await settle(pageAnswering([0]), { quiet: 200, pause: 20 });
  assert.equal(opened.longestStallMs, 0);
  assert.ok(opened.settledMs >= 200 && opened.settledMs < 1000);
});

test("a freeze restarts the quiet time and is reported", async () => {
  const opened = await settle(pageAnswering([0, 0, 300, 0]), { quiet: 200, slow: 150, pause: 20 });
  assert.ok(opened.longestStallMs >= 300);
  assert.ok(opened.settledMs >= 500);
});

test("a page that never settles stops at the limit", async () => {
  const opened = await settle(pageAnswering([200]), { quiet: 200, slow: 150, most: 700, pause: 20 });
  assert.ok(opened.settledMs >= 700 && opened.settledMs < 1500);
  assert.ok(opened.longestStallMs >= 200);
});

test("a screen is judged once the messages have stopped sliding", async () => {
  const browser = await launchBrowser();
  const page = await browser.newPage();
  try {
    await page.setContent('<div class="messages nudge"></div>');
    await page.evaluate(() => setTimeout(() => document.querySelector(".messages").classList.remove("nudge"), 300));
    await messagesStill(page);
    assert.equal(await page.locator(".messages.nudge").count(), 0);
    await page.evaluate(() => document.querySelector(".messages").classList.add("nudge"));
    const started = Date.now();
    await messagesStill(page, 400);
    assert.ok(Date.now() - started >= 380, "gives up on one that never stops");
  } finally {
    await browser.close();
  }
});
