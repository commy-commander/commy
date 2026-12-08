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

export function compare(plan, statuses, map) {
  const latest = latestStatuses(statuses);
  const ranNames = [...latest].filter(([, status]) => outcomeOf(status) === "ran").map(([name]) => name);
  const stillPending = [...latest].filter(([, status]) => outcomeOf(status) === "pending").map(([name]) => name);
  const wanted = plan.checks.map(check => check.name).filter(name => compared(name, map));
  const ranFor = pattern => ranNames.filter(name => checkNameMatches(pattern, name));
  const planWantedOldSkipped = wanted.filter(pattern => ranFor(pattern).length === 0);
  const oldRanPlanSkips = ranNames.filter(name => compared(name, map) && !wanted.some(pattern => checkNameMatches(pattern, name)));
  const agreed = wanted.filter(pattern => ranFor(pattern).length > 0);
  return { agreed, planWantedOldSkipped, oldRanPlanSkips, stillPending: stillPending.filter(name => compared(name, map)) };
}

function whyFor(plan, pattern) {
  const check = plan.checks.find(entry => entry.name === pattern);
  if (!check) return "";
  const first = check.why[0];
  return first.files ? `${first.area}: ${first.files.slice(0, 2).join(", ")}` : `${first.area}: ${first.why}`;
}

export function summaryMarkdown(plan, result) {
  const lines = ["## Ready to merge (shadow)", ""];
  lines.push("Shadow mode: this check always passes. It compares the planned checks with what the path filters ran.", "");
  lines.push(`Agreed: ${result.agreed.length}. Plan wanted, filters skipped: ${result.planWantedOldSkipped.length}. Filters ran, plan would skip: ${result.oldRanPlanSkips.length}.`, "");
  for (const name of result.planWantedOldSkipped) lines.push(`- plan wanted **${name}**, old filters skipped it (${whyFor(plan, name)})`);
  for (const name of result.oldRanPlanSkips) lines.push(`- old filters ran **${name}**, plan would skip it`);
  if (result.stillPending.length) lines.push("", `Still running when the wait ended: ${result.stillPending.join(", ")}.`);
  if (result.timedOut) lines.push("", `Stopped waiting after ${WAIT_MINUTES} minutes.`);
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
    wanted: plan.checks.length,
    agreed: result.agreed.length,
    plan_wanted_old_skipped: result.planWantedOldSkipped,
    old_ran_plan_skips: result.oldRanPlanSkips,
    still_pending: result.stillPending,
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
  const result = { ...compare(plan, await allStatuses(plan.head), loadMap()), timedOut };
  const markdown = summaryMarkdown(plan, result);
  console.log(markdown);
  const line = recordLine(plan, result);
  console.log(line);
  writeFileSync(recordPath, line + "\n");
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
