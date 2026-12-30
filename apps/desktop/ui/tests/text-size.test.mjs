import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const { iosTextScale, longestThatFits, textScaleLook } = require("../scripts/text-size.js");

test("the iPhone's own body text size sets the scale, from normal to twice as big", () => {
  assert.equal(iosTextScale(17), 1);
  assert.equal(iosTextScale(14), 1);
  assert.ok(Math.abs(iosTextScale(23) - 23 / 17) < 1e-9);
  assert.equal(iosTextScale(53), 2);
  assert.equal(iosTextScale(NaN), 1);
});

test("rows start to grow once the text that is really shown is a quarter bigger", () => {
  assert.deepEqual(textScaleLook(1), { scale: 1, big: false });
  assert.deepEqual(textScaleLook(1.2), { scale: 1.2, big: false });
  assert.deepEqual(textScaleLook(1.3), { scale: 1.3, big: true });
  assert.deepEqual(textScaleLook(NaN), { scale: 1, big: false });
});

test("a hint falls back to shorter words when the full ones do not fit", () => {
  const words = ["Find a person or a chat", "Find a person", "Search"];
  const widthOf = each => each.length * 10;
  assert.equal(longestThatFits(words, 300, widthOf), words[0]);
  assert.equal(longestThatFits(words, 150, widthOf), words[1]);
  assert.equal(longestThatFits(words, 80, widthOf), words[2]);
  assert.equal(longestThatFits(words, 20, widthOf), words[2]);
});
