import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { launchBrowser } from "../browser.mjs";
import { serveUi } from "../serve.mjs";
import { LAYOUTS, openOn } from "../ux-bench/layouts.mjs";
import { doubleText, newlyCramped, readCramped } from "./big-text.mjs";
import { staticFindings } from "./css.mjs";
import { compareWithKnown, grouped, knownFrom } from "./known.mjs";
import { spokenNames } from "./names.mjs";
import { ringless, stuckMenus, unreached } from "./keyboard.mjs";
import { inspectSource, keyboardCover } from "./page.mjs";
import { reportMarkdown } from "./report.mjs";
import { SCREENS, screensFor } from "./screens.mjs";

const { DEFAULT_LANGUAGE, availableLanguages } = createRequire(import.meta.url)("../../scripts/i18n.js");
const EVERY_OTHER_LANGUAGE = "others";

const HERE = new URL("./", import.meta.url);
const UI_ROOT = new URL("../../", import.meta.url);
const NIGHT_GROUND = "#0b0e24";
const DAY_GROUND = "#e8ebf8";
const SETTLE_MS = 350;
const LONGEST_SETTLE_MS = 2000;
const OUTSIDE_THE_PAGE = ["keyboard-cover", "spoken-names", "keyboard-reach", "focus-ring", "menu-keys", "big-text"];
const NO_TRANSITIONS = "*, *::before, *::after { transition: none !important; }";
const TOAST_LETS_TAPS_THROUGH = "#toast, #toast * { pointer-events: none !important; }";

function languagesNamed(text) {
  const offered = availableLanguages().map(language => language.code);
  const wanted = text === EVERY_OTHER_LANGUAGE ? offered.filter(code => code !== DEFAULT_LANGUAGE) : text.split(",").map(s => s.trim());
  for (const code of wanted) if (!offered.includes(code)) throw new Error(`unknown language ${code}; known: ${offered.join(", ")}`);
  return wanted;
}

function options(argv) {
  const out = { jobs: 4, out: fileURLToPath(new URL("out/", HERE)), known: fileURLToPath(new URL("known.json", HERE)), strict: false, record: false, css: true, languages: [DEFAULT_LANGUAGE] };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const next = () => argv[++i];
    if (flag === "--layout") out.layouts = next().split(",").map(s => s.trim());
    else if (flag === "--screen") out.screens = next().split(",").map(s => s.trim());
    else if (flag === "--rule") out.only = next().split(",").map(s => s.trim());
    else if (flag === "--language") out.languages = languagesNamed(next());
    else if (flag === "--jobs") out.jobs = Number(next());
    else if (flag === "--out") out.out = next();
    else if (flag === "--known") out.known = next();
    else if (flag === "--strict") out.strict = true;
    else if (flag === "--record") out.record = true;
    else if (flag === "--no-css") out.css = false;
    else throw new Error(`unknown option ${flag}`);
  }
  return out;
}

function rulesFor(rules, groups, layoutName, pass, only) {
  return rules
    .filter(rule => rule.check.startsWith("page"))
    .filter(rule => groups[rule.on].includes(layoutName))
    .filter(rule => (rule.themes || ["night"]).includes(pass))
    .filter(rule => !only || only.includes(rule.id))
    .map(rule => rule.id);
}

async function settle(page) {
  await page.evaluate(async ({ wait, longest }) => {
    await new Promise(done => setTimeout(() => requestAnimationFrame(() => done()), wait));
    const ending = document.getAnimations().filter(animation => animation.playState === "running" && animation.effect && animation.effect.getComputedTiming().iterations !== Infinity);
    await Promise.race([Promise.all(ending.map(animation => animation.finished.catch(() => {}))), new Promise(done => setTimeout(done, longest))]);
    await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
  }, { wait: SETTLE_MS, longest: LONGEST_SETTLE_MS });
}

async function groundOf(page, theme) {
  return page.evaluate(([fallback, expected]) => {
    if ((document.documentElement.dataset.theme === "light") !== (expected === "day")) throw new Error(`the app switched its theme away from ${expected}`);
    return getComputedStyle(document.documentElement).getPropertyValue("--sky-ground").trim() || fallback;
  }, [theme === "day" ? DAY_GROUND : NIGHT_GROUND, theme]);
}

async function chooseTheme(page, theme) {
  await page.evaluate(choice => {
    const select = document.getElementById("theme-select");
    select.value = choice;
    select.dispatchEvent(new Event("change"));
  }, theme);
  await page.waitForFunction(choice => document.documentElement.dataset.theme === choice, theme);
}

async function reset(page) {
  await page.evaluate(async () => {
    if (typeof closeFloating === "function") closeFloating();
    if (typeof hideModals === "function") hideModals();
    if (typeof closeSettingsLayers === "function") await closeSettingsLayers();
  });
}

async function checkLayout(browser, url, { layoutName, language }, config) {
  const layout = { ...LAYOUTS[layoutName], language };
  const translated = language !== DEFAULT_LANGUAGE;
  const inLanguage = translated ? { language } : {};
  const touch = Boolean(layout.touch);
  const phone = Boolean(layout.phone);
  const findings = [];
  const failures = [];
  const source = inspectSource();
  const screens = screensFor(layoutName, config.groups, config.screens);
  const base = SCREENS[0];
  const passes = [
    { theme: "night", setUp: page => chooseTheme(page, "dark") },
    {
      theme: "day",
      setUp: async page => {
        await page.emulateMedia({ reducedMotion: "reduce" });
        await chooseTheme(page, "light");
      },
    },
    {
      theme: "night",
      doubled: true,
      setUp: async page => {
        await chooseTheme(page, "dark");
        await page.evaluate(() => {
          const less = document.getElementById("reduced-motion-toggle");
          less.checked = true;
          less.dispatchEvent(new Event("change"));
        });
        await doubleText(page, layout);
      },
    },
  ];
  const atNormalSize = new Map();
  const rules = translated ? config.rules.filter(rule => rule.perLanguage) : config.rules;
  for (const pass of translated ? passes.slice(0, 1) : passes) {
    const ruleIds = rulesFor(rules, config.groups, layoutName, pass.doubled ? "doubled" : pass.theme, config.only);
    const text = pass.theme === "night" && ruleIds.includes("big-text");
    const keyboard = pass.theme === "night" && touch && ruleIds.includes("keyboard-cover");
    const names = ruleIds.includes("spoken-names");
    const pageRules = ruleIds.filter(id => !OUTSIDE_THE_PAGE.includes(id));
    const reach = pass.theme === "night" && ruleIds.includes("keyboard-reach");
    const rings = pass.theme === "night" && ruleIds.includes("focus-ring");
    const menus = pass.theme === "night" && ruleIds.includes("menu-keys");
    const pressed = new Set();
    if (!pageRules.length && !keyboard && !names && !reach && !rings && !menus && !text) continue;
    const page = await openOn(browser, url, layout);
    await page.addStyleTag({ content: `${NO_TRANSITIONS} ${TOAST_LETS_TAPS_THROUGH}` });
    await pass.setUp(page);
    for (const screen of screens) {
      const before = page.uxErrors.length;
      try {
        await reset(page);
        await settle(page);
        if (screen !== base) await page.evaluate(`(${base.open.toString()})()`);
        await page.evaluate(`(${screen.open.toString()})()`);
        await settle(page);
        const ground = await groundOf(page, pass.theme);
        const cramped = text ? await readCramped(page) : [];
        if (text && !pass.doubled) atNormalSize.set(screen.name, cramped);
        const found = await page.evaluate(`(() => {\n${source}\nreturn inspectScreen(${JSON.stringify({ rules: pageRules, touch, phone, width: layout.viewport.width, ground, limits: config.limits })});\n})()`);
        if (text && pass.doubled) found.push(...newlyCramped(atNormalSize.get(screen.name) || [], cramped));
        if (names) found.push(...await spokenNames(page));
        if (reach) found.push(...await unreached(page));
        if (keyboard && screen.keyboard !== false) found.push(...await keyboardCover(page));
        if (rings) found.push(...await ringless(page));
        if (menus) found.push(...await stuckMenus(page, pressed));
        for (const finding of found) findings.push({ ...finding, ...inLanguage, layout: layoutName, screen: screen.name, theme: pass.theme });
        if (screen.close) await page.evaluate(`(${screen.close.toString()})()`);
      } catch (error) {
        failures.push({ ...inLanguage, layout: layoutName, screen: screen.name, error: String(error.message || error).split("\n")[0] });
      }
      if (page.uxErrors.length > before) failures.push({ ...inLanguage, layout: layoutName, screen: screen.name, error: `page error: ${page.uxErrors.slice(before).join("; ").slice(0, 200)}` });
    }
    await page.context().close();
  }
  return { findings: grouped(findings), failures };
}

async function inPool(items, jobs, work) {
  const results = [];
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(jobs, items.length) }, async () => {
    while (next < items.length) {
      const item = items[next++];
      results.push(await work(item));
    }
  }));
  return results;
}

async function main() {
  const started = Date.now();
  const args = options(process.argv.slice(2));
  const spec = JSON.parse(readFileSync(new URL("rules.json", HERE), "utf8"));
  const limits = Object.fromEntries(spec.rules.filter(rule => rule.limits).map(rule => [rule.id, rule.limits]));
  for (const name of args.layouts || []) if (!LAYOUTS[name]) throw new Error(`unknown layout ${name}`);
  const layoutsFor = language => args.layouts || (language === DEFAULT_LANGUAGE ? spec.layouts.all : spec.languageLayouts);
  const visits = args.languages.flatMap(language => layoutsFor(language).map(layoutName => ({ layoutName, language })));
  const config = { rules: spec.rules, groups: spec.layouts, limits, only: args.only, screens: args.screens };
  const findings = [];
  const failures = [];
  if (args.css && args.languages.includes(DEFAULT_LANGUAGE)) findings.push(...staticFindings(UI_ROOT).filter(f => !args.only || args.only.includes(f.rule)));
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const results = await inPool(visits, args.jobs, visit => checkLayout(browser, ui.url, visit, config));
    for (const result of results) {
      findings.push(...result.findings);
      failures.push(...result.failures);
    }
  } finally {
    await browser.close();
    await ui.close();
  }
  findings.sort((a, b) => `${a.rule}|${a.layout}|${a.screen}|${a.node || a.key}`.localeCompare(`${b.rule}|${b.layout}|${b.screen}|${b.node || b.key}`));
  let known = { findings: [] };
  try { known = JSON.parse(readFileSync(args.known, "utf8")); } catch {}
  const compared = args.languages.map(language => compareWithKnown(findings.filter(finding => (finding.language || DEFAULT_LANGUAGE) === language), known));
  const fresh = compared.flatMap(result => result.fresh);
  const fixed = compared.filter((_, i) => args.languages[i] === DEFAULT_LANGUAGE).flatMap(result => result.fixed);
  const seconds = Math.round((Date.now() - started) / 1000);
  mkdirSync(args.out, { recursive: true });
  const markdown = reportMarkdown({ rules: spec.rules, findings, fresh, fixed, failures, seconds, strict: args.strict });
  writeFileSync(join(args.out, "report.md"), markdown);
  writeFileSync(join(args.out, "findings.json"), JSON.stringify({ findings, fresh, fixed, failures }, null, 2) + "\n");
  if (process.env.GITHUB_STEP_SUMMARY) {
    try { appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown.split("\n## Every finding")[0] + "\n"); } catch {}
  }
  if (args.record) writeFileSync(args.known, JSON.stringify(knownFrom(findings, spec.guide), null, 2) + "\n");
  console.log(`style check: ${findings.length} findings, ${fresh.length} new, ${fixed.length} fixed, ${failures.length} screens failed, ${seconds} s`);
  for (const finding of fresh.slice(0, 40)) console.log(`  new ${finding.rule} ${finding.language ? `${finding.language} ` : ""}${finding.layout} ${finding.screen}: ${finding.node || finding.where} ${finding.what}`);
  if (fresh.length > 40) console.log(`  and ${fresh.length - 40} more in ${join(args.out, "report.md")}`);
  for (const failure of failures) console.log(`  failed ${failure.language ? `${failure.language} ` : ""}${failure.layout} ${failure.screen}: ${failure.error}`);
  console.log(`report: ${join(args.out, "report.md")}`);
  if (args.strict && (fresh.length || failures.length)) process.exitCode = 1;
}

main().catch(error => {
  console.error(error);
  process.exitCode = 2;
});
