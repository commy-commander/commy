import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { controlsOverlap, offScreen } from "./ux-bench/screen-checks.mjs";
import { markByName } from "./ux-bench/reach-find.mjs";
import { describe, walk } from "./ux-bench/reach.mjs";

const BAR = `<style>
body { margin: 0; font: 14px sans-serif; }
#bar { position: relative; width: 320px; height: 48px; }
#list { position: absolute; left: 0; top: 0; width: 200px; height: 48px; display: flex; gap: 0; overflow-x: auto; overflow-y: hidden; }
#list button { flex: 0 0 40px; height: 40px; }
#add { position: absolute; left: 195px; top: 4px; width: 40px; height: 40px; }
</style><div id="bar"><div id="list">${Array.from({ length: 12 }, (_, i) => `<button>S${i}</button>`).join("")}</div><button id="add" aria-label="Add a Server">+</button></div>`;

async function withPage(html, check) {
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
    await page.setContent(html);
    await check(page);
  } finally {
    await browser.close();
  }
}

test("an icon cut off at the edge of a sideways list is not an overlap", async () => {
  await withPage(BAR, async page => {
    await page.evaluate(() => { document.getElementById("list").scrollLeft = 22; });
    assert.deepEqual(await controlsOverlap(page), []);
  });
});

test("two controls drawn over each other are still an overlap", async () => {
  await withPage(`<div style="position:relative;width:300px;height:60px"><button style="position:absolute;left:0;top:0;width:80px;height:40px">One</button><button style="position:absolute;left:50px;top:0;width:80px;height:40px">Two</button></div>`, async page => {
    const found = await controlsOverlap(page);
    assert.equal(found.length, 1);
    assert.match(found[0].what, /"One" and "Two" overlap/);
  });
});

test("tapping a friend's name picks their own conversation over a group with the same name", async () => {
  await withPage(`<div class="channel dm-thread" id="group" style="width:200px"><div class="group-avatar"></div><span>Ben</span></div><div class="channel dm-thread" id="direct" style="width:300px;height:50px"><span>Ben</span></div>`, async page => {
    assert.equal((await markByName(page, "Ben")).found, true);
    assert.equal(await page.evaluate(() => document.querySelector("[data-reach-target]").id), "direct");
  });
});

test("an optional step that is not on screen is skipped and the journey goes on", async () => {
  await withPage(`<button onclick="this.textContent='Done'">Go</button>`, async page => {
    await page.evaluate(() => { window.__uxActivity = []; });
    const result = await walk(page, { viewport: { width: 800, height: 600 } }, [{ tap: "Sign in with Plex", optional: true }, { tap: "Go" }, { see: "Done" }], {});
    assert.equal(result.ok, true);
    const stopped = await walk(page, { viewport: { width: 800, height: 600 } }, [{ tap: "Sign in with Plex" }], {});
    assert.equal(stopped.kind, "nothing-to-tap");
    assert.equal(describe({ tap: "Movie Night", optional: true }, {}), 'tap "Movie Night", if it is there');
  });
});

const SCROLLED_PAGE = keys => `<style>
body { margin: 0; font: 14px sans-serif; }
#page { position: fixed; left: 20px; top: 20px; width: 400px; height: 300px; overflow-y: auto; }
#card { position: relative; height: 1200px; }
#keys { position: ${keys}; top: 40px; right: 10px; z-index: 2; display: flex; gap: 8px; }
</style><div id="page"><div id="card"><div id="keys"><button>Change Avatar</button><button>Add banner</button></div></div></div>`;

test("keys pinned on a card that has scrolled up with its page can be reached by scrolling back", async () => {
  await withPage(SCROLLED_PAGE("absolute"), async page => {
    await page.evaluate(() => { document.getElementById("page").scrollTop = 400; });
    assert.deepEqual(await offScreen(page), []);
  });
});

test("keys stuck to the screen past its edge are still reported off the screen", async () => {
  await withPage(`<div style="position:fixed;top:-60px;left:20px;z-index:3;width:200px;height:80px"><button style="margin-top:10px">Change Avatar</button></div>`, async page => {
    const found = await offScreen(page);
    assert.equal(found.length, 1);
    assert.match(found[0].what, /"Change Avatar" cannot be reached/);
  });
});
