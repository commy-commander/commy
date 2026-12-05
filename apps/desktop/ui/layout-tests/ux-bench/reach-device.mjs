import { execFileSync, execSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { FEATURES, STARTS, featurePrsSince, fill, uncovered } from "./features.mjs";
import { describe } from "./reach.mjs";

export function parseAndroidDump(xml) {
  const nodes = [];
  const attr = (tag, name) => {
    const match = new RegExp(`\\s${name}="([^"]*)"`).exec(tag);
    return match ? match[1].replace(/&amp;/g, "&").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#39;/g, "'") : "";
  };
  for (const tag of xml.match(/<node\b[^>]*>/g) || []) {
    const bounds = /\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]/.exec(attr(tag, "bounds"));
    if (!bounds) continue;
    const [left, top, right, bottom] = bounds.slice(1).map(Number);
    const names = [attr(tag, "content-desc"), attr(tag, "text"), attr(tag, "hint")].map(text => text.trim().replace(/\s+/g, " ")).filter(Boolean);
    nodes.push({ names, left, top, right, bottom, enabled: attr(tag, "enabled") !== "false", clickable: attr(tag, "clickable") === "true" });
  }
  return nodes;
}

export function pickByName(nodes, name, screen) {
  const want = name.toLowerCase();
  const score = node => {
    if (node.names.includes(name)) return 4;
    const lower = node.names.map(text => text.toLowerCase());
    if (lower.includes(want)) return 3;
    if (lower.some(text => text.startsWith(want + " ") || text.startsWith(want + ":") || text.startsWith(want + "(") || text.startsWith(want + ",") || text.startsWith(want + "."))) return 2;
    return 0;
  };
  const shown = node => node.right > node.left && node.bottom > node.top && node.right > 0 && node.bottom > 0 && node.left < screen.width && node.top < screen.height;
  return nodes.filter(node => shown(node) && node.enabled && score(node)).sort((a, b) => score(b) - score(a) || (a.right - a.left) * (a.bottom - a.top) - (b.right - b.left) * (b.bottom - b.top))[0] || null;
}

const ANDROID_KEYS = { Enter: "66", Escape: "111", Backspace: "67", Tab: "61" };

function androidDriver(serial, pkg) {
  const adb = (...args) => execFileSync("adb", [...(serial ? ["-s", serial] : []), ...args], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  const size = /(\d+)x(\d+)/.exec(adb("shell", "wm", "size").split("\n").filter(Boolean).pop());
  const screen = { width: Number(size[1]), height: Number(size[2]) };
  const dump = () => {
    try {
      adb("shell", "uiautomator", "dump", "/sdcard/reach-ui.xml");
    } catch {
      execSync("sleep 1");
      adb("shell", "uiautomator", "dump", "/sdcard/reach-ui.xml");
    }
    return parseAndroidDump(adb("exec-out", "cat", "/sdcard/reach-ui.xml"));
  };
  return {
    name: "android",
    async names() { return [...new Set(dump().filter(node => node.bottom > 0 && node.top < screen.height).flatMap(node => node.names.slice(0, 1)))]; },
    async find(name) {
      for (let tries = 0; tries < 4; tries++) {
        const node = pickByName(dump(), name, screen);
        if (node) return node;
        if (tries === 1 || tries === 2) adb("shell", "input", "swipe", String(screen.width / 2), String(screen.height * 0.7), String(screen.width / 2), String(screen.height * 0.35), "300");
        await new Promise(done => setTimeout(done, 900));
      }
      return null;
    },
    async tap(node, hold) {
      const x = String(Math.round((node.left + node.right) / 2)), y = String(Math.round((node.top + node.bottom) / 2));
      if (hold) adb("shell", "input", "swipe", x, y, x, y, "900");
      else adb("shell", "input", "tap", x, y);
    },
    async shown(name) { return pickByName(dump(), name, screen); },
    async pick(name) {
      const node = await this.find(name);
      if (node) await this.tap(node);
      return Boolean(node);
    },
    async tapAt(x, y) { adb("shell", "input", "tap", String(Math.round(screen.width * x)), String(Math.round(screen.height * y))); },
    async swipeDown() { adb("shell", "input", "swipe", String(screen.width / 2), String(Math.round(screen.height * 0.3)), String(screen.width / 2), String(Math.round(screen.height * 0.92)), "350"); },
    async type(text) { adb("shell", "input", "text", text.replace(/ /g, "%s").replace(/(['"&;|<>()$`\\])/g, "\\$1")); },
    async press(key) { adb("shell", "input", "keyevent", ANDROID_KEYS[key] || key); },
    async shot() { return execFileSync("adb", [...(serial ? ["-s", serial] : []), "exec-out", "screencap", "-p"], { maxBuffer: 64 * 1024 * 1024 }); },
    async relaunch() {
      adb("shell", "am", "force-stop", pkg);
      adb("shell", "monkey", "-p", pkg, "-c", "android.intent.category.LAUNCHER", "1");
      await new Promise(done => setTimeout(done, 6000));
    },
    async close() {},
  };
}

async function iosDriver(appium, udid, bundleId, wda = {}) {
  const call = async (method, path, body) => {
    const response = await fetch(`${appium}${path}`, { method, headers: { "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
    const data = await response.json();
    if (!response.ok) throw new Error(`${method} ${path}: ${JSON.stringify(data.value).slice(0, 300)}`);
    return data.value;
  };
  const session = await call("POST", "/session", { capabilities: { alwaysMatch: { platformName: "iOS", "appium:automationName": "XCUITest", "appium:udid": udid, "appium:bundleId": bundleId, "appium:noReset": true, "appium:newCommandTimeout": 600, "appium:isHeadless": true, "appium:wdaLaunchTimeout": 600000, "appium:wdaConnectionTimeout": 600000, ...(wda.port ? { "appium:wdaLocalPort": wda.port } : {}), ...(wda.dir ? { "appium:derivedDataPath": wda.dir } : {}) } } });
  const id = session.sessionId;
  const quote = text => text.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
  const elementId = element => element["element-6066-11e4-a07f-4e5e1b8a3c9b"] || element.ELEMENT;
  const window = await call("GET", `/session/${id}/window/rect`);
  const screen = { width: window.width, height: window.height };
  let lastField = null;
  const nodesFor = async predicate => {
    const found = await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: predicate });
    const nodes = [];
    for (const element of found.slice(0, 60)) {
      const eid = elementId(element);
      const [label, rect, enabled] = await Promise.all([
        call("GET", `/session/${id}/element/${eid}/attribute/label`).catch(() => ""),
        call("GET", `/session/${id}/element/${eid}/rect`).catch(() => null),
        call("GET", `/session/${id}/element/${eid}/enabled`).catch(() => true),
      ]);
      if (!rect) continue;
      nodes.push({ eid, names: [String(label || "").trim().replace(/\s+/g, " ")].filter(Boolean), left: rect.x, top: rect.y, right: rect.x + rect.width, bottom: rect.y + rect.height, enabled: enabled !== false && enabled !== "false" });
    }
    return nodes;
  };
  return {
    name: "ios",
    async names() { return [...new Set((await nodesFor('visible == 1 AND label != ""')).flatMap(node => node.names))]; },
    async find(name) {
      const q = quote(name);
      for (let tries = 0; tries < 4; tries++) {
        const field = (await nodesFor(`visible == 1 AND type IN {"XCUIElementTypeTextField", "XCUIElementTypeTextView", "XCUIElementTypeSecureTextField"} AND (label ==[c] "${q}" OR name ==[c] "${q}")`))[0];
        if (field) return field;
        const node = pickByName(await nodesFor(`visible == 1 AND (label ==[c] "${q}" OR label BEGINSWITH[c] "${q} " OR label BEGINSWITH[c] "${q}," OR label BEGINSWITH[c] "${q}:" OR label BEGINSWITH[c] "${q}." OR name ==[c] "${q}")`), name, screen);
        if (node) return node;
        if (tries === 1 || tries === 2) await call("POST", `/session/${id}/execute/sync`, { script: "mobile: swipe", args: [{ direction: "up" }] }).catch(() => {});
        await new Promise(done => setTimeout(done, 900));
      }
      return null;
    },
    async tap(node, hold) {
      if (hold) await call("POST", `/session/${id}/execute/sync`, { script: "mobile: touchAndHold", args: [{ elementId: node.eid, duration: 0.9 }] });
      else {
        const kind = await call("GET", `/session/${id}/element/${node.eid}/attribute/type`).catch(() => "");
        if (/TextField|TextView/.test(kind)) { lastField = node.eid; await call("POST", `/session/${id}/element/${node.eid}/click`, {}); }
        else {
          const rect = await call("GET", `/session/${id}/element/${node.eid}/rect`);
          await call("POST", `/session/${id}/execute/sync`, { script: "mobile: tap", args: [{ x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 }] });
        }
      }
    },
    async shown(name) {
      const q = quote(name);
      return pickByName(await nodesFor(`visible == 1 AND (label ==[c] "${q}" OR label BEGINSWITH[c] "${q} " OR label BEGINSWITH[c] "${q}," OR label BEGINSWITH[c] "${q}:" OR label BEGINSWITH[c] "${q}." OR name ==[c] "${q}")`), name, screen);
    },
    async pick(name) {
      const wheel = (await nodesFor('visible == 1 AND type == "XCUIElementTypePickerWheel"'))[0];
      if (!wheel) {
        const node = await this.find(name);
        if (node) await this.tap(node);
        return Boolean(node);
      }
      await call("POST", `/session/${id}/element/${wheel.eid}/value`, { text: name });
      const value = await call("GET", `/session/${id}/element/${wheel.eid}/attribute/value`).catch(() => "");
      const done = await this.shown("Done");
      if (done) await this.tap(done);
      return String(value || "").trim() === name;
    },
    async tapAt(x, y) {
      await call("POST", `/session/${id}/execute/sync`, { script: "mobile: tap", args: [{ x: screen.width * x, y: screen.height * y }] });
    },
    async swipeDown() {
      await call("POST", `/session/${id}/execute/sync`, { script: "mobile: dragFromToForDuration", args: [{ fromX: screen.width / 2, fromY: screen.height * 0.3, toX: screen.width / 2, toY: screen.height * 0.92, duration: 0.3 }] });
    },
    async type(text) {
      const focused = await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: "hasKeyboardFocus == 1" });
      const target = focused.length ? elementId(focused[0]) : lastField;
      if (!target) throw new Error("no field has the keyboard");
      await call("POST", `/session/${id}/element/${target}/value`, { text });
    },
    async press(key) {
      if (key === "Escape") {
        const shut = (await this.shown("Close")) || (await this.shown("Back"));
        if (shut) await this.tap(shut);
        return;
      }
      const focused = await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: "hasKeyboardFocus == 1" });
      const target = focused.length ? elementId(focused[0]) : lastField;
      if (target) await call("POST", `/session/${id}/element/${target}/value`, { text: key === "Enter" ? "\n" : key });
    },
    async shot() { return Buffer.from(await call("GET", `/session/${id}/screenshot`), "base64"); },
    async relaunch() {
      await call("POST", `/session/${id}/execute/sync`, { script: "mobile: terminateApp", args: [{ bundleId }] }).catch(() => {});
      await call("POST", `/session/${id}/execute/sync`, { script: "mobile: activateApp", args: [{ bundleId }] });
      await new Promise(done => setTimeout(done, 12000));
      await call("POST", `/session/${id}/execute/sync`, { script: "mobile: tap", args: [{ x: screen.width / 2, y: screen.height / 2 }] });
      await new Promise(done => setTimeout(done, 1000));
    },
    async close() { await call("DELETE", `/session/${id}`).catch(() => {}); },
  };
}

export async function walkDevice(driver, steps, names, answerCommand, typing = []) {
  for (const [index, step] of steps.entries()) {
    const what = describe(step, names);
    try {
      const stopped = await stepOnDevice(driver, step, what, index, names, answerCommand, typing);
      if (stopped) return stopped;
    } catch (error) {
      return { ok: false, index, step: what, kind: "device-error", onScreen: [String(error.message || error).slice(0, 200)] };
    }
  }
  return { ok: true };
}

const pause = ms => new Promise(done => setTimeout(done, ms));
const CONFIRM_KEYS = ["OK", "Confirm", "Yes"];

async function shownNow(driver, label) {
  return driver.shown ? driver.shown(label) : driver.find(label);
}

async function seenWithin(driver, label, within) {
  const until = Date.now() + within;
  for (;;) {
    const node = await shownNow(driver, label);
    if (node) return node;
    if (Date.now() > until) return driver.find(label);
    await pause(2000);
  }
}

async function goneWithin(driver, label, within) {
  const until = Date.now() + (within || 1200);
  for (;;) {
    if (!(await shownNow(driver, label))) return true;
    if (Date.now() > until) return false;
    await pause(2000);
  }
}

async function stepOnDevice(driver, step, what, index, names, answerCommand, typing) {
  const stop = async kind => ({ ok: false, index, step: what, kind, onScreen: await driver.names() });
  if (step.optional) {
    const { optional, ...rest } = step;
    await stepOnDevice(driver, rest, what, index, names, answerCommand, typing);
    return null;
  }
  if ((step.choose && !step.from) || (step.swipeDown && !driver.swipeDown) || (step.shut && !driver.tapAt) || step.turn || step.file || step.icons || step.plexSignIn || step.plays || step.on || step.tapAny || step.gif || step.picture || step.reload || step.back) return { ok: false, index, step: what, kind: "browser-only", onScreen: [] };
  if (step.wait) {
    await pause(step.wait);
    return null;
  }
  if (step.press) {
    await driver.press(step.press);
    await pause(800);
    return null;
  }
  if (step.answer) {
    if (!answerCommand) return { ok: false, index, step: what, kind: "needs-partner", onScreen: [] };
    execSync(answerCommand, { stdio: "inherit" });
    await pause(3000);
    return null;
  }
  if (step.type) {
    await driver.type(fill(step.type, names));
    await pause(900);
    if (driver.shot) typing.push({ what, png: await driver.shot() });
    return null;
  }
  if (step.shut) {
    const close = await shownNow(driver, "Close");
    if (close) await driver.tap(close, false);
    else await driver.tapAt(0.5, 0.12);
    await pause(1200);
    return null;
  }
  if (step.swipeDown) {
    const label = typeof step.swipeDown === "string" ? fill(step.swipeDown, names) : null;
    for (let tries = 0; tries < 4; tries++) {
      await driver.swipeDown();
      await pause(1200);
      if (!label || !(await shownNow(driver, label))) return null;
    }
    return stop("still-shown");
  }
  if (step.gone) return (await goneWithin(driver, fill(step.gone, names), step.within)) ? null : stop("still-shown");
  if (step.choose) {
    const box = await driver.find(fill(step.from, names));
    if (!box) return stop("nothing-to-tap");
    await driver.tap(box, false);
    await pause(1200);
    if (!(await driver.pick(fill(step.choose, names)))) return stop("not-a-choice");
    await pause(800);
    return null;
  }
  const label = fill(step.tap || step.hold || step.see, names);
  const node = step.within ? await seenWithin(driver, label, step.within) : await driver.find(label);
  if (!node) return stop(step.see ? "not-shown" : "nothing-to-tap");
  if (step.see) return null;
  await driver.tap(node, Boolean(step.hold));
  await pause(1200);
  if (step.accept) {
    for (const key of CONFIRM_KEYS) {
      const yes = await shownNow(driver, key);
      if (!yes) continue;
      await driver.tap(yes, false);
      await pause(1200);
      return null;
    }
    return stop("no-question-shown");
  }
  return null;
}

function options(argv) {
  const opts = { android: false, serial: null, pkg: "chat.commy.mobile.beta", ios: false, appium: "http://127.0.0.1:4725", udid: null, wdaPort: null, wdaDir: null, bundleId: "chat.commy.mobile.beta", phone: true, current: null, friend: null, server: null, feature: null, answer: null, out: "ux-bench/reach-device-out", since: null };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--android") opts.android = true;
    else if (arg === "--serial") opts.serial = argv[++i];
    else if (arg === "--package") opts.pkg = argv[++i];
    else if (arg === "--ios") opts.ios = true;
    else if (arg === "--appium") opts.appium = argv[++i];
    else if (arg === "--udid") opts.udid = argv[++i];
    else if (arg === "--wda-port") opts.wdaPort = Number(argv[++i]);
    else if (arg === "--wda-dir") opts.wdaDir = argv[++i];
    else if (arg === "--bundle") opts.bundleId = argv[++i];
    else if (arg === "--wide") opts.phone = false;
    else if (arg === "--current") opts.current = argv[++i];
    else if (arg === "--friend") opts.friend = argv[++i];
    else if (arg === "--server") opts.server = argv[++i];
    else if (arg === "--feature") opts.feature = argv[++i];
    else if (arg === "--answer") opts.answer = argv[++i];
    else if (arg === "--out") opts.out = argv[++i];
    else if (arg === "--since") opts.since = argv[++i];
    else throw new Error(`unknown option ${arg}`);
  }
  if (opts.android === opts.ios) throw new Error("pass --android or --ios");
  if (!opts.current || !opts.friend) throw new Error("pass --current (the server open on the device now) and --friend (a friend for the call checks)");
  return opts;
}

async function run() {
  const opts = options(process.argv.slice(2));
  const out = resolve(opts.out);
  mkdirSync(out, { recursive: true });
  const stamp = new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "");
  const names = { current: opts.current, friend: opts.friend, server: opts.server || `Reach ${stamp}` };
  const form = opts.phone ? "phone" : "wide";
  const wanted = opts.feature ? opts.feature.split(",") : null;
  const features = FEATURES.filter(feature => !feature.manual && !feature.needs && feature[form] && (!wanted || wanted.includes(feature.id)) && (!feature.only || feature.only.includes(form) || (opts.android && feature.only.includes("android")) || (opts.ios && feature.only.includes("ios"))));
  const driver = opts.android ? androidDriver(opts.serial, opts.pkg) : await iosDriver(opts.appium, opts.udid, opts.bundleId, { port: opts.wdaPort, dir: opts.wdaDir });
  const rows = [];
  let made = false;
  try {
    for (const feature of features) {
      const start = feature.start ? STARTS[feature.start] : null;
      let result = { ok: true };
      const typing = [];
      try {
        await driver.relaunch();
      } catch (error) {
        result = { ok: false, index: 0, step: "open the app", kind: "device-error", during: String(error && error.message || error).split("\n")[0], onScreen: [] };
      }
      if (result.ok && start && !(feature.start === "new-server" && made)) {
        result = await walkDevice(driver, start[form], names, opts.answer, typing);
        if (feature.start === "new-server" && result.ok) { made = true; names.current = names.server; }
        if (!result.ok) result.during = `getting to ${start.about}`;
      }
      if (result.ok) {
        result = await walkDevice(driver, feature[form], names, opts.answer, typing);
        if (!result.ok) result.during = feature.about;
      }
      const row = { feature: feature.id, prs: feature.prs, about: feature.about, device: driver.name, ...result };
      row.picture = `${driver.name}__${feature.id}.png`;
      writeFileSync(join(out, row.picture), await driver.shot().catch(() => Buffer.alloc(0)));
      row.typing = typing.map((item, n) => {
        const picture = `${driver.name}__${feature.id}__typing-${n + 1}.png`;
        writeFileSync(join(out, picture), item.png);
        return { after: item.what, picture };
      });
      rows.push(row);
      console.log(`${row.ok ? "ok  " : "FAIL"} ${driver.name}/${feature.id}${row.ok ? "" : `: stopped at ${row.step} (${row.kind})`}`);
      if (start && start.after) await walkDevice(driver, start.after[form], names, null).catch(() => {});
    }
  } finally {
    await driver.close();
  }
  const missing = opts.since ? uncovered(featurePrsSince(opts.since)) : [];
  writeFileSync(join(out, "results.json"), JSON.stringify({ names, rows, missing }, null, 2));
  console.log(`results: ${join(out, "results.json")}`);
  return rows.some(row => !row.ok) ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) run().then(code => process.exit(code), error => { console.error(error); process.exit(2); });
