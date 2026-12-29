import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
const app = readFileSync(new URL("../scripts/app.js", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const ids = new Set([...html.matchAll(/\sid="([^"]+)"/g)].map(match => match[1]));
const attribute = (tag, name) => (tag.match(new RegExp(`\\s${name}="([^"]*)"`)) || [])[1];

function named(tag) {
  const by = attribute(tag, "aria-labelledby");
  if (by) return by.split(" ").every(id => ids.has(id));
  return Boolean(attribute(tag, "aria-label") || attribute(tag, "title"));
}

function insideLabel(at) {
  return html.lastIndexOf("<label", at) > html.lastIndexOf("</label>", at);
}

function labelledFor(tag) {
  return html.includes(`for="${attribute(tag, "id")}"`);
}

test("every dialog on the page is a dialog with a name", () => {
  const dialogs = [...html.matchAll(/<div class="modal[ "][^>]*id="modal-(?!backdrop)[^>]*>/g)].map(match => match[0]);
  assert.ok(dialogs.length > 60);
  for (const tag of dialogs) {
    assert.match(tag, /role="(alert)?dialog"/, tag);
    assert.ok(named(tag), tag);
  }
});

test("every menu on the page has a name, or a title the app names it from", () => {
  const titledWhenOpened = ["invite-menu", "fp-menu", "member-menu", "room-member-menu", "remind-pop"];
  for (const [tag] of html.matchAll(/<div [^>]*role="menu"[^>]*>/g)) {
    assert.ok(named(tag) || titledWhenOpened.includes(attribute(tag, "id")), tag);
  }
});

test("a menu built when it opens is named by its title, and a volume slider in it by its words", () => {
  assert.match(app, /if \(title\) menu\.setAttribute\("aria-label", title\.textContent\.trim\(\)\);/);
  assert.match(app, /function placeMenuAt\(menu, x, y, flipY = null\) \{\n  menu\.classList\.remove\("hidden"\);\n  nameMenuFromTitle\(menu\);/);
  assert.match(app, /range\.setAttribute\("aria-label", label\);/);
});

test("a slider speaks the value written beside it", () => {
  const start = app.indexOf("function sayRangeValue(");
  const context = vm.createContext({ $: id => ({ "tts-rate-label": { textContent: " 1.4x " } })[id] });
  vm.runInContext(app.slice(start, app.indexOf("\n}\n", start) + 3), context);
  const spoken = {};
  const range = id => ({ id, setAttribute: (name, value) => { spoken[id] = `${name}=${value}`; } });
  context.sayRangeValue(range("tts-rate"));
  context.sayRangeValue(range("no-words"));
  context.sayRangeValue(range(""));
  assert.deepEqual(spoken, { "tts-rate": "aria-valuetext=1.4x" });
});

test("every slider and picker on the page has a name", () => {
  const controls = [...html.matchAll(/<select[^>]*>|<input type="range"[^>]*>/g)];
  assert.ok(controls.length > 40);
  for (const { 0: tag, index } of controls) assert.ok(named(tag) || insideLabel(index) || labelledFor(tag), tag);
});
