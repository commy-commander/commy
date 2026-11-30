import { chromium } from "playwright";
import { execSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { serveUi } from "../serve.mjs";
import { FEATURES, STARTS, featurePrsSince, runsOn, uncovered } from "./features.mjs";
import { openOn, pickLayouts } from "./layouts.mjs";
import { mockNames, reachFeature, walk } from "./reach.mjs";

function options(argv) {
  const opts = { layout: null, feature: null, out: "ux-bench/reach-out", since: null, url: null, profile: null, friend: null, answer: null, help: false };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--help" || arg === "-h") opts.help = true;
    else if (arg === "--layout") opts.layout = argv[++i];
    else if (arg === "--feature") opts.feature = argv[++i];
    else if (arg === "--out") opts.out = argv[++i];
    else if (arg === "--since") opts.since = argv[++i];
    else if (arg === "--url") opts.url = argv[++i];
    else if (arg === "--profile") opts.profile = argv[++i];
    else if (arg === "--friend") opts.friend = argv[++i];
    else if (arg === "--answer") opts.answer = argv[++i];
    else throw new Error(`unknown option ${arg}`);
  }
  return opts;
}

async function openReal(opts, layout) {
  const touch = layout.touch ? { hasTouch: true, isMobile: true } : {};
  const context = await chromium.launchPersistentContext(resolve(opts.profile), { viewport: layout.viewport, ...touch, locale: "en-US" });
  const page = context.pages()[0] || await context.newPage();
  page.uxEngine = "chromium";
  page.uxCdp = null;
  await page.addInitScript(() => { window.__uxActivity = []; });
  await page.goto(`${opts.url}${layout.query ? `${opts.url.includes("?") ? "&" : "?"}${layout.query}` : ""}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && document.getElementById("startup") && document.getElementById("startup").classList.contains("hidden"), null, { timeout: 60000 });
  await page.waitForTimeout(1500);
  return page;
}

const escape = text => String(text).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function report(rows, missing, manual) {
  const failed = rows.filter(row => !row.ok);
  const head = failed.length || missing.length ? `${failed.length} of ${rows.length} feature checks could not reach the feature` : `All ${rows.length} feature checks reached their feature`;
  const cards = failed.map(row => `<section><h2>${escape(row.feature)} on ${escape(row.layout)}</h2><p>${escape(row.about)}</p><p><b>Stopped at step ${row.index + 1}:</b> ${escape(row.step)} (${row.kind === "nothing-to-tap" ? "nothing on screen with that name" : row.kind === "dead-tap" ? "the tap changed nothing" : "not on screen"}), while ${escape(row.during)}.</p><p class="names">On screen: ${escape(row.onScreen.join(" · "))}</p><img src="${escape(row.picture)}" alt=""></section>`).join("\n");
  const table = rows.map(row => `<tr><td>${escape(row.feature)}</td><td>${escape(row.layout)}</td><td class="${row.ok ? "ok" : "bad"}">${row.ok ? "reached" : `stopped at ${escape(row.step)}`}</td></tr>`).join("\n");
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Feature reach</title><style>
:root{--bg:#f6f7fb;--fg:#16182a;--muted:#5b6078;--card:#fff;--line:#dfe2ee;--bad:#b3261e;--ok:#1d7a46}
@media (prefers-color-scheme: dark){:root{--bg:#12142a;--fg:#e8eaf6;--muted:#a3a8c3;--card:#1b1e3a;--line:#2c3058;--bad:#ff8a80;--ok:#7dd3a0}}
body{margin:0;padding:16px;background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,sans-serif}main{max-width:1100px;margin:auto}
section{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:16px;margin:16px 0}img{max-width:100%;border:1px solid var(--line);border-radius:8px}
.names{color:var(--muted);font-size:13px}table{border-collapse:collapse;width:100%}td{border-bottom:1px solid var(--line);padding:6px 8px}.ok{color:var(--ok)}.bad{color:var(--bad)}
</style></head><body><main><h1>${escape(head)}</h1>
${missing.length ? `<section><h2>Features with no reach check</h2><p>These feature PRs in this release have no entry in ux-bench/features.mjs: ${missing.map(pr => `#${pr}`).join(", ")}</p></section>` : ""}
${cards}
<section><h2>Checked by a person on a real device</h2><ul>${manual.map(feature => `<li>${escape(feature.about)} (${feature.prs.map(pr => `#${pr}`).join(", ")}): ${escape(feature.manual)}</li>`).join("")}</ul></section>
<section><h2>Every check</h2><table>${table}</table></section></main></body></html>`;
}

async function run() {
  const opts = options(process.argv.slice(2));
  if (opts.help) {
    console.log("node ux-bench/reach-run.mjs [--layout iphone,desktop] [--feature activity-channel] [--since v1.2.0] [--out DIR] [--url https://web-client --profile DIR --friend NAME --answer CMD]");
    return 0;
  }
  const out = resolve(opts.out);
  mkdirSync(out, { recursive: true });
  const wanted = opts.feature ? opts.feature.split(",") : null;
  const features = FEATURES.filter(feature => !wanted || wanted.includes(feature.id));
  const missing = opts.since ? uncovered(featurePrsSince(opts.since)) : [];
  if (opts.url && (!opts.profile || !opts.friend)) throw new Error("a real web client needs --profile (a signed-in browser profile folder) and --friend");
  const ui = opts.url ? null : await serveUi();
  const browser = opts.url ? null : await chromium.launch();
  const stamp = new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "");
  const real = { server: `Reach ${stamp}`, made: false };
  const rows = [];
  try {
    for (const [layoutName, layout] of pickLayouts(opts.layout)) {
      for (const feature of features.filter(feature => runsOn(feature, layoutName, layout))) {
        const page = opts.url ? await openReal(opts, layout) : await openOn(browser, ui.url, layout);
        const names = opts.url ? { ...(await mockNames(page, real.server)), friend: opts.friend } : await mockNames(page, "Reach Test");
        const answer = opts.answer ? async () => execSync(opts.answer, { stdio: "inherit" }) : undefined;
        let shown = feature;
        if (opts.url && feature.start === "new-server" && real.made) {
          const back = await walk(page, layout, layout.phone ? STARTS["open-server"].phone : STARTS["open-server"].wide, names, { answer });
          shown = back.ok ? { ...feature, start: null } : feature;
        }
        const result = await reachFeature(page, layout, shown, names, { answer });
        if (opts.url && feature.start === "new-server" && result.ok) real.made = true;
        const row = { feature: feature.id, about: feature.about, layout: layoutName, ...result };
        if (!result.ok) {
          row.picture = `${layoutName}__${feature.id}.png`;
          writeFileSync(join(out, row.picture), result.shot);
          delete row.shot;
        }
        rows.push(row);
        console.log(`${row.ok ? "ok  " : "FAIL"} ${layoutName}/${feature.id}${row.ok ? "" : `: stopped at ${row.step}`}`);
        await page.context().close();
      }
    }
  } finally {
    if (browser) await browser.close();
    if (ui) await ui.close();
  }
  const manual = features.filter(feature => feature.manual);
  writeFileSync(join(out, "index.html"), report(rows, missing, manual));
  writeFileSync(join(out, "results.json"), JSON.stringify({ rows, missing }, null, 2));
  for (const pr of missing) console.log(`MISSING feature PR #${pr} has no reach check`);
  console.log(`report: ${join(out, "index.html")}`);
  return rows.some(row => !row.ok) || missing.length ? 1 : 0;
}

run().then(code => process.exit(code), error => { console.error(error); process.exit(2); });
