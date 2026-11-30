import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { CALL_POP_WIDTH, CALL_POP_HEIGHT, containRect, popSelfRect, callPopOffered } = require("../scripts/call-pop.js");

test("the partner's camera fits the floating window without cropping", () => {
  assert.deepEqual(containRect(1280, 720, 640, 400), { x: 0, y: 20, w: 640, h: 360 });
  const portrait = containRect(720, 1280, 640, 400);
  assert.equal(portrait.h, 400);
  assert.equal(portrait.x + portrait.w / 2, 320);
  assert.equal(containRect(0, 720, 640, 400), null);
});

test("your camera sits in the corner you picked in the call", () => {
  const br = popSelfRect(CALL_POP_WIDTH, CALL_POP_HEIGHT, "br");
  assert.equal(br.x + br.w, CALL_POP_WIDTH - 12);
  assert.equal(br.y + br.h, CALL_POP_HEIGHT - 12);
  assert.deepEqual([popSelfRect(640, 400, "tl").x, popSelfRect(640, 400, "tl").y], [12, 12]);
  assert.equal(popSelfRect(640, 400, "tr").y, 12);
  assert.equal(popSelfRect(640, 400, "bl").x, 12);
  assert.ok(Math.abs(br.w / br.h - 1.6) < 0.01);
});

test("the pop out key shows only in a call where the window can float", () => {
  assert.equal(callPopOffered({ pipEnabled: true, inCall: true }), true);
  assert.equal(callPopOffered({ pipEnabled: false, inCall: true }), false);
  assert.equal(callPopOffered({ pipEnabled: undefined, inCall: true }), false);
  assert.equal(callPopOffered({ pipEnabled: true, inCall: false }), false);
});
