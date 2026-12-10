import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";

const GUARDED_WORKFLOWS = ["cut-release.yml", "promote.yml"];

function firstStep(file) {
  const text = readFileSync(new URL(`../workflows/${file}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
  const steps = text.slice(text.indexOf("\n    steps:\n") + "\n    steps:\n".length);
  const step = steps.slice(0, steps.indexOf("\n      - ", 1));
  const run = step.slice(step.indexOf("run: |\n") + "run: |\n".length).split("\n").map(line => line.slice(10)).join("\n");
  return { step, run };
}

function exitCodeAt(script, attempt) {
  return spawnSync("bash", ["-c", script], { env: { ...process.env, RUN_ATTEMPT: attempt }, encoding: "utf8" }).status;
}

for (const file of GUARDED_WORKFLOWS) {
  test(`${file} refuses re-runs before anything else`, () => {
    const { step, run } = firstStep(file);
    assert.match(step, /name: Refuse re-runs/);
    assert.match(step, /RUN_ATTEMPT: \$\{\{ github\.run_attempt \}\}/);
    assert.equal(exitCodeAt(run, "1"), 0, "the first attempt goes on");
    assert.equal(exitCodeAt(run, "2"), 1, "a re-run stops");
    assert.equal(exitCodeAt(run, ""), 1, "an unknown attempt stops");
  });
}
