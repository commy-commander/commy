import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { checkNameMatches, loadMap } from "./plan.mjs";

const EVENT_SUFFIX = / \((pull_request|push|schedule|workflow_dispatch)\)$/;
const SKIPPED_DESCRIPTION = /^Has been skipped/i;
const FINISHED_RUN = new Set(["success", "failure", "cancelled", "skipped"]);
const RAN = new Set(["success", "failure", "error", "warning"]);
const OWN_WORKFLOW = "gate.yml";
const POLL_SECONDS = 30;
const WAIT_MINUTES = 60;

export function checkName(context) {
  return context.replace(EVENT_SUFFIX, "").replace(/\s+/g, " ").trim();
}

export function latestStatuses(statuses) {
  const latest = new Map();
  for (const status of statuses) {
    const name = checkName(status.context);
    if (!latest.has(name) || status.id > latest.get(name).id) latest.set(name, status);
  }
  return latest;
}

export function outcomeOf(status) {
  if (!status) return "absent";
  if (status.status === "skipped" || SKIPPED_DESCRIPTION.test(status.description || "")) return "skipped";
  if (RAN.has(status.status)) return "ran";
  return "pending";
}

function compared(name, map) {
  return !(map.not_compared || []).some(pattern => checkNameMatches(pattern, name));
}

function wantedPatterns(plan, map) {
  return plan.checks.map(check => check.name).filter(name => compared(name, map));
}

function plannedCheckProblem(pattern, matches) {
  if (!matches.length) return `${pattern}: planned, but it never ran`;
  const failed = matches.filter(([, status]) => outcomeOf(status) === "ran" && status.status !== "success");
  if (failed.length) return `${pattern}: planned, and ${failed.map(([name, status]) => `${name} ended in ${status.status}`).join(", ")}`;
  const pending = matches.filter(([, status]) => outcomeOf(status) === "pending");
  if (pending.length) return `${pattern}: planned, and ${pending.map(([name]) => name).join(", ")} has not finished`;
  if (!matches.some(([, status]) => outcomeOf(status) === "ran")) return `${pattern}: planned, but every matching job was skipped`;
  return null;
}

export function verdict(plan, statuses, map) {
  const latest = [...latestStatuses(statuses)].filter(([name]) => compared(name, map));
  const wanted = wantedPatterns(plan, map);
  const matching = pattern => latest.filter(([name]) => checkNameMatches(pattern, name));
  const problems = [];
  const passed = [];
  for (const pattern of wanted) {
    const problem = plannedCheckProblem(pattern, matching(pattern));
    if (problem) problems.push(problem);
    else passed.push(pattern);
  }
  const unplannedRuns = latest.filter(([name, status]) => outcomeOf(status) === "ran" && !wanted.some(pattern => checkNameMatches(pattern, name)));
  for (const [name] of unplannedRuns) problems.push(`${name}: ran, but the plan did not select it`);
  return { ok: problems.length === 0, passed, problems };
}

export function summaryMarkdown(plan, result) {
  const lines = [`## Ready to merge: ${result.ok ? "yes" : "no"}`, ""];
  lines.push(`${result.passed.length} planned checks passed.`, "");
  for (const problem of result.problems) lines.push(`- ${problem}`);
  if (result.timedOut) lines.push("", `Stopped waiting for the other workflows after ${WAIT_MINUTES} minutes.`);
  if (!result.ok) lines.push("", "Re-run the failed job, then re-run this one. A `CI: all` or `CI: +area` line in the PR body widens the plan.");
  return lines.join("\n") + "\n";
}

export function recordLine(plan, result) {
  return JSON.stringify({
    pr: plan.pr,
    head: plan.head,
    at: new Date().toISOString(),
    files: plan.files,
    everything: plan.everything,
    bench: plan.bench?.size ?? null,
    planned: plan.checks.length,
    passed: result.passed.length,
    ok: result.ok,
    problems: result.problems,
    timed_out: Boolean(result.timedOut),
  });
}

async function api(path) {
  const headers = { accept: "application/json" };
  if (process.env.GATE_TOKEN) headers.authorization = `token ${process.env.GATE_TOKEN}`;
  const response = await fetch(`${process.env.GITHUB_API_URL}/repos/${process.env.GITHUB_REPOSITORY}${path}`, { headers });
  if (!response.ok) throw new Error(`${path}: HTTP ${response.status}`);
  return response.json();
}

async function otherRunsFinished(sha) {
  const body = await api(`/actions/runs?head_sha=${sha}&limit=50`);
  const runs = (body.workflow_runs || body).filter(run => run.commit_sha === sha && run.event === "pull_request" && run.workflow_id !== OWN_WORKFLOW);
  return runs.every(run => FINISHED_RUN.has(run.status));
}

async function allStatuses(sha) {
  const statuses = [];
  for (let page = 1; ; page++) {
    const batch = await api(`/commits/${sha}/statuses?limit=50&page=${page}`);
    statuses.push(...batch);
    if (batch.length < 50) return statuses;
  }
}

async function waitForOtherRuns(sha) {
  const deadline = Date.now() + WAIT_MINUTES * 60_000;
  while (Date.now() < deadline) {
    if (await otherRunsFinished(sha)) return false;
    await sleep(POLL_SECONDS * 1000);
  }
  return true;
}

async function main() {
  const [planPath, recordPath] = process.argv.slice(2);
  const plan = JSON.parse(readFileSync(planPath, "utf8"));
  const timedOut = await waitForOtherRuns(plan.head);
  const checked = verdict(plan, await allStatuses(plan.head), loadMap());
  const result = { ...checked, ok: checked.ok && !timedOut, timedOut };
  const markdown = summaryMarkdown(plan, result);
  console.log(markdown);
  const line = recordLine(plan, result);
  console.log(line);
  writeFileSync(recordPath, line + "\n");
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown);
  process.exitCode = result.ok ? 0 : 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
