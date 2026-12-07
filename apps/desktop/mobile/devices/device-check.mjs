#!/usr/bin/env node
import { execFile, spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile, rename } from "node:fs/promises";
import { tmpdir, homedir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const IPHONE_UDID = process.env.DEVICE_IPHONE_UDID || "";
const TABLET_SERIAL = process.env.DEVICE_TABLET_SERIAL || "";
const WDA_PORT = process.env.WDA_PORT || "8110";
const APPIUM_PORT = process.env.APPIUM_PORT || "4727";
const ADB = process.env.ANDROID_HOME ? join(process.env.ANDROID_HOME, "platform-tools", "adb") : "adb";

const args = process.argv.slice(2);
const mode = args.includes("--sleep") ? "sleep" : args.includes("--wake") ? "wake" : "check";
const healthIndex = args.indexOf("--health-file");
const healthFile = healthIndex >= 0 ? args[healthIndex + 1] : "";

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function run(file, argv, timeoutMs = 30000) {
  return new Promise((resolve) => {
    execFile(file, argv, { timeout: timeoutMs, maxBuffer: 16 * 1024 * 1024 }, (error, stdout, stderr) => {
      resolve({ ok: !error, code: error ? error.code ?? 1 : 0, out: String(stdout).trim(), err: String(stderr).trim() });
    });
  });
}

async function devicectlJson(argv, timeoutMs = 60000) {
  const dir = await mkdtemp(join(tmpdir(), "device-check-"));
  const file = join(dir, "out.json");
  try {
    const result = await run("/usr/bin/xcrun", ["devicectl", ...argv, "--quiet", "--json-output", file], timeoutMs);
    const json = JSON.parse(await readFile(file, "utf8").catch(() => "{}"));
    return { ...result, json };
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

async function wda(path, method = "GET") {
  try {
    const response = await fetch(`http://127.0.0.1:${WDA_PORT}${path}`, {
      method,
      headers: { "content-type": "application/json" },
      body: method === "POST" ? "{}" : undefined,
      signal: AbortSignal.timeout(8000),
    });
    return response.ok;
  } catch {
    return false;
  }
}

async function appium(path, method = "GET", body, timeoutMs = 10000) {
  try {
    const response = await fetch(`http://127.0.0.1:${APPIUM_PORT}${path}`, {
      method,
      headers: { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
    return { ok: response.ok, json: await response.json().catch(() => ({})) };
  } catch {
    return { ok: false, json: {} };
  }
}

async function waitForAppium(server) {
  for (let tries = 0; tries < 30 && server.exitCode === null; tries++) {
    if ((await appium("/status")).ok) return true;
    await sleep(1000);
  }
  return false;
}

export function iphoneLockCapabilities(env = process.env) {
  return {
    platformName: "iOS",
    "appium:automationName": "XCUITest",
    "appium:udid": env.DEVICE_IPHONE_UDID,
    "appium:wdaLocalPort": Number(env.WDA_PORT || 8110),
    "appium:mjpegServerPort": Number(env.MJPEG_PORT || 9110),
    "appium:usePrebuiltWDA": true,
    "appium:derivedDataPath": env.WDA_DERIVED_DATA || join(homedir(), "wda-derived"),
    "appium:updatedWDABundleId": env.WDA_BUNDLE_ID || "chat.commy.devices.WebDriverAgentRunner",
    "appium:wdaLaunchTimeout": 180000,
    "appium:noReset": true,
    "appium:newCommandTimeout": 60,
  };
}

async function lockIphoneThroughAppium() {
  if ((await appium("/status")).ok) return "skipped, another Appium already holds port " + APPIUM_PORT;
  const server = spawn("appium", ["--port", APPIUM_PORT, "--log-level", "error"], { stdio: "ignore" });
  try {
    if (!(await waitForAppium(server))) return "skipped, Appium did not start";
    const session = await appium("/session", "POST", { capabilities: { alwaysMatch: iphoneLockCapabilities() } }, 240000);
    const id = session.json.value?.sessionId;
    if (!id) return "skipped, WebDriverAgent did not start";
    const locked = await appium(`/session/${id}/execute/sync`, "POST", { script: "mobile: lock", args: [{}] }, 30000);
    await appium(`/session/${id}`, "DELETE", undefined, 30000);
    return locked.ok;
  } finally {
    server.kill();
  }
}

async function findIphone() {
  const { json } = await devicectlJson(["list", "devices"]);
  return (json.result?.devices || []).find((d) => d.hardwareProperties?.udid === IPHONE_UDID);
}

function iphoneSummary(device) {
  const connection = device.connectionProperties || {};
  return {
    pairing: connection.pairingState,
    tunnel: connection.tunnelState,
    transport: connection.transportType,
    ios: device.deviceProperties?.osVersionNumber,
    ddi: device.deviceProperties?.ddiServicesAvailable,
  };
}

async function connectIphone() {
  await devicectlJson(["device", "info", "details", "--device", IPHONE_UDID], 90000);
  return findIphone();
}

async function checkIphone() {
  if (!IPHONE_UDID) return { device: "iphone", state: "unreachable", detail: "DEVICE_IPHONE_UDID is not set" };
  let device = await findIphone();
  const recovery = [];
  if (!device) return { device: "iphone", state: "unreachable", detail: { udid: IPHONE_UDID, reason: "not listed by devicectl" } };
  if (device.connectionProperties?.pairingState !== "paired") {
    return { device: "iphone", state: "unreachable", detail: { ...iphoneSummary(device), reason: "not paired with this Mac user" } };
  }
  if (device.connectionProperties?.tunnelState !== "connected") {
    recovery.push("tunnel connect");
    device = (await connectIphone()) || device;
  }
  const summary = iphoneSummary(device);
  if (summary.tunnel !== "connected") {
    return { device: "iphone", state: "unreachable", detail: { ...summary, recovery, reason: "no CoreDevice tunnel" } };
  }
  const lock = await devicectlJson(["device", "info", "lockState", "--device", IPHONE_UDID]);
  summary.passcode = lock.json.result?.passcodeRequired;
  summary.wda = await wda("/status");
  if (mode === "wake" && summary.wda) summary.woke = await wda("/wda/unlock", "POST");
  if (mode === "sleep") summary.locked = summary.wda ? await wda("/wda/lock", "POST") : await lockIphoneThroughAppium();
  if (recovery.length) summary.recovery = recovery;
  return { device: "iphone", state: "ok", detail: summary };
}

async function adb(argv, timeoutMs = 20000) {
  return run(ADB, ["-s", TABLET_SERIAL, ...argv], timeoutMs);
}

async function tabletState() {
  return (await adb(["get-state"], 10000)).out;
}

async function recoverTablet(recovery) {
  recovery.push("adb reconnect");
  await run(ADB, ["reconnect"], 15000);
  await sleep(3000);
  if ((await tabletState()) === "device") return;
  recovery.push("adb kill-server + start-server");
  await run(ADB, ["kill-server"], 15000);
  await sleep(2000);
  await run(ADB, ["start-server"], 30000);
  await adb(["wait-for-device"], 20000);
}

async function checkTablet() {
  if (!TABLET_SERIAL) return { device: "tablet", state: "unreachable", detail: "DEVICE_TABLET_SERIAL is not set" };
  const recovery = [];
  if ((await tabletState()) !== "device") await recoverTablet(recovery);
  const state = await tabletState();
  if (state !== "device") {
    return { device: "tablet", state: "unreachable", detail: { serial: TABLET_SERIAL, adb: state || "absent", recovery } };
  }
  const model = (await adb(["shell", "getprop", "ro.product.model"])).out;
  if (mode === "wake") {
    await adb(["shell", "input", "keyevent", "KEYCODE_WAKEUP"]);
    await adb(["shell", "wm", "dismiss-keyguard"]);
  }
  if (mode === "sleep") await adb(["shell", "input", "keyevent", "KEYCODE_SLEEP"]);
  const power = (await adb(["shell", "dumpsys", "power"])).out;
  const wakefulness = (power.match(/mWakefulness=(\w+)/) || [])[1];
  const detail = { serial: TABLET_SERIAL, model, screen: wakefulness };
  if (recovery.length) detail.recovery = recovery;
  return { device: "tablet", state: model ? "ok" : "unreachable", detail };
}

async function writeHealth(results) {
  if (!healthFile) return;
  const body = JSON.stringify({ checked_at: new Date().toISOString(), mode, devices: results }) + "\n";
  await writeFile(`${healthFile}.tmp`, body);
  await rename(`${healthFile}.tmp`, healthFile);
}

async function main() {
  const results = await Promise.all([checkIphone(), checkTablet()]);
  for (const result of results) console.log(JSON.stringify(result));
  await writeHealth(results);
  process.exit(results.every((r) => r.state === "ok") ? 0 : 3);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main();
