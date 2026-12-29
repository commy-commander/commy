import { englishSource } from "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (...parts) => englishSource(readFileSync(new URL(`../${parts.join("/")}`, import.meta.url), "utf8").replace(/\r\n/g, "\n"));
const app = read("scripts", "app.js");
const phone = read("styles", "studio-tonal-phone.css");
const studio = read("styles", "studio.css");
const base = read("styles", "styles.css");
const SLIM_UP = 'html[data-look="studio"][data-fit="slim"].keyboard-up:root';
const SHEETS = ":is(#modal-activities, #modal-create-channel, #modal-create-server)";

test("Server Settings > Channels labels an activity channel Activity", () => {
  assert.match(app, /el\("span", "kind", pinnedActivity\(channel\) \? "Activity" : channelKindWord\(channel\.kind\)\)/);
});

test("a toast that does something when tapped is a button", () => {
  assert.match(app, /if \(onClick\) \{\n\s+node.setAttribute\("role", "button"\);\n\s+node.dataset.reachInner = "";\n\s+node.tabIndex = 0;\n\s+\} else \{\n\s+node.removeAttribute\("role"\);/);
});

test("phone sheets with a field scroll as a whole above the keyboard, with the field under the title", () => {
  assert.ok(phone.includes(`${SLIM_UP} ${SHEETS} { overflow: hidden auto; overscroll-behavior: contain; scroll-padding: 72px 0 112px;`));
  assert.ok(phone.includes(`${SLIM_UP} ${SHEETS} > .modal-actions { position: sticky; bottom: 0; z-index: 4; margin-top: 18px; padding: 10px 0 8px; background: var(--sheet-bg); }`));
  assert.ok(phone.includes(`${SLIM_UP} #modal-activities :is(#activity-setup, #activity-setup-watch, #activity-plex) { flex: none; overflow: visible; }`));
  assert.ok(phone.includes(`${SLIM_UP} #modal-activities #activity-plex-items { flex: none; min-height: 280px; }`));
});

test("settings pages pad for the keyboard and bring the field being typed in above it", () => {
  assert.ok(phone.includes(`${SLIM_UP} .settings-content-inner { padding-bottom: calc(var(--keyboard-height, 0px) + 16px); scroll-padding-bottom: calc(var(--keyboard-height, 0px) + 16px); }`));
  assert.match(app, /const SHEET_FIELDS = "#modal-event, \.modal, \.pt-sheet, \.pt-profile, \.pt-picker, \.settings-page[,"]/);
});

test("the phone profile editor pads for the keyboard so About me can be typed in", () => {
  assert.ok(phone.includes(`${SLIM_UP} .pt-profile .escroll { padding-bottom: calc(var(--keyboard-height, 0px) + 24px); scroll-padding-bottom: calc(var(--keyboard-height, 0px) + 16px); }`));
});

test("dialogs on tablets and the unfolded Duo fit above the keyboard", () => {
  assert.ok(base.includes('html:not([data-fit="slim"]).keyboard-up body.mobile-app .modal-backdrop { bottom: auto; height: var(--app-height, 100dvh); }'));
  assert.ok(base.includes('html:not([data-fit="slim"]).keyboard-up body.mobile-app .modal-backdrop > .modal { max-height: calc(var(--app-height, 100dvh) - 24px); overflow-y: auto; overscroll-behavior: contain; }'));
});

test("the Plex picker on tablets and the unfolded Duo scrolls as a whole above the keyboard", () => {
  const UP = 'html:not([data-fit="slim"]).keyboard-up body.mobile-app';
  assert.ok(base.includes(`${UP} #modal-activities.plex-wide { height: auto; max-height: calc(var(--app-height, 100dvh) - 24px); overflow: hidden auto; scroll-padding: 16px; }`));
  assert.ok(base.includes(`${UP} #modal-activities.plex-wide #activity-plex-items { flex: none; min-height: 280px; }`));
});

test("settings on tablets and the unfolded Duo pad for the keyboard", () => {
  const UP = 'html:not([data-fit="slim"]).keyboard-up body.mobile-app';
  assert.ok(base.includes(`${UP} .settings-content { scroll-padding-bottom: calc(var(--keyboard-height, 0px) + 16px); }`));
  assert.ok(base.includes(`${UP} .settings-content-inner { padding-bottom: calc(var(--keyboard-height, 0px) + 16px); }`));
});

test("game search results come into view above the keyboard", () => {
  assert.match(app, /if \(hits\.length && document\.documentElement\.classList\.contains\("keyboard-up"\)\) box\.scrollIntoView\(\{ block: "nearest" \}\);/);
});

test("a member card on tablets and the unfolded Duo sits above the keyboard while you message from it", () => {
  const CARD = 'html:not([data-fit="slim"]).keyboard-up body.mobile-app #member-card:focus-within';
  assert.ok(base.includes(`${CARD} { top: auto !important; bottom: calc(var(--keyboard-height, 0px) + 8px); display: flex; flex-direction: column; max-height: calc(var(--app-height, 100dvh) - 16px); }`));
  assert.ok(base.includes(`${CARD} > .mc-body { flex: 0 1 auto; min-height: 0; overflow-y: auto;`));
  assert.match(app, /const SHEET_FIELDS = "[^"]*, #member-card";/);
});

test("the voice room keeps its Activities key in narrow windows and on tablets", () => {
  assert.ok(!studio.includes("#vr-activities:not(.is-live)"));
});
