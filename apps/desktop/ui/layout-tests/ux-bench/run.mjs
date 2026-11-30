import { chromium, webkit, firefox } from "playwright";
import { mkdir, readFile, writeFile, copyFile, rm } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { serveUi } from "../serve.mjs";
import { settle } from "../sweep.mjs";
import { pickLayouts, openOn, screenshotOf } from "./layouts.mjs";
import { pickFlows } from "./flows.mjs";
import { controlsOverlap, textOnEdges, textUnderControls, tapTargets, layers, layerTexts, offScreen, acrossFold, keyboardCover, focusFirstSheetField } from "./screen-checks.mjs";
import { pixelPage, compareShots, blendingLayers, faintTexts, CHANGED_SHARE } from "./pixels.mjs";
import { centerOf, realTap, swipeConflicts, tapAt } from "./touch.mjs";
import { writeReport } from "./report.mjs";

const HERE = fileURLToPath(new URL(".", import.meta.url));

function options(argv) {
  const out = { approve: false, jobs: 4, browser: "chromium", baselines: join(HERE, "baselines"), out: join(HERE, "out") };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--approve") out.approve = true;
    else if (arg === "--layout") out.layout = argv[++i];
    else if (arg === "--flow") out.flow = argv[++i];
    else if (arg === "--baselines") out.baselines = resolve(argv[++i]);
    else if (arg === "--out") out.out = resolve(argv[++i]);
    else if (arg === "--browser") out.browser = argv[++i];
    else if (arg === "--jobs") out.jobs = Math.max(1, Number(argv[++i]) || 1);
    else if (arg === "--help") out.help = true;
    else throw new Error(`unknown option ${arg}`);
  }
  return out;
}

const SERIOUS = new Set(["keyboard-cover", "overlap", "off-screen", "across-fold", "text-on-edge", "text-under", "wrong-target", "tiny-target", "dead-tap", "unreachable", "swipe-tap", "swipe-stuck", "layer-blend", "faint-text", "page-error", "step-failed"]);

function slug(text) {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
}

async function readJson(path, fallback) {
  try {
    return JSON.parse(await readFile(path, "utf8"));
  } catch {
    return fallback;
  }
}

function makeGo(page, layout, findings) {
  return {
    page,
    layout,
    async tap(label, selectors, { expect, press, optional } = {}) {
      for (const selector of selectors) {
        const locator = page.locator(selector).filter({ visible: true }).first();
        if (await locator.count() === 0) continue;
        const before = await page.evaluate(() => window.__uxActivity.length);
        findings.push(...await realTap(page, layout, locator, label, press));
        if (expect) {
          const activity = await page.evaluate(from => window.__uxActivity.slice(from), before);
          if (!activity.includes(expect)) findings.push({ kind: "dead-tap", what: `tapping "${label}" did not ${expect === "clipboard" ? "copy anything" : `start ${expect}`}` });
        }
        await settle(page, 300);
        return true;
      }
      if (optional) return false;
      findings.push({ kind: "unreachable", what: `no "${label}" to tap on this layout` });
    },
  };
}

async function checkScreen(page, pixels, layout, step, shot) {
  const found = [];
  found.push(...await controlsOverlap(page));
  found.push(...await textOnEdges(page));
  found.push(...await textUnderControls(page));
  found.push(...await offScreen(page));
  if (page.uxEngine === "chromium") found.push(...await acrossFold(page, layout.hinge));
  if (layout.touch) found.push(...await tapTargets(page, layout.minTarget));
  const shownLayers = await layers(page);
  found.push(...await blendingLayers(pixels, shot, shownLayers));
  found.push(...await faintTexts(pixels, shot, await layerTexts(page, shownLayers)));
  if (step.swipe) found.push(...await swipeConflicts(page, layout));
  found.push(...await keyboardCover(page));
  return [...new Map(found.map(item => [`${item.kind}|${item.what}`, item])).values()];
}

async function run() {
  const opts = options(process.argv.slice(2));
  if (opts.help) {
    console.log("node ux-bench/run.mjs [--layout iphone,duo] [--flow chat,rules-card] [--browser chromium|webkit|firefox] [--jobs 4] [--approve] [--baselines DIR] [--out DIR]");
    return 0;
  }
  const layouts = pickLayouts(opts.layout);
  const flows = pickFlows(opts.flow);
  await rm(opts.out, { recursive: true, force: true });
  await mkdir(opts.out, { recursive: true });
  const ui = await serveUi();
  const engines = { chromium, webkit, firefox };
  if (!engines[opts.browser]) throw new Error(`unknown browser ${opts.browser}; known: ${Object.keys(engines).join(", ")}`);
  const browser = await engines[opts.browser].launch();
  const shown = name => opts.browser === "chromium" ? name : `${name}@${opts.browser}`;
  const helper = opts.browser === "chromium" ? browser : await chromium.launch();
  const pixels = await pixelPage(helper);
  const results = [];
  const runLayout = async (layoutName, layout) => {
      for (const [flowName, flow] of flows) {
        const page = await openOn(browser, ui.url, layout, opts.browser);
        const screens = [];
        for (const step of flow.steps) {
          if (step.only === "phone" && !layout.phone) continue;
          screens.push(step);
          if (layout.keyboard) screens.push({ name: `${step.name} keyboard`, keyboardOf: step });
        }
        for (const step of screens) {
          const key = `${shown(layoutName)}/${flowName}/${slug(step.name)}`;
          const findings = [];
          const go = makeGo(page, layout, findings);
          if (step.keyboardOf) {
            const field = page.uxEngine === "chromium" ? await focusFirstSheetField(page) : null;
            if (!field) continue;
            await tapAt(page, layout, await centerOf(page.locator("[data-ux-field]")));
            await settle(page, 700);
          }
          try {
            if (!step.keyboardOf) await step.run(go);
            await settle(page, 300);
          } catch (error) {
            findings.push({ kind: "step-failed", what: error.message.split("\n")[0] });
          }
          const shot = await screenshotOf(page);
          findings.push(...await checkScreen(page, pixels, layout, step, shot).catch(error => [{ kind: "step-failed", what: `checks: ${error.message.split("\n")[0]}` }]));
          findings.push(...page.uxErrors.splice(0).map(message => ({ kind: "page-error", what: message.slice(0, 160) })));
          const dir = join(opts.baselines, shown(layoutName), flowName);
          const basePng = join(dir, `${slug(step.name)}.png`);
          const baseJson = join(dir, `${slug(step.name)}.json`);
          const known = new Set((await readJson(baseJson, { findings: [] })).findings.map(item => `${item.kind}|${item.what}`));
          for (const item of findings) item.known = known.has(`${item.kind}|${item.what}`);
          let compare = { status: "new" };
          if (existsSync(basePng)) {
            const diff = await compareShots(pixels, shot, await readFile(basePng));
            compare = { status: diff.share > CHANGED_SHARE ? "changed" : "same", share: diff.share };
            if (diff.diff && compare.status === "changed") await writeFile(join(opts.out, `${key.replaceAll("/", "__")}.diff.png`), Buffer.from(diff.diff, "base64"));
            if (compare.status === "changed") await copyFile(basePng, join(opts.out, `${key.replaceAll("/", "__")}.base.png`));
          }
          await writeFile(join(opts.out, `${key.replaceAll("/", "__")}.png`), shot);
          if (opts.approve) {
            await mkdir(dir, { recursive: true });
            await writeFile(basePng, shot);
            await writeFile(baseJson, JSON.stringify({ findings: findings.map(({ kind, what }) => ({ kind, what })) }, null, 2) + "\n");
          }
          results.push({ key, layout: shown(layoutName), flow: flowName, about: flow.about, step: step.name, findings, compare });
          const fresh = findings.filter(item => !item.known && SERIOUS.has(item.kind)).length;
          console.log([`${fresh ? "FAIL" : "ok  "} ${key} ${compare.status}${fresh ? ` (${fresh} new)` : ""}`, ...findings.filter(item => !item.known).map(item => `       ${item.kind}: ${item.what}`)].join("\n"));
          if (step.keyboardOf) {
            await page.evaluate(() => document.activeElement && document.activeElement.blur && document.activeElement.blur());
            await settle(page, 400);
          }
        }
        await page.context().close();
      }
  };
  try {
    const queue = [...layouts];
    await Promise.all(Array.from({ length: Math.min(opts.jobs, queue.length) }, async () => {
      while (queue.length) {
        const [layoutName, layout] = queue.shift();
        await runLayout(layoutName, layout);
      }
    }));
  } finally {
    if (helper !== browser) await helper.close();
    await browser.close();
    await ui.close();
  }
  const order = layouts.map(([name]) => shown(name));
  results.sort((a, b) => order.indexOf(a.layout) - order.indexOf(b.layout));
  await writeReport(opts.out, results, { approved: opts.approve, serious: SERIOUS });
  console.log(`report: ${join(opts.out, "index.html")}`);
  const failing = results.filter(result => result.compare.status === "changed" || result.findings.some(item => !item.known && SERIOUS.has(item.kind)));
  return opts.approve || failing.length === 0 ? 0 : 1;
}

process.exitCode = await run();
