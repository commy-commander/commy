import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { windowFit, lookAttributes } = require("../scripts/look.js");
const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const phone = read("../scripts/studio-phone.js");
const look = read("../scripts/look.js");
const css = read("../styles/phone-touch.css");
const SLIM = 'html[data-look="studio"][data-fit="slim"].mobile-app';

test("a phone turned sideways while watching a stream keeps the phone layout", () => {
  assert.equal(windowFit(844, 390, true, false, "auto", false), "compact");
  assert.equal(windowFit(844, 390, true, false, "auto", true), "slim");
  assert.equal(windowFit(932, 430, true, false, "auto", true), "slim");
  assert.equal(windowFit(1180, 820, true, true, "auto", true), "roomy");
  assert.equal(windowFit(1280, 720, false, false, "auto", true), "compact");
  assert.equal(lookAttributes({ width: 844, height: 390, phoneApp: true, watching: true }).fit, "slim");
  assert.match(look, /watching: root\.classList\.contains\("phone-watching"\),/);
  assert.match(look, /\["mobile-app", "phone-watching"\]\.map/);
});

test("the phone app marks when it is watching a stream and goes full screen when turned sideways", () => {
  assert.match(phone, /return document\.body\.classList\.contains\("mobile-app"\) && state\.stageMode === "watch" && !\$\("video-pane"\)\.classList\.contains\("hidden"\);/);
  assert.match(phone, /const on = phoneWatching\(\) && \(studioSlim\(\) \|\| root\.classList\.contains\("phone-watching"\)\);/);
  assert.match(phone, /if \(on && phoneSideways\(\) && studioSlim\(\) && phoneWatchingStream\(\) && phonePane\(\) === "chat" && !\$\("app"\)\.classList\.contains\("pt-stream-full"\)\) \{/);
  assert.match(phone, /watch\(\$\("video-pane"\), \{ attributes: true, attributeFilter: \["class"\] \}, syncPhoneWatching\);\n  window\.addEventListener\("resize", syncPhoneWatching\);/);
});

test("sideways, the stream fills the screen and the controls show only after a tap", () => {
  assert.ok(css.includes("@media (orientation: landscape) {"));
  assert.ok(css.includes(`${SLIM} .app.pt-stream-full .stage-view .stage-frame { width: 100%; height: 100%; }`));
  assert.ok(css.includes(`${SLIM} .app.pt-stream-full:not(.pt-stream-tools) .pt-watch { opacity: 0; visibility: hidden; }`));
  assert.ok(css.includes(`${SLIM} .app.pt-stream-full .pt-watch :is(.bubbles, .wfield) { display: none; }`));
  assert.ok(css.includes(`${SLIM} .app.pt-stream-full > .rail { visibility: hidden; }`));
});
