import assert from "node:assert/strict";
import { test } from "node:test";
import { reviewed, sheetHtml } from "./ux-bench/sheet.mjs";

const rows = [
  { feature: "store-add", about: "Add a bot from the Store", layout: "iphone", ok: true, picture: "iphone__store-add.png", dayPicture: "iphone__store-add__day.png" },
  { feature: "store-add", about: "Add a bot from the Store", layout: "desktop", ok: false, picture: "desktop__store-add.png" },
];

test("the sheet shows Night and Day side by side, grouped by device", () => {
  const html = sheetHtml(rows);
  assert.match(html, /<h2>store-add<\/h2>/);
  assert.match(html, /<h3>Phones<\/h3>.*iphone__store-add\.png.*iphone__store-add__day\.png/s);
  assert.match(html, /<h3>Desktop and web<\/h3>.*desktop \(stopped\).*No Day picture/s);
  assert.doesNotMatch(html, /<h3>Tablets<\/h3>/);
});

test("only the exact review line counts as reviewed", () => {
  assert.equal(reviewed("What changed\n\nDesign review: passed\n"), true);
  assert.equal(reviewed("design review: Passed by the guide thread"), true);
  assert.equal(reviewed("Design review: pending"), false);
  assert.equal(reviewed(""), false);
});
