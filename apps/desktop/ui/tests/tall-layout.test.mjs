import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { midsizeZoom, knownZoom, LOOK_FIT, LOOK_TALL_KEY, TALL_LAYOUTS, tallLayoutChosen, tallLayoutNote, windowFit, windowZoom, windowLayout, windowStack, lookAttributes } = require("../scripts/look.js");
const { phoneAppViewport, browserViewport, SLIM_VIEWPORT, TWO_PANE_VIEWPORT, PHONE_APP_VIEWPORT, BROWSER_VIEWPORT } = require("../scripts/phone.js");
const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
const app = readFileSync(new URL("../scripts/app.js", import.meta.url), "utf8");
const en = readFileSync(new URL("../scripts/locales/en.js", import.meta.url), "utf8");
const es = readFileSync(new URL("../scripts/locales/es.js", import.meta.url), "utf8");

const base = { storedFx: null, phoneApp: false };

test("the tall screen choice is automatic unless phone or midsize was saved", () => {
  assert.equal(LOOK_TALL_KEY, "commy.tallLayout");
  assert.deepEqual(TALL_LAYOUTS, ["auto", "phone", "midsize"]);
  for (const stored of [null, "", "classic", "PHONE", "on"]) assert.equal(tallLayoutChosen(stored), "auto");
  assert.equal(tallLayoutChosen("phone"), "phone");
  assert.equal(tallLayoutChosen("midsize"), "midsize");
});

test("automatic keeps today's sizes", () => {
  for (const [width, height] of [[390, 844], [700, 1400], [1100, 3840], [1100, 2199], [1080, 1920], [1920, 1080], [800, 1000]]) {
    assert.equal(windowFit(width, height, false, false, "auto"), windowFit(width, height));
  }
});

test("phone layout puts every window taller than wide on the phone layout, and leaves windows on their side alone", () => {
  assert.equal(windowFit(1080, 1920, false, false, "phone"), "slim");
  assert.equal(windowFit(800, 1000, false, false, "phone"), "slim");
  assert.equal(windowFit(1440, 2560, false, false, "phone"), "slim");
  assert.equal(windowFit(1100, 1101, false, false, "phone"), "slim");
  assert.equal(windowFit(1100, 1100, false, false, "phone"), "compact");
  assert.equal(windowFit(1920, 1080, false, false, "phone"), "roomy");
  assert.equal(windowFit(1000, 700, false, false, "phone"), "compact");
});

test("midsize layout keeps tall windows wider than 700 on the midsize or roomy layout", () => {
  assert.equal(windowFit(1100, 3840, false, false, "midsize"), "compact");
  assert.equal(windowFit(701, 2000, false, false, "midsize"), "compact");
  assert.equal(windowFit(940, 2160, false, false, "midsize"), "compact");
  assert.equal(windowFit(1200, 3840, false, false, "midsize"), "roomy");
});

test("a page 700 wide or narrower is always on the phone layout", () => {
  for (const tall of TALL_LAYOUTS) {
    assert.equal(windowFit(700, 1400, false, false, tall), "slim");
    assert.equal(windowFit(390, 844, true, false, tall), "slim");
    assert.equal(windowFit(600, 600, false, false, tall), "slim");
  }
});

test("the desktop app zooms a window on the phone layout to 550 wide, and back to 1 on the midsize layout", () => {
  assert.equal(windowZoom(1100, 1600, "phone"), 2);
  assert.equal(windowZoom(1100, 1600, "auto"), 1);
  assert.equal(windowZoom(1100, 3840, "midsize"), 1);
  assert.equal(windowZoom(1100, 3840, "auto"), 2);
  assert.deepEqual(windowLayout({ width: 1100, height: 1600, canZoom: true, tall: "phone" }), { zoom: 2, width: 550, height: 800 });
  assert.deepEqual(windowLayout({ width: 550, height: 800, zoom: 2, canZoom: true, tall: "midsize" }), { zoom: 1, width: 1100, height: 1600 });
});

test("the stacked tall window only stacks on the phone layout", () => {
  assert.equal(windowStack(1100, 3840, "auto"), true);
  assert.equal(windowStack(1100, 3840, "midsize"), false);
  assert.equal(windowStack(1100, 3840, "phone"), true);
  assert.equal(lookAttributes({ ...base, storedStack: "on", storedTall: "midsize", width: 1100, height: 3840 }).stack, null);
});

test("the desktop app gets the phone layout it picked, zooming as it goes", () => {
  const attrs = lookAttributes({ ...base, storedTall: "phone", width: 550, height: 800, zoom: 2, canZoom: true });
  assert.deepEqual(attrs, { look: "studio", fit: "slim", fx: "lite", stack: null });
  assert.deepEqual(lookAttributes({ ...base, storedTall: "midsize", width: 1100, height: 3840, canZoom: true }), { look: "studio", fit: "compact", fx: null, stack: null });
});

test("a page that cannot zoom itself never mixes the phone layout into a page wider than 700", () => {
  assert.deepEqual(lookAttributes({ ...base, width: 1000, height: 2200, canZoom: false }), { look: "studio", fit: "compact", fx: null, stack: null, held: true });
  assert.deepEqual(lookAttributes({ ...base, storedTall: "phone", width: 1000, height: 1400, canZoom: false }), { look: "studio", fit: "compact", fx: null, stack: null, held: true });
  assert.deepEqual(lookAttributes({ ...base, storedTall: "phone", width: 1440, height: 2560, canZoom: false }), { look: "studio", fit: "roomy", fx: null, stack: null, held: true });
  assert.deepEqual(lookAttributes({ ...base, storedTall: "phone", width: 550, height: 800, canZoom: false }), { look: "studio", fit: "slim", fx: "lite", stack: null });
  assert.equal(lookAttributes({ ...base, storedStack: "on", width: 1100, height: 3840, canZoom: false }).stack, null);
});

test("the setting says why it cannot switch: zoom the browser in, or widen a window too narrow for midsize", () => {
  assert.equal(tallLayoutNote("phone", { fit: "compact", held: true }), "zoom-in");
  assert.equal(tallLayoutNote("phone", { fit: "slim" }), null);
  assert.equal(tallLayoutNote("auto", { fit: "compact", held: true }), null);
  assert.equal(tallLayoutNote("midsize", { fit: "slim" }), "too-narrow");
  assert.equal(tallLayoutNote("midsize", { fit: "compact" }), null);
});

test("an upright tablet on the phone layout is laid out 550 wide and gets one pane, a tablet on its side keeps its panes", () => {
  assert.equal(phoneAppViewport(834, true, true, true, "phone"), SLIM_VIEWPORT);
  assert.equal(phoneAppViewport(669, true, true, true, "phone"), SLIM_VIEWPORT);
  assert.equal(phoneAppViewport(1194, false, true, true, "phone"), PHONE_APP_VIEWPORT);
  assert.equal(phoneAppViewport(834, true, true, true, "midsize"), PHONE_APP_VIEWPORT);
  assert.equal(phoneAppViewport(669, true, true, true, "midsize"), TWO_PANE_VIEWPORT);
  assert.equal(phoneAppViewport(669, true, true, true), TWO_PANE_VIEWPORT);
  assert.equal(lookAttributes({ ...base, phoneApp: true, tablet: true, width: 550, height: 786 }).fit, "slim");
  assert.equal(lookAttributes({ ...base, phoneApp: true, tablet: true, width: 834, height: 1194 }).touch, "tablet");
});

test("a browser on an upright tablet asks for a 550 wide page for the phone layout, and leaves every other screen as the page ships", () => {
  assert.match(html, new RegExp(`<meta name="viewport" content="${BROWSER_VIEWPORT}" />`));
  assert.equal(browserViewport(820, true, "phone"), SLIM_VIEWPORT);
  assert.equal(browserViewport(820, true, "auto"), BROWSER_VIEWPORT);
  assert.equal(browserViewport(820, true, "midsize"), BROWSER_VIEWPORT);
  assert.equal(browserViewport(1180, false, "phone"), BROWSER_VIEWPORT);
  assert.equal(browserViewport(390, true, "phone"), BROWSER_VIEWPORT);
});

test("Appearance offers the choice, hidden only on phones too small for anything but the phone layout", () => {
  assert.match(html, /<div class="settings-card setting-row" id="tall-layout-row"/);
  for (const value of TALL_LAYOUTS) assert.match(html, new RegExp(`<option value="${value}" data-i18n="appearance.tallLayout.${value}">`));
  assert.match(html, /id="tall-layout-hint"/);
  assert.match(app, /\$\("tall-layout-row"\)\.classList\.toggle\("hidden", phoneApp && !tablet\)/);
  for (const key of ["appearance.tallLayout", "appearance.tallLayout.sub", "appearance.tallLayout.auto", "appearance.tallLayout.phone", "appearance.tallLayout.midsize", "appearance.tallLayout.zoomIn", "appearance.tallLayout.tooNarrow"]) {
    assert.ok(en.includes(`"${key}":`), `en ${key}`);
    assert.ok(es.includes(`"${key}":`), `es ${key}`);
  }
});

test("the desktop app zooms a midsize window narrower than 940 out to a 940 wide page, never below 0.7", () => {
  assert.equal(LOOK_FIT.midsizeWidth, 940);
  assert.equal(LOOK_FIT.zoomMin, 0.7);
  assert.equal(midsizeZoom(940), 1);
  assert.equal(midsizeZoom(1400), 1);
  assert.equal(midsizeZoom(846), 0.9);
  assert.equal(midsizeZoom(658), 0.7);
  assert.equal(midsizeZoom(520), 0.7);
  assert.equal(windowZoom(846, 1600, "midsize"), 0.9);
  assert.equal(windowZoom(650, 1400, "auto"), 650 / 550);
  assert.equal(knownZoom("0.7"), 0.7);
  assert.equal(knownZoom("0.69"), 1);
});

test("in the desktop app a midsize window as narrow as the smallest window stays on the midsize layout", () => {
  for (const [width, height] of [[520, 1400], [600, 1300], [650, 1400], [700, 2000], [846, 1600]]) {
    const layout = windowLayout({ width, height, canZoom: true, tall: "midsize" });
    assert.ok(layout.width > LOOK_FIT.slimWidth, `${width} wide lays out ${layout.width}`);
    const attrs = lookAttributes({ ...base, storedTall: "midsize", width: layout.width, height: layout.height, zoom: layout.zoom, canZoom: true });
    assert.equal(attrs.fit, "compact", `${width}x${height}`);
    assert.equal(tallLayoutNote("midsize", attrs), null);
  }
});

test("a browser cannot zoom itself out, so a midsize page 700 wide or narrower stays on the phone layout and says why", () => {
  const attrs = lookAttributes({ ...base, storedTall: "midsize", width: 650, height: 1400, canZoom: false });
  assert.equal(attrs.fit, "slim");
  assert.equal(tallLayoutNote("midsize", attrs), "too-narrow");
});
