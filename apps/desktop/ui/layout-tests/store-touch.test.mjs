import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, openLayout, settle, withBrowser } from "./sweep.mjs";
import { LAYOUTS as TOUCH_LAYOUTS, openOn } from "./ux-bench/layouts.mjs";

const FINGER = 44;

async function openStoreOn(browser, url, layout) {
  const page = await openLayout(browser, url, layout);
  await page.evaluate(() => openBotStore());
  await page.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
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
    const row = document.getElementById("discover-chips");
    const chips = [...row.querySelectorAll(".discover-chip")].filter(chip => chip.getBoundingClientRect().right <= row.getBoundingClientRect().right);
    const view = document.querySelector(".store-card:not(.soon) .discover-card-foot > button");
    const viewAnswers = answersOver(view);
    const own = [...document.querySelectorAll("#store-own button:not(.hidden)")];
    return {
      chips: chips.map(chip => ({ name: chip.textContent, drawn: Math.round(chip.getBoundingClientRect().height), height: answersOver(chip) })),
      view: viewAnswers,
      own: own.map(key => ({ name: key.textContent, height: Math.round(key.getBoundingClientRect().height) })),
      back: Math.round(document.getElementById("discover-back").getBoundingClientRect().height),
      scrolls: row.scrollWidth > row.clientWidth,
      hintsMore: getComputedStyle(row).maskImage !== "none" || getComputedStyle(row).webkitMaskImage !== "none",
      pageScrollsSideways: document.documentElement.scrollWidth > innerWidth || document.querySelector("#discover .discover-body").scrollWidth > document.querySelector("#discover .discover-body").clientWidth,
    };
  });
}

for (const name of ["iphone", "android"]) {
  test(`on ${name} the Store's filter chips and View keys are finger sized and the chip row shows it scrolls`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openStoreOn(browser, url, LAYOUTS[name]);
      const sizes = await storeTouchSizes(page);
      assert.ok(sizes.chips.length > 1);
      for (const chip of sizes.chips) {
        assert.ok(chip.drawn >= FINGER, `the ${chip.name} chip is drawn ${chip.drawn} px tall, under ${FINGER}`);
        assert.ok(chip.height >= FINGER - 1, `the ${chip.name} chip answers a finger over ${chip.height} px, under ${FINGER}`);
      }
      assert.ok(sizes.view >= FINGER, `the View key answers a finger over ${sizes.view} px, under ${FINGER}`);
      assert.ok(sizes.back >= FINGER, `the Back key is ${sizes.back} px tall, under ${FINGER}`);
      assert.ok(sizes.own.length > 0);
      for (const key of sizes.own) assert.ok(key.height >= FINGER, `${key.name} is ${key.height} px tall, under ${FINGER}`);
      assert.equal(sizes.scrolls, true);
      assert.equal(sizes.hintsMore, true, "the chip row runs past the edge with nothing showing there is more");
      assert.equal(sizes.pageScrollsSideways, false);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

function drawnHeights(page) {
  return page.evaluate(() => {
    const drawn = (what, nodes) => [...nodes].map(node => ({ name: `${node.textContent} ${what}`, drawn: Math.round(node.getBoundingClientRect().height) }));
    return {
      chips: drawn("chip", document.querySelectorAll("#discover-chips .discover-chip")),
      keys: drawn("key", document.querySelectorAll("#discover-grid .discover-card-foot > button")),
    };
  });
}

for (const name of ["iphone", "android", "ipad", "androidTablet"]) {
  test(`on ${name} the filter chips and card keys of the Store and of Discover are drawn finger sized`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openOn(browser, url, TOUCH_LAYOUTS[name]);
      for (const [open, shown] of [["openBotStore", "#discover[data-page='store']:not(.hidden) .store-card"], ["openDiscover", "#discover[data-page='discover']:not(.hidden) .discover-card"]]) {
        await page.evaluate(run => window[run](), open);
        await page.waitForSelector(shown);
        await settle(page, 400);
        const { chips, keys } = await drawnHeights(page);
        assert.ok(chips.length > 1);
        assert.ok(keys.length > 0);
        for (const part of [...chips, ...keys]) assert.ok(part.drawn >= FINGER, `${open}: the ${part.name} is drawn ${part.drawn} px tall, under ${FINGER}`);
      }
    });
  });
}

function lastChipAtRowEnd(page) {
  return page.evaluate(() => {
    const row = document.getElementById("discover-chips");
    row.scrollLeft = row.scrollWidth;
    const box = row.getBoundingClientRect();
    const fadeStarts = Number(/(\d+)%/.exec(getComputedStyle(row).maskImage)[1]) / 100;
    const last = [...row.querySelectorAll(".discover-chip")].at(-1);
    return {
      name: last.textContent,
      scrolled: row.scrollLeft > 0,
      right: Math.round(last.getBoundingClientRect().right),
      fadeFrom: Math.round(box.left + box.width * fadeStarts),
    };
  });
}

for (const name of ["iphone", "android", "ipad", "androidTablet"]) {
  test(`on ${name} the last filter chip of the Store and of Discover is clear of the edge fade once the row is swiped to its end`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openOn(browser, url, TOUCH_LAYOUTS[name]);
      for (const [open, shown] of [["openBotStore", "#discover[data-page='store']:not(.hidden) .store-card"], ["openDiscover", "#discover[data-page='discover']:not(.hidden) .discover-card"]]) {
        await page.evaluate(run => window[run](), open);
        await page.waitForSelector(shown);
        await settle(page, 400);
        const last = await lastChipAtRowEnd(page);
        assert.equal(last.scrolled, true);
        assert.ok(last.right <= last.fadeFrom, `${open}: the ${last.name} chip ends at ${last.right} px, inside the fade that starts at ${last.fadeFrom} px`);
      }
    });
  });
}
