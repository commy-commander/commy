import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const ITALY = "\u{1F1EE}\u{1F1F9}";

async function openWithoutFlagEmoji(browser, url) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  await page.goto(`${url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => document.documentElement.classList.add("emoji-flag-font"));
  return page;
}

async function fontsDrawing(page, selector) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("DOM.enable");
  await cdp.send("CSS.enable");
  const { root } = await cdp.send("DOM.getDocument");
  const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector });
  assert.ok(nodeId, `${selector} is on the page`);
  const { fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId });
  await cdp.detach();
  return fonts;
}

async function flagFace(page) {
  return page.evaluate(async () => {
    await document.fonts.load('1em "Commy Flags"', "\u{1F1EE}\u{1F1F9}");
    const face = [...document.fonts].find(font => font.family.replace(/"/g, "") === "Commy Flags");
    return face?.status;
  });
}

async function withApp(check) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openWithoutFlagEmoji(browser, ui.url);
    assert.equal(await flagFace(page), "loaded");
    await check(page);
  } finally {
    await browser.close();
    await ui.close();
  }
}

const drawnFromBundledFlags = fonts => fonts.some(font => font.isCustomFont && font.glyphCount > 0);

test("on a device without flag emoji, a flag in a channel name draws from the bundled flag font in the Tonal look", async () => {
  await withApp(async page => {
    assert.equal(await page.evaluate(() => document.documentElement.dataset.look), "studio");
    await page.evaluate(flag => {
      const label = document.querySelector("#channel-list .channel-label");
      label.id = "flag-channel";
      label.textContent = flag;
    }, ITALY);
    const fonts = await fontsDrawing(page, "#flag-channel");
    assert.ok(drawnFromBundledFlags(fonts), JSON.stringify(fonts));
  });
});

test("on a device without flag emoji, a flag in a chat message draws from the bundled flag font", async () => {
  await withApp(async page => {
    await page.evaluate(flag => {
      const body = renderMarkdown(flag);
      body.id = "flag-message";
      document.getElementById("messages").appendChild(body);
    }, ITALY);
    const fonts = await fontsDrawing(page, "#flag-message");
    assert.ok(drawnFromBundledFlags(fonts), JSON.stringify(fonts));
  });
});

test("on a device without flag emoji, the Italy flag in the emoji picker draws from the bundled flag font", async () => {
  await withApp(async page => {
    await page.evaluate(flag => {
      openEmojiPop(document.getElementById("channel-list"), () => {});
      const cell = [...document.querySelectorAll("#emoji-pop button")].find(button => button.textContent.trim() === flag);
      cell.id = "flag-pick";
    }, ITALY);
    const fonts = await fontsDrawing(page, "#flag-pick");
    assert.ok(drawnFromBundledFlags(fonts), JSON.stringify(fonts));
  });
});
