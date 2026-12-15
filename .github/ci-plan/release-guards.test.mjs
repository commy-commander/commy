import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";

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

const RELEASE_LANE = /runs-on: commy-release(-2204)?\n/;

function jobsOf(text) {
  const jobs = text.slice(text.indexOf("\njobs:\n"));
  return jobs.split(/\n(?=  [A-Za-z0-9_-]+:\n)/).slice(1);
}

test("release work has its own lane, and no pull request job can take it", () => {
  const folder = new URL("../workflows/", import.meta.url);
  const release = readFileSync(new URL("release.yml", folder), "utf8").replace(/\r\n/g, "\n");
  assert.match(release, /- name: Linux x64\n\s+os: commy-release-2204\n/);
  assert.match(release.slice(release.indexOf("\n  publish:\n")), /^[\s\S]*?runs-on: commy-release\n/);
  for (const file of ["images.yml", "promote.yml"]) {
    assert.match(readFileSync(new URL(file, folder), "utf8").replace(/\r\n/g, "\n"), RELEASE_LANE, `${file} publishes on the release lane`);
  }
  for (const file of readdirSync(folder).filter(name => name.endsWith(".yml"))) {
    const text = readFileSync(new URL(file, folder), "utf8").replace(/\r\n/g, "\n");
    if (!text.slice(0, text.indexOf("\njobs:\n")).includes("\n  pull_request:")) continue;
    for (const job of jobsOf(text).filter(body => RELEASE_LANE.test(body))) {
      assert.match(job, /if: [^\n]*github\.event_name != 'pull_request'/, `${file}: a job on the release lane must not run for pull requests`);
    }
  }
});

test("every cosign install brings envsubst first, which the release lane lacks", () => {
  const folder = new URL("../workflows/", import.meta.url);
  for (const file of readdirSync(folder).filter(name => name.endsWith(".yml"))) {
    const text = readFileSync(new URL(file, folder), "utf8").replace(/\r\n/g, "\n");
    for (const at of [...text.matchAll(/- uses: sigstore\/cosign-installer@/g)].map(match => match.index)) {
      const before = text.slice(text.lastIndexOf("\n      - ", text.lastIndexOf("\n", at - 1) - 1), at);
      assert.match(before, /envsubst/, `${file}: install envsubst right before the cosign installer`);
    }
  }
});

test("a Beta branch build never reaches publishing or the bot and Stream Deck builds", () => {
  const release = readFileSync(new URL("../workflows/release.yml", import.meta.url), "utf8").replace(/\r\n/g, "\n");
  const jobs = Object.fromEntries(jobsOf(release).map(job => [job.slice(2, job.indexOf(":")), job]));
  for (const name of ["publish", "streamdeck", "bot"]) {
    assert.match(jobs[name], /\n    if: .*needs\.plan\.outputs\.beta != 'true'/, name);
  }
  assert.match(jobs["github-copy"], /needs\.publish\.result == 'success'/);
});
