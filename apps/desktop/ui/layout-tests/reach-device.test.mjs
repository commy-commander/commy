import test from "node:test";
import assert from "node:assert/strict";
import { CLEANUP, adbText, deviceCannot, fieldBelowReach, keyOverLabel, keyAbove, outOfTime, IOS_CLEANUP_MS, namesFromIosSource, dropdownBounds, dropdownChoice, dropdownRows, serverFromWindowTitle, sideRows, featuresFor, pickFeatures, fieldFor, fieldIdFor, fieldsFromHtml, iosCapabilities, keyFor, listBoxFor, needsOwnServer, nodeWithId, rowKeyFor, sameSpot, openServer, parseAndroidDump, pickByName, runsOnDevice, signInOnDevice, titleOf, verdictOf, walkDevice } from "./ux-bench/reach-device.mjs";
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
  let screen = ["Orbit FM", "Server", "Add to Server"];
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

test("on a device the list box under a heading is tapped, not the heading that shares its name", async () => {
  const driver = storeDriver();
  driver.listBox = async name => (name === "Language" ? { name: "English" } : null);
  driver.set(["Language", "English"]);
  driver.pick = async name => { driver.log.push(`pick ${name}`); return name === "Español"; };
  assert.deepEqual(await walkDevice(driver, [{ choose: "Español", from: "Language" }], {}, null), { ok: true });
  assert.deepEqual(driver.log, ["tap English", "pick Español"]);
});

test("a heading's list box is the Spinner just under it or beside it, never one further down the page", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="Language" class="android.view.View" clickable="false" enabled="true" bounds="[51,395][148,420]" />
<node text="Changes the words across the whole app." class="android.view.View" clickable="false" enabled="true" bounds="[51,425][700,450]" />
<node text="English" class="android.widget.Spinner" clickable="true" enabled="true" bounds="[51,470][748,530]" />
<node text="Automatic" class="android.widget.Spinner" clickable="true" enabled="true" bounds="[51,1175][748,1235]" />
</hierarchy>`);
  const screen = { width: 800, height: 1340 };
  assert.deepEqual(listBoxFor(nodes, pickByName(nodes, "Language", screen)).names, ["English"]);
  assert.equal(listBoxFor(nodes, null), null);
  const wide = parseAndroidDump(`<hierarchy>
<node text="Language" class="android.view.View" clickable="false" enabled="true" bounds="[40,300][200,330]" />
<node text="English" class="android.widget.Spinner" clickable="true" enabled="true" bounds="[900,295][1200,345]" />
</hierarchy>`);
  assert.deepEqual(listBoxFor(wide, wide[0]).names, ["English"]);
});

test("a row of keys cut off at the right edge is a row to swipe sideways, and the bottom dock is not", () => {
  const screen = { width: 800, height: 1340 };
  const chips = parseAndroidDump(`<hierarchy>
<node text="All" clickable="true" enabled="true" bounds="[27,290][93,348]" />
<node text="Moderation" clickable="true" enabled="true" bounds="[101,290][246,348]" />
<node text="Welcome and roles" clickable="true" enabled="true" bounds="[254,290][469,348]" />
<node text="Music" clickable="true" enabled="true" bounds="[665,290][760,348]" />
<node text="View" clickable="true" enabled="true" bounds="[653,590][749,648]" />
<node text="Home" clickable="true" enabled="true" bounds="[0,1240][200,1320]" />
<node text="Messages" clickable="true" enabled="true" bounds="[200,1240][400,1320]" />
<node text="Live" clickable="true" enabled="true" bounds="[400,1240][600,1320]" />
<node text="You" clickable="true" enabled="true" bounds="[600,1240][800,1320]" />
</hierarchy>`);
  assert.deepEqual(sideRows(chips, screen), [{ left: 27, right: 760, top: 290, bottom: 348 }]);
  const scroller = parseAndroidDump(`<hierarchy>
<node text="" scrollable="true" clickable="false" enabled="true" bounds="[27,285][773,352]" />
<node text="All" clickable="true" enabled="true" bounds="[27,290][93,348]" />
</hierarchy>`);
  assert.deepEqual(sideRows(scroller, screen), [{ left: 27, right: 773, top: 285, bottom: 352 }]);
  assert.deepEqual(sideRows(chips.slice(0, 3), screen), []);
});

test("on a device a sheet is swiped down until its key is gone, and a removal says yes to the question", async () => {
  const driver = storeDriver();
  assert.deepEqual(await walkDevice(driver, [{ swipeDown: "Add to Server" }, { gone: "Add to Server" }], {}, null), { ok: true });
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
  assert.deepEqual(await walkDevice(driver, [{ shut: true }, { gone: "Add to Server" }], {}, null), { ok: true });
  assert.deepEqual(driver.log, ["tapAt 0.5,0.12"]);
});

test("the bot store journey names the Server box for device runs", () => {
  const feature = FEATURES.find(item => item.id === "bot-store-add");
  for (const form of ["phone", "wide"]) for (const step of feature[form].filter(item => item.choose)) assert.equal(step.from, "Server");
});

test("the open server's name is read from the large title at the top of the phone screen, not the status bar or the tab bar", () => {
  const screen = { width: 800, height: 1340 };
  const nodes = parseAndroidDump(`<hierarchy>
<node text="2:52" package="com.android.systemui" enabled="true" bounds="[30,10][90,40]" />
<node text="Test New" package="chat.commy.mobile.beta" enabled="true" bounds="[30,55][225,110]" />
<node text="Search this server" package="chat.commy.mobile.beta" enabled="true" bounds="[90,170][400,210]" />
<node text="Home" package="chat.commy.mobile.beta" enabled="true" bounds="[80,1290][140,1315]" />
</hierarchy>`);
  assert.equal(nodes[1].pkg, "chat.commy.mobile.beta");
  assert.equal(titleOf(nodes, screen, "chat.commy.mobile.beta"), "Test New");
  assert.equal(titleOf([], screen), null);
});

test("text typed through adb keeps every character the shell would otherwise eat", () => {
  assert.equal(adbText("Reach 1211"), "Reach%s1211");
  assert.equal(adbText("a@b.c"), "a\\@b\\.c");
  assert.equal(adbText("p#ss*?~'"), "p\\#ss\\*\\?\\~\\'");
});

test("a real iPhone uses the runner's prebuilt test driver and is never asked for a headless simulator", () => {
  const real = iosCapabilities({ udid: "u", bundleId: "b", real: true, wdaPort: 8110, wdaDir: "/w", wdaBundle: "x.WebDriverAgentRunner", mjpegPort: 9110 });
  assert.equal(real["appium:usePrebuiltWDA"], true);
  assert.equal(real["appium:derivedDataPath"], "/w");
  assert.equal(real["appium:updatedWDABundleId"], "x.WebDriverAgentRunner");
  assert.equal(real["appium:mjpegServerPort"], 9110);
  assert.equal(real["appium:isHeadless"], undefined);
  const sim = iosCapabilities({ udid: "u", bundleId: "b", wdaDir: "/w" });
  assert.equal(sim["appium:isHeadless"], true);
  assert.equal(sim["appium:usePrebuiltWDA"], undefined);
});

test("journeys that need the browser build, a second device, Plex or names a device run lacks are not walked on the phones", () => {
  assert.equal(deviceCannot({ drag: "A", onto: "B" }), true);
  assert.equal(deviceCannot({ unread: "general" }), true);
  assert.equal(deviceCannot({ quiet: 5000 }), true);
  assert.equal(deviceCannot({ tap: "Back", optional: true }), false);
  assert.equal(deviceCannot({ swipeDown: true }, {}), true);
  assert.equal(deviceCannot({ swipeDown: true }, { swipeDown() {} }), false);
  const phone = featuresFor({ form: "phone", android: true }).filter(feature => runsOnDevice(feature, "phone")).map(feature => feature.id);
  assert.ok(phone.includes("activity-channel"));
  assert.ok(!phone.includes("username-change"));
  assert.ok(!phone.includes("phone-server-drag"));
  assert.ok(!phone.includes("activity-channel-plex"));
});

test("a device run can pick only the journeys of PRs merged since a tag", () => {
  const picked = featuresFor({ form: "phone", android: true, newPrs: [607] });
  assert.ok(picked.length >= 1);
  assert.ok(picked.every(feature => feature.prs.includes(607)));
});

test("a device run with no journey linked to the new PRs walks every journey instead of none", () => {
  const every = featuresFor({ form: "phone", android: true }).map(feature => feature.id);
  const empty = pickFeatures({ form: "phone", android: true, newPrs: [99999] });
  assert.equal(empty.widened, true);
  assert.deepEqual(empty.features.map(feature => feature.id), every);
  const linked = pickFeatures({ form: "phone", android: true, newPrs: [607] });
  assert.equal(linked.widened, false);
  assert.ok(linked.features.length >= 1 && linked.features.length < every.length);
  assert.equal(pickFeatures({ form: "phone", android: true }).widened, false);
});

test("on a device a list of answers passes when any of them shows", async () => {
  const driver = storeDriver();
  driver.set(["Nothing is playing."]);
  assert.deepEqual(await walkDevice(driver, [{ see: ["Queue is empty", "Nothing is playing."] }], {}, null), { ok: true });
  assert.equal((await walkDevice(driver, [{ see: ["Queue is empty", "Paused"] }], {}, null)).kind, "not-shown");
});

function signInDriver(screens) {
  let at = 0;
  const typed = [];
  return {
    typed,
    async names() { return screens[at]; },
    async shown(name) { return screens[at].includes(name) ? { name } : null; },
    async find(name) { return this.shown(name); },
    async tap(node) { if (node.name === "Continue" || node.name === "Got It") at = Math.min(at + 1, screens.length - 1); },
    async type(text) { typed.push(text); },
    async press() {},
  };
}

test("a phone that is still signed in is left alone", async () => {
  const driver = signInDriver([["Home", "Messages"]]);
  assert.deepEqual(await signInOnDevice(driver, null), { state: "signed in" });
  assert.deepEqual(driver.typed, []);
});

test("a signed-out phone with no stored sign-in says sign-in needed instead of failing", async () => {
  const result = await signInOnDevice(signInDriver([["Sign in to Commy", "Email", "Messages"]]), null);
  assert.equal(result.state, "sign-in needed");
  assert.match(result.reason, /no stored sign-in/);
});

test("a signed-out phone signs in again with the stored address, password and two-step code", async () => {
  const driver = signInDriver([
    ["Sign in to Commy", "Email", "Continue"],
    ["Sign in to Commy", "Password", "Continue"],
    ["Sign in to Commy", "Sign-in code", "Continue"],
    ["Home", "Messages"],
  ]);
  const result = await signInOnDevice(driver, { email: "a@b.test", password: "pw", totp: "AAAAAAAAAAAAAAAA" }, { within: 2000 });
  assert.equal(result.state, "signed in again");
  assert.deepEqual(driver.typed.slice(0, 2), ["a@b.test", "pw"]);
  assert.match(driver.typed[2], /^\d{6}$/);
});

test("a two-step account with no stored secret is a sign-in needed, not a failure", async () => {
  const driver = signInDriver([["Sign in to Commy", "Email", "Continue"], ["Sign in to Commy", "Password", "Continue"], ["Sign in to Commy", "Sign-in code"]]);
  const result = await signInOnDevice(driver, { email: "a@b.test", password: "pw" }, { within: 2000 });
  assert.equal(result.state, "sign-in needed");
  assert.match(result.reason, /two-step/);
});

test("skipped journeys never fail the run, failed ones do, and a needed sign-in is its own result", () => {
  assert.deepEqual(verdictOf([{ ok: true }, { ok: false, skipped: "needs-partner" }], null), { code: 0, line: "1 passed, 0 failed, 1 skipped" });
  assert.equal(verdictOf([{ ok: false, kind: "not-shown" }], { state: "signed in" }).code, 1);
  assert.equal(verdictOf([], { state: "sign-in needed", reason: "no stored sign-in for this phone" }).code, 4);
});

test("the run deletes the server it made from that server's own settings", () => {
  assert.deepEqual(CLEANUP.phone.slice(0, 3), [{ tap: "{server}" }, { tap: "{server} options" }, { tap: "Server Settings" }]);
  assert.ok(CLEANUP.phone.some(step => step.type === "{server}"));
  assert.ok(CLEANUP.wide.some(step => step.press === "Enter"));
});

test("a tap on a field's label lands in the field, not on the emoji key beside it", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="Channel Name" class="android.view.View" clickable="true" enabled="true" bounds="[40,800][760,960]" />
<node text="" content-desc="Channel emoji" class="android.widget.Button" clickable="true" enabled="true" bounds="[80,880][160,950]" />
<node text="" hint="Movie Night" class="android.widget.EditText" clickable="true" enabled="true" bounds="[170,880][740,950]" />
<node text="Create Channel" class="android.widget.Button" clickable="true" enabled="true" bounds="[400,1000][700,1080]" />
</hierarchy>`);
  assert.equal(fieldFor(nodes, nodes[0]), nodes[2]);
  assert.equal(fieldFor(nodes, nodes[3]), nodes[3]);
  const label = parseAndroidDump(`<hierarchy>
<node text="Server Name" class="android.widget.TextView" clickable="false" enabled="true" bounds="[40,700][300,740]" />
<node text="" class="android.widget.EditText" clickable="true" enabled="true" bounds="[40,750][760,820]" />
</hierarchy>`);
  assert.equal(fieldFor(label, label[0]), label[1]);
  assert.equal(fieldFor(nodes, null), null);
});

test("after a relaunch the run goes back to the server it made through the server list", async () => {
  const taps = [];
  let screen = ["general", "Write a message"];
  const driver = {
    async names() { return screen; },
    async shown(name) { return screen.includes(name) ? { name } : null; },
    async find(name) { return this.shown(name); },
    async back() { screen = ["Test New", "general", "Home", "Messages"]; },
    async title() { return screen[0] === "Test New" ? "Test New" : null; },
    async tap(node) { taps.push(node.name); if (node.name === "Test New") screen = ["Test New", "Reach 1", "Home", "Messages"]; },
    async type() {},
  };
  assert.deepEqual(await openServer(driver, { server: "Reach 1" }), { ok: true });
  assert.deepEqual(taps, ["Home", "Test New", "Reach 1"]);
});

test("a real iPhone says yes to the app's own permission questions so they never cover the screen", () => {
  assert.equal(iosCapabilities({ udid: "u", bundleId: "b", real: true })["appium:autoAcceptAlerts"], true);
  assert.equal(iosCapabilities({ udid: "u", bundleId: "b" })["appium:autoAcceptAlerts"], undefined);
});

test("a key's caption under the round button taps the button, which is what opens the menu", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="" content-desc="More voice controls" class="android.widget.Button" clickable="true" enabled="true" bounds="[19,1200][91,1274]" />
<node text="More" class="android.widget.TextView" clickable="false" enabled="true" bounds="[35,1292][77,1315]" />
<node text="" content-desc="Search" class="android.widget.Button" clickable="true" enabled="true" bounds="[30,159][769,223]" />
<node text="general" class="android.view.View" clickable="false" enabled="true" bounds="[25,375][774,444]" />
</hierarchy>`);
  assert.equal(keyFor(nodes, nodes[1]), nodes[0]);
  assert.equal(keyFor(nodes, nodes[3]), nodes[3]);
  assert.equal(keyFor(nodes, nodes[0]), nodes[0]);
  assert.equal(keyFor(nodes, null), null);
});

test("a box the phone reads out with no name is found by the id behind its placeholder", () => {
  const fields = fieldsFromHtml(`<textarea id="message-input" rows="1" placeholder="Message #welcome"></textarea>
<input id="activity-yt-link" type="text" placeholder="Paste a YouTube link or a video link" aria-label="Video link" />
<input id="game-tag-input" type="text" placeholder="Add a game and press Enter" />
<input id="no-name" type="text" />`);
  assert.equal(fieldIdFor(fields, "Message #general"), "message-input");
  assert.equal(fieldIdFor(fields, "Video link"), "activity-yt-link");
  assert.equal(fieldIdFor(fields, "Add a game and press Enter"), "game-tag-input");
  assert.equal(fieldIdFor(fields, "Search"), null);
  const nodes = parseAndroidDump(`<hierarchy>
<node text="" resource-id="game-tag-input" class="android.widget.EditText" clickable="true" enabled="true" bounds="[49,167][750,234]" />
<node text="" resource-id="message-input" class="android.widget.EditText" clickable="true" enabled="true" bounds="[0,0][0,0]" />
</hierarchy>`);
  const screen = { width: 800, height: 1340 };
  assert.equal(nodeWithId(nodes, "game-tag-input", screen), nodes[0]);
  assert.equal(nodeWithId(nodes, "message-input", screen), null);
  assert.equal(nodeWithId(nodes, null, screen), null);
});

test("a section header named like the one room under it is not what gets tapped", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="AFK" class="android.widget.TextView" clickable="false" enabled="true" bounds="[25,551][774,596]" />
<node text="AFK" class="android.widget.TextView" clickable="false" enabled="true" bounds="[25,593][774,662]" />
</hierarchy>`);
  assert.equal(pickByName(nodes, "AFK", { width: 800, height: 1340 }), nodes[1]);
});

test("a tap step can name a second way the phone may show the same thing", async () => {
  const tapped = [];
  const driver = {
    name: "android",
    async find(name) { return name.startsWith("YouTube Big Buck Bunny") ? { name } : null; },
    async tap(node) { tapped.push(node.name); },
    async names() { return []; },
    async shot() { return Buffer.alloc(0); },
  };
  const result = await walkDevice(driver, [{ tap: "YouTube video", or: "YouTube Big Buck Bunny" }], {}, null);
  assert.equal(result.ok, true);
  assert.deepEqual(tapped, ["YouTube Big Buck Bunny"]);
});

test("a member's actions key the phone reads out with no name is found on that member's row", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="Ben" class="android.widget.TextView" clickable="false" enabled="true" bounds="[109,186][145,213]" />
<node text="OWNER" class="android.widget.TextView" clickable="false" enabled="true" bounds="[161,187][219,209]" />
<node text="Orbit FM" class="android.widget.TextView" clickable="false" enabled="true" bounds="[109,260][186,286]" />
<node NAF="true" text="" content-desc="" class="android.widget.Button" clickable="true" enabled="true" bounds="[682,242][744,303]" />
</hierarchy>`);
  const screen = { width: 800, height: 1340 };
  assert.equal(rowKeyFor(nodes, "Actions for Orbit FM", screen), nodes[3]);
  assert.equal(rowKeyFor(nodes, "Actions for Ben", screen), null);
  assert.equal(rowKeyFor(nodes, "Orbit FM", screen), null);
});

test("a journey that checks key names the phone never reads out is left to the browser", () => {
  const afk = FEATURES.find(feature => feature.id === "afk-mutes-and-deafens");
  assert.equal(runsOnDevice(afk, "phone"), false);
  assert.equal(runsOnDevice(FEATURES.find(feature => feature.id === "afk-camera-off"), "phone"), true);
});

test("of two keys with the same name the dialog's, which the phone lists first, is tapped", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="Remove" class="android.widget.Button" clickable="true" enabled="true" bounds="[404,1195][777,1267]" />
<node text="Remove" class="android.widget.Button" clickable="true" enabled="true" bounds="[491,453][605,513]" />
</hierarchy>`);
  assert.equal(pickByName(nodes, "Remove", { width: 800, height: 1340 }), nodes[0]);
});

test("a check for words finds them inside a longer line, a tap does not", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="Scout, Suki &amp; Stella (@scout2015)" class="android.widget.TextView" clickable="false" enabled="true" bounds="[40,600][700,640]" />
</hierarchy>`);
  const screen = { width: 800, height: 1340 };
  assert.equal(pickByName(nodes, "scout2015", screen, true), nodes[0]);
  assert.equal(pickByName(nodes, "scout2015", screen), null);
});

test("a setting's words tap the unnamed switch on their row", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="Ask to join" class="android.widget.TextView" clickable="false" enabled="true" bounds="[49,167][660,195]" />
<node text="New people wait outside." class="android.widget.TextView" clickable="false" enabled="true" bounds="[49,199][660,250]" />
<node text="" class="android.widget.CheckBox" clickable="true" enabled="true" bounds="[676,186][750,231]" />
<node text="Orbit FM" class="android.widget.TextView" clickable="false" enabled="true" bounds="[109,260][186,286]" />
<node text="" class="android.widget.Button" clickable="true" enabled="true" bounds="[682,242][744,303]" />
</hierarchy>`);
  assert.equal(keyFor(nodes, nodes[0]), nodes[2]);
  assert.equal(keyFor(nodes, nodes[3]), nodes[3]);
});

test("a message that shows too briefly for a phone to read does not stop the journey there", async () => {
  const driver = {
    name: "android",
    async find() { return null; },
    async shown() { return null; },
    async tap() {},
    async names() { return []; },
    async shot() { return Buffer.alloc(0); },
  };
  const result = await walkDevice(driver, [{ see: "Your camera turned off because you're AFK.", within: 10, brief: true }], {}, null);
  assert.equal(result.ok, true);
});

test("each Store journey on a phone gets a server of its own, so bots added earlier never get in the way", () => {
  const byId = id => FEATURES.find(feature => feature.id === id);
  assert.equal(needsOwnServer(byId("store-kick-then-add"), "phone"), true);
  assert.equal(needsOwnServer(byId("bot-store-add"), "phone"), true);
  assert.equal(needsOwnServer(byId("youtube-rows"), "phone"), true);
  assert.equal(needsOwnServer(byId("join-sound"), "phone"), false);
  assert.equal(needsOwnServer(byId("long-game-name"), "phone"), false);
});

test("a sheet's title and its button share a name, and the button is what gets tapped", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="Create Channel" class="android.widget.TextView" clickable="false" enabled="true" bounds="[0,40][800,90]" />
<node text="Plex Opens on your Plex libraries" class="android.view.View" clickable="true" enabled="true" bounds="[22,100][777,160]" />
<node text="Create Channel" class="android.widget.Button" clickable="true" enabled="true" bounds="[404,1195][777,1267]" />
</hierarchy>`);
  assert.equal(pickByName(nodes, "Create Channel", { width: 800, height: 1340 }), nodes[2]);
});

test("a list still moving after a scroll is read again before a row is tapped", () => {
  const row = { left: 0, top: 400, right: 800, bottom: 460 };
  assert.equal(sameSpot(row, { ...row }), true);
  assert.equal(sameSpot(row, { ...row, top: 380, bottom: 440 }), false);
  assert.equal(sameSpot(row, null), false);
});

test("a native select list on Android is picked by its row names, never by a name hidden in the page behind it", () => {
  const label = "com.google.android.webview:id/dropdown_label";
  const row = (name, top, id = label) => ({ names: [name], left: 27, right: 587, top, bottom: top + 64, enabled: true, clickable: false, id });
  const rows = dropdownRows([row("Reach 1212 2", 300, "server-row"), row("Bench Official", 650), row("Reach 1212 (already added)", 714), row("Reach 1212 2", 778)]);
  assert.equal(rows.length, 3);
  assert.equal(dropdownChoice(rows, "Reach 1212 2").top, 778);
  assert.equal(dropdownChoice(rows, "Reach 1212").top, 714);
  assert.equal(dropdownChoice(rows, "Reach 1212 3"), null);
  assert.deepEqual(dropdownBounds(rows), { left: 27, right: 587, top: 650, bottom: 842 });
});

test("the iPhone reads the open server's name from the page title the app sets", () => {
  assert.equal(serverFromWindowTitle("Bench Official - Commy"), "Bench Official");
  assert.equal(serverFromWindowTitle("Reach 1212 2 - Commy"), "Reach 1212 2");
  assert.equal(serverFromWindowTitle("Commy"), null);
  assert.equal(serverFromWindowTitle(""), null);
});

test("a field in the bottom quarter of the screen is scrolled up before it is tapped, so the tap never lands on the dialog's keys over it", () => {
  const screen = { width: 800, height: 1340 };
  assert.equal(fieldBelowReach({ top: 1290, bottom: 1350 }, screen), true);
  assert.equal(fieldBelowReach({ top: 1500, bottom: 1560 }, screen), true);
  assert.equal(fieldBelowReach({ top: 600, bottom: 660 }, screen), false);
});

test("on the iPhone a key beats a heading of the same name, but never a row whose name fits better", () => {
  const key = names => ({ names });
  assert.deepEqual(keyOverLabel(key(["Create Channel"]), key(["Create Channel"]), "Create Channel").names, ["Create Channel"]);
  assert.equal(keyOverLabel(key(["More voice controls"]), key(["More"]), "More").names[0], "More");
  assert.equal(keyOverLabel(key(["General voice channel options"]), key(["General"]), "General").names[0], "General");
  assert.equal(keyOverLabel(null, key(["General"]), "General").names[0], "General");
});

test("on the iPhone a key's caption taps the round key just above it", () => {
  const caption = { names: ["More"], left: 24, right: 60, top: 640, bottom: 656, enabled: true };
  const keys = [
    { names: ["Speaker"], left: 113, right: 165, top: 572, bottom: 624, enabled: true },
    { names: ["More voice controls"], left: 16, right: 68, top: 572, bottom: 624, enabled: true },
  ];
  assert.equal(keyAbove(keys, caption).names[0], "More voice controls");
  assert.equal(keyAbove(keys, { ...caption, top: 700, bottom: 716 }), null);
  const row = { names: ["general"], left: 20, right: 355, top: 272, bottom: 322, enabled: true };
  assert.equal(keyAbove([row], { names: ["General"], left: 66, right: 150, top: 352, bottom: 372, enabled: true }), null);
});

test("on the iPhone a section header is skipped when its room sits a little lower and indented for its icon", () => {
  const screen = { width: 375, height: 667 };
  const header = { names: ["AFK"], left: 32, right: 58, top: 426, bottom: 444, enabled: true };
  const row = { names: ["AFK"], left: 66, right: 97, top: 458, bottom: 480, enabled: true };
  assert.equal(pickByName([header, row], "AFK", screen, false, 40), row);
});

test("the iPhone's names come from its page source, visible labels only, once each", () => {
  const xml = `<AppiumAUT><XCUIElementTypeApplication type="XCUIElementTypeApplication" label="Commy" visible="true">
<XCUIElementTypeButton type="XCUIElementTypeButton" name="More voice controls" label="More voice controls" visible="true"/>
<XCUIElementTypeStaticText type="XCUIElementTypeStaticText" label="File Backup&#10;Off" visible="true"/>
<XCUIElementTypeStaticText type="XCUIElementTypeStaticText" label="Tom &amp; Jerry" visible="true"/>
<XCUIElementTypeStaticText type="XCUIElementTypeStaticText" label="Hidden" visible="false"/>
<XCUIElementTypeOther type="XCUIElementTypeOther" label="" visible="true"/>
<XCUIElementTypeButton type="XCUIElementTypeButton" label="More voice controls" visible="true"/>
</XCUIElementTypeApplication></AppiumAUT>`;
  assert.deepEqual(namesFromIosSource(xml), ["Commy", "More voice controls", "File Backup\nOff", "Tom & Jerry"]);
});

test("on the iPhone a section header named like the room under it is skipped even with a small gap between them", () => {
  const screen = { width: 375, height: 667 };
  const header = { names: ["AFK"], left: 32, right: 60, top: 425, bottom: 445, enabled: true };
  const row = { names: ["AFK"], left: 20, right: 355, top: 460, bottom: 477, enabled: true };
  assert.equal(pickByName([header, row], "AFK", screen), header);
  assert.equal(pickByName([header, row], "AFK", screen, false, 40), row);
});

test("an open sheet in the tablet's dump is marked as a dialog, so the runner never swipes it away", () => {
  const nodes = parseAndroidDump(`<hierarchy>
<node text="" resource-id="modal-activities" class="android.app.AlertDialog" clickable="false" enabled="true" bounds="[0,291][800,1340]" />
<node text="Shared in #general" class="android.widget.TextView" clickable="false" enabled="true" bounds="[22,891][193,918]" />
</hierarchy>`);
  assert.deepEqual(nodes.map(node => node.dialog), [true, false]);
});

test("a run stops starting journeys early enough to delete every server it made inside its budget", () => {
  const minute = 60000;
  const deadline = 50 * minute;
  assert.equal(outOfTime(20 * minute, deadline, 2, IOS_CLEANUP_MS), false);
  assert.equal(outOfTime(40 * minute, deadline, 3, IOS_CLEANUP_MS), true);
  assert.equal(outOfTime(0, Infinity, 40, IOS_CLEANUP_MS), false);
});
