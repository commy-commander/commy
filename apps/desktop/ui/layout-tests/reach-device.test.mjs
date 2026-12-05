import test from "node:test";
import assert from "node:assert/strict";
import { parseAndroidDump, pickByName, walkDevice } from "./ux-bench/reach-device.mjs";
import { FEATURES, STARTS, fill, runsOn, uncovered } from "./ux-bench/features.mjs";
import { LAYOUTS } from "./ux-bench/layouts.mjs";

const dump = `<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0">
<node index="0" text="" content-desc="More voice controls" clickable="true" enabled="true" bounds="[0,1800][200,1900]" />
<node index="1" text="Activities" content-desc="" clickable="true" enabled="true" bounds="[40,1500][600,1600]" />
<node index="2" text="Create Channel" content-desc="" clickable="true" enabled="false" bounds="[400,2400][700,2500]" />
<node index="3" text="Rust &amp; Friends" content-desc="" clickable="true" enabled="true" bounds="[0,0][500,80]" />
<node index="4" text="Activity" content-desc="" clickable="true" enabled="true" bounds="[0,3000][500,3100]" />
</hierarchy>`;

test("an Android screen dump gives each node its names and bounds", () => {
  const nodes = parseAndroidDump(dump);
  assert.equal(nodes.length, 5);
  assert.deepEqual(nodes[0].names, ["More voice controls"]);
  assert.deepEqual(nodes[3].names, ["Rust & Friends"]);
  assert.equal(nodes[2].enabled, false);
});

test("a name matches the exact label first, then a label that starts with it, and never a disabled or off-screen control", () => {
  const nodes = parseAndroidDump(dump);
  const screen = { width: 1080, height: 2400 };
  assert.deepEqual(pickByName(nodes, "Activities", screen).names, ["Activities"]);
  assert.deepEqual(pickByName(nodes, "More", screen).names, ["More voice controls"]);
  assert.equal(pickByName(nodes, "Create Channel", screen), null);
  assert.equal(pickByName(nodes, "Activity", screen), null);
});

test("a device walk taps by name and stops at the first name that is not on screen", async () => {
  const tapped = [];
  const screens = [["Rust Hangout", "General"], ["More voice controls", "Mute"], ["Sounds", "Camera"]];
  let at = 0;
  const driver = {
    async names() { return screens[at]; },
    async find(name) { return screens[at].some(text => text === name || text.startsWith(name + " ")) ? { name } : null; },
    async tap(node) { tapped.push(node.name); at = Math.min(at + 1, screens.length - 1); },
    async type() {},
  };
  const result = await walkDevice(driver, [{ tap: "General" }, { tap: "More" }, { tap: "Activities" }], {}, null);
  assert.deepEqual(tapped, ["General", "More"]);
  assert.equal(result.ok, false);
  assert.equal(result.kind, "nothing-to-tap");
  assert.equal(result.step, 'tap "Activities"');
  assert.deepEqual(result.onScreen, ["Sounds", "Camera"]);
});

test("a call check without a way for the friend to answer says so instead of passing", async () => {
  const driver = { async names() { return []; }, async find(name) { return { name }; }, async tap() {}, async type() {} };
  const result = await walkDevice(driver, STARTS["dm-call"].phone, { friend: "sleepy" }, null);
  assert.equal(result.kind, "needs-partner");
});

test("every feature has steps for the layouts it runs on, or says why a person checks it", () => {
  for (const feature of FEATURES) {
    assert.ok(feature.prs.length, feature.id);
    if (feature.manual) continue;
    assert.ok(feature.phone || feature.wide, feature.id);
    if (feature.start) assert.ok(STARTS[feature.start], `${feature.id} starts from ${feature.start}`);
    if (feature.only && feature.only.every(where => where === "ios" || where === "android")) continue;
    const layouts = Object.entries(LAYOUTS).filter(([name, layout]) => runsOn(feature, name, layout, feature.needs || []));
    assert.ok(layouts.length, `${feature.id} runs on no layout`);
  }
});

test("names fill in and feature PRs without a check are listed", () => {
  assert.equal(fill("{server} options", { server: "Reach 1130" }), "Reach 1130 options");
  assert.deepEqual(uncovered([607, 99999]), [99999]);
});

test("a step the device cannot do stops that feature with the reason, not the whole run", async () => {
  const driver = { find: async () => ({}), tap: async () => {}, names: async () => [], type: async () => { throw new Error("no field has the keyboard"); } };
  const result = await walkDevice(driver, [{ tap: "Server Name" }, { type: "Reach" }], {}, null);
  assert.deepEqual(result, { ok: false, index: 1, step: 'type "Reach"', kind: "device-error", onScreen: ["no field has the keyboard"] });
  assert.equal((await walkDevice(driver, [{ plays: true }], {}, null)).kind, "browser-only");
});

function storeDriver() {
  const log = [];
  let screen = ["Orbit FM", "Server", "Add to server"];
  return {
    log,
    set(names) { screen = names; },
    async names() { return screen; },
    async shown(name) { return screen.some(text => text === name || text.startsWith(name + " ") || text.startsWith(name + ".")) ? { name } : null; },
    async find(name) { return this.shown(name); },
    async tap(node) { log.push(`tap ${node.name}`); if (node.name === "Remove") screen = [...screen, "OK"]; if (node.name === "OK") screen = ["Removed Orbit FM"]; },
    async pick(name) { log.push(`pick ${name}`); return name === "Reach 1"; },
    async swipeDown() { log.push("swipe"); if (log.filter(item => item === "swipe").length === 2) screen = ["general"]; },
    async tapAt(x, y) { log.push(`tapAt ${x},${y}`); screen = ["general"]; },
    async type() {},
    async press() {},
  };
}

test("on a device a server is picked from the list the Server box opens", async () => {
  const driver = storeDriver();
  assert.deepEqual(await walkDevice(driver, [{ choose: "{server}", from: "Server" }], { server: "Reach 1" }, null), { ok: true });
  assert.deepEqual(driver.log, ["tap Server", "pick Reach 1"]);
  const missing = await walkDevice(storeDriver(), [{ choose: "Reach 2", from: "Server" }], {}, null);
  assert.equal(missing.kind, "not-a-choice");
  const unnamed = await walkDevice(storeDriver(), [{ choose: "Reach 1" }], {}, null);
  assert.equal(unnamed.kind, "browser-only");
});

test("on a device a sheet is swiped down until its key is gone, and a removal says yes to the question", async () => {
  const driver = storeDriver();
  assert.deepEqual(await walkDevice(driver, [{ swipeDown: "Add to server" }, { gone: "Add to server" }], {}, null), { ok: true });
  assert.deepEqual(driver.log, ["swipe", "swipe"]);
  driver.set(["Orbit FM", "Remove"]);
  assert.deepEqual(await walkDevice(driver, [{ tap: "Remove", accept: true }, { see: "Removed Orbit FM", within: 3000 }], {}, null), { ok: true });
  assert.deepEqual(driver.log.slice(2), ["tap Remove", "tap OK"]);
});

test("on a device a removal with no question shown fails, and a step marked optional never stops the walk", async () => {
  const driver = storeDriver();
  driver.set(["Remove"]);
  driver.tap = async node => driver.log.push(`tap ${node.name}`);
  const result = await walkDevice(driver, [{ tap: "Remove", accept: true }], {}, null);
  assert.equal(result.kind, "no-question-shown");
  assert.deepEqual(await walkDevice(storeDriver(), [{ tap: "Back", optional: true }, { see: "Orbit FM" }], {}, null), { ok: true });
});

test("on a device a dialog with no Close key is closed by tapping above it", async () => {
  const driver = storeDriver();
  assert.deepEqual(await walkDevice(driver, [{ shut: true }, { gone: "Add to server" }], {}, null), { ok: true });
  assert.deepEqual(driver.log, ["tapAt 0.5,0.12"]);
});

test("the bot store journey names the Server box for device runs", () => {
  const feature = FEATURES.find(item => item.id === "bot-store-add");
  for (const form of ["phone", "wide"]) for (const step of feature[form].filter(item => item.choose)) assert.equal(step.from, "Server");
});
