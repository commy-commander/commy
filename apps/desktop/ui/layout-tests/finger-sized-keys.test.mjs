import test from "node:test";
import assert from "node:assert/strict";
import { settle, withBrowser } from "./sweep.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";

const FINGER = 44;
const ANDROID_FINGER = 48;
const IPHONE_SE = { ...LAYOUTS.iphone, viewport: { width: 375, height: 667 } };

function drawnSizes(page, selector) {
  return page.$$eval(selector, nodes => nodes.filter(node => node.getClientRects().length).map(node => {
    const box = node.getBoundingClientRect();
    return { name: node.id || node.className, width: Math.round(box.width), height: Math.round(box.height) };
  }));
}

function assertFingerSized(sizes, least, count) {
  assert.ok(sizes.length >= count, `only ${sizes.length} of ${count} controls are on screen`);
  for (const size of sizes) assert.ok(size.width >= FINGER && size.height >= least, `${size.name} is ${size.width} x ${size.height} px, under ${least}`);
}

async function openOverview(page) {
  await page.evaluate(async () => {
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.needs_rules = false;
    server.pet = { ...server.pet, name: "Cosmo", suit: "orange", look: "astronaut" };
    await selectServer(server.id);
    openServerSettings();
    document.getElementById("server-tag-remove").classList.remove("hidden");
  });
  await settle(page, 400);
}

for (const name of ["iphone", "android", "ipad", "androidTablet"]) {
  test(`on ${name} the pet, tag and Store keys are drawn finger sized`, () => withBrowser(async (browser, url) => {
    const page = await openOn(browser, url, LAYOUTS[name]);
    await openOverview(page);
    assertFingerSized(await drawnSizes(page, "#pet-release, #server-tag-remove, #tip-jar-remove"), ANDROID_FINGER, 3);
    assertFingerSized(await drawnSizes(page, "#pet-save, #server-tag-save, #tip-jar-save, #banner-upload, #rename-save"), FINGER, 5);
    assertFingerSized(await drawnSizes(page, ".server-tag-swatch, .pet-suit"), FINGER, 15);
    const [effect] = await drawnSizes(page, "#server-tag-effect");
    assert.ok(effect.width >= 100, `the Effect list box is squeezed to ${effect.width} px`);
    assert.deepEqual(await page.$$eval("#banner-upload, .server-tag-swatch, #server-tag-save, #pet-save", nodes => nodes.filter(node => node.getBoundingClientRect().right > document.getElementById("pet-card").getBoundingClientRect().right + 1).map(node => node.id || node.className)), [], "nothing runs past the card");

    const store = await openOn(browser, url, LAYOUTS[name]);
    await store.evaluate(() => openBotStore());
    await store.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
    if (name === "androidTablet") assertFingerSized(await drawnSizes(store, "#discover-chips .discover-chip"), ANDROID_FINGER, 3);
    await store.locator(".store-card:not(.soon) .discover-card-foot > button").first().click();
    await store.waitForSelector("#store-back");
    await settle(store, 400);
    assertFingerSized(await drawnSizes(store, "#store-back"), ANDROID_FINGER, 1);
    assertFingerSized(await drawnSizes(store, "#store-add-btn"), FINGER, 1);
    await store.locator("#store-back").click({ position: { x: 20, y: 4 } });
    await settle(store, 300);
    assert.equal(await store.locator("#store-back").isVisible(), false, "a tap near the edge of Back to the Store goes back");
  }));
}

test("on a small iPhone a long friend list leaves the invite code row on screen", () => withBrowser(async (browser, url) => {
  const page = await openOn(browser, url, IPHONE_SE);
  await page.evaluate(() => {
    for (let i = 0; i < 8; i++) state.people.set(`friend-${i}`, { id: `friend-${i}`, name: `Friend ${i}`, servers: [] });
    document.querySelector(".sidebar-invite").click();
  });
  await page.waitForSelector("#modal-invite:not(.hidden) .invite-person");
  await settle(page, 800);
  const seen = await page.evaluate(() => {
    const row = document.getElementById("invite-code-toggle").getBoundingClientRect(), list = document.getElementById("invite-people");
    return { bottom: row.bottom, screen: innerHeight, list: list.clientHeight, scrolls: list.scrollHeight > list.clientHeight };
  });
  assert.ok(seen.bottom <= seen.screen, `the invite code row ends at ${seen.bottom} of ${seen.screen}`);
  assert.ok(seen.list >= 132, `the friend list is only ${seen.list} px tall`);
  assert.equal(seen.scrolls, true);
}));
