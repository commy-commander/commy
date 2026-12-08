import assert from "node:assert/strict";
import { test } from "node:test";
import { touchedIds, verdict } from "./ux-bench/touched.mjs";

const one = { id: "one", prs: [1], wide: [{ tap: "A" }] };
const two = { id: "two", prs: [2], wide: [{ tap: "B" }] };

test("new and changed journeys are picked, untouched ones are not", () => {
  const changedTwo = { ...two, wide: [{ tap: "C" }] };
  const three = { id: "three", prs: [], phone: [{ tap: "D" }] };
  assert.deepEqual(touchedIds([one, two], [one, changedTwo, three]), ["two", "three"]);
  assert.deepEqual(touchedIds([one, two], [one, two]), []);
});

test("a feature with no journey fails the works gate", () => {
  assert.equal(verdict({ ids: [], works: true, manualIds: [] }).ok, false);
});

test("a manual entry passes the works gate without a run", () => {
  const result = verdict({ ids: [], works: true, manualIds: ["tv-remote"] });
  assert.equal(result.ok, true);
  assert.equal(result.run, false);
});

test("a change without the works gate passes with nothing to run", () => {
  assert.deepEqual(verdict({ ids: [], works: false, manualIds: [] }).run, false);
  assert.equal(verdict({ ids: [], works: false, manualIds: [] }).ok, true);
});

test("touched journeys run even when the size has no works gate", () => {
  assert.equal(verdict({ ids: ["one"], works: false, manualIds: [] }).run, true);
});
