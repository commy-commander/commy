import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";
import { newlyCramped, readCramped } from "./style-check/big-text.mjs";
import { SCREENS } from "./style-check/screens.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";

const opener = name => `(${SCREENS.find(screen => screen.name === name).open})()`;
let ui;
let browser;

before(async () => {
  ui = await serveUi();
  browser = await launchBrowser();
});

after(async () => {
  await browser.close();
  await ui.close();
});

async function onLayout(name, run) {
  const page = await openOn(browser, ui.url, LAYOUTS[name]);
  try {
    await run(page);
  } finally {
    await page.context().close();
  }
}

const inkOf = (page, selector) => page.evaluate(at => {
  const node = document.querySelector(at);
  const range = document.createRange();
  range.selectNodeContents(node);
  return range.getBoundingClientRect().height;
}, selector);

test("a phone's text size makes the words grow and hides the desktop picker", () => onLayout("iphone", async page => {
  await page.evaluate(opener("accessibility settings"));
  const name = "#app-size-name";
  await page.waitForSelector(name);
  const normal = await inkOf(page, name);
  await page.evaluate(() => holdTextScale(2));
  const doubled = await inkOf(page, name);
  assert.ok(doubled > normal * 1.7, `${normal} grew to ${doubled}`);
  assert.equal(await page.evaluate(() => document.documentElement.dataset.text), "big");
  assert.equal(await page.isVisible("#app-size-select"), false);
}));

test("Ctrl with plus, minus and zero changes the desktop size and says so", () => onLayout("desktop", async page => {
  await page.evaluate(() => {
    window.zooms = [];
    window.__TAURI__ = { ...window.__TAURI__, webview: { getCurrentWebview: () => ({ setZoom: async zoom => { window.zooms.push(zoom); } }) } };
  });
  const chosen = () => page.evaluate(() => lookSizeChosen());
  await page.keyboard.press("Control+=");
  assert.equal(await chosen(), 1.1);
  await page.keyboard.press("Control+=");
  assert.equal(await chosen(), 1.25);
  await page.waitForFunction(() => document.getElementById("said-aloud").textContent.includes("125%"));
  await page.keyboard.press("Control+-");
  assert.equal(await chosen(), 1.1);
  await page.keyboard.press("Control+0");
  assert.equal(await chosen(), 1);
  assert.ok((await page.evaluate(() => window.zooms)).some(zoom => zoom > 1));
}));

test("the check sees a row that clips doubled text", () => onLayout("iphone", async page => {
  await page.evaluate(opener("messages tab"));
  await page.evaluate(() => {
    const row = document.createElement("div");
    row.id = "fixed-row";
    row.style.cssText = "position: fixed; z-index: 9999; top: 120px; left: 20px; width: 200px;";
    row.innerHTML = '<div style="height: 22px; overflow: hidden"><span id="fixed-words" style="font: 16px/1.2 sans-serif">Weekly raid</span></div>';
    document.body.append(row);
  });
  const normal = await readCramped(page);
  await page.evaluate(() => holdTextScale(2));
  const found = newlyCramped(normal, await readCramped(page));
  assert.ok(found.some(({ node, what }) => node.includes("fixed-words") && what === "is cut off above or below at 200%"), JSON.stringify(found));
}));
