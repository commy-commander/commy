import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const { SOUND_SEARCH_SHOWN_FROM, soundMatches, soundSearchWanted, filterSoundGrid } = require("../scripts/sound-search.js");
const read = name => readFileSync(new URL(`../${name}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const html = read("index.html");
const app = read("scripts/app.js");
const core = readFileSync(new URL("../../../../crates/commy-core/src/server.rs", import.meta.url), "utf8");

function node(classes, text = "", search) {
  const set = new Set(classes.split(" "));
  return {
    textContent: text,
    dataset: search === undefined ? {} : { search },
    classList: {
      contains: name => set.has(name),
      toggle: (name, on) => (on ? set.add(name) : set.delete(name)),
    },
    get hidden() {
      return set.has("hidden");
    },
  };
}

function board() {
  const children = [
    node("sb-section", "Friends"),
    node("sb-sound", "💥 boom", "boom"),
    node("sb-sound", "sad trombone", "sad_trombone"),
    node("sb-sound sb-plus", "+"),
    node("sb-section", "Game night"),
    node("sb-sound", "victory", "victory"),
    node("sb-section", "Default"),
    node("sb-sound", "Airhorn", "Airhorn"),
  ];
  return { children };
}

test("search matches every word, ignoring case and underscores", () => {
  assert.ok(soundMatches("", "boom"));
  assert.ok(soundMatches("BOOM", "boom"));
  assert.ok(soundMatches("sad trom", "sad_trombone"));
  assert.ok(soundMatches("trombone sad", "sad_trombone"));
  assert.ok(!soundMatches("sad horn", "sad_trombone"));
});

test("search also matches the server a shared sound comes from", () => {
  assert.ok(soundMatches("game", "victory", "Game night"));
  assert.ok(!soundMatches("game", "boom", "Friends"));
});

test("filtering hides sounds that do not match and sections left empty", () => {
  const grid = board();
  assert.equal(filterSoundGrid(grid, "trom"), 1);
  const hidden = grid.children.map(n => n.hidden);
  assert.deepEqual(hidden, [false, true, false, true, true, true, true, true]);
});

test("searching a server name shows all of its sounds", () => {
  const grid = board();
  assert.equal(filterSoundGrid(grid, "game"), 1);
  assert.equal(grid.children[4].hidden, false);
  assert.equal(grid.children[5].hidden, false);
  assert.equal(grid.children[0].hidden, true);
});

test("clearing the search shows everything again", () => {
  const grid = board();
  filterSoundGrid(grid, "nothing like this");
  assert.equal(filterSoundGrid(grid, ""), 4);
  assert.ok(grid.children.every(n => !n.hidden));
});

test("the search box only shows once the board is long", () => {
  assert.ok(!soundSearchWanted(SOUND_SEARCH_SHOWN_FROM - 1));
  assert.ok(soundSearchWanted(SOUND_SEARCH_SHOWN_FROM));
});

test("the soundboard pop has a search box and a no match note", () => {
  assert.match(html, /id="sb-search"[^>]*data-i18n-placeholder="ui.search-sounds"/);
  assert.match(html, /<label class="sb-search hidden" id="sb-search-field">\s*<span class="sb-search-icon" id="sb-search-icon"><\/span>/);
  assert.match(html, /id="sb-nothing"/);
  assert.match(html, /<script src="scripts\/sound-search.js"><\/script>/);
  assert.match(app, /setUpSoundSearch\(grid\);/);
});

test("the app, the settings text and the shared model agree on 75 sounds per server", () => {
  assert.match(core, /pub const MAX_SOUNDS: usize = 75;/);
  assert.match(app, /const MAX_SOUNDS = 75;/);
  assert.match(html, /75 sounds per server/);
  assert.equal(t("ui.short-clips-anyone-in-a-voice-channel").includes("75 sounds per server"), true);
});

test("the sound search field is a rounded Tonal field with its own spacing on desktop and phones", () => {
  const studio = read("styles/studio.css");
  const phone = read("styles/phone-touch.css");
  for (const css of [studio, phone]) {
    const rule = /\.soundboard-pop \.sb-search \{([^}]*)\}/.exec(css);
    assert.ok(rule, "search field rule");
    assert.match(rule[1], /border-radius: var\(--radius-pill\)/);
    assert.match(rule[1], /background: var\(--input-bg\)/);
    assert.match(rule[1], /margin(-top)?: 12px/);
  }
  assert.match(phone, /\.pt-tray:not\(\.pt-tray-full\) :is\(\.sb-search, \.sb-nothing\) \{ display: none; \}/);
  assert.match(app, /svgIcon\("search", 16\)\);\n  search\.value = "";/);
});
