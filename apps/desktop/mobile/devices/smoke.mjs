#!/usr/bin/env node
import { execFile } from "node:child_process";
import { mkdtemp, readFile, readdir, rm, writeFile, mkdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, basename } from "node:path";
import { parseArgs } from "node:util";
import { pathToFileURL } from "node:url";

const SETTLE_MS = 20000;

export function verdict(results) {
  const failed = results.filter((r) => r.result === "fail");
  const unreachable = results.filter((r) => r.result === "unreachable");
  const lines = results.map((r) => `${r.device}: ${r.result}${r.reason ? ` (${r.reason})` : ""}`);
  for (const r of unreachable) lines.push(`::warning::${r.device} unreachable, so it was not tested: ${r.reason}`);
  for (const r of failed) lines.push(`::error::${r.device} failed the smoke check: ${r.reason}`);
  return { lines, exitCode: failed.length ? 1 : 0 };
}

export function healthOf(health, device) {
  const entry = (health.devices || []).find((d) => d.device === device);
  if (!entry) return { ok: false, reason: "no health check result" };
  if (entry.state === "ok") return { ok: true };
  const detail = entry.detail;
  return { ok: false, reason: typeof detail === "string" ? detail : detail?.reason || detail?.adb || "unreachable" };
}

function run(file, argv, { timeoutMs = 60000, encoding = "utf8" } = {}) {
  return new Promise((resolve) => {
    execFile(file, argv, { timeout: timeoutMs, maxBuffer: 64 * 1024 * 1024, encoding }, (error, stdout, stderr) => {
      resolve({ ok: !error, out: encoding === "buffer" ? stdout : String(stdout).trim(), err: String(stderr).trim() });
    });
  });
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function devicectl(argv, timeoutMs = 180000) {
  const dir = await mkdtemp(join(tmpdir(), "smoke-devicectl-"));
  const file = join(dir, "out.json");
  try {
    const result = await run("/usr/bin/xcrun", ["devicectl", ...argv, "--quiet", "--json-output", file], { timeoutMs });
    const json = JSON.parse(await readFile(file, "utf8").catch(() => "{}"));
    return { ...result, json };
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

async function unpackIpa(ipa) {
  const dir = await mkdtemp(join(tmpdir(), "smoke-ipa-"));
  const unpacked = await run("/usr/bin/ditto", ["-x", "-k", ipa, dir]);
  if (!unpacked.ok) throw new Error(`could not unpack ${basename(ipa)}: ${unpacked.err}`);
  const app = (await readdir(join(dir, "Payload"))).find((name) => name.endsWith(".app"));
  if (!app) throw new Error(`${basename(ipa)} has no app inside`);
  return { dir, app: join(dir, "Payload", app), appName: app };
}

async function smokeIphone({ udid, ipa, bundleId }) {
  const { dir, app, appName } = await unpackIpa(ipa);
  try {
    const install = await devicectl(["device", "install", "app", "--device", udid, app]);
    if (!install.ok) return { result: "fail", reason: `install failed: ${install.err || install.out}` };
    const launch = await devicectl(["device", "process", "launch", "--terminate-existing", "--device", udid, bundleId]);
    if (!launch.ok) return { result: "fail", reason: `launch failed: ${launch.err || launch.out}` };
    await sleep(SETTLE_MS);
    const processes = await devicectl(["device", "info", "processes", "--device", udid]);
    const running = (processes.json.result?.runningProcesses || []).some((p) => String(p.executable || "").includes(`/${appName}/`));
    return running ? { result: "pass", reason: `${bundleId} installed and still running after ${SETTLE_MS / 1000} s` } : { result: "fail", reason: `${bundleId} was not running ${SETTLE_MS / 1000} s after launch` };
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

async function smokeTablet({ serial, apk, packageName, out }) {
  const adbPath = process.env.ANDROID_HOME ? join(process.env.ANDROID_HOME, "platform-tools", "adb") : "adb";
  const adb = (argv, opts) => run(adbPath, ["-s", serial, ...argv], opts);
  const install = await adb(["install", "-r", apk], { timeoutMs: 300000 });
  if (!install.ok || !/Success/.test(install.out)) return { result: "fail", reason: `install failed: ${install.err || install.out}` };
  await adb(["shell", "am", "force-stop", packageName]);
  const launch = await adb(["shell", "monkey", "-p", packageName, "-c", "android.intent.category.LAUNCHER", "1"]);
  if (!launch.ok) return { result: "fail", reason: `launch failed: ${launch.err || launch.out}` };
  await sleep(SETTLE_MS);
  const pid = await adb(["shell", "pidof", packageName]);
  const shot = await adb(["exec-out", "screencap", "-p"], { encoding: "buffer" });
  if (shot.ok && shot.out.length) await writeFile(join(out, "tablet.png"), shot.out);
  return pid.ok && pid.out ? { result: "pass", reason: `${packageName} installed and still running after ${SETTLE_MS / 1000} s` } : { result: "fail", reason: `${packageName} was not running ${SETTLE_MS / 1000} s after launch` };
}

async function smokeDevice(device, health, built, smoke) {
  if (!built) return { device, result: "not built" };
  const reach = healthOf(health, device);
  if (!reach.ok) return { device, result: "unreachable", reason: reach.reason };
  try {
    return { device, ...(await smoke()) };
  } catch (error) {
    return { device, result: "fail", reason: error.message };
  }
}

async function main() {
  const { values } = parseArgs({
    options: {
      health: { type: "string" },
      ipa: { type: "string", default: "" },
      apk: { type: "string", default: "" },
      "ios-bundle": { type: "string", default: "" },
      "android-package": { type: "string", default: "" },
      out: { type: "string", default: "device-results" },
    },
  });
  await mkdir(values.out, { recursive: true });
  const health = JSON.parse(await readFile(values.health, "utf8"));
  const results = [
    await smokeDevice("iphone", health, values.ipa, () =>
      smokeIphone({ udid: process.env.DEVICE_IPHONE_UDID, ipa: values.ipa, bundleId: values["ios-bundle"] })),
    await smokeDevice("tablet", health, values.apk, () =>
      smokeTablet({ serial: process.env.DEVICE_TABLET_SERIAL, apk: values.apk, packageName: values["android-package"], out: values.out })),
  ];
  await writeFile(join(values.out, "results.json"), JSON.stringify({ checked_at: new Date().toISOString(), results }, null, 2) + "\n");
  const { lines, exitCode } = verdict(results);
  for (const line of lines) console.log(line);
  process.exit(exitCode);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main();
