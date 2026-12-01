import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, settle } from "./sweep.mjs";

async function openServerOverview(page) {
  await openRustHangout(page);
  await page.evaluate(() => openServerSettings());
  await settle(page, 300);
}

async function showTab(page, tab) {
  await page.evaluate(name => document.querySelector(`#emoji-pop-tabs [data-tab="${name}"]`).click(), tab);
  await settle(page, 400);
}

async function pickFirstKlipySticker(page) {
  await page.waitForSelector("#emoji-pop-sticker-grid .catalog-sticker:not([disabled]) img");
  await page.evaluate(() => document.querySelector("#emoji-pop-sticker-grid .catalog-sticker:not([disabled])").click());
}

async function shownTabs(page) {
  return page.evaluate(() => {
    const row = document.getElementById("emoji-pop-tabs");
    const pop = document.getElementById("emoji-pop").getBoundingClientRect();
    const shown = [...row.querySelectorAll("button")].filter(b => b.getBoundingClientRect().width > 0);
    const tops = new Set(shown.map(b => Math.round(b.getBoundingClientRect().top)));
    return {
      tabs: shown.map(b => b.dataset.tab),
      oneRow: tops.size === 1,
      inside: pop.left >= -0.5 && pop.right <= innerWidth + 0.5 && pop.top >= -0.5 && pop.bottom <= innerHeight + 0.5,
    };
  });
}

for (const [layoutName, layout] of Object.entries(LAYOUTS)) {
  test(`the server avatar offers an emoji, GIF or sticker with all three tabs on one row on ${layoutName}`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, layout);
      await openServerOverview(page);
      await page.evaluate(() => document.getElementById("overview-icon").click());
      const menu = await page.evaluate(() => [...document.querySelectorAll("#server-avatar-menu button")].filter(b => b.getBoundingClientRect().width > 0).map(b => b.textContent.trim()));
      assert.deepEqual(menu, ["Upload Image", "Use an Emoji, GIF or Sticker"]);
      await page.evaluate(() => document.getElementById("server-avatar-emoji").click());
      await settle(page, 400);
      assert.deepEqual(await shownTabs(page), { tabs: ["emoji", "gifs", "stickers"], oneRow: true, inside: true });
      await showTab(page, "stickers");
      assert.equal(await page.evaluate(() => document.getElementById("emoji-pop-stickers").classList.contains("hidden")), false);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("a plain emoji becomes a 256 pixel server avatar", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openServerOverview(page);
    await page.evaluate(async () => {
      await pickServerAvatarEmoji("\u{1F680}");
    });
    await page.waitForFunction(() => Boolean(state.currentServer.icon && mock.serverImages[state.currentServer.icon]));
    const size = await page.evaluate(async () => {
      const img = new Image();
      img.src = mock.serverImages[state.currentServer.icon];
      await img.decode();
      return [img.naturalWidth, img.naturalHeight];
    });
    assert.deepEqual(size, [256, 256]);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a KLIPY sticker picked for the server avatar is saved as the server avatar", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openServerOverview(page);
    const before = await page.evaluate(() => state.currentServer.icon || null);
    await page.evaluate(() => document.getElementById("overview-icon").click());
    await page.evaluate(() => document.getElementById("server-avatar-emoji").click());
    await showTab(page, "stickers");
    await pickFirstKlipySticker(page);
    await page.waitForFunction(old => Boolean(state.currentServer.icon && state.currentServer.icon !== old), before);
    assert.equal(await page.evaluate(() => document.getElementById("emoji-pop").classList.contains("hidden")), true);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a sticker picked for a sound becomes that sound's emoji without using a server emoji slot", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openRustHangout(page);
    const slots = await page.evaluate(() => (state.currentServer.emojis || []).length);
    await page.evaluate(() => {
      const button = document.createElement("button");
      document.body.appendChild(button);
      let picked = null;
      window.pickedSoundEmoji = () => picked;
      openEmojiPop(button, emoji => { picked = emoji; }, { custom: true, onPicture: pictureAsEmoji(emoji => { picked = emoji; }) });
    });
    await showTab(page, "stickers");
    await pickFirstKlipySticker(page);
    await page.waitForFunction(() => Boolean(window.pickedSoundEmoji()));
    const token = await page.evaluate(() => window.pickedSoundEmoji());
    assert.match(token, /^<:[a-z0-9_]{2,32}:[A-Za-z0-9]+@[A-Za-z0-9]+>$/);
    assert.equal(await page.evaluate(() => (state.currentServer.emojis || []).length), slots);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a sticker picked for a new channel's name is added to the server's emoji and leads the name", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openRustHangout(page);
    await page.evaluate(() => openCreateChannel("text"));
    await settle(page, 300);
    await page.evaluate(() => document.getElementById("create-channel-emoji").click());
    await settle(page, 300);
    assert.deepEqual((await shownTabs(page)).tabs, ["emoji", "gifs", "stickers"]);
    const before = await page.evaluate(() => (state.currentServer.emojis || []).map(e => e.name));
    await showTab(page, "stickers");
    await pickFirstKlipySticker(page);
    await page.waitForFunction(count => (state.currentServer.emojis || []).length > count, before.length);
    const added = await page.evaluate(names => state.currentServer.emojis.map(e => e.name).find(n => !names.includes(n)), before);
    assert.equal(await page.evaluate(() => channelNameDrafts.create.lead), `:${added}:`);
    assert.ok(await page.evaluate(() => Boolean(document.querySelector("#create-channel-emoji img"))));
    assert.deepEqual(page.uiErrors, []);
  });
});
