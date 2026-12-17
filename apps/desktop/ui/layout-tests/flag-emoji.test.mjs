import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";
import { PAGE_LOAD } from "./sweep.mjs";

const ITALY = "\u{1F1EE}\u{1F1F9}";

async function openApp(browser, url, { noFlagEmoji = true } = {}) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  await page.goto(`${url}/index.html`, PAGE_LOAD);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"), null, PAGE_LOAD);
  if (noFlagEmoji) await page.evaluate(() => document.documentElement.classList.add("emoji-flag-font"));
  return page;
}

async function fontsDrawing(page, selector) {
  const cdp = await page.context().newCDPSession(page);
  try {
    await cdp.send("DOM.enable");
    await cdp.send("CSS.enable");
    const { root } = await cdp.send("DOM.getDocument");
    const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector });
    if (!nodeId) return [];
    const { fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId });
    return fonts;
  } catch {
    return [];
  } finally {
    await cdp.detach().catch(() => {});
  }
}

async function fontsOnceSettled(page, place, selector) {
  const deadline = Date.now() + 10000;
  let fonts = [];
  while (Date.now() < deadline) {
    await page.evaluate(place, ITALY);
    await page.evaluate(() => document.fonts.ready.then(() => new Promise(requestAnimationFrame)));
    fonts = await fontsDrawing(page, selector);
    if (drawnFromBundledFlags(fonts)) return fonts;
    await page.waitForTimeout(250);
  }
  return fonts;
}

async function flagFace(page) {
  return page.evaluate(async () => {
    await document.fonts.load('1em "Commy Flags"', "\u{1F1EE}\u{1F1F9}");
    const face = [...document.fonts].find(font => font.family.replace(/"/g, "") === "Commy Flags");
    return face?.status;
  });
}

async function withApp(check, open = {}) {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const page = await openApp(browser, ui.url, open);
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
    const fonts = await fontsOnceSettled(page, flag => {
      const label = document.querySelector("#channel-list .channel-label");
      label.id = "flag-channel";
      label.textContent = flag;
    }, "#flag-channel");
    assert.ok(drawnFromBundledFlags(fonts), JSON.stringify(fonts));
  });
});

test("on a device without flag emoji, a flag in a chat message draws from the bundled flag font", async () => {
  await withApp(async page => {
    const fonts = await fontsOnceSettled(page, flag => {
      if (document.getElementById("flag-message")) return;
      const body = renderMarkdown(flag);
      body.id = "flag-message";
      document.getElementById("messages").appendChild(body);
    }, "#flag-message");
    assert.ok(drawnFromBundledFlags(fonts), JSON.stringify(fonts));
  });
});

test("on a device without flag emoji, the Italy flag in the emoji picker draws from the bundled flag font", async () => {
  await withApp(async page => {
    const fonts = await fontsOnceSettled(page, flag => {
      if (document.getElementById("flag-pick")) return;
      openEmojiPop(document.getElementById("channel-list"), () => {});
      const cell = [...document.querySelectorAll("#emoji-pop button")].find(button => button.textContent.trim() === flag);
      if (cell) cell.id = "flag-pick";
    }, "#flag-pick");
    assert.ok(drawnFromBundledFlags(fonts), JSON.stringify(fonts));
  });
});

test("on a device whose emoji font has no flags, like Windows, the app notices by itself and draws a flag in a channel name from the bundled flag font", { skip: process.platform !== "win32" && !process.env.COMMY_FLAGLESS_EMOJI && "needs Windows or the flag-less emoji font from flagless-emoji.sh" }, async () => {
  await withApp(async page => {
    assert.equal(await page.evaluate(() => document.documentElement.classList.contains("emoji-flag-font")), true);
    const fonts = await fontsOnceSettled(page, flag => {
      const label = document.querySelector("#channel-list .channel-label");
      label.id = "flag-channel";
      label.textContent = flag;
    }, "#flag-channel");
    assert.ok(drawnFromBundledFlags(fonts), JSON.stringify(fonts));
  }, { noFlagEmoji: false });
});
