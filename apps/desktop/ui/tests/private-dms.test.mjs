import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const { PRIVATE_DM_STATES, PRIVACY_HIDDEN, privateDmView, privateGroupView, privateDmsAsksFirst } = require("../scripts/private-dms.js");
const en = require("../scripts/locales/en.js");
const es = require("../scripts/locales/es.js");

test("while privacy mode is hidden, conversations and groups show no lock, notice or line", () => {
  for (const view of [privateDmView(PRIVACY_HIDDEN, "Sam"), privateGroupView(PRIVACY_HIDDEN)]) {
    assert.deepEqual(view, { mark: false, title: "", notice: null, open: "" });
  }
});

test("the privacy mode settings stay hidden until the app offers them", () => {
  const html = readFileSync(join(import.meta.dirname, "..", "index.html"), "utf8");
  const rows = html.match(/<[a-z]+ class="setting-row[^"]*" data-privacy-mode[^>]*>/g) || [];
  assert.equal(rows.length, 3);
  for (const row of rows) assert.match(row, /class="setting-row hidden"/);
});

test("a private conversation shows the lock and no notice", () => {
  const view = privateDmView("private", "Sam");
  assert.ok(view.mark);
  assert.match(view.title, /Only your devices and theirs/);
  assert.equal(view.notice, null);
});

test("checking the other person names them and says messages wait", () => {
  const view = privateDmView("waiting_for_them", "Sam");
  assert.ok(!view.mark);
  assert.match(view.notice.title, /Checking this conversation/);
  assert.match(view.notice.text, /Sam/);
  assert.match(view.notice.text, /wait here/);
  assert.equal(view.open, "");
});

test("waiting on this device says so", () => {
  assert.match(privateDmView("waiting_for_us", "Sam").notice.title, /Getting this device ready/);
});

test("a plain or unknown state says the conversation is not private", () => {
  for (const name of ["plain", "something new", undefined]) {
    const view = privateDmView(name, "Sam");
    assert.ok(!view.mark);
    assert.equal(view.notice, null);
    assert.match(view.open, /Turn on private conversations in Settings/);
  }
  assert.equal(privateDmView("private", "Sam").open, "");
  assert.deepEqual(PRIVATE_DM_STATES, ["plain", "private", "waiting_for_them", "waiting_for_us", "older_app"]);
});

test("someone on an older app gets regular messages with a note that names them", () => {
  const view = privateDmView("older_app", "Sam");
  assert.ok(!view.mark);
  assert.equal(view.notice, null);
  assert.equal(view.open, "Sam is on an older version of Commy, so messages go out the regular way.");
  assert.match(privateGroupView("older_app").open, /Someone here is on an older version/);
  assert.equal(privateGroupView("older_app").notice, null);
});

test("the not private line sits with the composer and has both languages", () => {
  const html = readFileSync(join(import.meta.dirname, "..", "index.html"), "utf8");
  const line = html.indexOf('id="dm-not-private"');
  assert.ok(line > html.indexOf('id="typing-strip"') && line < html.indexOf('<div class="composer">'));
  for (const key of ["ui.not-private", "ui.not-private-dm", "ui.not-private-older", "ui.not-private-group", "ui.not-private-group-older"]) {
    assert.ok(en[key] && es[key], key);
  }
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

const { privateBackupView, privateBackupRestored } = require("../scripts/private-dms.js");

test("the backup row says whether backups are on and when the last one ran", () => {
  const when = date => `at ${date.getTime()}`;
  assert.equal(privateBackupView({ on: false }, when).button, "Turn On");
  assert.match(privateBackupView(null, when).sub, /Only a backup key that you keep can open it/);
  const on = privateBackupView({ on: true, last_ms: 5 }, when);
  assert.equal(on.button, "Turn Off");
  assert.equal(on.sub, "On. Last backed up at 5.");
  assert.match(privateBackupView({ on: true, last_ms: null }, when).sub, /first backup runs in a moment/);
});

test("a restore says how many conversations came back", () => {
  assert.equal(privateBackupRestored(1), "Restored private conversations with 1 person.");
  assert.equal(privateBackupRestored(3), "Restored private conversations with 3 people.");
});

test("the backup key is shown once and Done waits for the saved box", () => {
  const html = readFileSync(join(import.meta.dirname, "..", "index.html"), "utf8");
  const modal = html.slice(html.indexOf('id="modal-private-backup-key"'), html.indexOf('id="modal-private-backup-restore"'));
  assert.ok(modal.includes('id="private-backup-done" data-i18n="ui.done" disabled'));
  assert.ok(modal.includes('id="private-backup-saved"'));
  assert.ok(modal.includes("readonly"));
});

test("a private group shows its own lock text and waits while it checks", () => {
  const view = privateGroupView("private");
  assert.ok(view.mark);
  assert.match(view.title, /people in this group/);
  const waiting = privateGroupView("waiting_for_them");
  assert.ok(!waiting.mark);
  assert.match(waiting.notice.title, /Checking this group/);
  assert.equal(privateGroupView("plain").notice, null);
  assert.match(privateGroupView("plain").open, /person who started this group/);
  assert.equal(privateGroupView("something new").mark, false);
});
