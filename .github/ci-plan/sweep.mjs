import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { loadMap as loadSizes, pickSize } from "../bench-size/size.mjs";
import { loadMap, planChecks } from "./plan.mjs";
import { checkName, latestStatuses, outcomeOf, verdict } from "./ready.mjs";

export const GATE_CONTEXT = "commy gate: ready to merge";
const FINISHED_RUN = new Set(["success", "failure", "cancelled", "skipped"]);
const DESCRIPTION_LIMIT = 140;
const PAGE_SIZE = 50;
const RETIRED_GATE_JOB = /^PR gate \/ Ready to merge\b/;

function isGateStatus(name) {
  return name === GATE_CONTEXT || RETIRED_GATE_JOB.test(name);
}

export function withoutGate(statuses) {
  return statuses.filter(status => !isGateStatus(checkName(status.context)));
}

export function gateState(plan, statuses, runsFinished, map) {
  const others = withoutGate(statuses);
  const latest = [...latestStatuses(others)];
  const failed = latest.filter(([, status]) => outcomeOf(status) === "ran" && status.status !== "success").map(([name]) => name);
  if (failed.length) return { state: "failure", description: `failed: ${failed.join(", ")}` };
  if (!runsFinished) {
    const running = latest.filter(([, status]) => outcomeOf(status) === "pending").length;
    return { state: "pending", description: running ? `waiting for ${running} checks to finish` : "waiting for checks to start" };
  }
  const result = verdict(plan, others, map);
  if (result.ok) return { state: "success", description: `all ${result.passed.length} planned checks passed` };
  return { state: "failure", description: result.problems.join("; ") };
}

export function clip(text) {
  return text.length <= DESCRIPTION_LIMIT ? text : `${text.slice(0, DESCRIPTION_LIMIT - 3)}...`;
}

export function runsFinished(runs, sha) {
  const own = runs.filter(run => run.commit_sha === sha);
  return own.length > 0 && own.every(run => FINISHED_RUN.has(run.status));
}

export function needsPosting(current, result) {
  return !current || current.status !== result.state || current.description !== result.description;
}

function noteFor(outcome, post) {
  if (!outcome.changed) return "";
  return post ? " (posted)" : " (would post)";
}

function forge(base, token) {
  const headers = { accept: "application/json", "content-type": "application/json", authorization: `token ${token}` };
  return async (method, path, body) => {
    const response = await fetch(`${base}${path}`, { method, headers, body: body ? JSON.stringify(body) : undefined });
    if (!response.ok) throw new Error(`${method} ${path}: HTTP ${response.status}`);
    return response.status === 204 ? null : response.json();
  };
}

export async function allPages(call, path) {
  const items = [];
  for (let page = 1; ; page++) {
    const batch = await call("GET", `${path}${path.includes("?") ? "&" : "?"}limit=${PAGE_SIZE}&page=${page}`) || [];
    items.push(...batch);
    if (batch.length < PAGE_SIZE) return items;
  }
}

async function runsFor(call, repo, sha) {
  const body = await call("GET", `/repos/${repo}/actions/runs?head_sha=${sha}&limit=${PAGE_SIZE}`);
  return body.workflow_runs || body;
}

async function sweepPullRequest(call, repo, pr, maps, post) {
  const files = (await allPages(call, `/repos/${repo}/pulls/${pr.number}/files`)).map(file => file.filename);
  const size = pickSize({ files, title: pr.title, body: pr.body }, maps.sizes);
  const plan = planChecks({ files, body: pr.body, benchGates: size.gates }, maps.checks);
  const statuses = await allPages(call, `/repos/${repo}/commits/${pr.head.sha}/statuses`);
  const finished = runsFinished(await runsFor(call, repo, pr.head.sha), pr.head.sha);
  const state = gateState(plan, statuses, finished, maps.checks);
  const result = { ...state, description: clip(state.description) };
  const changed = needsPosting(latestStatuses(statuses).get(GATE_CONTEXT), result);
  if (changed && post) {
    await call("POST", `/repos/${repo}/statuses/${pr.head.sha}`, { state: result.state, context: GATE_CONTEXT, description: result.description, target_url: pr.html_url });
  }
  return { number: pr.number, ...result, changed };
}

async function main() {
  const [repo, ...flags] = process.argv.slice(2);
  const post = flags.includes("--post");
  const quiet = flags.includes("--quiet");
  const only = flags.filter(flag => /^\d+$/.test(flag)).map(Number);
  const token = readFileSync(process.env.GATE_TOKEN_FILE, "utf8").trim();
  const call = forge(process.env.FORGE_API || "https://git.commy.chat/api/v1", token);
  const maps = { checks: loadMap(), sizes: loadSizes() };
  const pulls = (await allPages(call, `/repos/${repo}/pulls?state=open`)).filter(pr => !only.length || only.includes(pr.number));
  for (const pr of pulls) {
    try {
      const outcome = await sweepPullRequest(call, repo, pr, maps, post);
      if (outcome.changed || !quiet) console.log(`#${outcome.number} ${outcome.state}${noteFor(outcome, post)}: ${outcome.description}`);
    } catch (error) {
      console.log(`#${pr.number} skipped: ${error.message}`);
    }
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
