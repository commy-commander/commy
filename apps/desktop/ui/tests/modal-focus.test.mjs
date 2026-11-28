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
  assert.equal(target(stops, "cancel", false), null);
  assert.equal(target(stops, "server-bar", false), "cancel");
  assert.equal(target(stops, "server-bar", true), "close");
  assert.equal(target([], "server-bar", false), null);
  assert.match(app, /document\.addEventListener\("keydown", keepTabInModal, true\);/);
});

test("closing a dialog hands the focus back to what had it before", () => {
  assert.match(app, /\$\("modal-backdrop"\)\.classList\.add\("hidden"\);\n  giveFocusBackFromModal\(\);\n\}/);
});
