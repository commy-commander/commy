import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const phone = read("../scripts/studio-phone.js");
const room = read("../scripts/watch-room.js");
const css = read("../styles/studio-watch.css");
const touch = read("../styles/phone-touch.css");
const PANEL = 'html[data-look="studio"][data-fit="slim"] .app > .activity-panel.watch-view';
const WIDE = `${PANEL}:is(.pt-watch-side, .pt-watch-turned)`;
const DOCKED = '.app.pt-watch-docked[data-pane="list"]';

test("an open Watch together keeps a phone on its own layout like a stream does", () => {
  assert.match(phone, /return document\.body\.classList\.contains\("mobile-app"\) && Boolean\(run\) && run\.kind === "watch" && !panel\.classList\.contains\("hidden"\) && !panel\.classList\.contains\("mini"\);/);
  assert.match(phone, /function phoneWatching\(\) \{\n  return phoneWatchingStream\(\) \|\| phoneWatchingTogether\(\);\n\}/);
  assert.match(phone, /syncPhoneWatchSide\(on && phoneSideways\(\) && phoneWatchingTogether\(\)\);/);
  assert.match(phone, /syncPhoneWatchTurned\(on && !phoneSideways\(\) && phoneWatchingTogether\(\) && watchUi\.turned\);/);
  assert.match(phone, /placeActivityPanel\(\);\n    syncPhoneWatching\(\);/);
});

test("sideways or in full screen the video fills the phone and the rest of the room steps aside", () => {
  assert.ok(css.includes(`${WIDE} .activity-screen { flex: 1 1 0; min-height: 0; aspect-ratio: auto; }`));
  assert.ok(css.includes(`${WIDE} .watch-below { display: none; }`));
  assert.ok(css.includes(`${WIDE} .wt-mic { display: inline-grid; }`));
  assert.match(css, /\.activity-panel\.watch-view\.pt-watch-turned \{ inset: 0 auto auto 100vw; width: 100dvh; height: 100vw; [^}]*transform: rotate\(90deg\); \}/);
  assert.ok(css.includes(`${PANEL}.pt-watch-side #activity-full { display: none; }`));
  assert.ok(!touch.includes("pt-watch-side"));
});

test("turning the phone for real takes over from the full screen key", () => {
  assert.match(phone, /panel\.classList\.toggle\("pt-watch-side", side\);\n  if \(side\) dropWatchTurn\(\);/);
  assert.match(room, /function dropWatchTurn\(\) \{\n  if \(!watchUi\.turned\) return;\n  watchUi\.turned = false;\n  paintWatchFull\(\);\n\}/);
  assert.match(room, /function shrinkWatch\(\) \{\n  if \(watchOnPhone\(\) && watchUi\.turned\) return toggleWatchFull\(\);/);
});

test("the upright player sits on the voice keys of the room it plays in", () => {
  assert.match(phone, /\$\("app"\)\.classList\.toggle\("pt-watch-docked", now\.full && now\.sheet && !wide\);/);
  assert.match(phone, /if \(step === "open-room"\) openWatchRoomSheet\(\);\n  else if \(step === "close-room"\) closeSheets\(\);\n  else if \(step === "shrink"\) toggleActivityPanel\(false\);\n  else if \(step === "expand"\) toggleActivityPanel\(true\);/);
  assert.ok(css.includes(`html[data-look="studio"][data-fit="slim"] ${DOCKED} > .activity-panel.watch-view:not(.mini) { padding-bottom: calc(var(--hz-line) + 76px); }`));
  assert.ok(css.includes(`html[data-look="studio"][data-fit="slim"] ${DOCKED} > .hzn { z-index: 11; }`));
  assert.ok(css.includes(`${PANEL}:not(.idle, .mini) .activity-screen { flex: none; width: 100%; aspect-ratio: 16 / 9; border-radius: 0; }`));
});
