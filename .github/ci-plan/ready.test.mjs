import test from "node:test";
import assert from "node:assert/strict";
import { loadMap } from "./plan.mjs";
import { checkName, latestStatuses, outcomeOf, recordLine, summaryMarkdown, verdict } from "./ready.mjs";

const map = loadMap();

function status(id, context, state, description = "") {
  return { id, context: `${context} (pull_request)`, status: state, description };
}

function planOf(...names) {
  return { pr: 1, head: "abc", files: 1, everything: false, bench: null, checks: names.map(name => ({ name, why: [{ area: "rust", files: ["crates/x.rs"] }] })) };
}

const passing = (id, context) => status(id, context, "success", "Successful in 10s");
const skipped = (id, context) => status(id, context, "success", "Has been skipped");

test("check names drop the event and extra spaces", () => {
  assert.equal(checkName("Mobile builds / Apple TV  build (pull_request)"), "Mobile builds / Apple TV build");
});

test("the newest status by id wins, even when two share a time", () => {
  const latest = latestStatuses([status(2, "UI checks / UI tests", "success", "Successful in 20s"), status(1, "UI checks / UI tests", "pending", "Has started running")]);
  assert.equal(outcomeOf(latest.get("UI checks / UI tests")), "ran");
});

test("a skipped job counts as skipped even when its status says success", () => {
  assert.equal(outcomeOf({ status: "success", description: "Has been skipped" }), "skipped");
  assert.equal(outcomeOf({ status: "skipped", description: "" }), "skipped");
  assert.equal(outcomeOf({ status: "failure", description: "Failure" }), "ran");
  assert.equal(outcomeOf({ status: "pending", description: "Waiting to run" }), "pending");
});

test("ready when every planned check passed and every other check was skipped", () => {
  const result = verdict(planOf("Rust checks / Linux tests", "Secret scan / gitleaks"), [
    passing(1, "Rust checks / Pick platforms"),
    passing(2, "Rust checks / Linux tests"),
    passing(3, "Secret scan / gitleaks"),
    skipped(4, "Rust checks / Windows check"),
    skipped(5, "UI checks / Call bar layout"),
    passing(6, "PR gate / Plan checks"),
  ], map);
  assert.equal(result.ok, true);
  assert.deepEqual(result.passed, ["Rust checks / Linux tests", "Secret scan / gitleaks"]);
});

test("a planned check reported as success but actually skipped is not ready", () => {
  const result = verdict(planOf("Mobile builds / iOS * build"), [skipped(1, "Mobile builds / iOS simulator build")], map);
  assert.equal(result.ok, false);
  assert.match(result.problems[0], /every matching job was skipped/);
});

test("a planned check that failed, never ran or has not finished is not ready", () => {
  assert.match(verdict(planOf("Rust checks / Linux tests"), [status(1, "Rust checks / Linux tests", "failure", "Failing after 3m")], map).problems[0], /ended in failure/);
  assert.match(verdict(planOf("Rust checks / Linux tests"), [], map).problems[0], /never ran/);
  assert.match(verdict(planOf("Rust checks / Linux tests"), [status(1, "Rust checks / Linux tests", "pending", "Has started running")], map).problems[0], /has not finished/);
});

test("a check the plan did not select must not run", () => {
  const result = verdict(planOf("Secret scan / gitleaks"), [passing(1, "Secret scan / gitleaks"), passing(2, "UI checks / UI tests")], map);
  assert.equal(result.ok, false);
  assert.deepEqual(result.problems, ["UI checks / UI tests: ran, but the plan did not select it"]);
});

test("a matrix check passes when one build ran and the others were skipped by their own conditions", () => {
  const result = verdict(planOf("Bot builds / commy-bot *"), [passing(1, "Bot builds / commy-bot Linux x64"), skipped(2, "Bot builds / commy-bot macOS universal")], map);
  assert.equal(result.ok, true);
});

test("helper jobs never decide the verdict", () => {
  const result = verdict(planOf("Secret scan / gitleaks"), [
    passing(1, "Secret scan / gitleaks"),
    passing(2, "UI checks / Pick UI checks"),
    passing(3, "Server images / Web client"),
    passing(4, "Server images / Tag is on main"),
  ], map);
  assert.equal(result.ok, true);
});

test("the summary and the record line say what is wrong", () => {
  const plan = planOf("Mobile builds / iOS * build");
  const result = { ok: false, passed: [], problems: ["Mobile builds / iOS * build: planned, but it never ran"] };
  assert.match(summaryMarkdown(plan, result), /## Ready to merge: no/);
  assert.match(summaryMarkdown(plan, result), /- Mobile builds \/ iOS \* build: planned, but it never ran/);
  const record = JSON.parse(recordLine(plan, result));
  assert.equal(record.ok, false);
  assert.deepEqual(record.problems, result.problems);
});
