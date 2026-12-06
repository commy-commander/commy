import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, settle } from "./sweep.mjs";

const TOKEN = /^<:[a-z0-9_]{2,32}:[A-Za-z0-9]+@[A-Za-z0-9]+>$/;

async function openServerTagEditor(page) {
  await openRustHangout(page);
  await page.evaluate(() => openServerSettings());
  await settle(page, 300);
  await page.evaluate(() => document.getElementById("server-tag-card").scrollIntoView({ block: "center" }));
  await settle(page, 200);
}

async function openTagPicker(page) {
  await page.evaluate(() => document.getElementById("server-tag-emoji").click());
  await settle(page, 400);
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

async function pickServerEmoji(page, name) {
  await page.evaluate(wanted => {
    const button = [...document.querySelectorAll("#emoji-pop button.custom[data-token]")].find(b => b.dataset.token.startsWith(`<:${wanted}:`));
    button.click();
  }, name);
  await settle(page, 300);
}

async function saveTag(page, letters) {
  await page.evaluate(async value => {
    const input = document.getElementById("server-tag-letters");
    input.value = value;
    input.dispatchEvent(new Event("input"));
    document.getElementById("server-tag-save").click();
  }, letters);
  await page.waitForFunction(value => state.currentServer.server_tag && state.currentServer.server_tag.letters === value, letters);
  await settle(page, 300);
}

function chipHeight(page, selector) {
  return page.evaluate(sel => document.querySelector(sel).getBoundingClientRect().height, selector);
}

for (const [layoutName, layout] of Object.entries(LAYOUTS)) {
  test(`the server tag emoji offers server emojis, GIFs and stickers on one row on ${layoutName}`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, layout);
      await openServerTagEditor(page);
      await openTagPicker(page);
      assert.deepEqual(await shownTabs(page), { tabs: ["emoji", "gifs", "stickers"], oneRow: true, inside: true });
      const servers = await page.evaluate(() => [...document.querySelectorAll("#emoji-pop button.custom[data-token]")].length);
      assert.ok(servers > 0, "server emojis are offered");
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("a server emoji worn in the tag shows as its picture in the editor, the preview and beside names", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openServerTagEditor(page);
    await openTagPicker(page);
    await pickServerEmoji(page, "ferris");
    assert.equal(await page.evaluate(() => Boolean(document.querySelector("#server-tag-emoji img.custom-emoji"))), true);
    assert.equal(await page.evaluate(() => Boolean(document.querySelector("#server-tag-preview .server-tag .server-tag-emoji.custom img"))), true);
    await saveTag(page, "QA");
    const saved = await page.evaluate(() => state.currentServer.server_tag.emoji);
    assert.match(saved, TOKEN);
    assert.ok(saved.startsWith("<:ferris:"));
    const plain = await page.evaluate(() => {
      const holder = document.createElement("div");
      holder.id = "plain-tag-check";
      holder.className = "msg-head";
      holder.append(serverTagChip({ letters: "QA", emoji: "\u{1F680}", color: "blue", effect: "none", server: "Rust Hangout" }));
      holder.append(serverTagChip({ letters: "QA", emoji: state.currentServer.server_tag.emoji, color: "blue", effect: "none", server: "Rust Hangout" }));
      document.querySelector("#messages, body").appendChild(holder);
      return true;
    });
    assert.ok(plain);
    await settle(page, 300);
    const [withGlyph, withPicture] = await page.evaluate(() => [...document.querySelectorAll("#plain-tag-check .server-tag")].map(c => c.getBoundingClientRect().height));
    assert.ok(Math.abs(withPicture - withGlyph) <= 4, `a picture tag (${withPicture}px) stays as tall as an emoji tag (${withGlyph}px)`);
    assert.ok(await chipHeight(page, "#plain-tag-check .server-tag:last-child .custom-emoji") > 8);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a KLIPY sticker picked for the tag is worn without using a server emoji slot", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openServerTagEditor(page);
    const slots = await page.evaluate(() => (state.currentServer.emojis || []).length);
    await openTagPicker(page);
    await page.evaluate(() => document.querySelector('#emoji-pop-tabs [data-tab="stickers"]').click());
    await page.waitForSelector("#emoji-pop-sticker-grid .catalog-sticker:not([disabled]) img");
    await page.evaluate(() => document.querySelector("#emoji-pop-sticker-grid .catalog-sticker:not([disabled])").click());
    await page.waitForFunction(() => document.querySelector("#server-tag-emoji img.custom-emoji"));
    await saveTag(page, "GG");
    assert.match(await page.evaluate(() => state.currentServer.server_tag.emoji), TOKEN);
    assert.equal(await page.evaluate(() => (state.currentServer.emojis || []).length), slots);
    assert.deepEqual(page.uiErrors, []);
  });
});
