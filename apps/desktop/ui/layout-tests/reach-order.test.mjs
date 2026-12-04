import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { inOrder, mockNames, titleNames, walk } from "./ux-bench/reach.mjs";

let ui;
let browser;

test.before(async () => {
  ui = await serveUi();
  browser = await chromium.launch();
});

test.after(async () => {
  await browser.close();
  await ui.close();
});

test("a server's name matches its tile even when the tile adds a note after it", () => {
  assert.equal(titleNames("Rust Hangout", "Rust Hangout"), true);
  assert.equal(titleNames("Rust Hangout: can't reach its host", "Rust Hangout"), true);
  assert.equal(titleNames("Rust Hangout Two", "Rust Hangout"), false);
  assert.equal(inOrder(["A", "B", "C"], ["A", "C"]), true);
  assert.equal(inOrder(["A", "B", "C"], ["C", "A"]), false);
  assert.equal(inOrder(["A", "B"], ["A", "Z"]), false);
});

test("on a phone a server can be held and dragged in front of another in the switcher, and back again", async () => {
  const page = await openOn(browser, ui.url, LAYOUTS.iphone);
  const names = await mockNames(page, "Reach Test");
  const titles = await page.evaluate(() => [...document.querySelectorAll("#server-list .server-icon:not(.waiting)[title]")].map(node => node.title));
  const first = titles[0];
  const last = titles[titles.length - 1];
  assert.notEqual(first, last);
  const there = await walk(page, LAYOUTS.iphone, [{ tap: "{current}" }, { drag: last, onto: first }, { order: [last, first] }], names);
  assert.equal(there.ok, true, `${there.step}: ${there.kind} ${(there.onScreen || []).join(", ")}`);
  const back = await walk(page, LAYOUTS.iphone, [{ drag: first, onto: last }, { order: [first, last] }], names);
  assert.equal(back.ok, true, `${back.step}: ${back.kind} ${(back.onScreen || []).join(", ")}`);
  const wrong = await walk(page, LAYOUTS.iphone, [{ order: [last, first] }], names);
  assert.equal(wrong.ok, false);
  assert.equal(wrong.kind, "wrong-order");
  const nothing = await walk(page, LAYOUTS.iphone, [{ drag: "Nowhere Server", onto: first }], names);
  assert.equal(nothing.kind, "nothing-to-drag");
  await page.context().close();
});
