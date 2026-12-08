import { execSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { BROWSER_CHANNEL, launchBrowser, launchProfile } from "../browser.mjs";
import { serveUi } from "../serve.mjs";
import { FEATURES, STARTS, featurePrsSince, runsOn, uncovered } from "./features.mjs";
import { LAYOUTS, openOn, pickLayouts } from "./layouts.mjs";
import { settle } from "./settle.mjs";
import { plexAccount } from "./plex.mjs";
import { runAtOnce, workerCount } from "./at-once.mjs";
import { mockNames, reachFeature, signInAccount, walk, watchAlerts } from "./reach.mjs";

function options(argv) {
  const opts = { layout: null, feature: null, out: "ux-bench/reach-out", since: null, url: null, profile: null, friend: null, answer: null, twinProfile: null, friendProfile: null, shared: null, sharedVoice: "General", server: null, fresh: false, workers: 1, day: false, help: false };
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
    else if (arg === "--twin-profile") opts.twinProfile = argv[++i];
    else if (arg === "--friend-profile") opts.friendProfile = argv[++i];
    else if (arg === "--shared") opts.shared = argv[++i];
    else if (arg === "--shared-voice") opts.sharedVoice = argv[++i];
    else if (arg === "--server") opts.server = argv[++i];
    else if (arg === "--fresh") opts.fresh = true;
    else if (arg === "--day") opts.day = true;
    else if (arg === "--workers") opts.workers = workerCount(argv[++i]);
    else throw new Error(`unknown option ${arg}`);
  }
  return opts;
}

async function dayPicture(page) {
  try {
    await page.evaluate(() => {
      const select = document.getElementById("theme-select");
      select.value = "light";
      select.dispatchEvent(new Event("change"));
    });
    await page.waitForFunction(() => document.documentElement.dataset.theme === "light", null, { timeout: 5000 });
    await settle(page);
    return await page.screenshot();
  } catch {
    return null;
  }
}

const MEDIA = ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--auto-select-desktop-capture-source=Entire screen", "--auto-accept-this-tab-capture"];

async function openApp(page, url, layout) {
  await page.goto(`${url}${layout.query ? `${url.includes("?") ? "&" : "?"}${layout.query}` : ""}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && document.getElementById("startup") && document.getElementById("startup").classList.contains("hidden"), null, { timeout: 180000 });
  page.uxOpening = await settle(page);
  const notice = page.locator("#privacy-notice-done");
  if (await notice.isVisible().catch(() => false)) await notice.click().catch(() => {});
}

async function openReal(opts, layout, profile = opts.profile) {
  const touch = layout.touch ? { hasTouch: true, isMobile: true } : {};
  const context = await launchProfile(resolve(profile), { viewport: layout.viewport, ...touch, locale: "en-US", args: MEDIA });
  const page = context.pages()[0] || await context.newPage();
  page.uxEngine = "chromium";
  page.uxCdp = null;
  await page.addInitScript(() => { window.__uxActivity = []; });
  await context.grantPermissions(["notifications"], { origin: new URL(opts.url).origin }).catch(() => {});
  await watchAlerts(page);
  await openApp(page, opts.url, layout);
  return page;
}

async function openFresh(opts) {
  const layout = LAYOUTS.desktop;
  const context = await launchProfile(mkdtempSync(join(tmpdir(), "reach-fresh-")), { viewport: layout.viewport, locale: "en-US", args: MEDIA });
  const page = context.pages()[0] || await context.newPage();
  page.uxEngine = "chromium";
  page.uxCdp = null;
  await page.addInitScript(() => { window.__uxActivity = []; });
  await context.grantPermissions(["notifications"], { origin: new URL(opts.url).origin }).catch(() => {});
  await watchAlerts(page);
  await page.goto(opts.url);
  return page;
}

async function openPartners(opts) {
  const partners = {};
  if (!opts.url) return partners;
  if (opts.twinProfile) partners.twin = { page: await openReal(opts, LAYOUTS.desktop, opts.twinProfile), layout: LAYOUTS.desktop, open: () => openReal(opts, LAYOUTS.desktop, opts.twinProfile) };
  if (opts.friendProfile) partners.friend = { page: await openReal(opts, LAYOUTS.desktop, opts.friendProfile), layout: LAYOUTS.desktop, open: () => openReal(opts, LAYOUTS.desktop, opts.friendProfile) };
  if (opts.fresh && signInAccount()) partners.fresh = { page: null, layout: LAYOUTS.desktop, fresh: true, open: () => openFresh(opts) };
  return partners;
}

function haves(opts) {
  return [!opts.url && "mock", opts.url && "web", opts.url && plexAccount() && "plex", opts.url && opts.twinProfile && "twin", opts.url && opts.friendProfile && "friend", opts.url && opts.friendProfile && opts.shared && "shared", opts.url && opts.fresh && signInAccount() && "fresh"].filter(Boolean);
}

const KIND_TEXT = {
  "not-quiet": "a toast, notification or sound came up (listed below)",
  "unread-shown": "an unread mark showed (listed below)",
  "not-unread": "no unread mark showed",
  "no-account": "no bench account to sign in with (BENCH_SIGNIN_EMAIL, BENCH_SIGNIN_PASSWORD)",
  "no-sign-in-form": "the sign-in form did not show",
  "needs-code": "sign-in asked for a two-step code and BENCH_SIGNIN_TOTP_SECRET is not set",
  "code-refused": "sign-in did not finish after the two-step code",
  "not-signed-in": "sign-in did not finish",
};

const escape = text => String(text).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function report(rows, missing, manual, staging = []) {
  const failed = rows.filter(row => !row.ok);
  const troubled = rows.filter(row => row.ok && row.problems.length);
  const head = failed.length || troubled.length || missing.length ? `${failed.length} of ${rows.length} feature checks could not be used to the end, ${troubled.length} worked with something covered or overlapping` : `All ${rows.length} feature checks were used to the end with nothing covered`;
  const problemList = row => row.problems.length ? `<ul>${row.problems.map(item => `<li>${escape(item.what)} (after ${escape(item.at)})</li>`).join("")}</ul>` : "";
  const cards = failed.map(row => `<section><h2>${escape(row.feature)} on ${escape(row.layout)}</h2><p>${escape(row.about)}</p><p><b>Stopped at step ${row.index + 1}:</b> ${escape(row.step)} (${KIND_TEXT[row.kind] || (row.kind === "nothing-to-tap" ? "nothing on screen with that name" : row.kind === "dead-tap" ? "the tap changed nothing" : row.kind === "needs-partner" ? "no second device or friend for this step" : row.kind === "still-shown" ? "still on screen" : row.kind === "icon-broken" ? "an icon did not load or draw" : row.kind === "plex-sign-in" ? "Plex sign-in did not go through" : row.kind === "not-playing" ? "no video playing" : row.kind === "crashed" ? "the check itself crashed" : "not on screen")}${row.partner ? `, picture from the ${row.partner === "twin" ? "other device" : row.partner === "fresh" ? "fresh web session" : "friend's device"}` : ""}), while ${escape(row.during)}.</p>${problemList(row)}<p class="names">On screen: ${escape((row.onScreen || []).join(" · "))}</p><img src="${escape(row.picture)}" alt=""></section>`).join("\n")
    + troubled.map(row => `<section><h2>${escape(row.feature)} on ${escape(row.layout)}: works, but something is covered</h2><p>${escape(row.about)}</p>${problemList(row)}<img src="${escape(row.picture)}" alt=""></section>`).join("\n");
  const table = rows.map(row => `<tr><td>${escape(row.feature)}</td><td>${escape(row.layout)}</td><td class="${row.ok && !row.problems.length ? "ok" : "bad"}">${!row.ok ? `stopped at ${escape(row.step)}` : row.problems.length ? `${row.problems.length} covered or overlapping` : "used to the end"}</td><td><a href="${escape(row.picture)}">last screen</a></td></tr>`).join("\n");
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Feature reach</title><style>
:root{--bg:#f6f7fb;--fg:#16182a;--muted:#5b6078;--card:#fff;--line:#dfe2ee;--bad:#b3261e;--ok:#1d7a46}
@media (prefers-color-scheme: dark){:root{--bg:#12142a;--fg:#e8eaf6;--muted:#a3a8c3;--card:#1b1e3a;--line:#2c3058;--bad:#ff8a80;--ok:#7dd3a0}}
body{margin:0;padding:16px;background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,sans-serif}main{max-width:1100px;margin:auto}
section{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:16px;margin:16px 0}img{max-width:100%;border:1px solid var(--line);border-radius:8px}
.names{color:var(--muted);font-size:13px}table{border-collapse:collapse;width:100%}td{border-bottom:1px solid var(--line);padding:6px 8px}.ok{color:var(--ok)}.bad{color:var(--bad)}
</style></head><body><main><h1>${escape(head)}</h1>
<p class="names">Browser: ${escape(BROWSER_CHANNEL || "Chromium")}</p>
${missing.length ? `<section><h2>Features with no reach check</h2><p>These feature PRs in this release have no entry in ux-bench/features.mjs: ${missing.map(pr => `#${pr}`).join(", ")}</p></section>` : ""}
${cards}
${staging.length ? `<section><h2>Run only against staging with a partner</h2><p>These need the real web client and a second signed-in device or a friend (--url, --twin-profile, --friend-profile, --shared), so this run skipped them:</p><ul>${staging.map(feature => `<li>${escape(feature.about)} (${feature.prs.map(pr => `#${pr}`).join(", ")})</li>`).join("")}</ul></section>` : ""}
<section><h2>Checked by a person on a real device</h2><ul>${manual.map(feature => `<li>${escape(feature.about)} (${feature.prs.map(pr => `#${pr}`).join(", ")}): ${escape(feature.manual)}</li>`).join("")}</ul></section>
<section><h2>Every check</h2><table>${table}</table></section></main></body></html>`;
}

async function run() {
  const opts = options(process.argv.slice(2));
  if (opts.help) {
    console.log("node ux-bench/reach-run.mjs [--layout iphone,desktop] [--feature activity-channel] [--since v1.2.0] [--out DIR] [--workers N, browser build only] [--url https://web-client --profile DIR --friend NAME --answer CMD] [--twin-profile DIR] [--friend-profile DIR --shared SERVER --shared-voice CHANNEL] [--fresh, with BENCH_SIGNIN_EMAIL and BENCH_SIGNIN_PASSWORD for the --profile account] [--day, also keep each last screen in Day]");
    return 0;
  }
  const out = resolve(opts.out);
  mkdirSync(out, { recursive: true });
  const wanted = opts.feature ? opts.feature.split(",") : null;
  const features = FEATURES.filter(feature => !wanted || wanted.includes(feature.id));
  const missing = opts.since ? uncovered(featurePrsSince(opts.since)) : [];
  if (opts.url && (!opts.profile || !opts.friend)) throw new Error("a real web client needs --profile (a signed-in browser profile folder) and --friend");
  if (opts.url && opts.workers > 1) throw new Error("--workers is for the browser build only; the real web client runs one check at a time on one account");
  const have = haves(opts);
  const checks = pickLayouts(opts.layout).flatMap(([layoutName, layout]) => features.filter(feature => runsOn(feature, layoutName, layout, have)).map(feature => ({ layoutName, layout, feature })));
  const ui = opts.url ? null : await serveUi();
  const browser = opts.url ? null : await launchBrowser({ args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream"] });
  const stamp = new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "");
  const real = { server: opts.server || `Reach ${stamp}`, made: Boolean(opts.server) };
  const partners = await openPartners(opts);
  const checkOne = async ({ layoutName, layout, feature }) => {
    let page = null;
    let result;
    try {
      page = opts.url ? await openReal(opts, layout) : await openOn(browser, ui.url, layout);
      if (!opts.url) await watchAlerts(page);
      const serverName = opts.url && feature.ownServer ? `${real.server}-${(real.own = (real.own || 0) + 1)}` : real.server;
      const names = opts.url ? { ...(await mockNames(page, serverName)), friend: opts.friend, shared: opts.shared, sharedVoice: opts.sharedVoice } : await mockNames(page, "Reach Test");
      for (const partner of Object.values(partners)) {
        if (partner.fresh) continue;
        if (!partner.page) partner.page = await partner.open();
        else await openApp(partner.page, opts.url, partner.layout);
      }
      const answer = partners.friend ? async () => walk(partners.friend.page, partners.friend.layout, [{ tap: "Accept", within: 20000 }], names) : opts.answer ? async () => execSync(opts.answer, { stdio: "inherit" }) : undefined;
      let shown = feature;
      if (opts.url && feature.start === "new-server" && real.made && !feature.ownServer) {
        const back = await walk(page, layout, layout.phone ? STARTS["open-server"].phone : STARTS["open-server"].wide, names, { answer, partners });
        shown = back.ok ? { ...feature, start: null } : feature;
      }
      result = await reachFeature(page, layout, shown, names, { answer, partners });
      if (opts.url && feature.start === "new-server" && result.ok && !feature.ownServer) real.made = true;
    } catch (error) {
      result = { ok: false, index: 0, step: "running the check", kind: "crashed", during: String(error && error.message || error).split("\n")[0], onScreen: [], shot: page ? await page.screenshot().catch(() => Buffer.alloc(0)) : Buffer.alloc(0) };
    }
    const row = { feature: feature.id, prs: feature.prs, about: feature.about, layout: layoutName, ...result, problems: result.problems || [], ...(page && page.uxOpening ? { opening: page.uxOpening } : {}) };
    row.picture = `${layoutName}__${feature.id}.png`;
    writeFileSync(join(out, row.picture), result.shot);
    if (opts.day && row.ok && page) {
      const day = await dayPicture(page);
      if (day) {
        row.dayPicture = `${layoutName}__${feature.id}__day.png`;
        writeFileSync(join(out, row.dayPicture), day);
      }
    }
    delete row.shot;
    console.log(`${!row.ok ? "FAIL" : row.problems.length ? "BAD " : "ok  "} ${layoutName}/${feature.id}${row.ok ? "" : `: stopped at ${row.step}`}`);
    for (const item of row.problems) console.log(`       ${item.kind}: ${item.what} (at ${item.at})`);
    if (row.opening && row.opening.longestStallMs >= 5000) console.log(`       slow-open: the page stopped answering for up to ${Math.round(row.opening.longestStallMs / 1000)} s while it opened, and settled after ${Math.round(row.opening.settledMs / 1000)} s`);
    if (page) await page.context().close().catch(() => {});
    if (partners.fresh && partners.fresh.page) {
      await partners.fresh.page.context().close().catch(() => {});
      partners.fresh.page = null;
    }
    return row;
  };
  let rows;
  try {
    rows = await runAtOnce(checks, opts.workers, checkOne);
  } finally {
    for (const partner of Object.values(partners)) if (partner.page) await partner.page.context().close().catch(() => {});
    if (browser) await browser.close();
    if (ui) await ui.close();
  }
  const manual = features.filter(feature => feature.manual);
  const staging = features.filter(feature => !feature.manual && !(feature.needs || []).includes("mock") && (feature.needs || []).some(need => !have.includes(need)));
  writeFileSync(join(out, "index.html"), report(rows, missing, manual, staging));
  writeFileSync(join(out, "results.json"), JSON.stringify({ browser: BROWSER_CHANNEL || "chromium", rows, missing }, null, 2));
  for (const pr of missing) console.log(`MISSING feature PR #${pr} has no reach check`);
  console.log(`report: ${join(out, "index.html")}`);
  return rows.some(row => !row.ok || row.problems.length) || missing.length ? 1 : 0;
}

run().then(code => process.exit(code), error => { console.error(error); process.exit(2); });
