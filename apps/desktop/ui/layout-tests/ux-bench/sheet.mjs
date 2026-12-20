import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const GROUPS = [
  ["Phones", ["iphone", "android"]],
  ["Tablets", ["duo", "ipad", "androidTablet"]],
  ["Desktop and web", ["desktop", "desktopNarrow", "web"]],
];
const RULES = [
  "01 Touch targets", "02 Touch, not hover", "03 Phone patterns", "04 Keyboard", "05 Fit", "06 Four keys", "07 Reach",
  "08 Gestures", "09 Guide values only", "10 Readable", "11 Steady", "12 No network words", "13 No flash",
];
const REVIEWED = /^\s*design review:\s*passed\b/im;

function escape(text) {
  return String(text).replace(/[&<>"]/g, char => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[char]);
}

export function sheetRows(rows) {
  const byFeature = new Map();
  for (const row of rows) {
    const list = byFeature.get(row.feature) || { about: row.about, rows: [] };
    list.rows.push(row);
    byFeature.set(row.feature, list);
  }
  return byFeature;
}

export function sheetHtml(rows) {
  const features = sheetRows(rows);
  const sections = [...features].map(([id, feature]) => {
    const groups = GROUPS.map(([title, layouts]) => {
      const cells = layouts.map(layout => feature.rows.find(row => row.layout === layout)).filter(Boolean).map(row => `<figure><figcaption>${escape(row.layout)}${row.ok ? "" : " (stopped)"}</figcaption><div class="pair"><img src="${escape(row.picture)}" alt="${escape(row.layout)} Night">${row.dayPicture ? `<img src="${escape(row.dayPicture)}" alt="${escape(row.layout)} Day">` : "<p>No Day picture</p>"}</div></figure>`).join("");
      return cells ? `<h3>${title}</h3><div class="row">${cells}</div>` : "";
    }).join("");
    return `<section><h2>${escape(id)}</h2><p>${escape(feature.about)}</p>${groups}</section>`;
  }).join("\n");
  return `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>Design sheet</title><style>
body{font:14px system-ui,sans-serif;margin:24px;background:#f4f5fb;color:#12152b}
section{background:#fff;border-radius:12px;padding:16px 20px;margin:0 0 24px}
.row{display:flex;gap:16px;flex-wrap:wrap}.pair{display:flex;gap:6px}
figure{margin:0}figcaption{font-weight:600;margin:0 0 4px}img{max-height:420px;border:1px solid #ccd;border-radius:6px}
ol{columns:2}
</style></head><body><h1>Design sheet</h1>
<p>Each new screen at the end of its journey, Night on the left and Day on the right. A reviewer who did not build it checks every picture against design guide 2.2 and its rules that are checked (docs/ui-rules.md), and against the closest pattern in the guide. When nothing is wrong, the reviewer adds the line <code>Design review: passed</code> to the PR body.</p>
<ol>${RULES.map(rule => `<li>${escape(rule)}</li>`).join("")}</ol>
${sections || "<p>No journeys ran.</p>"}
</body></html>
`;
}

export function reviewed(body) {
  return REVIEWED.test(String(body || ""));
}

export async function prBody(env = process.env, fetcher = fetch) {
  const pull = eventOf(env)?.pull_request;
  if (!pull) return "";
  return (await liveBody(env, pull.number, fetcher)) ?? (pull.body || "");
}

function eventOf(env) {
  const path = env.GITHUB_EVENT_PATH;
  if (!path || !existsSync(path)) return null;
  return JSON.parse(readFileSync(path, "utf8"));
}

async function liveBody(env, number, fetcher) {
  if (!env.GITHUB_API_URL || !env.GITHUB_REPOSITORY || !env.GITHUB_TOKEN || !number) return null;
  try {
    const answer = await fetcher(`${env.GITHUB_API_URL}/repos/${env.GITHUB_REPOSITORY}/pulls/${number}`, {
      headers: { Authorization: `token ${env.GITHUB_TOKEN}`, Accept: "application/json" },
    });
    if (!answer.ok) return null;
    const pull = await answer.json();
    return typeof pull.body === "string" ? pull.body : null;
  } catch {
    return null;
  }
}

async function main() {
  const [folder, ...flags] = process.argv.slice(2);
  if (!folder) throw new Error("usage: node ux-bench/sheet.mjs <journeys out folder> [--require-review]");
  const { rows } = JSON.parse(readFileSync(join(folder, "results.json"), "utf8"));
  writeFileSync(join(folder, "sheet.html"), sheetHtml(rows));
  console.log(`design sheet: ${join(folder, "sheet.html")}`);
  if (!flags.includes("--require-review")) return;
  const done = reviewed(await prBody());
  const message = done
    ? "The design sheet was reviewed."
    : "This PR adds a screen, so its design sheet (artifact feature-journeys, sheet.html) needs a review by someone who did not build it. When the review finds nothing, add the line \"Design review: passed\" to the PR body and run this job again.";
  console.log(message);
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `## Design sheet\n\n${message}\n`);
  if (!done) process.exitCode = 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
