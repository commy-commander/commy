import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { STAGE_SIZE, stageSizeRange, stageSizePercent, stageSizeFromPointer, stageSizeKeyStep } = require("../scripts/stage-size.js");

test("the stream can be dragged from its smallest size up to leaving room for the chat box", () => {
  assert.deepEqual(stageSizeRange(1000), { min: 22, max: 84 });
  assert.deepEqual(stageSizeRange(300), { min: 73, max: 73 });
  assert.deepEqual(stageSizeRange(0), { min: 0, max: 100 });
});

test("a saved or dragged size is kept inside that range", () => {
  assert.equal(stageSizePercent(56, 1000), 56);
  assert.equal(stageSizePercent(5, 1000), 22);
  assert.equal(stageSizePercent(99, 1000), 84);
  assert.equal(stageSizePercent(null, 1000), null);
  assert.equal(stageSizePercent("junk", 1000), null);
});

test("the grab bar follows the pointer down the chat column", () => {
  assert.equal(stageSizeFromPointer(700, 100, 1000), 60);
  assert.equal(stageSizeFromPointer(120, 100, 1000), 22);
  assert.equal(stageSizeFromPointer(700, 100, 0), null);
});

test("arrow keys step the stream size and Home and End jump to the ends", () => {
  assert.equal(stageSizeKeyStep("ArrowDown", 56, 1000), 56 + STAGE_SIZE.step);
  assert.equal(stageSizeKeyStep("ArrowUp", 56, 1000), 56 - STAGE_SIZE.step);
  assert.equal(stageSizeKeyStep("Home", 56, 1000), 22);
  assert.equal(stageSizeKeyStep("End", 56, 1000), 84);
  assert.equal(stageSizeKeyStep("a", 56, 1000), null);
});
