import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const { reachMove, reachStop, reachSentence } = require("../scripts/list-reach.js");

test("up and down move one row and stop at the ends", () => {
  assert.equal(reachMove("ArrowDown", 0, 3), 1);
  assert.equal(reachMove("ArrowDown", 2, 3), 2);
  assert.equal(reachMove("ArrowUp", 2, 3), 1);
  assert.equal(reachMove("ArrowUp", 0, 3), 0);
});

test("Home and End jump, and any other key moves nothing", () => {
  assert.equal(reachMove("Home", 2, 3), 0);
  assert.equal(reachMove("End", 0, 3), 2);
  assert.equal(reachMove("a", 1, 3), -1);
  assert.equal(reachMove("ArrowDown", 0, 0), -1);
});

test("left and right only move in a grid of cards", () => {
  assert.equal(reachMove("ArrowRight", 0, 3), -1);
  assert.equal(reachMove("ArrowRight", 0, 3, true), 1);
  assert.equal(reachMove("ArrowLeft", 1, 3, true), 0);
});

test("Tab lands on the row that held focus, then the open one, then the first", () => {
  assert.equal(reachStop({ held: 4, active: 2, count: 6 }), 4);
  assert.equal(reachStop({ held: -1, active: 2, count: 6 }), 2);
  assert.equal(reachStop({ held: -1, active: -1, count: 6 }), 0);
  assert.equal(reachStop({ held: -1, active: -1, count: 0 }), -1);
});

test("a row is said once per word, with the name first", () => {
  assert.equal(reachSentence("general", ["unread", "", null, "unread", " 2\n people "]), "general, unread, 2 people");
});
