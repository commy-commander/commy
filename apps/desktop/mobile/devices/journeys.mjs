#!/usr/bin/env node
import { spawn } from "node:child_process";
import { appendFile, mkdir, readFile, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { pathToFileURL } from "node:url";
import { healthOf } from "./smoke.mjs";

const RUNNER = resolve(new URL("../../ui/layout-tests", import.meta.url).pathname);
const OUTCOMES = { 0: "passed", 1: "failed", 2: "crashed", 4: "sign-in needed" };
const SECRET_KEYS = /(EMAIL|PASSWORD|TOTP_SECRET)$/;

export function parseSignIns(text) {
  const values = {};
  for (const line of text.split(/\r?\n/)) {
    const match = /^\s*(?:export\s+)?([A-Z][A-Z0-9_]*)=(.*)$/.exec(line);
    if (!match) continue;
    values[match[1]] = match[2].trim().replace(/^(['"])(.*)\1$/, "$2");
  }
  return values;
}

export function accountFor(device, stored) {
  const prefix = device.toUpperCase();
  const email = stored[`${prefix}_EMAIL`];
  const password = stored[`${prefix}_PASSWORD`];
  if (!email || !password) return {};
  const env = { BENCH_SIGNIN_EMAIL: email, BENCH_SIGNIN_PASSWORD: password };
  if (stored[`${prefix}_TOTP_SECRET`]) env.BENCH_SIGNIN_TOTP_SECRET = stored[`${prefix}_TOTP_SECRET`];
  return env;
}

export function masksFor(stored) {
  return Object.entries(stored).filter(([key, value]) => SECRET_KEYS.test(key) && value).map(([, value]) => `::add-mask::${value}`);
}

export function journeyArgs(device, { out, stored, newSince = "", budget = 0, env = process.env, iosBundle = "", androidPackage = "" }) {
  const common = ["--current", stored[`${device.toUpperCase()}_SERVER`] || "auto", "--friend", stored.FRIEND || "nobody", "--sign-in", "--out", out];
  if (newSince) common.push("--new-since", newSince);
  if (budget) common.push("--budget", String(budget));
  if (device === "tablet") return ["--android", "--serial", env.DEVICE_TABLET_SERIAL || "", "--package", androidPackage, ...common];
  return [
    "--ios", "--real", "--appium", `http://127.0.0.1:${env.APPIUM_PORT || 4727}`, "--udid", env.DEVICE_IPHONE_UDID || "", "--bundle", iosBundle,
    "--wda-port", env.WDA_PORT || "8110", "--wda-dir", env.WDA_DERIVED_DATA || join(homedir(), "wda-derived"),
    "--wda-bundle", env.WDA_BUNDLE_ID || "chat.commy.devices.WebDriverAgentRunner", "--mjpeg-port", env.MJPEG_PORT || "9110", ...common,
  ];
}

export function smokeOf(smoke, device) {
  return (smoke.results || []).find(r => r.device === device)?.result || "not run";
}

export function summary(results, strict = false) {
  const lines = ["| Phone | Journeys | Result |", "|---|---|---|"];
  const annotations = [];
  for (const r of results) {
    lines.push(`| ${r.device} | ${r.detail || ""} | ${r.outcome} |`);
    if (r.outcome === "sign-in needed") annotations.push(`::warning::sign-in needed: ${r.device} (${r.detail}). Store its test sign-in in phones.env on the device runner.`);
    if (r.outcome === "failed" || r.outcome === "crashed") annotations.push(`::${strict ? "error" : "warning"}::${r.device} journeys ${r.outcome}: ${r.detail}`);
    if (r.outcome === "unreachable") annotations.push(`::warning::${r.device} unreachable, so its journeys did not run: ${r.detail}`);
  }
  const missing = [...new Set(results.flatMap(r => r.missing || []))].sort((a, b) => a - b);
  if (missing.length) annotations.push(`::warning::no phone journey covers these feature PRs, so walk them by hand: ${missing.map(pr => `#${pr}`).join(", ")}`);
  const exitCode = strict && results.some(r => r.outcome === "failed" || r.outcome === "crashed") ? 1 : 0;
  return { table: lines.join("\n"), annotations, exitCode };
}

function runNode(script, argv, env) {
  return new Promise(done => {
    const child = spawn(process.execPath, [script, ...argv], { cwd: RUNNER, env, stdio: "inherit" });
    child.on("exit", code => done(code ?? 2));
    child.on("error", () => done(2));
  });
}

async function appiumUp(port) {
  try {
    return (await fetch(`http://127.0.0.1:${port}/status`, { signal: AbortSignal.timeout(3000) })).ok;
  } catch {
    return false;
  }
}

async function startAppium(port) {
  if (await appiumUp(port)) return null;
  const server = spawn("appium", ["--port", String(port), "--log-level", "error"], { stdio: "ignore" });
  for (let tries = 0; tries < 30; tries++) {
    if (await appiumUp(port)) return server;
    await new Promise(done => setTimeout(done, 1000));
  }
  server.kill();
  throw new Error("Appium did not start");
}

async function deviceReport(out) {
  try {
    const { verdict = "", missing = [], widened = false } = JSON.parse(await readFile(join(out, "results.json"), "utf8"));
    return { verdict, missing, widened };
  } catch {
    return { verdict: "", missing: [], widened: false };
  }
}

export function journeyDetail({ verdict, widened }, code) {
  const line = verdict || `exit ${code}`;
  return widened ? `${line} (no journey for this release's PRs, so every journey ran)` : line;
}

async function journeysOn(device, opts) {
  const reach = healthOf(opts.health, device);
  if (!reach.ok) return { device, outcome: "unreachable", detail: reach.reason };
  const smoked = smokeOf(opts.smoke, device);
  if (smoked !== "pass") return { device, outcome: "not run", detail: `its smoke check was ${smoked}` };
  const out = resolve(opts.out, device);
  await mkdir(out, { recursive: true });
  const env = { ...process.env };
  for (const key of ["BENCH_SIGNIN_EMAIL", "BENCH_SIGNIN_PASSWORD", "BENCH_SIGNIN_TOTP_SECRET"]) delete env[key];
  Object.assign(env, accountFor(device, opts.stored));
  let appium = null;
  try {
    if (device === "iphone") appium = await startAppium(process.env.APPIUM_PORT || 4727);
    const code = await runNode("ux-bench/reach-device.mjs", journeyArgs(device, { ...opts, out }), env);
    const report = await deviceReport(out);
    return { device, outcome: OUTCOMES[code] || "crashed", detail: journeyDetail(report, code), missing: report.missing };
  } catch (error) {
    return { device, outcome: "crashed", detail: error.message };
  } finally {
    if (appium) appium.kill();
  }
}

async function main() {
  const { values } = parseArgs({
    options: {
      health: { type: "string" },
      smoke: { type: "string" },
      "ios-bundle": { type: "string", default: "" },
      "android-package": { type: "string", default: "" },
      "new-since": { type: "string", default: "" },
      budget: { type: "string", default: "0" },
      "sign-ins": { type: "string", default: join(homedir(), ".config", "commy-bench", "phones.env") },
      out: { type: "string", default: "device-results/journeys" },
    },
  });
  const stored = parseSignIns(await readFile(values["sign-ins"], "utf8").catch(() => ""));
  for (const line of masksFor(stored)) console.log(line);
  const health = JSON.parse(await readFile(values.health, "utf8"));
  const smoke = JSON.parse(await readFile(values.smoke, "utf8").catch(() => "{}"));
  const opts = { health, smoke, stored, out: resolve(values.out), newSince: values["new-since"], budget: Number(values.budget) || 0, iosBundle: values["ios-bundle"], androidPackage: values["android-package"] };
  await mkdir(opts.out, { recursive: true });
  const results = [];
  if (opts.androidPackage) results.push(await journeysOn("tablet", opts));
  if (opts.iosBundle) results.push(await journeysOn("iphone", opts));
  const { table, annotations, exitCode } = summary(results, process.env.JOURNEYS_STRICT === "true");
  await writeFile(join(opts.out, "summary.md"), `${table}\n`);
  if (process.env.GITHUB_STEP_SUMMARY) await appendFile(process.env.GITHUB_STEP_SUMMARY, `### Feature journeys on the phones\n\n${table}\n`);
  console.log(table);
  for (const line of annotations) console.log(line);
  process.exit(exitCode);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main();
