import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { giveEveryoneLongNames, settle } from "./sweep.mjs";
import { LAYOUTS, openOn, screenshotOf } from "./ux-bench/layouts.mjs";
import { blendingLayers, faintTexts, pixelPage } from "./ux-bench/pixels.mjs";
import { layerTexts, layers, tapTargets, textUnderControls } from "./ux-bench/screen-checks.mjs";

async function onLayout(name, run) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openOn(browser, ui.url, LAYOUTS[name]);
    await page.evaluate(async () => {
      const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
      server.needs_rules = false;
      await selectServer(server.id);
      hideModals();
      await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
      hideModals();
    });
    await settle(page, 300);
    await run(page, LAYOUTS[name], browser);
  } finally {
    await browser.close();
    await ui.close();
  }
}

const tiny = found => found.filter(item => item.kind === "tiny-target").map(item => item.what);

async function openMemberCard(page) {
  await page.evaluate(() => openMemberCard(fullMember(state.currentServer.members.find(member => member.id === "m1")), { getBoundingClientRect: () => ({ left: 200, top: 200, right: 240, bottom: 240, width: 40, height: 40 }) }));
  await settle(page, 400);
}

for (const name of ["ipad", "duo"]) {
  test(`on ${name} the game chips, plus keys and member card emoji answer taps on at least 24 px`, async () => {
    await onLayout(name, async (page, layout) => {
      assert.deepEqual(tiny(await tapTargets(page, layout.minTarget)), [], "channel list");
      await page.evaluate(() => document.getElementById("home-btn").click());
      await settle(page, 500);
      assert.deepEqual(tiny(await tapTargets(page, layout.minTarget)), [], "messages");
      await page.evaluate(async () => { await selectServer(Object.values(mock.servers).find(s => s.name === "Rust Hangout").id); hideModals(); });
      await settle(page, 400);
      await openMemberCard(page);
      assert.deepEqual(tiny(await tapTargets(page, layout.minTarget)), [], "member card");
    });
  });
}

test("on iPad the remove keys on a server's game tags answer taps on at least 24 px", async () => {
  await onLayout("ipad", async (page, layout) => {
    await page.evaluate(() => openServerSettings());
    await settle(page, 500);
    assert.deepEqual(tiny(await tapTargets(page, layout.minTarget)).filter(what => /Remove/.test(what)), []);
  });
});

for (const name of ["ipad", "androidTablet"]) {
  test(`on ${name} a role row keeps its labels clear of Edit`, async () => {
    await onLayout(name, async page => {
      await page.evaluate(() => openServerSettings());
      await settle(page, 500);
      await page.evaluate(() => document.getElementById("tab-roles").click());
      await settle(page, 500);
      await page.evaluate(() => document.querySelector(".role-card-row").scrollIntoView({ block: "center" }));
      await settle(page, 300);
      assert.deepEqual((await textUnderControls(page)).filter(found => /Edit/.test(found.what)), []);
    });
  });
}

test("on the Android tablet a long channel or person name leaves every header key on screen", async () => {
  await onLayout("androidTablet", async (page, layout) => {
    await giveEveryoneLongNames(page);
    await settle(page, 400);
    assert.deepEqual(tiny(await tapTargets(page, layout.minTarget)).filter(what => /Show Members|Notification/.test(what)), [], "channel");
    await page.evaluate(() => document.getElementById("home-btn").click());
    await settle(page, 600);
    assert.deepEqual(tiny(await tapTargets(page, layout.minTarget)).filter(what => /Start a Group|Profile|Call/.test(what)), [], "messages");
  });
});

for (const name of ["desktop", "ipad", "web"]) {
  test(`on ${name} the member card has a visible edge and readable server initials`, async () => {
    await onLayout(name, async (page, layout, browser) => {
      await giveEveryoneLongNames(page);
      await settle(page, 400);
      await openMemberCard(page);
      const pixels = await pixelPage(browser);
      const shot = await screenshotOf(page);
      const card = (await layers(page)).filter(layer => layer.name === "#member-card");
      assert.equal(card.length, 1, "the member card did not show");
      assert.deepEqual(await blendingLayers(pixels, shot, card), [], "edge");
      assert.deepEqual(await faintTexts(pixels, shot, await layerTexts(page, card)), [], "contrast");
    });
  });
}
