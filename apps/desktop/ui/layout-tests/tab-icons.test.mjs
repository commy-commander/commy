import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";
import { tabIconProblems } from "./ux-bench/icons.mjs";
import { FEATURES } from "./ux-bench/features.mjs";
import { walk } from "./ux-bench/reach.mjs";
import { LAYOUTS } from "./ux-bench/layouts.mjs";

async function withPage(check) {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    await page.goto(`${ui.url}/index.html`);
    await check(page);
  } finally {
    await browser.close();
    await ui.close();
  }
}

test("the web client's tab and Home Screen icons load and draw at the sizes the page says", () => withPage(async page => {
  assert.deepEqual(await tabIconProblems(page), []);
}));

test("the web icon journey stops and names the icon when one does not load", () => withPage(async page => {
  await page.evaluate(() => document.querySelector('link[rel="apple-touch-icon"]').setAttribute("href", "images/gone.png"));
  const steps = FEATURES.find(feature => feature.id === "web-icon").wide;
  const result = await walk(page, LAYOUTS.web, steps, {});
  assert.equal(result.ok, false);
  assert.equal(result.kind, "icon-broken");
  assert.deepEqual(result.onScreen, ["images/gone.png did not load (404)"]);
}));

test("a Home Screen icon smaller than 180 px is reported", () => withPage(async page => {
  await page.evaluate(() => document.querySelector('link[rel="apple-touch-icon"]').setAttribute("href", "images/favicon-32.png"));
  assert.deepEqual(await tabIconProblems(page), ["images/favicon-32.png is 32 px wide, the Home Screen needs 180"]);
}));
