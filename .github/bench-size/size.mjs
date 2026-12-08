import { appendFileSync, readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const MAP_PATH = fileURLToPath(new URL("sizes.json", import.meta.url));
const GATE_NAMES = ["design", "sheet", "works", "plumbing", "devices", "devices-nightly", "test-first"];
const OVERRIDE = /^\s*bench size:\s*(skip|tweak|fix|feature|plumbing)\b/im;

export function loadMap(path = MAP_PATH) {
  return JSON.parse(readFileSync(path, "utf8"));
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
    } else if (char === "?") {
      pattern += "[^/]";
    } else {
      pattern += char.replace(/[.+^${}()|[\]\\]/g, "\\$&");
    }
  }
  return new RegExp(`^${pattern}$`);
}

export function areaOf(file, map) {
  for (const area of map.areas) {
    if (area.paths.some(glob => globToRegExp(glob).test(file))) return area;
  }
  return { name: "not in the map", kind: map.unmatched };
}

export function changeType(title) {
  const match = /^(\w+)(\([^)]*\))?(!)?:/.exec(String(title || "").trim());
  const type = match ? match[1].toLowerCase() : "";
  if (type === "feat") return "Feature";
  if (type === "fix" || type === "revert") return "Fix";
  if (type === "docs" || type === "test" || type === "ci" || type === "build") return "Skip";
  return "Tweak";
}

export function overrideFrom(body) {
  const match = OVERRIDE.exec(String(body || ""));
  if (!match) return null;
  return match[1][0].toUpperCase() + match[1].slice(1).toLowerCase();
}

function sizeFor(kind, type) {
  if (kind === "skip") return "Skip";
  if (kind === "plumbing") return "Plumbing";
  if (kind === "code") return type === "Feature" ? "Fix" : type;
  return type;
}

function gatesFor(map, kind, type) {
  if (kind === "skip" || type === "Skip") return [];
  const table = map.gates[kind] || {};
  return table[type] || table.Fix || [];
}

function kindUnder(override, kind) {
  if (override && override !== "Plumbing" && kind === "plumbing") return "code";
  return kind;
}

export function pickSize({ files, title, body }, map = loadMap()) {
  const override = overrideFrom(body);
  const titleType = changeType(title);
  const fromTitle = titleType === "Skip" ? "Tweak" : titleType;
  const type = override && override !== "Plumbing" && override !== "Skip" ? override : fromTitle;
  const order = map.sizes;
  const areas = new Map();
  let size = "Skip";
  const gates = new Set();
  for (const file of files) {
    const area = areaOf(file, map);
    const entry = areas.get(area.name) || { kind: area.kind, files: [] };
    entry.files.push(file);
    areas.set(area.name, entry);
    const kind = kindUnder(override, area.kind);
    const fileSize = sizeFor(kind, type);
    if (order.indexOf(fileSize) > order.indexOf(size)) size = fileSize;
    for (const gate of gatesFor(map, kind, type)) gates.add(gate);
  }
  if (override === "Skip") gates.clear();
  if (override === "Plumbing") gates.add("plumbing");
  if (override) size = override;
  const unsure = areas.has("not in the map");
  return { size, gates: GATE_NAMES.filter(gate => gates.has(gate)), override, titleType, unsure, areas: Object.fromEntries(areas) };
}

export function outputLines(result) {
  const lines = [`size=${result.size}`, `gates=${result.gates.join(",")}`];
  for (const gate of GATE_NAMES) lines.push(`${gate.replace(/-/g, "_")}=${result.gates.includes(gate)}`);
  return lines;
}

export function summaryMarkdown(result) {
  const lines = [`## Bench size: ${result.size}`, ""];
  lines.push(result.gates.length ? `Gates: ${result.gates.join(", ")}.` : "No test gates for this change.");
  lines.push(result.override ? `Set by the PR body line "Bench size: ${result.override}".` : `From the title (${result.titleType}) and the files changed.`);
  if (result.unsure) lines.push("Some files are not in .github/bench-size/sizes.json, so they count as Plumbing. Add their folder to the map.");
  lines.push("", "| Area | Kind | Files |", "|---|---|---|");
  for (const [name, area] of Object.entries(result.areas)) lines.push(`| ${name} | ${area.kind} | ${area.files.length} |`);
  return lines.join("\n") + "\n";
}

function changedFiles(base, head) {
  const output = execFileSync("git", ["diff", "--name-only", `${base}...${head}`], { encoding: "utf8" });
  return output.split("\n").map(line => line.trim()).filter(Boolean);
}

function eventFacts() {
  const path = process.env.GITHUB_EVENT_PATH;
  if (!path) return {};
  const event = JSON.parse(readFileSync(path, "utf8"));
  if (event.pull_request) {
    return { title: event.pull_request.title, body: event.pull_request.body, base: event.pull_request.base.sha, head: event.pull_request.head.sha };
  }
  const message = event.head_commit ? event.head_commit.message : "";
  const [title, ...rest] = String(message).split("\n");
  return { title, body: rest.join("\n"), base: event.before, head: event.after };
}

function options(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const next = () => argv[++i];
    if (flag === "--base") out.base = next();
    else if (flag === "--head") out.head = next();
    else if (flag === "--title") out.title = next();
    else if (flag === "--body") out.body = next();
    else if (flag === "--files") out.files = next().split(",").filter(Boolean);
    else if (flag === "--json") out.json = true;
    else throw new Error(`unknown option ${flag}`);
  }
  return out;
}

function main() {
  const args = { ...eventFacts(), ...options(process.argv.slice(2)) };
  const files = args.files || changedFiles(args.base || "origin/main", args.head || "HEAD");
  const result = pickSize({ files, title: args.title, body: args.body });
  if (args.json) console.log(JSON.stringify(result, null, 2));
  else console.log(outputLines(result).join("\n"));
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, outputLines(result).join("\n") + "\n");
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, summaryMarkdown(result));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
