import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const app = readFileSync(new URL("../scripts/app.js", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const css = readFileSync(new URL("../styles/styles.css", import.meta.url), "utf8");

function tabTarget() {
  const start = app.indexOf("function modalTabTarget(");
  const end = app.indexOf("\n}\n", start) + 3;
  const context = vm.createContext({});
  vm.runInContext(app.slice(start, end), context);
  return context.modalTabTarget;
}

test("an open dialog takes the focus, and the invite dialog puts it on Join Server", () => {
  assert.match(app, /placeModalClose\(\$\(id\)\);\n  holdFocusInModal\(\$\(id\)\);\n\}/);
  assert.match(app, /const MODAL_FIRST_FOCUS = \{ "modal-invite-link": "invite-link-join" \};/);
  assert.match(app, /modal\.setAttribute\("aria-modal", "true"\);/);
  assert.match(app, /if \(!modal\.hasAttribute\("role"\)\) modal\.setAttribute\("role", "dialog"\);/);
  assert.match(css, /\.modal:focus \{ outline: none; \}/);
});

test("Tab and Shift+Tab wrap around inside the open dialog instead of reaching the app behind it", () => {
  const target = tabTarget();
  const stops = ["cancel", "join", "close"];
  assert.equal(target(stops, "close", false), "cancel");
  assert.equal(target(stops, "cancel", true), "close");
  assert.equal(target(stops, "cancel", false), "join", "every step is moved by the app, not left to the web view");
  assert.equal(target(stops, "join", true), "cancel");
  assert.equal(target(["join"], "join", true), "join");
  assert.equal(target(stops, "server-bar", false), "cancel");
  assert.equal(target(stops, "server-bar", true), "close");
  assert.equal(target([], "server-bar", false), null);
  assert.match(app, /document\.addEventListener\("keydown", keepTabInModal, true\);/);
});

test("closing a dialog hands the focus back to what had it before", () => {
  assert.match(app, /\$\("modal-backdrop"\)\.classList\.add\("hidden"\);\n  giveFocusBackFromModal\(\);\n\}/);
});

function pick(name) {
  const start = app.indexOf(`function ${name}(`);
  const end = app.indexOf("\n}\n", start) + 3;
  const context = vm.createContext({});
  vm.runInContext(app.slice(start, end), context);
  return context[name];
}

test("Shift+Tab counts as Tab where Linux reports it under another name", () => {
  const isTabKey = pick("isTabKey");
  assert.equal(isTabKey({ key: "Tab" }), true);
  assert.equal(isTabKey({ key: "Unidentified", code: "Tab" }), true);
  assert.equal(isTabKey({ key: "ISO_Left_Tab", code: "" }), true);
  assert.equal(isTabKey({ key: "Unidentified", code: "", keyCode: 9 }), true);
  assert.equal(isTabKey({ key: "Enter", code: "Enter", keyCode: 13 }), false);
  assert.match(app, /function keepTabInModal\(e\) \{\n  if \(!isTabKey\(e\)\) return;/);
});

test("a dialog opened by a click that left the focus nowhere hands it back to the key that was clicked", () => {
  const start = app.indexOf("function focusBefore(");
  const end = app.indexOf("\n}\n", start) + 3;
  const body = { id: "body" };
  const button = { id: "add-server" };
  const context = vm.createContext({ document: { activeElement: body, body, documentElement: {} }, lastPressed: button });
  vm.runInContext(app.slice(start, end), context);
  const modal = { contains: node => node === "inside" };
  assert.equal(context.focusBefore(modal), button);
  context.document.activeElement = "composer";
  assert.equal(context.focusBefore(modal), "composer");
  assert.match(app, /if \(!modalOpener\) modalOpener = focusBefore\(modal\);/);
  assert.match(app, /document\.addEventListener\("pointerdown", e => \{\n  lastPressed = pressedFocusable\(e\.target\);\n  keyboardLast = false;\n\}, true\);/);
});

test("a dialog opened from the keyboard shows the ring on its first button, even where the web view hides it", () => {
  const start = app.indexOf("function ringUntilBlur(");
  const end = app.indexOf("\n}\n", start) + 3;
  const context = vm.createContext({});
  vm.runInContext(app.slice(start, end), context);
  const classes = new Set();
  let onBlur = null;
  const node = { classList: { add: c => classes.add(c), remove: c => classes.delete(c) }, addEventListener: (type, fn, opts) => { assert.equal(type, "blur"); assert.equal(opts.once, true); onBlur = fn; } };
  context.ringUntilBlur(node);
  assert.ok(classes.has("ring-now"));
  onBlur();
  assert.ok(!classes.has("ring-now"), "the ring goes with the focus");
  assert.match(app, /\(first \|\| modal\)\.focus\(\{ preventScroll: true, focusVisible: keyboardLast \}\);\n  if \(first && keyboardLast\) ringUntilBlur\(first\);/);
  assert.match(app, /document\.addEventListener\("keydown", \(\) => \{\n  keyboardLast = true;\n\}, true\);/);
  assert.match(app, /lastPressed = pressedFocusable\(e\.target\);\n  keyboardLast = false;/);
  assert.match(css, /\.ring-now:focus \{ outline: 2px solid var\(--focus\); outline-offset: 2px; \}/);
});

test("in the Tonal look, a dialog opened from the keyboard keeps the ring on its first key while it is still quiet", () => {
  const dialogs = readFileSync(new URL("../styles/studio-dialogs.css", import.meta.url), "utf8");
  assert.match(dialogs, /\.modal\.dialog\.quiet > \.answers > \.key:focus-visible:not\(\.ring-now\) \{ outline: 0; \}/);
  assert.doesNotMatch(dialogs, /\.quiet > \.answers > \.key:focus-visible \{/);
});
