import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const { PRIVATE_DM_STATES, privateDmView, privateDmsAsksFirst } = require("../scripts/private-dms.js");
const en = require("../scripts/locales/en.js");
const es = require("../scripts/locales/es.js");

test("a private conversation shows the lock and no notice", () => {
  const view = privateDmView("private", "Sam");
  assert.ok(view.mark);
  assert.match(view.title, /Only your devices and theirs/);
  assert.equal(view.notice, null);
});

test("waiting on the other person names them and says messages wait", () => {
  const view = privateDmView("waiting_for_them", "Sam");
  assert.ok(!view.mark);
  assert.match(view.notice.title, /Waiting for them to update/);
  assert.match(view.notice.text, /Sam/);
  assert.match(view.notice.text, /wait here/);
});

test("waiting on this device says so", () => {
  assert.match(privateDmView("waiting_for_us", "Sam").notice.title, /Getting this device ready/);
});

test("a plain or unknown state shows nothing", () => {
  for (const name of ["plain", "something new", undefined]) {
    const view = privateDmView(name, "Sam");
    assert.ok(!view.mark);
    assert.equal(view.notice, null);
  }
  assert.deepEqual(PRIVATE_DM_STATES, ["plain", "private", "waiting_for_them", "waiting_for_us"]);
});

test("turning it on asks first and turning it off does not", () => {
  assert.ok(privateDmsAsksFirst(true));
  assert.ok(!privateDmsAsksFirst(false));
});

test("the note before turning it on covers previews, new devices and older apps", () => {
  const html = readFileSync(join(import.meta.dirname, "..", "index.html"), "utf8");
  const modal = html.slice(html.indexOf('id="modal-private-dms"'), html.indexOf('id="modal-clear-cache"'));
  for (const key of ["ui.private-note-keys", "ui.private-note-previews", "ui.private-note-new-devices", "ui.private-note-older-apps"]) {
    assert.ok(modal.includes(key), key);
    assert.ok(en[key] && es[key], key);
  }
  assert.ok(html.includes('id="private-dms-toggle"'));
  assert.ok(html.includes('scripts/private-dms.js'));
});
