import test from "node:test";
import assert from "node:assert/strict";
import { loadMap } from "./plan.mjs";
import { GATE_CONTEXT, allPages, clip, gateState, needsPosting, runsFinished, withoutGate } from "./sweep.mjs";

const map = loadMap();

function status(id, context, state, description = "") {
  return { id, context: `${context} (pull_request)`, status: state, description };
}

function planOf(...names) {
  return { checks: names.map(name => ({ name, why: [{ area: "rust", files: ["crates/x.rs"] }] })) };
}

const passing = (id, context) => status(id, context, "success", "Successful in 10s");
const running = (id, context) => status(id, context, "pending", "Has started running");
const skipped = (id, context) => status(id, context, "success", "Has been skipped");
const gate = (id, state) => ({ id, context: GATE_CONTEXT, status: state, description: "earlier verdict" });

const rustPlan = planOf("Rust checks / Linux tests", "Secret scan / gitleaks");

test("every planned check passing once the runs finish is ready", () => {
  const statuses = [passing(1, "Rust checks / Linux tests"), passing(2, "Secret scan / gitleaks"), passing(3, "Rust checks / Pick platforms")];
  assert.deepEqual(gateState(rustPlan, statuses, true, map), { state: "success", description: "all 2 planned checks passed" });
});

test("a planned check still running keeps the gate pending", () => {
  const statuses = [running(1, "Rust checks / Linux tests"), passing(2, "Secret scan / gitleaks")];
  assert.deepEqual(gateState(rustPlan, statuses, false, map), { state: "pending", description: "waiting for 1 checks to finish" });
});

test("a run with no statuses yet waits for checks to start", () => {
  assert.equal(gateState(rustPlan, [], false, map).description, "waiting for checks to start");
});

test("a failed check fails the gate before the other runs finish", () => {
  const statuses = [status(1, "Rust checks / Linux tests", "failure", "Failing after 3m"), running(2, "Secret scan / gitleaks")];
  assert.deepEqual(gateState(rustPlan, statuses, false, map), { state: "failure", description: "failed: Rust checks / Linux tests" });
});

test("a failure in a check the plan leaves out still blocks the merge", () => {
  const statuses = [passing(1, "Rust checks / Linux tests"), passing(2, "Secret scan / gitleaks"), status(3, "PR gate / Plan checks", "failure")];
  assert.equal(gateState(rustPlan, statuses, true, map).state, "failure");
});

test("a re-run that passes replaces the earlier failure", () => {
  const statuses = [status(1, "Rust checks / Linux tests", "failure"), passing(2, "Secret scan / gitleaks"), passing(3, "Rust checks / Linux tests")];
  assert.equal(gateState(rustPlan, statuses, true, map).state, "success");
});

test("a planned check that never ran fails once every run has finished", () => {
  const result = gateState(rustPlan, [passing(1, "Secret scan / gitleaks")], true, map);
  assert.equal(result.state, "failure");
  assert.match(result.description, /Rust checks \/ Linux tests: planned, but it never ran/);
});

test("a planned check that was only skipped fails once every run has finished", () => {
  const statuses = [skipped(1, "Rust checks / Linux tests"), passing(2, "Secret scan / gitleaks")];
  assert.match(gateState(rustPlan, statuses, true, map).description, /every matching job was skipped/);
});

test("a check that ran without being planned fails the gate", () => {
  const statuses = [passing(1, "Rust checks / Linux tests"), passing(2, "Secret scan / gitleaks"), passing(3, "UI checks / UI tests")];
  assert.match(gateState(rustPlan, statuses, true, map).description, /UI checks \/ UI tests: ran, but the plan did not select it/);
});

test("the gate's own earlier verdict never counts as a check", () => {
  const statuses = [passing(1, "Rust checks / Linux tests"), passing(2, "Secret scan / gitleaks"), gate(3, "failure")];
  assert.equal(gateState(rustPlan, statuses, true, map).state, "success");
  assert.equal(withoutGate(statuses).length, 2);
});

test("the retired Ready to merge job and its shadow never count as checks", () => {
  const statuses = [
    passing(1, "Rust checks / Linux tests"),
    passing(2, "Secret scan / gitleaks"),
    status(3, "PR gate / Ready to merge (shadow)", "failure"),
    status(4, "PR gate / Ready to merge", "failure"),
  ];
  assert.equal(gateState(rustPlan, statuses, true, map).state, "success");
});

test("a failed Plan checks job still blocks the merge", () => {
  const statuses = [passing(1, "Rust checks / Linux tests"), passing(2, "Secret scan / gitleaks"), status(3, "PR gate / Plan checks", "failure")];
  assert.deepEqual(gateState(rustPlan, statuses, true, map), { state: "failure", description: "failed: PR gate / Plan checks" });
});

test("runs count as finished only when the head has runs and all of them ended", () => {
  assert.equal(runsFinished([], "abc"), false);
  assert.equal(runsFinished([{ commit_sha: "abc", status: "success" }, { commit_sha: "abc", status: "running" }], "abc"), false);
  assert.equal(runsFinished([{ commit_sha: "abc", status: "success" }, { commit_sha: "abc", status: "failure" }, { commit_sha: "old", status: "running" }], "abc"), true);
});

test("a verdict is posted only when it changes", () => {
  const result = { state: "pending", description: "waiting for 2 checks to finish" };
  assert.equal(needsPosting(undefined, result), true);
  assert.equal(needsPosting({ status: "pending", description: "waiting for 2 checks to finish" }, result), false);
  assert.equal(needsPosting({ status: "pending", description: "waiting for 3 checks to finish" }, result), true);
  assert.equal(needsPosting({ status: "success", description: "waiting for 2 checks to finish" }, result), true);
});

test("long descriptions are clipped to what a status can hold", () => {
  assert.equal(clip("short"), "short");
  const clipped = clip("x".repeat(400));
  assert.equal(clipped.length, 140);
  assert.ok(clipped.endsWith("..."));
});

test("a list that ends on a full page is read whole when the forge answers the next page with null", async () => {
  const pages = [Array.from({ length: 50 }, (_, i) => i), null];
  assert.equal((await allPages(async () => pages.shift(), "/files")).length, 50);
});
