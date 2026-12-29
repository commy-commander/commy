import test from "node:test";
import assert from "node:assert/strict";
import { withBrowser, openLayout, openRustHangout, joinVoiceRoom, settle, LAYOUTS } from "./sweep.mjs";

async function shareAt(browser, url, quality) {
  const page = await openLayout(browser, url, LAYOUTS.desktop, "encoder");
  await openRustHangout(page);
  await joinVoiceRoom(page);
  await page.evaluate(quality => startShareWith({ kind: "monitor", id: 1, name: "Display 1" }, quality, false), quality);
  await page.waitForFunction(() => /fps/.test(document.getElementById("vp-live-rate").textContent), null, { timeout: 10_000 });
  await settle(page, 300);
  return page;
}

function readouts(page) {
  return page.evaluate(() => ({
    source: document.getElementById("vp-live-source").textContent,
    rate: document.getElementById("vp-live-rate").textContent,
    rateFits: (rate => rate.scrollWidth <= rate.clientWidth)(document.getElementById("vp-live-rate")),
    room: voiceRoomQuality({ quality: state.shareQuality, lines: voiceRoom.lines, fps: voiceRoom.fps }).readout,
  }));
}

test("an Ultra share shows the H.264 rate and the capture size, not the JPEG copy's", async () => {
  await withBrowser(async (browser, url) => {
    const page = await shareAt(browser, url, "4k60");
    const shown = await readouts(page);
    const fps = Number(shown.rate.match(/^(\d+) fps/)[1]);
    assert.ok(fps >= 55 && fps <= 62, shown.rate);
    assert.match(shown.rate, /fps · 3840×2160$/);
    assert.equal(shown.source, "Streaming Display 1");
    assert.ok(shown.rateFits, `${shown.rate} is cut off`);
    assert.match(shown.room, /2160p, \d+ fps$/);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a share without an H.264 copy keeps the JPEG rate", async () => {
  await withBrowser(async (browser, url) => {
    const page = await shareAt(browser, url, "balanced");
    const shown = await readouts(page);
    const fps = Number(shown.rate.match(/^(\d+) fps/)[1]);
    assert.ok(fps >= 27 && fps <= 32, shown.rate);
    assert.match(shown.rate, /fps · 1920×1080$/);
    assert.deepEqual(page.uiErrors, []);
  });
});
