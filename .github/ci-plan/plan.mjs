import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const REPO_ROOT = fileURLToPath(new URL("../../", import.meta.url));
const MAP_PATH = fileURLToPath(new URL("../ci-map.yml", import.meta.url));
const BENCH_SIZE_SCRIPT = fileURLToPath(new URL("../bench-size/size.mjs", import.meta.url));
const OVERRIDE_LINE = /^\s*CI:\s*(.+?)\s*$/im;
const UNMATCHED = "not in the map";
const WHY_FILES_SHOWN = 3;

function indentOf(line) {
  return line.length - line.trimStart().length;
}

function scalar(text) {
  const value = text.trim();
  if (value === "[]") return [];
  if (value.startsWith('"') && value.endsWith('"')) return JSON.parse(value);
  return value;
}

function meaningfulLines(text) {
  return text
    .replace(/\r\n/g, "\n")
    .split("\n")
    .filter(line => line.trim() !== "")
    .map(line => ({ indent: indentOf(line), text: line.trim() }));
}

function readBlock(lines, start, indent) {
  if (lines[start].text.startsWith("- ")) return readList(lines, start, indent);
  return readMapping(lines, start, indent);
}

function readList(lines, start, indent) {
  const items = [];
  let i = start;
  while (i < lines.length && lines[i].indent === indent && lines[i].text.startsWith("- ")) {
    items.push(scalar(lines[i].text.slice(2)));
    i++;
  }
  return [items, i];
}

function readMapping(lines, start, indent) {
  const mapping = {};
  let i = start;
  while (i < lines.length && lines[i].indent === indent) {
    const match = /^([A-Za-z0-9_.-]+):(.*)$/.exec(lines[i].text);
    if (!match) throw new Error(`ci-map: cannot read "${lines[i].text}"`);
    const [, key, rest] = match;
    i++;
    if (rest.trim() !== "") {
      mapping[key] = scalar(rest);
    } else if (i < lines.length && lines[i].indent > indent) {
      [mapping[key], i] = readBlock(lines, i, lines[i].indent);
    } else {
      mapping[key] = [];
    }
  }
  if (i < lines.length && lines[i].indent > indent) throw new Error(`ci-map: unexpected indent at "${lines[i].text}"`);
  return [mapping, i];
}

export function parseMap(text) {
  const lines = meaningfulLines(text);
  if (!lines.length) return {};
  const [map, end] = readMapping(lines, 0, lines[0].indent);
  if (end !== lines.length) throw new Error(`ci-map: cannot read "${lines[end].text}"`);
  return map;
}

export function loadMap(path = MAP_PATH) {
  return parseMap(readFileSync(path, "utf8"));
}

export function globToRegExp(glob) {
  let pattern = "";
  for (let i = 0; i < glob.length; i++) {
    const char = glob[i];
    if (char === "*" && glob[i + 1] === "*") {
      const slashAfter = glob[i + 2] === "/";
      pattern += slashAfter ? "(?:.*/)?" : ".*";
      i += slashAfter ? 2 : 1;
    } else if (char === "*") {
      pattern += "[^/]*";
    } else {
      pattern += char.replace(/[.+?^${}()|[\]\\]/g, "\\$&");
    }
  }
  return new RegExp(`^${pattern}$`);
}

export function matchesAny(path, globs = []) {
  return globs.some(glob => globToRegExp(glob).test(path));
}

export function checkNameMatches(pattern, name) {
  const normalise = text => text.replace(/\s+/g, " ").trim();
  const escaped = normalise(pattern).split("*").map(part => part.replace(/[.+?^${}()|[\]\\]/g, "\\$&"));
  const wildcards = escaped.join(".*").replaceAll(" .* ", " (?:.* )?");
  return new RegExp(`^${wildcards}$`).test(normalise(name));
}

export function areasOf(file, map) {
  return Object.entries(map.areas || {})
    .filter(([, area]) => matchesAny(file, area.paths) && !matchesAny(file, area.except))
    .map(([name]) => name);
}

function knownToMap(file, map) {
  return Object.values(map.areas || {}).some(area => matchesAny(file, area.paths));
}

export function overrideFrom(body) {
  const match = OVERRIDE_LINE.exec(String(body || ""));
  if (!match) return null;
  const words = match[1].split(/\s+/);
  if (words.some(word => word.toLowerCase() === "all")) return { all: true, add: [], remove: [] };
  return {
    all: false,
    add: words.filter(word => word.startsWith("+")).map(word => word.slice(1)),
    remove: words.filter(word => word.startsWith("-")).map(word => word.slice(1)),
  };
}

function addReason(reasons, check, reason) {
  if (!reasons.has(check)) reasons.set(check, []);
  reasons.get(check).push(reason);
}

function areaReasons(files, map) {
  const areas = {};
  const unmatched = [];
  const everythingFiles = files.filter(file => matchesAny(file, map.everything));
  for (const file of files) {
    const names = areasOf(file, map);
    for (const name of names) (areas[name] ||= []).push(file);
    if (!names.length && !knownToMap(file, map) && !everythingFiles.includes(file)) unmatched.push(file);
  }
  return { areas, unmatched, everythingFiles };
}

function turnOnEverything(reasons, map, why) {
  for (const [name, area] of Object.entries(map.areas || {})) {
    for (const check of area.checks || []) addReason(reasons, check, { area: name, why });
  }
}

function applyOverride(reasons, override, map) {
  for (const name of override.add) {
    for (const check of map.areas?.[name]?.checks || []) addReason(reasons, check, { area: name, why: "CI: +" + name });
  }
  for (const name of override.remove) {
    for (const check of map.areas?.[name]?.checks || []) reasons.delete(check);
  }
}

export function planChecks({ files, body, benchGates = [] }, map = loadMap()) {
  const override = overrideFrom(body);
  const { areas, unmatched, everythingFiles } = areaReasons(files, map);
  const reasons = new Map();
  for (const check of map.always || []) addReason(reasons, check, { area: "always", why: "every pull request" });
  for (const [name, hits] of Object.entries(areas)) {
    for (const check of map.areas[name].checks || []) addReason(reasons, check, { area: name, files: hits });
  }
  for (const gate of benchGates) {
    for (const check of map.bench_gates?.[gate] || []) addReason(reasons, check, { area: "bench size", why: `gate ${gate}` });
  }
  const everything = everythingFiles.length > 0 || unmatched.length > 0 || Boolean(override?.all);
  if (everythingFiles.length) turnOnEverything(reasons, map, `CI files changed: ${everythingFiles.slice(0, WHY_FILES_SHOWN).join(", ")}`);
  if (unmatched.length) turnOnEverything(reasons, map, `not in the map: ${unmatched.slice(0, WHY_FILES_SHOWN).join(", ")}`);
  if (override?.all) turnOnEverything(reasons, map, "CI: all");
  if (override && !override.all) applyOverride(reasons, override, map);
  const checks = [...reasons].map(([name, why]) => ({ name, why })).sort((a, b) => a.name.localeCompare(b.name));
  return { files: files.length, everything, override, unmatched, areas, checks };
}

export function plannedFor(plan, pattern) {
  return plan.checks.some(check => check.name === pattern || checkNameMatches(pattern, check.name) || checkNameMatches(check.name, pattern));
}

export function outputLines(plan, wanted) {
  return wanted.map(({ name, pattern }) => `${name}=${plannedFor(plan, pattern)}`);
}

function describeReason(reason) {
  if (reason.files) {
    const shown = reason.files.slice(0, WHY_FILES_SHOWN).map(file => `\`${file}\``).join(", ");
    const more = reason.files.length > WHY_FILES_SHOWN ? ` and ${reason.files.length - WHY_FILES_SHOWN} more` : "";
    return `${reason.area}: ${shown}${more}`;
  }
  return `${reason.area}: ${reason.why}`;
}

export function summaryMarkdown(plan, bench) {
  const lines = ["## Planned checks", ""];
  if (bench) lines.push(`Bench size: ${bench.size}${bench.gates?.length ? ` (gates: ${bench.gates.join(", ")})` : ""}.`, "");
  if (plan.everything) lines.push("Every area is on for this change.", "");
  if (plan.unmatched.length) lines.push(`Files not in .github/ci-map.yml: ${plan.unmatched.map(file => `\`${file}\``).join(", ")}.`, "");
  lines.push(`${plan.checks.length} checks from ${plan.files} changed files.`, "", "| Check | Why |", "|---|---|");
  for (const check of plan.checks) {
    const unique = [...new Set(check.why.map(describeReason))];
    const shown = unique.slice(0, WHY_FILES_SHOWN).join("<br>");
    lines.push(`| ${check.name} | ${shown}${unique.length > WHY_FILES_SHOWN ? "<br>..." : ""} |`);
  }
  return lines.join("\n") + "\n";
}

export function changedFiles(base, head) {
  const output = execFileSync("git", ["diff", "--name-only", `${base}...${head}`], { cwd: REPO_ROOT, encoding: "utf8" });
  return output.split("\n").map(line => line.trim()).filter(Boolean);
}

export function benchSize({ files, title, body }, script = BENCH_SIZE_SCRIPT) {
  if (!existsSync(script)) return null;
  const args = [script, "--json", "--files", files.join(","), "--title", title || "", "--body", body || ""];
  const env = { ...process.env, GITHUB_OUTPUT: "", GITHUB_STEP_SUMMARY: "", GITHUB_EVENT_PATH: "" };
  const result = JSON.parse(execFileSync(process.execPath, args, { encoding: "utf8", env }));
  return { size: result.size, gates: result.gates };
}

function pullRequestFacts() {
  const path = process.env.GITHUB_EVENT_PATH;
  if (!path || !existsSync(path)) return {};
  const pr = JSON.parse(readFileSync(path, "utf8")).pull_request;
  if (!pr) return {};
  return { number: pr.number, title: pr.title, body: pr.body, base: pr.base.sha, head: pr.head.sha };
}

function wantedOutput(text) {
  const at = text.indexOf("=");
  if (at < 1) throw new Error(`--outputs needs name=check, got ${text}`);
  return { name: text.slice(0, at), pattern: text.slice(at + 1) };
}

function options(argv) {
  const out = { outputs: [] };
  const names = { "--base": "base", "--head": "head", "--title": "title", "--body": "body", "--out": "out" };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--outputs") out.outputs.push(wantedOutput(argv[++i]));
    else if (names[argv[i]]) out[names[argv[i]]] = argv[++i];
    else throw new Error(`unknown option ${argv[i]}`);
  }
  return out;
}

function main() {
  const args = { ...pullRequestFacts(), ...options(process.argv.slice(2)) };
  const files = changedFiles(args.base || "origin/main", args.head || "HEAD");
  const bench = benchSize({ files, title: args.title, body: args.body });
  const plan = { pr: args.number ?? null, head: args.head ?? null, bench, ...planChecks({ files, body: args.body, benchGates: bench?.gates || [] }) };
  if (args.out) writeFileSync(args.out, JSON.stringify(plan, null, 2));
  console.log(plan.checks.map(check => check.name).join("\n"));
  const lines = outputLines(plan, args.outputs);
  if (lines.length) console.log(lines.join("\n"));
  if (lines.length && process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, lines.join("\n") + "\n");
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, summaryMarkdown(plan, bench));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
