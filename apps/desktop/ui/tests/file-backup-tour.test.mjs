import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const tour = require("../scripts/file-backup-tour.js");
const { helpUrl } = require("../scripts/move-guide.js");
const en = require("../scripts/locales/en.js");
const {
  FILE_BACKUP_TOUR, FILE_BACKUP_TOUR_STEPS, humanMemberCount, isSmallServer, brandNewAccount, fileBackupTourMemory, saveFileBackupTourMemory,
  fileBackupTourDue, fileBackupTourShown, fileBackupTourNewServer, afterFileBackupTour, fileBackupTourPrefChange, fileBackupTourFromPrefs, fileBackupTourStep,
} = tour;

const ui = join(import.meta.dirname, "..");
const DAY = 24 * 60 * 60 * 1000;
const NOW = Date.UTC(2026, 11, 3, 19);

function members(count, bots = 0) {
  return [
    ...Array.from({ length: count }, (_, i) => ({ id: `m${i}`, name: `member ${i}` })),
    ...Array.from({ length: bots }, (_, i) => ({ id: `b${i}`, name: `bot ${i}`, bot: true })),
  ];
}

function server(overrides = {}) {
  return { id: "s1", name: "Pixel Club", can_manage_file_storage: true, file_store: null, members: members(4), ...overrides };
}

function memoryStore(initial = {}) {
  const data = { ...initial };
  return { getItem: key => (key in data ? data[key] : null), setItem: (key, value) => { data[key] = String(value); }, data };
}

const fresh = { never: false, snoozed: {} };

test("a small server is one with fewer than ten people, not counting bots", () => {
  assert.equal(humanMemberCount(server({ members: members(9, 3) })), 9);
  assert.equal(isSmallServer(server({ members: members(9, 3) })), true);
  assert.equal(isSmallServer(server({ members: members(10) })), false);
  assert.equal(isSmallServer({ id: "s2", member_count: 6 }), true);
  assert.equal(isSmallServer({ id: "s2", member_count: 40 }), false);
});

test("the explainer is for people who can set up File Backup on a small server that has none yet", () => {
  assert.equal(fileBackupTourDue(server(), fresh, NOW), true);
  assert.equal(fileBackupTourDue(server({ can_manage_file_storage: false }), fresh, NOW), false);
  assert.equal(fileBackupTourDue(server({ file_store: "https://commy-files.pixelclub.workers.dev" }), fresh, NOW), false);
  assert.equal(fileBackupTourDue(server({ members: members(12) }), fresh, NOW), false);
  assert.equal(fileBackupTourDue(server({ group: true }), fresh, NOW), false);
  assert.equal(fileBackupTourDue(null, fresh, NOW), false);
});

test("closing without the box ticked brings it back a week later for that server only", () => {
  const after = afterFileBackupTour(fresh, "s1", { neverAgain: false, now: NOW, reopened: false });
  assert.equal(after.never, false);
  assert.equal(fileBackupTourDue(server(), after, NOW + 6 * DAY), false);
  assert.equal(fileBackupTourDue(server({ id: "s2" }), after, NOW + DAY), true);
  assert.equal(fileBackupTourDue(server(), after, NOW + FILE_BACKUP_TOUR.snoozeMs + 1), true);
});

test("ticking Don't show this again hides it on every server and syncs to the account", () => {
  const after = afterFileBackupTour(fresh, "s1", { neverAgain: true, now: NOW, reopened: false });
  assert.equal(fileBackupTourDue(server({ id: "s2" }), after, NOW + 365 * DAY), false);
  assert.deepEqual(fileBackupTourPrefChange(fresh, after), { [FILE_BACKUP_TOUR.prefKey]: "off" });
  assert.deepEqual(fileBackupTourPrefChange(after, { ...after, never: false }), { [FILE_BACKUP_TOUR.prefKey]: null });
  assert.equal(fileBackupTourPrefChange(after, after), null);
});

test("opening it again from settings never pushes the next reminder back", () => {
  const snoozed = { never: false, snoozed: { s1: NOW + DAY } };
  const after = afterFileBackupTour(snoozed, "s1", { neverAgain: false, now: NOW, reopened: true });
  assert.equal(after.snoozed.s1, NOW + DAY);
});

test("reminders that have run out are dropped", () => {
  const after = afterFileBackupTour({ never: false, snoozed: { old: NOW - 1, soon: NOW + DAY } }, "s1", { neverAgain: false, now: NOW, reopened: false });
  assert.deepEqual(Object.keys(after.snoozed).sort(), ["s1", "soon"]);
});

test("another device turning it off reaches this one", () => {
  assert.deepEqual(fileBackupTourFromPrefs(fresh, { [FILE_BACKUP_TOUR.prefKey]: "off" }), { never: true, snoozed: {} });
  assert.deepEqual(fileBackupTourFromPrefs({ never: true, snoozed: {} }, { [FILE_BACKUP_TOUR.prefKey]: null }), { never: false, snoozed: {} });
  assert.equal(fileBackupTourFromPrefs(fresh, { "notify.level": "all" }), null);
  assert.equal(fileBackupTourFromPrefs(fresh, { [FILE_BACKUP_TOUR.prefKey]: null }), null);
});

test("what it remembers survives a reload and shrugs off broken or blocked storage", () => {
  const storage = memoryStore();
  saveFileBackupTourMemory(storage, { never: true, snoozed: { s1: NOW } });
  assert.deepEqual(fileBackupTourMemory(storage), { never: true, snoozed: { s1: NOW } });
  assert.deepEqual(fileBackupTourMemory(memoryStore({ [FILE_BACKUP_TOUR.storageKey]: "{oops" })), fresh);
  const blocked = { getItem() { throw new Error("blocked"); }, setItem() { throw new Error("blocked"); } };
  assert.deepEqual(fileBackupTourMemory(blocked), fresh);
  assert.doesNotThrow(() => saveFileBackupTourMemory(blocked, fresh));
});

test("three steps, each with its recording and words in English", () => {
  assert.equal(FILE_BACKUP_TOUR_STEPS.length, 3);
  for (const step of FILE_BACKUP_TOUR_STEPS) {
    assert.ok(existsSync(join(ui, step.picture)), step.picture);
    for (const key of [step.title, step.body, step.alt]) assert.ok(en[key], key);
  }
  assert.deepEqual([fileBackupTourStep(0).first, fileBackupTourStep(0).last], [true, false]);
  assert.deepEqual([fileBackupTourStep(2).first, fileBackupTourStep(2).last], [false, true]);
  assert.equal(fileBackupTourStep(9).index, 2);
  assert.equal(fileBackupTourStep(-1).index, 0);
});

test("the guide link goes to the setup part of the File Backup docs page", () => {
  assert.equal(helpUrl(FILE_BACKUP_TOUR.guidePage), "https://commy.chat/docs/cloudflare-storage#set-it-up");
});

test("the page has the explainer, its checkbox, and a way back in from File Backup settings", () => {
  const html = readFileSync(join(ui, "index.html"), "utf8");
  assert.match(html, /id="modal-file-backup-tour"/);
  assert.match(html, /<input type="checkbox" id="file-backup-tour-never" \/>/);
  assert.match(html, /id="file-backup-tour-guide"/);
  const page = html.slice(html.indexOf('data-page="file-storage"'));
  assert.ok(page.indexOf('id="file-backup-tour-open"') > 0 && page.indexOf('id="file-backup-tour-open"') < page.indexOf("</section>"));
  assert.ok(html.indexOf('src="scripts/file-backup-tour.js"') < html.indexOf('src="scripts/app.js"'));
});

test("an account made in the last day never sees it, so sign-up and a first server stay clear", () => {
  assert.equal(brandNewAccount({ created_at: new Date(NOW - 60 * 1000).toISOString() }, NOW), true);
  assert.equal(brandNewAccount({ created_at: new Date(NOW - DAY + 1000).toISOString() }, NOW), true);
  assert.equal(brandNewAccount({ created_at: new Date(NOW - DAY - 1000).toISOString() }, NOW), false);
  assert.equal(brandNewAccount({}, NOW), false);
  assert.equal(brandNewAccount(null, NOW), false);
});

test("a server made or joined this session waits for the next sign-in", () => {
  const app = readFileSync(join(ui, "scripts", "app.js"), "utf8");
  const create = app.slice(app.indexOf('invoke("create_server"'));
  assert.ok(create.indexOf("holdFileBackupTour(server.id)") < create.indexOf("selectServer(server.id)"));
  const joined = app.slice(app.indexOf("async function enterJoinedServer"));
  assert.ok(joined.indexOf("holdFileBackupTour(summary.id)") < joined.indexOf("selectServer(summary.id)"));
  const offer = app.slice(app.indexOf("function offerFileBackupTour"));
  assert.ok(offer.indexOf("brandNewAccount(account.user") < offer.indexOf("openFileBackupTour("));
});

test("showing it counts as seen, so it waits a week even if the app closes while it is open", () => {
  const shown = fileBackupTourShown(fresh, "s1", NOW);
  assert.equal(fileBackupTourDue(server(), shown, NOW + DAY), false);
  assert.equal(fileBackupTourDue(server(), shown, NOW + FILE_BACKUP_TOUR.snoozeMs + 1), true);
  assert.equal(fileBackupTourDue(server({ id: "s2" }), shown, NOW), true);
});

test("a server made or joined here waits a day before it can show, and never shortens a longer wait", () => {
  const held = fileBackupTourNewServer(fresh, "s1", NOW);
  assert.equal(fileBackupTourDue(server(), held, NOW + DAY - 1000), false);
  assert.equal(fileBackupTourDue(server(), held, NOW + DAY + 1000), true);
  const week = fileBackupTourShown(fresh, "s1", NOW);
  assert.equal(fileBackupTourNewServer(week, "s1", NOW).snoozed.s1, week.snoozed.s1);
});
