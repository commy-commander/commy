import test from "node:test";
import assert from "node:assert/strict";
import { loadMap } from "./plan.mjs";
import { checkName, compare, latestStatuses, outcomeOf, recordLine, summaryMarkdown } from "./shadow.mjs";

const map = loadMap();

function status(id, context, state, description = "") {
  return { id, context: `${context} (pull_request)`, status: state, description };
}

function planOf(...names) {
  return { pr: 1, head: "abc", files: 1, everything: false, bench: null, checks: names.map(name => ({ name, why: [{ area: "rust", files: ["crates/x.rs"] }] })) };
}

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

test("the comparison finds both kinds of mismatch and ignores helper jobs", () => {
  const plan = planOf("Rust checks / Linux tests", "Mobile builds / iOS * build", "Secret scan / gitleaks");
  const statuses = [
    status(1, "Rust checks / Pick platforms", "success", "Successful in 9s"),
    status(2, "Rust checks / Linux tests", "success", "Successful in 10m"),
    status(3, "Mobile builds / iOS simulator build", "success", "Has been skipped"),
    status(4, "Secret scan / gitleaks", "success", "Successful in 10s"),
    status(5, "UI checks / UI tests", "success", "Successful in 30s"),
    status(6, "Server images / Web client", "success", "Successful in 0s"),
    status(7, "PR gate / Plan checks", "success", "Successful in 5s"),
  ];
  const result = compare(plan, statuses, map);
  assert.deepEqual(result.agreed, ["Rust checks / Linux tests", "Secret scan / gitleaks"]);
  assert.deepEqual(result.planWantedOldSkipped, ["Mobile builds / iOS * build"]);
  assert.deepEqual(result.oldRanPlanSkips, ["UI checks / UI tests"]);
});

test("jobs still running are listed apart", () => {
  const result = compare(planOf("Rust checks / Linux tests"), [status(1, "Rust checks / Linux tests", "pending", "Has started running")], map);
  assert.deepEqual(result.stillPending, ["Rust checks / Linux tests"]);
  assert.deepEqual(result.planWantedOldSkipped, ["Rust checks / Linux tests"]);
});

test("the summary and the record line say what differed", () => {
  const plan = planOf("Mobile builds / iOS * build");
  const result = { agreed: [], planWantedOldSkipped: ["Mobile builds / iOS * build"], oldRanPlanSkips: ["UI checks / UI tests"], stillPending: [] };
  const markdown = summaryMarkdown(plan, result);
  assert.match(markdown, /plan wanted \*\*Mobile builds \/ iOS \* build\*\*, old filters skipped it \(rust: crates\/x\.rs\)/);
  assert.match(markdown, /old filters ran \*\*UI checks \/ UI tests\*\*, plan would skip it/);
  const record = JSON.parse(recordLine(plan, result));
  assert.equal(record.pr, 1);
  assert.deepEqual(record.old_ran_plan_skips, ["UI checks / UI tests"]);
});
