import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, openLayout, settle, withBrowser } from "./sweep.mjs";

const FINGER = 44;

async function openStoreOn(browser, url, layout) {
  const page = await openLayout(browser, url, layout);
  await page.evaluate(() => openBotStore());
  await page.waitForSelector("#modal-bot-store:not(.hidden) .store-card");
  await settle(page, 400);
  return page;
}

function storeTouchSizes(page) {
  return page.evaluate(() => {
    const answersOver = node => {
      const box = node.getBoundingClientRect();
      const x = box.left + box.width / 2;
      let top = box.top + box.height / 2;
      while (top > 0 && node.contains(document.elementFromPoint(x, top - 1))) top--;
      let bottom = box.top + box.height / 2;
      while (bottom < innerHeight && node.contains(document.elementFromPoint(x, bottom + 1))) bottom++;
      return Math.round(bottom - top + 1);
    };
    const row = document.getElementById("store-chips");
    const chips = [...row.querySelectorAll(".discover-chip")].filter(chip => chip.getBoundingClientRect().right <= row.getBoundingClientRect().right);
    const pill = document.querySelector(".store-card:not(.soon) .store-pill");
    return {
      chips: chips.map(chip => ({ name: chip.textContent, height: answersOver(chip) })),
      view: Math.round(pill.getBoundingClientRect().height),
      scrolls: row.scrollWidth > row.clientWidth,
      hintsMore: getComputedStyle(row).maskImage !== "none" || getComputedStyle(row).webkitMaskImage !== "none",
      pageScrollsSideways: document.getElementById("modal-bot-store").scrollWidth > document.getElementById("modal-bot-store").clientWidth,
    };
  });
}

for (const name of ["iphone", "android"]) {
  test(`on ${name} the Store's filter chips and View keys are finger sized and the chip row shows it scrolls`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openStoreOn(browser, url, LAYOUTS[name]);
      const sizes = await storeTouchSizes(page);
      assert.ok(sizes.chips.length > 1);
      for (const chip of sizes.chips) assert.ok(chip.height >= FINGER - 1, `the ${chip.name} chip answers a finger over ${chip.height} px, under ${FINGER}`);
      assert.ok(sizes.view >= FINGER, `the View key is ${sizes.view} px tall, under ${FINGER}`);
      assert.equal(sizes.scrolls, true);
      assert.equal(sizes.hintsMore, true, "the chip row runs past the edge with nothing showing there is more");
      assert.equal(sizes.pageScrollsSideways, false);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
