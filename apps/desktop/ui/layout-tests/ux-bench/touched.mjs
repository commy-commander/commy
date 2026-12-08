import { execFileSync } from "node:child_process";
import { appendFileSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const FEATURES_PATH = "apps/desktop/ui/layout-tests/ux-bench/features.mjs";

async function featuresAt(ref) {
  let source;
  try {
    source = execFileSync("git", ["show", `${ref}:${FEATURES_PATH}`], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  } catch {
    return null;
  }
  const folder = mkdtempSync(join(tmpdir(), "features-"));
  const file = join(folder, "features.mjs");
  writeFileSync(file, source);
  const module = await import(pathToFileURL(file).href);
  return module.FEATURES || [];
}

export function touchedIds(before, after) {
  const old = new Map(before.map(feature => [feature.id, JSON.stringify(feature)]));
  return after.filter(feature => old.get(feature.id) !== JSON.stringify(feature)).map(feature => feature.id);
}

export function verdict({ ids, works, manualIds }) {
  if (ids.length) return { run: true, ok: true, message: `Running the journeys this change adds or changes: ${ids.join(", ")}.` };
  if (!works) return { run: false, ok: true, message: "This change needs no feature journey." };
  if (manualIds.length) return { run: false, ok: true, message: `This feature is checked by a person: ${manualIds.join(", ")}.` };
  return { run: false, ok: false, message: "This change adds something people can see, so it brings its own journey in ux-bench/features.mjs (or a manual entry saying why it cannot be automated). If it adds nothing new, lower it with a PR body line such as \"Bench size: Fix\"." };
}

async function main() {
  const [base = "origin/main", head = "HEAD"] = process.argv.slice(2);
  const before = await featuresAt(base);
  const after = await featuresAt(head);
  if (!before || !after) {
    console.log(`Could not read the journeys at ${before ? head : base}, so no journey runs.`);
    if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, "ids=\nrun=false\n");
    return;
  }
  const changed = touchedIds(before, after);
  const manualIds = changed.filter(id => after.find(feature => feature.id === id).manual);
  const ids = changed.filter(id => !manualIds.includes(id));
  const result = verdict({ ids, works: process.env.WORKS === "true", manualIds });
  console.log(result.message);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `ids=${ids.join(",")}\nrun=${result.run}\n`);
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `## Feature journeys\n\n${result.message}\n`);
  if (!result.ok) process.exitCode = 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
