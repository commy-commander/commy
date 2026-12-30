import { englishSource } from "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { micChoices, micWord } = require("../scripts/phone-touch.js");
const read = (...parts) => englishSource(readFileSync(new URL(`../${parts.join("/")}`, import.meta.url), "utf8").replace(/\r\n/g, "\n"));
const css = read("styles", "studio-tonal-phone.css");
const tonal = read("styles", "studio-tonal.css");
const html = read("index.html");
const app = read("scripts", "app.js");
const glue = read("scripts", "studio-phone.js");
const P = 'html[data-look="studio"][data-fit="slim"]:root';
const K = 'html[data-look="studio"][data-fit="slim"].keyboard-up:root';
const Q = 'html[data-look="studio"][data-fit="slim"]:not([data-stack="on"]):root';

const rule = selector => {
  const start = css.indexOf(`${selector} {`);
  assert.ok(start >= 0, selector);
  return css.slice(start, css.indexOf("}", start));
};

const speaker = { id: "speaker", place: "speaker", name: "", on: true };
const phone = { id: "phone", place: "phone", name: "", on: false };
const pods = { id: "air", place: "bluetooth", name: "AirPods Pro", on: false };
const cable = { id: "jack", place: "wired", name: "", on: false };

test("the phone's tonal sheet loads right after the tonal sheet and before the contrast sheet", () => {
  const tonalAt = html.indexOf('id="studio-tonal" href="styles/studio-tonal.css"');
  const phoneAt = html.indexOf('<link rel="stylesheet" id="studio-tonal-phone" href="styles/studio-tonal-phone.css" media="not all" />');
  assert.ok(tonalAt > 0 && phoneAt > tonalAt);
  assert.ok(phoneAt < html.indexOf('id="studio-contrast"'));
  assert.equal(/\/\*|\/\//.test(css.replace(/url\("[^"]*"\)/g, "")), false);
});

test("the tab bar sits closer to the home bar and stands on the website's glow, with stars only at night", () => {
  assert.ok(css.includes(`${P} { --hz-line: calc(var(--hz-safe) + 30px); }`));
  const night = rule(`${P} .hzn-ground`);
  assert.match(night, /radial-gradient\(75% 150% at 50% 135%, rgba\(118, 134, 255, \.3\)/);
  assert.match(night, /url\("\.\.\/images\/stars-a\.svg"\) 0 0 \/ 620px 620px/);
  assert.match(night, /url\("\.\.\/images\/stars-b\.svg"\) 310px 40px \/ 910px 910px/);
  const day = rule('html[data-look="studio"][data-fit="slim"][data-theme="light"]:root .hzn-ground');
  assert.equal(day.includes("stars"), false);
  for (const file of ["stars-a.svg", "stars-b.svg"]) assert.match(read("images", file), /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg"/);
});

test("the picked tab turns periwinkle with a short line under its name, and no pill", () => {
  assert.match(rule(`${P} .hzn .tab .ic`), /translate: none;/);
  assert.equal(css.includes(".ic::before"), false);
  assert.ok(css.includes(`${P} .hzn .tab.on,\n${P} .hzn .tab.on .ic { color: var(--accent-lit); }`));
  const line = rule(`${P} .hzn .tab.on::after`);
  assert.match(line, /bottom: 6px;\n  width: 22px;\n  height: 3px;/);
  assert.match(line, /background: var\(--accent-lit\);/);
});

test("outside a call the bar keeps four tabs, and during a call You moves to a bubble at the top right", () => {
  const tabs = glue.slice(glue.indexOf("const STUDIO_TABS = ["), glue.indexOf("];", glue.indexOf("const STUDIO_TABS = [")));
  assert.deepEqual([...tabs.matchAll(/id: "(\w+)"/g)].map(match => match[1]), ["home", "messages", "live", "you"]);
  assert.ok(css.includes(`${P} .pt-you-bubble { display: none; }`));
  assert.ok(css.includes(`${Q} .hzn.in-voice .tab[data-tab="you"] { display: none; }`));
  const bubble = rule(`${Q} .app.pt-in-voice[data-pane="list"] > .pt-you-bubble`);
  assert.match(bubble, /position: fixed;/);
  assert.match(bubble, /top: calc\(env\(safe-area-inset-top\) \+ 12px\);\n  right: 16px;/);
  assert.match(bubble, /width: 44px;\n  height: 44px;/);
  assert.ok(css.includes(`${Q} .app.pt-in-voice[data-pane="list"][data-tab="you"] > .pt-you-bubble { box-shadow: 0 0 0 2px var(--accent-lit); }`));
  assert.match(glue, /youBubble\.onclick = \(\) => openPhoneTab\("you"\);/);
  assert.match(glue, /voiceSheet, youBubble, bar\);/);
  assert.match(glue, /if \(inVoice\) paintYouBubble\(\);\n\s+else closeVoiceSheet\(\);/);
});

test("counts, the news capsule and the friend request card use the Tonal colours instead of orange", () => {
  assert.ok(css.includes(`${P} .hzn .tab .badge { background: var(--accent-strong); color: #ffffff; }`));
  assert.ok(css.includes(`${P} .pt-count,`));
  assert.ok(css.includes(`${P} .sidebar-header > .pt-news:not([hidden]) { height: 32px; margin: 4px auto 0 -2px; padding: 0; background: none; box-shadow: none; }`));
  assert.ok(css.includes(`${P} .app[data-pane="list"] .dm-thread.pt-wait { background: var(--tonal); box-shadow: none; color: var(--tonal-ink); }`));
  assert.ok(css.includes(`${P} .app[data-pane="list"] .pt-wait .friend-yes { background: var(--on-fill); box-shadow: var(--on-lift); color: #ffffff; }`));
  assert.equal(css.includes("accent-2"), false);
});

test("news from other servers is a periwinkle count beside the server name, with no faces", () => {
  assert.ok(css.includes(`${P} .pt-news > .pt-news-face { display: none; }`));
  assert.match(rule(`${P} .pt-news > .pt-count`), /min-width: 24px; height: 24px; margin: 0; padding: 0 9px; border-radius: 999px;/);
});

test("Home gets a search field at the top of the list, and New message moves into the title row", () => {
  assert.match(glue, /<span class="pt-find-word">Search this server<\/span>/);
  const field = rule(`${Q} .app.pt-switch[data-pane="list"][data-tab="home"]:not(.dm-mode) > .sidebar > .pt-find.key`);
  assert.match(field, /inset: 14px 12px auto;/);
  assert.match(field, /height: 46px;/);
  assert.match(field, /background: var\(--input-bg\) !important;/);
  const compose = rule(`${Q} .app.dm-mode[data-pane="list"][data-tab="messages"] > .sidebar > .pt-compose.key`);
  assert.match(compose, /top: -67px;\n  right: 0;\n  width: 44px;\n  height: 44px;/);
  assert.ok(css.includes(`${Q} .app.dm-mode.pt-in-voice[data-pane="list"][data-tab="messages"] > .sidebar > .pt-compose.key { right: 52px; }`));
});

test("search opens as its own page with Cancel, not a sheet over the list", () => {
  assert.match(glue, /<button type="button" class="pt-search-cancel" id="pt-search-cancel">Cancel<\/button>/);
  assert.match(glue, /\$\("pt-search-cancel"\)\.onclick = \(\) => closeSheets\(\);/);
  const page = rule(`${P} .app.pt-search-open > .pt-search`);
  assert.match(page, /top: 0;/);
  assert.match(page, /border-radius: 0;/);
  assert.ok(css.includes(`${P} .app.pt-search-open > .pt-search { background: var(--sky-glow), var(--sky-stars), var(--sky-ground); }`));
});

test("every phone page sits on the website's sky, and the list pane lets it show through", () => {
  for (const part of ['.app:is([data-pane="list"], [data-pane="chat"], [data-pane="people"])', '.app[data-pane="list"].pt-voice-open > .pt-room', ":is(#events-layer, .settings-layer, .startup, .pt-profile.on)"]) assert.ok(css.includes(`${P} ${part}`), part);
  assert.ok(css.includes(`${P} .app[data-pane="list"] > .sidebar { background: var(--sky-pane); }`));
});

test("the call mic in the tab bar is periwinkle while it is live, like the room's Mic key", () => {
  assert.ok(css.includes(`${P} .hzn-voice .key.mic:not(.muted) { background: var(--on-fill); box-shadow: var(--on-lift); color: #ffffff; }`));
});

test("Voice settings on a phone list the phone's own microphones and sound outputs, and the one in use is a solid pick with a check", () => {
  assert.match(glue, /grid\.classList\.toggle\("pt-routed", Boolean\(route\) && studioSlim\(\)\);/);
  assert.match(glue, /\$\("pt-route-mic"\)\.replaceChildren\(\.\.\.micRows\(\)\);\n  \$\("pt-route-out"\)\.replaceChildren\(\.\.\.soundRows\(\)\);/);
  assert.match(rule(`${P} .pt-route-set > .srow[aria-checked="true"]`), /background: var\(--on-fill\); box-shadow: var\(--on-lift\); color: #ffffff;/);
  assert.match(glue, /function applySoundRoute\(route\) \{\n  state\.soundRoute = route \|\| null;\n  syncRoomKeys\(\);\n  paintRouteRows\(\);/);
  assert.ok(css.includes(`${P} .device-grid.pt-routed > .field-label { display: none; }`));
});

test("the voice room's Mic key is the same size and height as the keys beside it", () => {
  assert.ok(css.includes(`${P} .hzn-room .k.big { width: 52px; }`));
  assert.ok(css.includes(`${P} .hzn-room .k.big .key { bottom: 49px; width: 52px; height: 52px; }`));
  assert.ok(css.includes(`${P} .hzn-room .k.big .key .i { width: 22px; height: 22px; }`));
});

test("Night and Day share one track, and only the picked side fills in", () => {
  assert.match(rule(`${P} .pt-you .set .seg`), /gap: 0; padding: 4px; border-radius: 999px; background: var\(--input-bg\);/);
  assert.match(rule(`${P} .pt-you .set .seg > .key.key:not(.is-down)`), /background: transparent !important;/);
});

test("in Day the pencil key stands off the page and avatars keep a dark ground so faces read", () => {
  assert.match(rule('html[data-look="studio"][data-fit="slim"][data-theme="light"]:root .acct .edit.key.key'), /background: var\(--sheet-bg\) !important; box-shadow: 0 0 0 1px var\(--line\), var\(--shadow-1\) !important;/);
  const day = tonal.slice(tonal.indexOf(':root[data-theme="light"],'));
  assert.match(day.slice(0, day.indexOf("}")), /--a-ground: #262c4a;/);
});

test("search opens as one sheet, and its words stay above the keyboard", () => {
  assert.ok(css.includes(`${P} .pt-search-body > .search-pop { background: none !important; box-shadow: none !important; }`));
  assert.ok(css.includes(`${K} .app.pt-search-open > .pt-search { padding-bottom: var(--keyboard-height, 0px); }`));
  assert.ok(css.includes(`${K} .pt-search-body .search-empty > .pins-empty-mark { display: none; }`));
});

test("Create Event scrolls above the keyboard and the field being typed in comes into view", () => {
  const sheet = rule(`${K} #modal-event`);
  assert.match(sheet, /height: auto;/);
  assert.match(sheet, /padding-bottom: calc\(var\(--keyboard-height, 0px\) \+ 16px\);/);
  assert.match(sheet, /overflow: hidden auto;/);
  assert.match(sheet, /scroll-padding-bottom: calc\(var\(--keyboard-height, 0px\) \+ 16px\);/);
  assert.ok(css.includes(`${K} #modal-event > .modal-actions { position: static; margin-top: 18px; }`));
  assert.match(app, /const rising = frame\.keyboard > 0 && !root\.classList\.contains\("keyboard-up"\);/);
  assert.match(app, /if \(rising\) requestAnimationFrame\(revealTypingField\);/);
  assert.match(app, /if \(!field \|\| !field\.matches \|\| !field\.matches\(TYPING_FIELDS\) \|\| !field\.closest\(SHEET_FIELDS\)\) return;\n\s+const sheet = field\.closest\("\.modal\.dialog\.slab"\);\n\s+if \(sheet && typeof phoneDialogFit === "function"\) phoneDialogFit\(sheet\);\n\s+\(field\.closest\("\.msg-editor"\) \|\| field\)\.scrollIntoView\(\{ block: "nearest" \}\);\n\s+clearStickyEdges\(field\);/);
});

test("the microphone choices are the phone's own mic and each headset", () => {
  const route = { now: "speaker", name: "", choices: [pods, cable, speaker, phone] };
  assert.deepEqual(micChoices(route).map(choice => [choice.id, choice.on]), [["speaker", true], ["air", false], ["jack", false]]);
  assert.equal(micWord(route), "Phone");
  const onEarpiece = { now: "phone", name: "", choices: [{ ...speaker, on: false }, { ...phone, on: true }] };
  assert.equal(micChoices(onEarpiece)[0].id, "phone");
  const onPods = { now: "bluetooth", name: "AirPods Pro", choices: [{ ...pods, on: true }, { ...speaker, on: false }, phone] };
  assert.equal(micChoices(onPods)[0].on, false);
  assert.equal(micWord(onPods), "AirPods Pro");
  assert.deepEqual(micChoices(null), []);
});

test("on a phone the Voice sheet lists the phone's own sound places instead of the device dropdowns", () => {
  assert.match(glue, /const ROUTED_CARETS = \["mute-caret", "deafen-caret"\];/);
  assert.match(glue, /if \(ROUTED_CARETS\.includes\(row\.dataset\.caret\) && state\.soundRoute\) pickRouteFromSheet\(row\.dataset\.caret\);/);
  assert.match(glue, /if \(caret === "mute-caret"\) openPickSheet\("Microphone", micRows\);\n\s+else openPickSheet\("Play sound through", soundRows\);/);
  assert.match(glue, /\$\("pt-voice-mic"\)\.textContent = route \? micWord\(route\) :/);
  assert.match(glue, /\$\("pt-voice-out"\)\.textContent = route \? speakerKeyState\(route\)\.word :/);
});

test("tapping Home from Messages keeps the Messages page until the server is ready, so the server list never shows on the Messages page", () => {
  const set = glue.slice(glue.indexOf("async function setPhoneTab(tab) {"), glue.indexOf("function homeNeedsServer("));
  assert.ok(set.indexOf("if (server) return enterHomeTab(server);") < set.indexOf('$("app").dataset.tab = tab;'));
  const enter = glue.slice(glue.indexOf("async function enterHomeTab(server) {"), glue.indexOf("function openPhoneTab("));
  assert.match(enter, /studioPhone\.tabWait = "home";\n\s+paintHorizonTab\(false\);/);
  assert.ok(enter.indexOf("await selectServer(server.id);") < enter.indexOf('$("app").dataset.tab = "home";'));
  const sync = glue.slice(glue.indexOf("function syncPhoneTab() {"), glue.indexOf("if (phonePane() !== \"chat\" || app.classList.contains(\"thread-open\")) lowerChatBar();"));
  assert.match(sync, /const waiting = studioPhone\.tabWait === studioPhone\.tab && phonePane\(\) === "list" && view === "dm";\n\s+if \(!waiting && /);
});

test("with the keyboard up the Messages panel reaches down to the keyboard instead of keeping room for the hidden tab bar", () => {
  assert.ok(css.includes('html[data-look="studio"][data-fit="slim"].keyboard-up:root .app[data-pane="list"] > .sidebar { margin-bottom: 12px; }'));
});

test("Messages has an Add Friends key beside New message that opens the friend picker", () => {
  assert.match(glue, /const befriend = studioNode\("button", "key sq cream pt-compose pt-befriend", '<i data-i="user-plus"><\/i>'\);[\s\S]*befriend\.onclick = \(\) => openNewDm\("friend"\);\n\s+compose\.before\(befriend\);/);
  assert.ok(css.includes(`${Q} .app.dm-mode[data-pane="list"][data-tab="messages"] > .sidebar > .pt-befriend.key { right: 52px; }`));
  assert.ok(css.includes(`${Q} .app.dm-mode.pt-in-voice[data-pane="list"][data-tab="messages"] > .sidebar > .pt-befriend.key { right: 104px; }`));
  assert.match(app, /if \(newDmFriends\) return renderAddFriendList\(list, query\);/);
  assert.match(app, /newDmEntryRow\("new-friend", "friendAdd", /);
  assert.match(app, /if \(st === "none"\) return openAddFriend\(person, \(\) => openNewDm\("friend"\)\);/);
});
