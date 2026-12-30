import { execFileSync, execSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { FEATURES, STARTS, featurePrsSince, fill, prsSince, uncovered } from "./features.mjs";
import { describe, signInAccount, totpCode } from "./reach.mjs";

export function namesFromIosSource(xml) {
  const text = value => value.replace(/&#10;/g, "\n").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&apos;/g, "'").replace(/&amp;/g, "&");
  const names = [];
  for (const [tag] of xml.matchAll(/<XCUIElementType\w+\s[^>]*>/g)) {
    const label = /\slabel="([^"]*)"/.exec(tag);
    if (/\svisible="true"/.test(tag) && label && label[1]) names.push(text(label[1]));
  }
  return [...new Set(names)];
}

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
    nodes.push({ names, left, top, right, bottom, enabled: attr(tag, "enabled") !== "false", clickable: attr(tag, "clickable") === "true", pkg: attr(tag, "package"), field: attr(tag, "class") === "android.widget.EditText", check: /CheckBox|Switch/.test(attr(tag, "class")), dialog: /Dialog/.test(attr(tag, "class")), list: /Spinner|ComboBox/.test(attr(tag, "class")), scrollable: attr(tag, "scrollable") === "true", id: attr(tag, "resource-id") });
  }
  return nodes;
}

export function nameScore(node, name, loose = false) {
  const want = name.toLowerCase();
  if (node.names.includes(name)) return 4;
  const lower = node.names.map(text => text.toLowerCase());
  if (lower.includes(want)) return 3;
  if (lower.some(text => text.startsWith(want + " ") || text.startsWith(want + ":") || text.startsWith(want + "(") || text.startsWith(want + ",") || text.startsWith(want + "."))) return 2;
  if (loose && lower.some(text => text.includes(want))) return 1;
  return 0;
}

export function keyOverLabel(key, label, name) {
  if (!key) return label;
  if (!label) return key;
  return nameScore(key, name) >= nameScore(label, name) ? key : label;
}

export function keyAbove(keys, caption) {
  const middle = (caption.left + caption.right) / 2;
  const round = key => {
    const width = key.right - key.left, height = key.bottom - key.top;
    return height >= 0.6 * width && height <= 1.6 * width && width <= 2.5 * (caption.right - caption.left);
  };
  return keys.find(key => key.enabled && round(key) && key.left <= middle && key.right >= middle && key.bottom <= caption.top + 2 && caption.top - key.bottom <= 40) || null;
}

export function pickByName(nodes, name, screen, loose = false, headerGap = 4) {
  const score = node => nameScore(node, name, loose);
  const shown = node => node.right > node.left && node.bottom > node.top && node.right > 0 && node.bottom > 0 && node.left < screen.width && node.top < screen.height;
  const found = nodes.filter(node => shown(node) && node.enabled && score(node));
  const header = node => found.some(item => item !== node && item.names[0] === node.names[0] && Math.abs(item.top - node.bottom) <= headerGap && item.left < node.right + 40 && item.right > node.left);
  return found.filter(node => !header(node)).sort((a, b) => score(b) - score(a) || Number(b.clickable) - Number(a.clickable) || nodes.indexOf(a) - nodes.indexOf(b))[0] || null;
}

export function fieldFor(nodes, node) {
  if (!node || node.field) return node;
  const across = field => field.left < node.right && field.right > node.left;
  const inside = nodes.find(field => field.field && field.enabled && across(field) && field.top >= node.top && field.bottom <= node.bottom);
  if (inside) return inside;
  if (node.clickable) return node;
  const height = node.bottom - node.top;
  return nodes.find(field => field.field && field.enabled && across(field) && field.top >= node.bottom - 2 && field.top <= node.bottom + Math.max(3 * height, 40)) || node;
}

export function listBoxFor(nodes, label) {
  if (!label) return null;
  const height = Math.max(label.bottom - label.top, 24);
  const near = box => box.list && box.enabled && box.top >= label.top - height && box.top - label.bottom <= 6 * height;
  const gap = box => Math.max(0, box.top - label.bottom) + Math.max(0, box.left - label.right, label.left - box.right);
  return nodes.filter(near).sort((a, b) => gap(a) - gap(b))[0] || null;
}

const middleOf = node => (node.top + node.bottom) / 2;
const bandOf = nodes => ({ left: Math.min(...nodes.map(node => node.left)), right: Math.max(...nodes.map(node => node.right)), top: Math.min(...nodes.map(node => node.top)), bottom: Math.max(...nodes.map(node => node.bottom)) });

export function sideRows(nodes, screen) {
  const inBody = node => node.top >= screen.height * 0.08 && node.bottom <= screen.height * 0.85 && node.bottom - node.top < screen.height / 6;
  const scrollers = nodes.filter(node => node.scrollable && inBody(node) && node.right - node.left >= screen.width / 2);
  if (scrollers.length) return scrollers.map(node => bandOf([node]));
  const keys = nodes.filter(node => node.clickable !== false && node.enabled && inBody(node)).sort((a, b) => middleOf(a) - middleOf(b));
  const rows = [];
  for (const key of keys) {
    const row = rows.find(items => Math.abs(middleOf(items[0]) - middleOf(key)) <= 6);
    if (row) row.push(key);
    else rows.push([key]);
  }
  return rows.filter(row => row.length >= 3 && Math.max(...row.map(key => key.right)) >= screen.width - 48).map(bandOf);
}

export function fieldBelowReach(node, screen) {
  return (node.top + node.bottom) / 2 > screen.height * 0.75;
}

export const ANDROID_CLEANUP_MS = 140000;
export const IOS_CLEANUP_MS = 200000;

export function outOfTime(now, deadline, madeCount, cleanupMs) {
  return now + (madeCount + 1) * cleanupMs > deadline;
}

export function sameSpot(a, b) {
  return Boolean(a && b) && a.left === b.left && a.top === b.top && a.right === b.right && a.bottom === b.bottom;
}

export function keyFor(nodes, node) {
  if (!node || node.clickable || node.field) return node;
  const across = check => check.check && check.clickable && check.enabled && !check.names.length && check.left >= node.right - 2 && check.left - node.right <= 120 && check.top < node.bottom && check.bottom > node.top;
  const toggle = nodes.find(across);
  if (toggle) return toggle;
  const middle = (node.left + node.right) / 2, width = node.right - node.left, gap = Math.max(node.bottom - node.top, 24);
  const above = key => key.clickable && key.enabled && key.left <= middle && key.right >= middle && key.bottom <= node.top + 2 && node.top - key.bottom <= gap && key.right - key.left <= 4 * width;
  return nodes.find(above) || node;
}

export function rowKeyFor(nodes, name, screen) {
  const asked = /^Actions for (.+)$/.exec(name);
  const label = asked && pickByName(nodes, asked[1], screen);
  if (!label) return null;
  const middle = (label.top + label.bottom) / 2;
  return nodes.find(key => key.clickable && key.enabled && !key.names.length && key.left >= label.right && key.top <= middle && key.bottom >= middle) || null;
}

export function fieldsFromHtml(html) {
  const attr = (tag, name) => (new RegExp(`\\s${name}="([^"]*)"`).exec(tag) || [])[1] || "";
  return (html.match(/<(?:input|textarea)\b[^>]*>/g) || [])
    .map(tag => ({ id: attr(tag, "id"), names: [attr(tag, "aria-label"), attr(tag, "placeholder")].filter(Boolean) }))
    .filter(field => field.id && field.names.length);
}

export function fieldIdFor(fields, name) {
  const want = name.toLowerCase();
  const matches = text => {
    const lower = text.toLowerCase();
    const hash = lower.indexOf("#");
    return lower === want || (hash > 0 && want.startsWith(lower.slice(0, hash + 1)));
  };
  const field = fields.find(item => item.names.some(matches));
  return field ? field.id : null;
}

export function nodeWithId(nodes, id, screen) {
  if (!id) return null;
  return nodes.find(node => node.id === id && node.enabled && node.right > node.left && node.bottom > node.top && node.bottom > 0 && node.top < screen.height) || null;
}

const UI_FIELDS = (() => {
  try {
    return fieldsFromHtml(readFileSync(fileURLToPath(new URL("../../index.html", import.meta.url)), "utf8"));
  } catch {
    return [];
  }
})();

export function titleOf(nodes, screen, pkg = "") {
  const top = node => node.top >= screen.height * 0.03 && node.bottom <= screen.height * 0.16 && node.left < screen.width * 0.5;
  const ours = node => !pkg || !node.pkg || node.pkg === pkg;
  const tallest = nodes.filter(node => node.names.length && node.enabled && ours(node) && top(node)).sort((a, b) => (b.bottom - b.top) - (a.bottom - a.top) || a.top - b.top)[0];
  return tallest ? tallest.names[0] : null;
}

export function serverFromWindowTitle(title) {
  const found = /^(.+) - Commy$/.exec(String(title || "").trim());
  return found ? found[1] : null;
}

const DROPDOWN_LABEL = "com.google.android.webview:id/dropdown_label";

export function dropdownRows(nodes) {
  return nodes.filter(node => node.id === DROPDOWN_LABEL && node.names.length);
}

export function dropdownChoice(rows, name) {
  return rows.find(row => row.names[0] === name) || rows.find(row => row.names[0].startsWith(`${name} (`)) || null;
}

export function dropdownBounds(rows) {
  return {
    left: Math.min(...rows.map(row => row.left)),
    right: Math.max(...rows.map(row => row.right)),
    top: Math.min(...rows.map(row => row.top)),
    bottom: Math.max(...rows.map(row => row.bottom)),
  };
}

export function adbText(text) {
  return text.replace(/[^A-Za-z0-9 ]/g, letter => `\\${letter}`).replace(/ /g, "%s");
}

const PICK_SCROLLS = 12;
const SIDE_SWIPES = 3;
const IOS_HEADER_GAP = 40;
const AWAKE_FOR = 45000;
const LEAVING_KEYS = ["Escape", "Back"];
const APP_PERMISSIONS = ["android.permission.CAMERA", "android.permission.RECORD_AUDIO", "android.permission.POST_NOTIFICATIONS"];

const ANDROID_KEYS = { Enter: "66", Escape: "111", Backspace: "67", Tab: "61", Back: "4" };

function androidDriver(serial, pkg) {
  const adb = (...args) => execFileSync("adb", [...(serial ? ["-s", serial] : []), ...args], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, stdio: ["ignore", "pipe", "pipe"] });
  const size = /(\d+)x(\d+)/.exec(adb("shell", "wm", "size").split("\n").filter(Boolean).pop());
  const screen = { width: Number(size[1]), height: Number(size[2]) };
  let woken = 0;
  const wake = () => {
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP");
    woken = Date.now();
  };
  const dump = () => {
    if (Date.now() - woken > AWAKE_FOR) wake();
    try {
      adb("shell", "uiautomator", "dump", "/sdcard/reach-ui.xml");
    } catch {
      execSync("sleep 1");
      adb("shell", "uiautomator", "dump", "/sdcard/reach-ui.xml");
    }
    return parseAndroidDump(adb("exec-out", "cat", "/sdcard/reach-ui.xml"));
  };
  const ours = nodes => nodes.some(node => node.pkg === pkg && node.names.length);
  const launch = () => adb("shell", "monkey", "-p", pkg, "-c", "android.intent.category.LAUNCHER", "1");
  for (const permission of APP_PERMISSIONS) {
    try {
      adb("shell", "pm", "grant", pkg, permission);
    } catch {}
  }
  return {
    name: "android",
    async names() { return [...new Set(dump().filter(node => node.bottom > 0 && node.top < screen.height).flatMap(node => node.names.slice(0, 1)))]; },
    async title() { return titleOf(dump(), screen, pkg); },
    async ready(within = 30000) {
      const until = Date.now() + within;
      for (;;) {
        if (ours(dump())) return true;
        if (Date.now() > until) return false;
        await new Promise(done => setTimeout(done, 1500));
      }
    },
    async find(name, scrolls = 2) {
      for (let tries = 0; tries < scrolls + 2; tries++) {
        const look = (exact = false) => {
          const nodes = dump();
          const picked = pickByName(nodes, name, screen);
          const named = exact && picked && nameScore(picked, name) < 4 ? null : picked;
          return keyFor(nodes, fieldFor(nodes, named)) || nodeWithId(nodes, fieldIdFor(UI_FIELDS, name), screen) || (exact && picked && !named ? null : rowKeyFor(nodes, name, screen));
        };
        const node = look(tries === 0);
        const lowField = node && node.field && tries <= scrolls && fieldBelowReach(node, screen);
        if (node && !lowField && (tries < 2 || sameSpot(node, look()))) return node;
        if (node && !lowField) continue;
        if (lowField) {
          adb("shell", "input", "swipe", String(screen.width / 2), String(screen.height * 0.7), String(screen.width / 2), String(screen.height * 0.4), "600");
          await new Promise(done => setTimeout(done, 1500));
          continue;
        }
        if (tries >= 1 && tries <= scrolls) adb("shell", "input", "swipe", String(screen.width / 2), String(screen.height * 0.7), String(screen.width / 2), String(screen.height * 0.35), "300");
        await new Promise(done => setTimeout(done, tries >= 1 ? 1500 : 900));
      }
      for (let tries = 0; scrolls > 0 && !dump().some(node => node.dialog) && tries < scrolls + 2; tries++) {
        adb("shell", "input", "swipe", String(screen.width / 2), String(screen.height * 0.3), String(screen.width / 2), String(screen.height * 0.75), "300");
        await new Promise(done => setTimeout(done, 1500));
        const nodes = dump();
        const node = keyFor(nodes, fieldFor(nodes, pickByName(nodes, name, screen)));
        if (node) return node;
      }
      return scrolls > 0 ? this.findSideways(name) : null;
    },
    async findSideways(name) {
      for (const row of sideRows(dump(), screen)) {
        const y = String(Math.round(middleOf(row)));
        for (let swipes = 0; swipes < SIDE_SWIPES; swipes++) {
          adb("shell", "input", "swipe", String(Math.round(screen.width * 0.8)), y, String(Math.round(screen.width * 0.2)), y, "400");
          await new Promise(done => setTimeout(done, 900));
          const nodes = dump();
          const node = keyFor(nodes, fieldFor(nodes, pickByName(nodes, name, screen)));
          if (node) return node;
        }
      }
      return null;
    },
    async listBox(name) {
      const nodes = dump();
      return listBoxFor(nodes, pickByName(nodes, name, screen));
    },
    async tap(node, hold) {
      const x = String(Math.round((node.left + node.right) / 2)), y = String(Math.round((node.top + node.bottom) / 2));
      if (process.env.REACH_DEBUG) console.log(`tap ${node.names[0] || node.id || "unnamed"} at ${x},${y}`);
      if (hold) adb("shell", "input", "swipe", x, y, x, y, "900");
      else adb("shell", "input", "tap", x, y);
    },
    async shown(name) { return pickByName(dump(), name, screen, true); },
    async pick(name) {
      const until = Date.now() + 4000;
      let rows = dropdownRows(dump());
      while (!rows.length && Date.now() < until) {
        await new Promise(done => setTimeout(done, 500));
        rows = dropdownRows(dump());
      }
      if (!rows.length) {
        const node = await this.find(name, PICK_SCROLLS);
        if (node) await this.tap(node);
        return Boolean(node);
      }
      for (let tries = 0; tries <= PICK_SCROLLS; tries++) {
        const row = dropdownChoice(rows, name);
        if (row) {
          await this.tap(row);
          return true;
        }
        const list = dropdownBounds(rows);
        const x = String(Math.round((list.left + list.right) / 2));
        adb("shell", "input", "swipe", x, String(Math.round(list.bottom - (list.bottom - list.top) * 0.25)), x, String(Math.round(list.top + (list.bottom - list.top) * 0.25)), "1500");
        await new Promise(done => setTimeout(done, 900));
        rows = dropdownRows(dump());
        if (!rows.length) return false;
      }
      return false;
    },
    async tapAt(x, y) { adb("shell", "input", "tap", String(Math.round(screen.width * x)), String(Math.round(screen.height * y))); },
    async back() {
      adb("shell", "input", "keyevent", ANDROID_KEYS.Back);
      await new Promise(done => setTimeout(done, 1500));
      if (await this.ready(5000)) return;
      launch();
      await this.ready();
    },
    async swipeDown() { adb("shell", "input", "swipe", String(screen.width / 2), String(Math.round(screen.height * 0.3)), String(screen.width / 2), String(Math.round(screen.height * 0.92)), "350"); },
    async type(text) { adb("shell", "input", "text", adbText(text)); },
    async press(key) {
      adb("shell", "input", "keyevent", ANDROID_KEYS[key] || key);
      if (!LEAVING_KEYS.includes(key)) return false;
      await new Promise(done => setTimeout(done, 1500));
      if (ours(dump())) return false;
      launch();
      await this.ready();
      return true;
    },
    async shot() { return execFileSync("adb", [...(serial ? ["-s", serial] : []), "exec-out", "screencap", "-p"], { maxBuffer: 64 * 1024 * 1024 }); },
    async relaunch() {
      wake();
      adb("shell", "wm", "dismiss-keyguard");
      adb("shell", "am", "force-stop", pkg);
      launch();
      await new Promise(done => setTimeout(done, 6000));
      await this.ready();
    },
    async close() {},
  };
}

export function iosCapabilities({ udid, bundleId, real = false, wdaPort = null, wdaDir = null, wdaBundle = null, mjpegPort = null }) {
  const caps = { platformName: "iOS", "appium:automationName": "XCUITest", "appium:udid": udid, "appium:bundleId": bundleId, "appium:noReset": true, "appium:newCommandTimeout": 600, "appium:wdaLaunchTimeout": 600000, "appium:wdaConnectionTimeout": 600000 };
  if (!real) caps["appium:isHeadless"] = true;
  if (wdaPort) caps["appium:wdaLocalPort"] = wdaPort;
  if (wdaDir) caps["appium:derivedDataPath"] = wdaDir;
  if (real && wdaDir) caps["appium:usePrebuiltWDA"] = true;
  if (wdaBundle) caps["appium:updatedWDABundleId"] = wdaBundle;
  if (mjpegPort) caps["appium:mjpegServerPort"] = mjpegPort;
  if (real) caps["appium:autoAcceptAlerts"] = true;
  return caps;
}

async function iosDriver(appium, udid, bundleId, wda = {}) {
  const call = async (method, path, body) => {
    const response = await fetch(`${appium}${path}`, { method, headers: { "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
    const data = await response.json();
    if (!response.ok) throw new Error(`${method} ${path}: ${JSON.stringify(data.value).slice(0, 300)}`);
    return data.value;
  };
  const session = await call("POST", "/session", { capabilities: { alwaysMatch: iosCapabilities({ udid, bundleId, real: wda.real, wdaPort: wda.port, wdaDir: wda.dir, wdaBundle: wda.bundle, mjpegPort: wda.mjpeg }) } });
  const id = session.sessionId;
  const quote = text => text.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
  const elementId = element => element["element-6066-11e4-a07f-4e5e1b8a3c9b"] || element.ELEMENT;
  const window = await call("GET", `/session/${id}/window/rect`);
  const screen = { width: window.width, height: window.height };
  let lastField = null;
  let lastFieldName = null;
  let dumps = 0;
  const fieldNamed = q => `visible == 1 AND type IN {"XCUIElementTypeTextField", "XCUIElementTypeTextView", "XCUIElementTypeSecureTextField"} AND (label ==[c] "${q}" OR name ==[c] "${q}" OR placeholderValue ==[c] "${q}")`;
  const typingTarget = async () => {
    const focused = await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: "hasKeyboardFocus == 1" });
    if (focused.length) return elementId(focused[0]);
    if (lastField) return lastField;
    if (lastFieldName) {
      const named = await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: fieldNamed(quote(lastFieldName)) });
      if (named.length) {
        lastField = elementId(named[0]);
        return lastField;
      }
    }
    if (await keyboardUp()) return null;
    const fields = await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: 'visible == 1 AND type IN {"XCUIElementTypeTextField", "XCUIElementTypeTextView", "XCUIElementTypeSecureTextField"}' });
    if (fields.length === 1) {
      lastField = elementId(fields[0]);
      await call("POST", `/session/${id}/element/${lastField}/click`, {});
    }
    return lastField;
  };
  const dialogOpen = async () => (await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: 'label ENDSWITH ", web dialog"' })).length > 0;
  const keyboardUp = async () => (await call("POST", `/session/${id}/elements`, { using: "-ios predicate string", value: 'type == "XCUIElementTypeKeyboard"' })).length > 0;
  const sendKeys = async text => {
    for (let tries = 0; ; tries++) {
      const target = await typingTarget();
      if (!target && (await keyboardUp())) {
        await call("POST", `/session/${id}/execute/sync`, { script: "mobile: keys", args: [{ keys: [...text] }] });
        return true;
      }
      if (!target) return false;
      try {
        await call("POST", `/session/${id}/element/${target}/value`, { text });
        return true;
      } catch (error) {
        if (tries >= 2 || !/stale element/.test(String(error.message || error))) throw error;
        lastField = null;
        await new Promise(done => setTimeout(done, 1000));
        const again = await typingTarget();
        const value = again ? await call("GET", `/session/${id}/element/${again}/attribute/value`).catch(() => "") : "";
        if (text !== "\n" && String(value || "").includes(text)) return true;
      }
    }
  };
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
    async names() {
      const fromSource = namesFromIosSource(String(await call("GET", `/session/${id}/source`).catch(() => "")));
      return fromSource.length ? fromSource : [...new Set((await nodesFor('visible == 1 AND label != ""')).flatMap(node => node.names))];
    },
    async title() {
      const windows = await nodesFor('label ENDSWITH " - Commy"');
      return windows.map(node => serverFromWindowTitle(node.names[0])).find(Boolean) || titleOf(await nodesFor('visible == 1 AND type != "XCUIElementTypeOther" AND label != ""'), screen);
    },
    async find(name, scrolls = 2) {
      const q = quote(name);
      for (let tries = 0; tries < 2 * scrolls + 4; tries++) {
        const field = (await nodesFor(fieldNamed(q)))[0];
        if (field) return { ...field, fieldName: name };
        const named = `(label CONTAINS[c] "${q}" OR name ==[c] "${q}")`;
        const topFirst = (await dialogOpen()) ? list => list.reverse() : list => list;
        const key = pickByName(topFirst(await nodesFor(`visible == 1 AND type IN {"XCUIElementTypeButton", "XCUIElementTypeLink", "XCUIElementTypeCell", "XCUIElementTypeSwitch"} AND ${named}`)), name, screen, false, IOS_HEADER_GAP);
        const found = keyOverLabel(key, pickByName(topFirst(await nodesFor(`visible == 1 AND ${named}`)), name, screen, false, IOS_HEADER_GAP), name);
        const node = found && (tries > 0 || nameScore(found, name) === 4) ? found : null;
        if (node && node !== key && (await call("GET", `/session/${id}/element/${node.eid}/attribute/type`).catch(() => "")) === "XCUIElementTypeStaticText") {
          return keyAbove(await nodesFor('visible == 1 AND type == "XCUIElementTypeButton"'), node) || node;
        }
        if (node) return node;
        if (process.env.REACH_DEBUG) console.log(`find ${name} try ${tries}: ${found ? `${found.names[0]} (score ${nameScore(found, name)})` : "nothing"}`);
        const direction = tries < scrolls + 2 ? "up" : "down";
        if (tries >= 1 && (tries <= scrolls || (scrolls > 0 && tries >= scrolls + 2 && !(await dialogOpen())))) await call("POST", `/session/${id}/execute/sync`, { script: "mobile: swipe", args: [{ direction }] }).catch(() => {});
        await new Promise(done => setTimeout(done, 900));
      }
      return scrolls > 0 ? this.findSideways(name) : null;
    },
    async findSideways(name) {
      const q = quote(name);
      for (const row of sideRows(await nodesFor('visible == 1 AND type == "XCUIElementTypeButton"'), screen)) {
        const y = middleOf(row);
        for (let swipes = 0; swipes < SIDE_SWIPES; swipes++) {
          await call("POST", `/session/${id}/execute/sync`, { script: "mobile: dragFromToForDuration", args: [{ fromX: screen.width * 0.8, fromY: y, toX: screen.width * 0.2, toY: y, duration: 0.3 }] }).catch(() => {});
          await new Promise(done => setTimeout(done, 900));
          const node = pickByName(await nodesFor(`visible == 1 AND (label CONTAINS[c] "${q}" OR name ==[c] "${q}")`), name, screen, false, IOS_HEADER_GAP);
          if (node) return node;
        }
      }
      return null;
    },
    async listBox(name) {
      const q = quote(name);
      const boxes = await nodesFor(`visible == 1 AND type IN {"XCUIElementTypePopUpButton", "XCUIElementTypeComboBox", "XCUIElementTypeOther"} AND (label ==[c] "${q}" OR name ==[c] "${q}")`);
      return boxes.find(box => box.bottom - box.top >= 24 && box.bottom - box.top <= 120) || null;
    },
    async tap(node, hold) {
      if (process.env.REACH_DEBUG) console.log(`${new Date().toISOString()} tap ${node.names[0] || "unnamed"} at ${Math.round((node.left + node.right) / 2)},${Math.round((node.top + node.bottom) / 2)}`);
      if (process.env.REACH_DUMP_DIR) writeFileSync(join(process.env.REACH_DUMP_DIR, `before-tap-${String(++dumps).padStart(3, "0")}-${(node.names[0] || "unnamed").replace(/[^\w]+/g, "-").slice(0, 40)}.xml`), String(await call("GET", `/session/${id}/source`).catch(error => String(error.message || error))));
      if (hold) await call("POST", `/session/${id}/execute/sync`, { script: "mobile: touchAndHold", args: [{ elementId: node.eid, duration: 0.9 }] });
      else {
        const kind = await call("GET", `/session/${id}/element/${node.eid}/attribute/type`).catch(() => "");
        if (/TextField|TextView/.test(kind)) {
          lastField = node.eid;
          lastFieldName = node.fieldName || null;
          await call("POST", `/session/${id}/element/${node.eid}/click`, {});
        }
        else {
          lastField = null;
          lastFieldName = null;
          await call("POST", `/session/${id}/execute/sync`, { script: "mobile: tap", args: [{ x: (node.left + node.right) / 2, y: (node.top + node.bottom) / 2 }] });
        }
      }
    },
    keyboardUp,
    async shown(name) {
      const q = quote(name);
      return pickByName(await nodesFor(`visible == 1 AND (label ==[c] "${q}" OR label BEGINSWITH[c] "${q} " OR label BEGINSWITH[c] "${q}," OR label BEGINSWITH[c] "${q}:" OR label BEGINSWITH[c] "${q}." OR label CONTAINS[c] "${q}" OR name ==[c] "${q}")`), name, screen, true);
    },
    async present(name) {
      const q = quote(name);
      return (await nodesFor(`label ==[c] "${q}" OR label BEGINSWITH[c] "${q} " OR label BEGINSWITH[c] "${q}," OR label CONTAINS[c] "${q}"`))[0] || null;
    },
    async pick(name) {
      const wheel = (await nodesFor('visible == 1 AND type == "XCUIElementTypePickerWheel"'))[0];
      if (!wheel) {
        const node = await this.find(name, PICK_SCROLLS);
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
      if (!(await sendKeys(text))) throw new Error("no field has the keyboard");
    },
    async press(key) {
      if (key === "Escape") {
        for (let tries = 0; tries < 4; tries++) {
          const shut = (await this.shown("Close")) || (await this.shown("Back"));
          if (!shut) return;
          await this.tap(shut);
          await new Promise(done => setTimeout(done, 1200));
          if (!(await dialogOpen())) return;
        }
        return;
      }
      await sendKeys(key === "Enter" ? "\n" : key);
    },
    async shot() { return Buffer.from(await call("GET", `/session/${id}/screenshot`), "base64"); },
    async source() { return String(await call("GET", `/session/${id}/source`)); },
    async back() {
      const shut = (await this.shown("Back")) || (await this.shown("Close"));
      if (shut) await this.tap(shut);
    },
    async relaunch() {
      await call("POST", `/session/${id}/execute/sync`, { script: "mobile: terminateApp", args: [{ bundleId }] }).catch(() => {});
      await call("POST", `/session/${id}/execute/sync`, { script: "mobile: activateApp", args: [{ bundleId }] });
      await new Promise(done => setTimeout(done, 12000));
      if (wda.real) return;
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
const UNREAD_ON_DEVICE = ["Muted while AFK", "Deafened while AFK"];
const BROWSER_ONLY = ["turn", "file", "icons", "plexSignIn", "plays", "on", "tapAny", "gif", "picture", "reload", "back", "listen", "signIn", "offline", "online", "quiet", "noUnread", "unread", "scrollBack", "away", "drag", "order"];
export const SKIPPED_KINDS = ["browser-only", "needs-partner"];

export function deviceCannot(step, driver = null) {
  if (step.optional) return false;
  if (step.choose && !step.from) return true;
  if ([step.see, step.gone].some(label => UNREAD_ON_DEVICE.includes(label))) return true;
  if (driver && step.swipeDown && !driver.swipeDown) return true;
  if (driver && step.shut && !driver.tapAt) return true;
  return BROWSER_ONLY.some(key => step[key] !== undefined && step[key] !== false);
}

export function deviceSteps(feature, form) {
  const start = feature.start ? STARTS[feature.start] : null;
  return [...(start ? start[form] || [] : []), ...(feature[form] || [])];
}

const DEVICE_NAMES = ["current", "server", "friend", "stamp"];

function placeholders(step) {
  return [...JSON.stringify(step).matchAll(/\{(\w+)\}/g)].map(match => match[1]);
}

export function needsOwnServer(feature, form) {
  return Boolean(feature.ownServer) || (feature[form] || []).some(step => step.tap === "Store" || step.tap === "Activities");
}

export function runsOnDevice(feature, form) {
  const steps = deviceSteps(feature, form);
  return Boolean(feature[form]) && !feature.manual && !feature.needs
    && !steps.some(step => deviceCannot(step) || (step.optional && step.plexSignIn) || placeholders(step).some(name => !DEVICE_NAMES.includes(name)));
}
const CONFIRM_KEYS = ["OK", "Confirm", "Yes"];

async function shownNow(driver, label) {
  return driver.shown ? driver.shown(label) : driver.find(label);
}

async function offScreen(driver, label) {
  return driver.present ? driver.present(label) : null;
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

async function listBoxNear(driver, name) {
  if (!driver.listBox) return driver.find(name);
  const box = await driver.listBox(name);
  if (box) return box;
  const label = await driver.find(name);
  return (label && (await driver.listBox(name))) || label;
}

async function stepOnDevice(driver, step, what, index, names, answerCommand, typing) {
  const stop = async kind => ({ ok: false, index, step: what, kind, onScreen: await driver.names() });
  if (step.device && step.device !== driver.name) return null;
  if (step.optional || step.brief) {
    const { optional, brief, ...rest } = step;
    await stepOnDevice(driver, rest, what, index, names, answerCommand, typing);
    return null;
  }
  if (deviceCannot(step, driver)) return { ok: false, index, step: what, kind: "browser-only", onScreen: [] };
  if (step.unlessTyping && driver.keyboardUp && (await driver.keyboardUp())) return null;
  const [pauseName, pauseMs] = (process.env.REACH_PAUSE_BEFORE || "").split("=");
  if (pauseName && (step.tap === pauseName || step.see === pauseName)) {
    if (process.env.REACH_DEBUG) console.log(`${new Date().toISOString()} waiting ${pauseMs} ms before ${pauseName}`);
    await pause(Number(pauseMs) || 0);
  }
  if (step.wait) {
    await pause(step.wait);
    return null;
  }
  if (step.press) {
    const reopened = await driver.press(step.press);
    await pause(800);
    if (reopened && names.made) {
      const back = await openServer(driver, names);
      if (!back.ok) return stop("app-closed");
    }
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
    const box = await listBoxNear(driver, fill(step.from, names));
    if (!box) return stop("nothing-to-tap");
    await driver.tap(box, false);
    await pause(1200);
    if (!(await driver.pick(fill(step.choose, names)))) return stop("not-a-choice");
    await pause(800);
    return null;
  }
  if (Array.isArray(step.see)) {
    for (const [n, text] of step.see.entries()) {
      const shown = n === step.see.length - 1 && step.within ? await seenWithin(driver, fill(text, names), step.within) : await shownNow(driver, fill(text, names));
      if (shown || (await offScreen(driver, fill(text, names)))) return null;
    }
    return stop("not-shown");
  }
  const label = fill(step.tap || step.hold || step.see, names);
  const node = (step.within ? await seenWithin(driver, label, step.within) : (step.see && driver.shown && (await driver.shown(label))) || await driver.find(label, step.scrolls)) || (step.or ? await driver.find(fill(step.or, names), step.scrolls) : null) || (step.see ? await offScreen(driver, label) : null);
  if (!node) return stop(step.see ? "not-shown" : "nothing-to-tap");
  if (step.see) return null;
  await driver.tap(node, Boolean(step.hold));
  await pause(step.quick ? 300 : 1200);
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

export const SIGN_IN_TITLE = "Sign in to Commy";
const SIGNED_IN = "Messages";

export const CLEANUP = {
  about: "delete the server this run made",
  phone: [{ tap: "{server}" }, { tap: "{server} options" }, { tap: "Server Settings" }, { tap: "Overview" }, { tap: "Delete Server", scrolls: 12 }, { wait: 1500 }, { tap: "Type the server name to confirm", unlessTyping: true }, { type: "{server}" }, { press: "Enter" }, { gone: "Type the server name to confirm", within: 20000 }],
  wide: [{ tap: "{server}" }, { tap: "Server Settings" }, { tap: "Overview" }, { tap: "Delete Server" }, { tap: "Type the server name to confirm" }, { type: "{server}" }, { press: "Enter" }, { gone: "Type the server name to confirm", within: 20000 }],
};

async function signedIn(driver) {
  return Boolean(await shownNow(driver, SIGNED_IN)) && !(await shownNow(driver, SIGN_IN_TITLE));
}

async function untilShown(driver, labels, within) {
  const until = Date.now() + within;
  for (;;) {
    for (const label of labels) {
      if (label === SIGNED_IN ? await signedIn(driver) : await shownNow(driver, label)) return label;
    }
    if (Date.now() > until) return null;
    await pause(3000);
  }
}

export async function signInOnDevice(driver, account, { within = 180000 } = {}) {
  const shown = await untilShown(driver, [SIGNED_IN, SIGN_IN_TITLE], 60000);
  if (shown === SIGNED_IN) return { state: "signed in" };
  if (!shown) return { state: "sign-in needed", reason: "the app showed neither its sign-in page nor its Messages tab" };
  if (!account) return { state: "sign-in needed", reason: "no stored sign-in for this phone" };
  const form = [{ tap: "Email" }, { type: account.email }, { tap: "Continue" }, { see: "Password", within: 30000 }, { tap: "Password" }, { type: account.password }, { tap: "Continue" }];
  const filled = await walkDevice(driver, form, {}, null);
  if (!filled.ok) return { state: "sign-in needed", reason: `the sign-in form stopped at step ${filled.index + 1} (${filled.kind})` };
  const next = await untilShown(driver, ["Sign-in code", SIGNED_IN], within);
  if (next === "Sign-in code") {
    if (!account.totp) return { state: "sign-in needed", reason: "the account asks for a two-step code and no two-step secret is stored" };
    if (Date.now() % 30000 > 25000) await pause(30000 - (Date.now() % 30000) + 500);
    const coded = await walkDevice(driver, [{ tap: "Sign-in code" }, { type: totpCode(account.totp) }, { tap: "Continue" }], {}, null);
    if (!coded.ok || !(await untilShown(driver, [SIGNED_IN], within))) return { state: "sign-in needed", reason: "the two-step code was not taken" };
  } else if (!next) return { state: "sign-in needed", reason: "the password was not taken" };
  await walkDevice(driver, [{ tap: "Got It", optional: true }], {}, null);
  return { state: "signed in again" };
}

export async function goHome(driver) {
  if (driver.ready) await driver.ready();
  for (let tries = 0; tries < 3; tries++) {
    const home = await shownNow(driver, "Home");
    if (home && (await shownNow(driver, SIGNED_IN))) {
      await driver.tap(home, false);
      await pause(1500);
      return true;
    }
    if (!driver.back) return false;
    await driver.back();
    await pause(1500);
  }
  return false;
}

export async function openServerName(driver, given) {
  if (given && given !== "auto") return given;
  await goHome(driver);
  return driver.title ? driver.title() : null;
}

export async function openServer(driver, names) {
  await goHome(driver);
  const title = driver.title ? await driver.title() : null;
  if (title === names.server) return { ok: true };
  if (!title) return { ok: false, index: 0, step: "read the open server's name", kind: "not-shown", onScreen: await driver.names() };
  return walkDevice(driver, [{ tap: title }, { tap: "{server}", scrolls: 12 }, { wait: 1500 }], names, null);
}


export function featuresFor({ form, android, ios, wanted = null, newPrs = null }) {
  return FEATURES.filter(feature => feature[form] && !feature.manual && !feature.needs
    && (!wanted || wanted.includes(feature.id))
    && (!newPrs || feature.prs.some(pr => newPrs.includes(pr)))
    && (!feature.only || feature.only.includes(form) || (android && feature.only.includes("android")) || (ios && feature.only.includes("ios"))));
}

export function pickFeatures({ newPrs = null, ...rest }) {
  const picked = featuresFor({ ...rest, newPrs });
  if (!newPrs || picked.length) return { features: picked, widened: false };
  return { features: featuresFor(rest), widened: true };
}

export function verdictOf(rows, signIn) {
  if (signIn && signIn.state === "sign-in needed") return { code: 4, line: `sign-in needed: ${signIn.reason}` };
  const failed = rows.filter(row => !row.ok && !row.skipped);
  const skipped = rows.filter(row => row.skipped);
  const passed = rows.filter(row => row.ok);
  return { code: failed.length ? 1 : 0, line: `${passed.length} passed, ${failed.length} failed, ${skipped.length} skipped` };
}

function options(argv) {
  const opts = { android: false, serial: null, pkg: "chat.commy.mobile.beta", ios: false, real: false, appium: "http://127.0.0.1:4725", udid: null, wdaPort: null, wdaDir: null, wdaBundle: null, mjpegPort: null, bundleId: "chat.commy.mobile.beta", phone: true, current: null, friend: null, server: null, feature: null, answer: null, out: "ux-bench/reach-device-out", since: null, newSince: null, signIn: false, keepServer: false, budget: 0, remove: null };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--android") opts.android = true;
    else if (arg === "--serial") opts.serial = argv[++i];
    else if (arg === "--package") opts.pkg = argv[++i];
    else if (arg === "--ios") opts.ios = true;
    else if (arg === "--real") opts.real = true;
    else if (arg === "--appium") opts.appium = argv[++i];
    else if (arg === "--udid") opts.udid = argv[++i];
    else if (arg === "--wda-port") opts.wdaPort = Number(argv[++i]);
    else if (arg === "--wda-dir") opts.wdaDir = argv[++i];
    else if (arg === "--wda-bundle") opts.wdaBundle = argv[++i];
    else if (arg === "--mjpeg-port") opts.mjpegPort = Number(argv[++i]);
    else if (arg === "--bundle") opts.bundleId = argv[++i];
    else if (arg === "--wide") opts.phone = false;
    else if (arg === "--current") opts.current = argv[++i];
    else if (arg === "--friend") opts.friend = argv[++i];
    else if (arg === "--server") opts.server = argv[++i];
    else if (arg === "--feature") opts.feature = argv[++i];
    else if (arg === "--answer") opts.answer = argv[++i];
    else if (arg === "--out") opts.out = argv[++i];
    else if (arg === "--since") opts.since = argv[++i];
    else if (arg === "--new-since") opts.newSince = argv[++i];
    else if (arg === "--sign-in") opts.signIn = true;
    else if (arg === "--keep-server") opts.keepServer = true;
    else if (arg === "--budget") opts.budget = Number(argv[++i]);
    else if (arg === "--remove") opts.remove = argv[++i];
    else throw new Error(`unknown option ${arg}`);
  }
  if (opts.android === opts.ios) throw new Error("pass --android or --ios");
  if (!opts.current || !opts.friend) throw new Error("pass --current (the server open on the device now, or auto to read it off the screen) and --friend (a friend for the call checks)");
  return opts;
}

async function saveShot(driver, out, picture) {
  writeFileSync(join(out, picture), await driver.shot().catch(() => Buffer.alloc(0)));
  return picture;
}

async function run() {
  const opts = options(process.argv.slice(2));
  const out = resolve(opts.out);
  mkdirSync(out, { recursive: true });
  const stamp = new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "");
  const names = { current: opts.current, friend: opts.friend, server: opts.server || `Reach ${stamp}`, stamp };
  const form = opts.phone ? "phone" : "wide";
  if (opts.remove) names.server = opts.remove;
  const { features, widened } = opts.remove ? { features: [], widened: false } : pickFeatures({ form, android: opts.android, ios: opts.ios, wanted: opts.feature ? opts.feature.split(",") : null, newPrs: opts.newSince ? prsSince(opts.newSince) : null });
  if (widened) console.log(`no journey is linked to a PR since ${opts.newSince}, so every journey runs`);
  const driver = opts.android ? androidDriver(opts.serial, opts.pkg) : await iosDriver(opts.appium, opts.udid, opts.bundleId, { real: opts.real, port: opts.wdaPort, dir: opts.wdaDir, bundle: opts.wdaBundle, mjpeg: opts.mjpegPort });
  const rows = [];
  const deadline = opts.budget ? Date.now() + opts.budget * 60000 : Infinity;
  let made = Boolean(opts.remove);
  const madeServers = opts.remove ? [opts.remove] : [];
  if (opts.remove) names.made = true;
  let signIn = null;
  let cleanup = null;
  try {
    await driver.relaunch();
    if (opts.signIn) {
      signIn = await signInOnDevice(driver, signInAccount());
      console.log(`sign-in: ${signIn.state}${signIn.reason ? ` (${signIn.reason})` : ""}`);
      if (signIn.state === "sign-in needed") await saveShot(driver, out, `${driver.name}__sign-in.png`);
    }
    if (!signIn || signIn.state !== "sign-in needed") {
      names.current = await openServerName(driver, opts.current);
      names.startedOn = names.current;
      if (!names.current) {
        await saveShot(driver, out, `${driver.name}__no-server-name.png`);
        throw new Error(`could not read the name of the server open on the device; pass --current. On screen: ${(await driver.names()).slice(0, 30).join(" | ")}`);
      }
    }
    for (const feature of signIn && signIn.state === "sign-in needed" ? [] : features) {
      if (!runsOnDevice(feature, form)) {
        rows.push({ feature: feature.id, prs: feature.prs, about: feature.about, device: driver.name, ok: false, skipped: "browser-only", kind: "browser-only" });
        console.log(`skip ${driver.name}/${feature.id}: needs the browser build or a second device`);
        continue;
      }
      if (feature.start === "dm-call" && !opts.answer) {
        rows.push({ feature: feature.id, prs: feature.prs, about: feature.about, device: driver.name, ok: false, skipped: "needs-partner", kind: "needs-partner" });
        console.log(`skip ${driver.name}/${feature.id}: no friend device to answer the call`);
        continue;
      }
      if (outOfTime(Date.now(), deadline, madeServers.length, opts.android ? ANDROID_CLEANUP_MS : IOS_CLEANUP_MS)) {
        rows.push({ feature: feature.id, prs: feature.prs, about: feature.about, device: driver.name, ok: false, skipped: "out-of-time", kind: "out-of-time" });
        console.log(`skip ${driver.name}/${feature.id}: the run used its ${opts.budget} minutes`);
        continue;
      }
      const start = feature.start ? STARTS[feature.start] : null;
      let result = { ok: true };
      const typing = [];
      try {
        await driver.relaunch();
      } catch (error) {
        result = { ok: false, index: 0, step: "open the app", kind: "device-error", during: String(error && error.message || error).split("\n")[0], onScreen: [] };
      }
      if (result.ok && !(feature.start === "new-server" && made && !needsOwnServer(feature, form))) names.current = (await openServerName(driver, opts.current)) || names.startedOn;
      if (result.ok && made && feature.start === "new-server" && needsOwnServer(feature, form)) {
        made = false;
        names.server = `Reach ${stamp} ${madeServers.length + 1}`;
      }
      if (result.ok && made && feature.start === "new-server") {
        result = await openServer(driver, names);
        if (!result.ok) result.during = `getting back to ${names.server}`;
      }
      if (result.ok && start && !(feature.start === "new-server" && made)) {
        result = await walkDevice(driver, start[form], names, opts.answer, typing);
        if (feature.start === "new-server" && result.ok) {
          made = true;
          names.made = true;
          names.current = names.server;
          madeServers.push(names.server);
        }
        if (!result.ok) result.during = `getting to ${start.about}`;
      }
      if (result.ok) {
        result = await walkDevice(driver, feature[form], names, opts.answer, typing);
        if (!result.ok) result.during = feature.about;
      }
      const row = { feature: feature.id, prs: feature.prs, about: feature.about, device: driver.name, ...result };
      if (!row.ok && SKIPPED_KINDS.includes(row.kind)) row.skipped = row.kind;
      row.picture = await saveShot(driver, out, `${driver.name}__${feature.id}.png`);
      if (!row.ok && !row.skipped && process.env.REACH_DEBUG && driver.source) writeFileSync(join(out, `${driver.name}__${feature.id}.xml`), await driver.source().catch(error => String(error.message || error)));
      row.typing = typing.map((item, n) => {
        const picture = `${driver.name}__${feature.id}__typing-${n + 1}.png`;
        writeFileSync(join(out, picture), item.png);
        return { after: item.what, picture };
      });
      rows.push(row);
      console.log(`${row.ok ? "ok  " : row.skipped ? "skip" : "FAIL"} ${driver.name}/${feature.id}${row.ok ? "" : `: stopped at ${row.step} (${row.kind})`}`);
      if (start && start.after) await walkDevice(driver, start.after[form], names, null).catch(() => {});
    }
    if (madeServers.length && !opts.keepServer && !opts.server) {
      const left = [];
      for (const server of madeServers) {
        names.server = server;
        await driver.relaunch();
        const opened = await openServer(driver, names);
        const removed = opened.ok ? await walkDevice(driver, CLEANUP[form], names, null) : opened;
        const said = removed.ok ? "deleted" : `left behind: stopped at ${removed.step} (${removed.kind}${removed.kind === "device-error" && removed.onScreen ? `: ${removed.onScreen[0]}` : ""})`;
        if (!removed.ok) left.push(`${server} ${said}`);
        console.log(`cleanup: ${server} ${said}`);
      }
      cleanup = left.length ? `left behind: ${left.join("; ")}` : "deleted";
    }
  } finally {
    await driver.close();
  }
  const since = opts.since || opts.newSince;
  const missing = since ? uncovered(featurePrsSince(since)) : [];
  const verdict = verdictOf(rows, signIn);
  writeFileSync(join(out, "results.json"), JSON.stringify({ device: driver.name, signIn, names, rows, missing, widened, cleanup, verdict: verdict.line }, null, 2));
  console.log(`${driver.name}: ${verdict.line}`);
  console.log(`results: ${join(out, "results.json")}`);
  return verdict.code;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) run().then(code => process.exit(code), error => { console.error(error); process.exit(2); });
