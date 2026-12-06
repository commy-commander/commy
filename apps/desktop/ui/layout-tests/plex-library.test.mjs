import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

async function openPlexBrowser(browser, url, layout) {
  const page = await openLayout(browser, url, layout, "moviechannel");
  await page.evaluate(async () => {
    mock.plexSignedIn = true;
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    await selectServer(home.id);
    const room = state.currentServer.channels.find(channel => channel.name === "Movie Night");
    await selectChannel(room);
    await toggleVoice(room);
    await refreshCurrentServer();
    activityUi.watchSource = "plex";
    openActivityPicker();
    activityUi.watchSource = "plex";
    renderActivityPicker();
    await openPlexPicker();
    document.getElementById("toast").classList.add("hidden");
  });
  await settle(page, 600);
  return page;
}

const pictures = page => page.evaluate(() => {
  const shown = [...document.querySelectorAll("#modal-activities img")].filter(img => img.getClientRects().length > 0);
  return { count: shown.length, broken: shown.filter(img => !img.complete || !img.naturalWidth).map(img => img.closest("[class]").className) };
});

const run = async (page, step, wait = 700) => {
  await page.evaluate(step);
  await settle(page, wait);
};

for (const [name, layout] of [["desktop", LAYOUTS.desktop], ["iphone", LAYOUTS.iphone]]) {
  test(`Plex filters, categories, playlists and info pages show every picture on ${name}`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openPlexBrowser(browser, url, layout);

      const home = await page.evaluate(() => {
        const wide = [...document.querySelectorAll("#activity-plex-rows .activity-plex-strip.wide .activity-plex-art")].map(art => art.getBoundingClientRect());
        return { wide: wide.length, landscape: wide.every(box => box.width > box.height * 1.5), menu: !document.getElementById("activity-plex-menu-key").classList.contains("hidden"), connectHidden: !document.getElementById("activity-plex-connect").getClientRects().length };
      });
      assert.deepEqual(home, { wide: 3, landscape: true, menu: true, connectHidden: true });
      await page.locator("#activity-plex-menu-key").click();
      await settle(page, 300);
      assert.equal(await page.locator("#activity-plex-connect").isVisible(), true);
      assert.equal(await page.locator("#activity-plex-menu-key").getAttribute("aria-expanded"), "true");
      await page.locator("#activity-plex-menu-key").click();
      await settle(page, 300);

      await run(page, async () => { await browsePlex({ at: "library", key: "1" }); });
      const grid = await page.evaluate(() => {
        const arts = [...document.querySelectorAll("#activity-plex-items .activity-plex-art")].map(art => art.getBoundingClientRect());
        const heights = new Set(arts.map(box => Math.round(box.height)));
        return { cards: arts.length, sameShape: heights.size === 1, portrait: arts.every(box => box.height > box.width * 1.4), watched: document.querySelectorAll("#activity-plex-items .activity-plex-art.seen .plex-seen[role=img]").length };
      });
      assert.ok(grid.cards >= 6 && grid.sameShape && grid.portrait && grid.watched >= 1, JSON.stringify(grid));
      assert.equal(await page.locator("#activity-plex-refine").isVisible(), true);
      assert.equal(await page.locator("#activity-plex-refine .plex-seg button").count(), 4);
      await run(page, async () => { await setPlexFilter("1", "genre", "8"); });
      assert.match(await page.locator("#activity-plex-refine .plex-count").innerText(), /2/);
      assert.equal(await page.locator("#activity-plex-items > li").count(), 2);
      let seen = await pictures(page);
      assert.ok(seen.count >= 2 && !seen.broken.length, JSON.stringify(seen));

      await run(page, async () => { await browsePlex({ at: "categories", key: "1" }); }, 1200);
      assert.ok(await page.locator("#activity-plex-cats .plex-group").count() >= 6);
      seen = await pictures(page);
      assert.ok(seen.count >= 3 && !seen.broken.length, JSON.stringify(seen));

      await run(page, async () => { await browsePlex({ at: "playlists" }); }, 1000);
      const lists = await page.evaluate(() => [...document.querySelectorAll("#activity-plex-lists .plex-group")].map(card => card.querySelectorAll(".plex-mosaic img").length));
      assert.ok(lists.length >= 2 && lists.every(count => count === 4), JSON.stringify(lists));
      await run(page, async () => { await openPlexItem(activityUi.plexBrowse.items[0]); });
      assert.ok(await page.locator("#activity-plex-playlist").isVisible());
      assert.equal(await page.locator("#activity-plex-playlist .plex-hero .plex-poster.plex-mosaic img").count(), 4);
      seen = await pictures(page);
      assert.ok(seen.count >= 4 && !seen.broken.length, JSON.stringify(seen));

      await run(page, async () => { closePlexPlaylist(); await browsePlex({ at: "library", key: "1" }); await openPlexItem(activityUi.plexBrowse.items[0]); }, 1000);
      const movie = await page.evaluate(() => ({
        banner: Boolean(document.querySelector("#activity-plex-page .plex-banner img")?.naturalWidth),
        poster: Boolean(document.querySelector("#activity-plex-page .plex-poster img")?.naturalWidth),
        faces: [...document.querySelectorAll("#activity-plex-page .plex-face img")].filter(img => img.naturalWidth).length,
        keys: document.querySelectorAll("#activity-plex-page .plex-keys > button").length,
        facts: document.querySelector("#activity-plex-page .plex-facts")?.innerText || "",
        status: document.querySelector("#activity-plex-page .plex-status")?.innerText || "",
        start: getComputedStyle(document.getElementById("activity-start")).display,
      }));
      assert.ok(movie.banner && movie.poster, JSON.stringify(movie));
      assert.equal(movie.faces, 5);
      assert.ok(movie.keys >= 1 && movie.keys <= 4);
      assert.match(movie.facts, /\dh \d+m|\d+m/);
      assert.ok(movie.status.length > 0);
      assert.equal(movie.start, "none");
      seen = await pictures(page);
      assert.deepEqual(seen.broken, []);

      await run(page, async () => { closePlexPage(); await browsePlex({ at: "library", key: "2" }); await openPlexShow("300", "Harbor Lights"); }, 1000);
      const show = await page.evaluate(() => ({
        banner: Boolean(document.querySelector("#activity-plex-show-hero .plex-banner img")?.naturalWidth),
        status: document.querySelector("#activity-plex-show-hero .plex-status")?.innerText || "",
      }));
      assert.ok(show.banner, JSON.stringify(show));
      assert.match(show.status, /11/);
      seen = await pictures(page);
      assert.deepEqual(seen.broken, []);

      const width = await page.evaluate(() => document.documentElement.scrollWidth);
      assert.ok(width <= layout.viewport.width, `page is ${width}px wide`);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("the phone filter sheet covers the dialog keys and shows its results key", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPlexBrowser(browser, url, LAYOUTS.iphone);
    await run(page, async () => { await browsePlex({ at: "library", key: "1" }); });
    await page.locator("#activity-plex-refine .plex-filter-key").click();
    await settle(page, 400);
    const sheet = await page.evaluate(() => {
      const box = document.querySelector(".plex-sheet").getBoundingClientRect();
      const done = document.querySelector(".plex-sheet-done").getBoundingClientRect();
      const top = document.elementFromPoint(done.left + done.width / 2, done.top + done.height / 2);
      return { inView: box.top >= 0 && box.bottom <= innerHeight + 1, doneOnTop: Boolean(top && top.closest(".plex-sheet-done")), actions: getComputedStyle(document.querySelector("#modal-activities .modal-actions")).display };
    });
    assert.deepEqual(sheet, { inView: true, doneOnTop: true, actions: "none" });
    await page.locator(".plex-sheet-done").click();
    await settle(page, 300);
    assert.equal(await page.locator(".plex-sheet").count(), 0);
    assert.notEqual(await page.evaluate(() => getComputedStyle(document.querySelector("#modal-activities .modal-actions")).display), "none");
  });
});
