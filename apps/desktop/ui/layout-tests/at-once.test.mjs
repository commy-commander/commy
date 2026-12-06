import test from "node:test";
import assert from "node:assert/strict";
import { runAtOnce, workerCount } from "./ux-bench/at-once.mjs";

const later = ms => new Promise(done => setTimeout(done, ms));

test("checks run a few at a time and their rows keep the order they were listed in", async () => {
  let running = 0;
  let most = 0;
  const rows = await runAtOnce([40, 5, 30, 10, 20, 1], 3, async (wait, at) => {
    running++;
    most = Math.max(most, running);
    await later(wait);
    running--;
    return `row ${at}`;
  });
  assert.equal(most, 3);
  assert.deepEqual(rows, ["row 0", "row 1", "row 2", "row 3", "row 4", "row 5"]);
});

test("one worker runs the checks one after another", async () => {
  const order = [];
  await runAtOnce(["a", "b", "c"], 1, async name => {
    order.push(`start ${name}`);
    await later(5);
    order.push(`end ${name}`);
  });
  assert.deepEqual(order, ["start a", "end a", "start b", "end b", "start c", "end c"]);
});

test("more workers than checks and no checks at all both finish", async () => {
  assert.deepEqual(await runAtOnce([1], 8, async wait => wait), [1]);
  assert.deepEqual(await runAtOnce([], 4, async () => 1), []);
});

test("--workers takes only a whole number of 1 or more", () => {
  assert.equal(workerCount("4"), 4);
  for (const bad of ["0", "-2", "1.5", "four", undefined]) assert.throws(() => workerCount(bad), /--workers/);
});
