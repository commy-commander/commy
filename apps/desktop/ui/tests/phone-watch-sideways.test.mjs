import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const phone = read("../scripts/studio-phone.js");
const css = read("../styles/phone-touch.css");
const SIDE = 'html[data-look="studio"][data-fit="slim"].mobile-app .app > .activity-panel.pt-watch-side';

test("an open Watch together keeps a phone on its own layout like a stream does", () => {
  assert.match(phone, /return document\.body\.classList\.contains\("mobile-app"\) && Boolean\(run\) && run\.kind === "watch" && !panel\.classList\.contains\("hidden"\) && !panel\.classList\.contains\("mini"\);/);
  assert.match(phone, /function phoneWatching\(\) \{\n  return phoneWatchingStream\(\) \|\| phoneWatchingTogether\(\);\n\}/);
  assert.match(phone, /syncPhoneWatchSide\(on && phoneSideways\(\) && phoneWatchingTogether\(\)\);/);
  assert.match(phone, /placeActivityPanel\(\);\n    syncPhoneWatching\(\);/);
  assert.match(phone, /\$\("activity-panel"\)\.addEventListener\("pointerdown", showPhoneWatchTools, \{ capture: true, passive: true \}\);/);
});

test("sideways the video fills the screen and the header and watch line show on a tap", () => {
  assert.match(phone, /phoneWatchToolsTimer = setTimeout\(\(\) => panel\.classList\.remove\("pt-watch-tools"\), PHONE_WATCH_TOOLS_MS\);/);
  assert.ok(css.includes(`${SIDE} .activity-queue { display: none; }`));
  assert.ok(css.includes(`${SIDE}:not(.pt-watch-tools) > .activity-head,\n  ${SIDE}:not(.pt-watch-tools) .activity-watch-line { opacity: 0; visibility: hidden; }`));
  assert.ok(css.includes(`${SIDE}:has(.activity-youtube:not(.hidden)) > .activity-head { position: static; opacity: 1; visibility: visible; }`));
});
