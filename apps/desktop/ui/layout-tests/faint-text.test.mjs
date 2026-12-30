import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { faintTexts, isPicture, pixelPage } from "./ux-bench/pixels.mjs";

test("only text made of nothing but emoji counts as a picture", () => {
  for (const text of ["🦀", "❤️", "🏳️‍🌈", "1️⃣", "👍🏽 🇮🇹"]) assert.ok(isPicture(text), text);
  for (const text of ["RUST", "🦀 RUST", "12", "#", "©", ""]) assert.ok(!isPicture(text), text);
});

test("faint words are still found, also next to an emoji", async () => {
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 200, height: 60 } });
    await page.setContent('<body style="margin:0;background:#2b2f58"><p style="margin:0;font:20px sans-serif;color:#4a4f7a">faint words</p>');
    const shot = await page.screenshot();
    const spot = { layer: "#card", left: 0, top: 0, right: 110, bottom: 24 };
    const found = await faintTexts(await pixelPage(browser), shot, ["faint words", "🦀 faint", "🦀"].map(text => ({ ...spot, text })));
    assert.deepEqual(found.map(item => item.what.match(/"(.+)" on/)[1]), ["faint words", "🦀 faint"]);
  } finally {
    await browser.close();
  }
});
