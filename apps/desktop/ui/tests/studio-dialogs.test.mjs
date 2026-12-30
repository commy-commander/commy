import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { STUDIO_DIALOGS, DIALOG_BLUE_ACTIONS, dialogAnswerClasses, JOIN_DIALOGS, JOIN_ANSWERS, joinAnswerClasses, joinTileServer, dialogJustOpened, MODERATE_DIALOGS, leavingTitleIcon, PEOPLE_DIALOGS, PEOPLE_LISTS, PEOPLE_SEARCHES, INVITE_KEYS, inviteRowKey, MAKING_DIALOGS, MAKING_KEYS, MAKING_ROW_KEYS, MAKING_FIELD_ICONS, MAKING_SELECTS, studioKeyNames, SERVER_DIALOGS, SERVER_LISTS, LATCH_ROWS, SIGNIN_DIALOGS, SIGNIN_KEYS, SIGNIN_ERRORS, dialogStarState, SLIM_OWN_SHEETS, dialogDressed } = require("../scripts/studio-dialogs.js");
const read = path => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const html = read("../index.html");
const css = read("../styles/studio-dialogs.css");
const app = read("../scripts/app.js");
const glue = read("../scripts/studio-dialogs.js");
const parts = read("../styles/studio-parts.css");

const R = 'html[data-look="studio"]:not([data-fit="slim"])';
const P = 'html[data-look="studio"]';
const selectors = [...css.matchAll(/(^|\})\s*([^{}@]+)\{/g)].flatMap(match => match[2].split(/,\n/).map(part => part.trim()).filter(Boolean));
const rule = selector => {
  const start = css.indexOf(`${selector} {`);
  assert.ok(start >= 0, selector);
  return css.slice(start, css.indexOf("}", start));
};

test("the dialogs' new look stays off until the switch is on, and its parts also dress the phone", () => {
  assert.ok(selectors.length > 20);
  for (const selector of selectors) assert.ok(selector.startsWith(R) || selector.startsWith(`${P} `) || selector.startsWith(`${P}[data-theme="light"] `) || selector.startsWith(`${P}:not(.mobile-app) .modal > .modal-close`), selector);
  assert.equal(css.includes("/*"), false);
  assert.deepEqual(css.match(/#[0-9a-fA-F]{3,8}\b/g), null);
  const sheet = html.indexOf('<link rel="stylesheet" id="studio-dialogs" href="styles/studio-dialogs.css" media="not all" />');
  assert.ok(sheet > html.indexOf('id="studio-profile-editor"'));
  assert.ok(sheet < html.indexOf('id="studio-phone"'));
  const script = html.indexOf('<script src="scripts/studio-dialogs.js"></script>');
  assert.ok(script > html.indexOf('<script src="scripts/studio-accounts.js"></script>'));
  assert.ok(script < html.indexOf('<script src="scripts/app.js"></script>'));
  assert.match(app, /\n  if \(studioLook\(\)\) studioDialogs\(\);\n/);
  assert.ok(glue.includes('const roomy = dialogDressed(modal.id, document.documentElement.dataset.fit);'));
  assert.equal(css.includes('[data-fit="slim"] '), false);
  assert.ok(glue.includes('attributeFilter: ["data-fit"]'));
});

test("only the sheets the phone draws itself skip the dialog dress on the phone", () => {
  assert.deepEqual(SLIM_OWN_SHEETS, ["modal-invite-link", "modal-event", "modal-forum-post"]);
  for (const id of SLIM_OWN_SHEETS) {
    assert.equal(dialogDressed(id, "slim"), false, id);
    assert.equal(dialogDressed(id, "wide"), true, id);
    assert.equal(dialogDressed(id, undefined), true, id);
  }
  for (const id of ["modal-signin", "modal-rules", "modal-server-notify", "modal-create-channel"]) assert.equal(dialogDressed(id, "slim"), true, id);
});

test("step one covers the plain confirms and small forms, each with its answers row", () => {
  assert.equal(STUDIO_DIALOGS.length, 24);
  for (const id of STUDIO_DIALOGS) {
    const start = html.indexOf(`id="${id}"`);
    assert.ok(start > 0, id);
    const rest = html.slice(start + 1);
    const found = rest.search(/<div class="modal[ "]/);
    const next = found >= 0 ? start + 1 + found : -1;
    assert.ok(html.slice(start, next > 0 ? next : undefined).includes('<div class="modal-actions">'), id);
  }
  for (const id of ["modal-accounts", "modal-profile", "modal-share", "modal-rules", "modal-signin"]) assert.equal(STUDIO_DIALOGS.includes(id), false, id);
});

test("a dialog gets one bright key: cream beside red, plain glass beside blue", () => {
  assert.deepEqual(dialogAnswerClasses(["plain", "danger"]), ["key cream", "key danger"]);
  assert.deepEqual(dialogAnswerClasses(["plain", "primary"]), ["key", "key primary"]);
  assert.deepEqual(dialogAnswerClasses(["plain", "plain", "primary"]), ["key", "key third", "key primary"]);
  assert.deepEqual(dialogAnswerClasses(["primary"]), ["key primary"]);
  assert.deepEqual(dialogAnswerClasses(["plain"]), ["key"]);
  for (const classes of [["plain", "danger"], ["plain", "primary"], ["plain", "plain", "primary"]]) {
    const keys = dialogAnswerClasses(classes);
    assert.equal(keys.filter(key => /cream|primary|danger/.test(key)).length <= 2, true);
    assert.equal(keys.some(key => key.includes("cream")) && keys.some(key => key.includes("primary")), false);
  }
  assert.match(rule(`${R} .modal.dialog > .answers > .key.third`), /order: -1;/);
});

test("the dialog is the guide's slab with its answers inside, on the last row", () => {
  assert.match(rule(`${R} .modal.dialog`), /width: min\(400px, calc\(100vw - 48px\)\);\n  padding: 26px 28px 24px;\n  border: 0;\n  border-radius: var\(--radius-xl\);/);
  assert.match(rule(`${R} .modal.dialog`), /max-height: calc\(100% - 24px\);\n  overflow: hidden auto;/);
  assert.match(rule(`${P} .modal.dialog > h2`), /font: 700 21px\/1\.2 var\(--font-display\);/);
  const answers = rule(`${R} .modal.dialog > .modal-actions.answers`);
  assert.match(answers, /display: flex;\n  flex: none;\n  justify-content: flex-end;\n  gap: 8px;\n  margin: 10px 0 0;/);
  assert.doesNotMatch(answers, /position: absolute|bottom: -/);
  assert.match(rule(`${R} .modal-backdrop:has(> .modal.dialog:not(.hidden))`), /background: var\(--scrim\);/);
  assert.match(rule(`${P} .modal.dialog > .answers > .key:disabled`), /opacity: 1;/);
});

test("the four undrawn parts follow the guide's reading", () => {
  assert.ok(glue.includes('studioIconMarkup("triangle-alert")'));
  assert.ok(glue.includes('studioIconMarkup("check", "tick")'));
  assert.match(rule(`${P} .modal.dialog > .danger-callout`), /border: 0;\n  border-radius: 14px;\n  background: var\(--input-bg\);\n  box-shadow: var\(--slot\);\n  font: 400 14px\/1\.4 var\(--font\);/);
  assert.match(rule(`${P} .modal.dialog > .danger-callout > .i`), /color: var\(--danger-text\);/);
  assert.match(rule(`${P} .modal.dialog > .tray-opt + .tray-opt`), /box-shadow: inset 0 1px 0 var\(--line\);/);
  assert.match(rule(`${P} .modal.dialog > .tray-opt`), /background: none;/);
  assert.match(rule(`${P} .modal.dialog > .report-reasons > label`), /height: 32px;\n  padding: 0 10px;\n  border-radius: 7px;/);
  assert.match(rule(`${P} .modal.dialog > .report-reasons > label > input`), /opacity: 0;/);
  assert.ok(css.includes(`${P} .modal.dialog > .report-reasons > label:has(> input:checked) > .tick { opacity: 1; }`));
  assert.match(rule(`${P} .modal.dialog > .delete-preview`), /border-radius: 14px;\n  background: var\(--input-bg\);\n  box-shadow: var\(--slot\);/);
  assert.match(rule(`${P} .modal.dialog > .delete-preview > .avatar`), /width: 32px;\n  height: 32px;/);
  assert.equal(css.includes(".danger-callout > .i,\n"), false);
});

test("reporting is a blue action with a switch row to also block", () => {
  assert.deepEqual(DIALOG_BLUE_ACTIONS, ["report-go"]);
  assert.ok(glue.includes('if (DIALOG_BLUE_ACTIONS.includes(button.id)) return "primary";'));
  assert.ok(glue.includes(`box.classList.toggle("switch", roomy)`));
  assert.match(rule(`${P} .modal.dialog > .report-also-block`), /min-height: 44px;/);
  assert.match(rule(`${P} .modal.dialog > .report-reasons > label:has(> input:checked)`), /background: var\(--bg-active\);/);
  assert.ok(css.includes("resize: none;"));
});

const J = `${P} .modal.dialog.join`;
const JR = `${R} .modal.dialog.join`;

test("joining a server: seven dialogs, each answer named, red words on the left", () => {
  assert.deepEqual(JOIN_DIALOGS, ["modal-invite-link", "modal-invite-password", "modal-join-wait", "modal-server-welcome", "modal-onboarding", "modal-rules", "modal-server-info"]);
  for (const id of JOIN_DIALOGS) assert.ok(html.includes(`id="${id}"`), id);
  for (const id of Object.keys(JOIN_ANSWERS)) assert.ok(html.includes(`id="${id}"`), id);
  assert.deepEqual(joinAnswerClasses(["join-wait-cancel", "join-wait-send", "join-wait-close"]), ["key out-k", "key", "key primary"]);
  assert.deepEqual(joinAnswerClasses(["si-leave", "si-answers", "si-close"]), ["key out-k", "key", "key primary"]);
  assert.deepEqual(joinAnswerClasses(["invite-link-cancel", "invite-link-join"]), ["key", "key primary"]);
  assert.deepEqual(joinAnswerClasses(["invite-password-cancel", "invite-password-go"]), ["key", "key primary"]);
  for (const id of Object.keys(JOIN_ANSWERS)) assert.ok(JOIN_ANSWERS[id].split(" ").filter(name => name === "primary").length <= 1, id);
  assert.equal(css.includes(".modal-actions.answers.spread"), false);
  assert.match(rule(`${J} > .answers > .key.out-k`), /margin-right: auto;\n  color: var\(--danger-text\);/);
  assert.match(rule(`${JR}`), /width: min\(440px, calc\(100vw - 48px\)\);/);
  assert.match(rule(`${R} .modal.modal-wide.dialog.join`), /width: min\(560px, calc\(100vw - 48px\)\);/);
});

test("the head row's tile takes the strip's colour, with no id before you join", () => {
  assert.equal(joinTileServer("modal-invite-link", "s1", "w1"), null);
  assert.equal(joinTileServer("modal-join-wait", "s1", "w1"), "w1");
  assert.equal(joinTileServer("modal-server-info", "s1", "w1"), "s1");
  assert.equal(joinTileServer("modal-rules", null, null), null);
  assert.match(rule(`${J} .sw-icon`), /width: 48px;\n  height: 48px;/);
  assert.ok(rule(`${J} .sw-icon::before`).includes("color-mix(in srgb, var(--server-tint, var(--accent)) 26%, var(--bg-raised))"));
  assert.ok(css.includes(`${J}#modal-join-wait:has(#join-wait-send:not(.hidden)) #join-wait-icon::after {`));
  assert.ok(glue.includes('icon.style.setProperty("--server-tint", serverTint(id));'));
});

test("hero, warning slot, rules slot and steps follow the joining drawing", () => {
  assert.ok(css.includes(`${J}#modal-invite-link.has-hero > .invite-link-hero,\n${J} > .si-banner:not(.hidden) {\n  position: relative;\n  display: block;\n  height: 112px;`));
  assert.ok(css.includes("margin-top: -48px;"));
  assert.ok(css.includes("box-shadow: 0 0 0 4px var(--bg-dark), var(--pillow-sm);"));
  assert.match(rule(`${J} > .invite-link-warning > .i`), /color: var\(--danger-text\);/);
  assert.ok(glue.includes('warning.insertAdjacentHTML("afterbegin", studioIconMarkup("triangle-alert"))'));
  assert.ok(css.includes(`${J} .join-wait-rules-text,\n${J} #si-rules { max-height: 132px; }`));
  assert.match(rule(`${J} #sw-steps > .sw-step.active`), /outline: var\(--ring-on\);/);
  assert.match(rule(`${J} #sw-steps > .sw-step.active > b`), /background: var\(--accent-strong\);/);
  assert.match(rule(`${J} #sw-steps > .sw-step.done > .i`), /display: block;/);
  assert.match(rule(`${J} #ob-steps > .sw-step.active`), /width: 20px;/);
  assert.match(rule(`${J} #ob-steps`), /order: 1;/);
});

test("roles and answers are pick rows, banner roles grow into cards", () => {
  assert.ok(css.includes(`${J} .ob-answer,\n${J} .role-pick {\n  display: flex;\n  align-items: center;\n  gap: 12px;\n  width: 100%;\n  height: 46px;`));
  assert.ok(css.includes(`${J} .ob-answer.picked,\n${J} .role-pick.held {\n  background: var(--bg-active);\n  box-shadow: inset 0 0 0 1.5px var(--accent-lit);`));
  assert.match(rule(`${J} .role-pick.has-banner`), /border-radius: 18px;/);
  assert.match(rule(`${J} .role-pick.has-banner > .role-pick-banner`), /height: 38px;/);
  assert.ok(css.includes(`${J} .ob-check,\n${J} .role-pick > .role-pick-check {\n  order: 1;`));
  assert.equal(css.includes(".invite-link-warning > .i,"), false);
});

test("a dialog opens without the focus ring until a key is pressed", () => {
  assert.equal(dialogJustOpened("modal hidden", false), true);
  assert.equal(dialogJustOpened("modal dialog slab", false), false);
  assert.equal(dialogJustOpened("modal hidden", true), false);
  assert.equal(dialogJustOpened(null, false), false);
  assert.ok(css.includes(`${P} .modal.dialog.quiet > .answers > .key:focus-visible:not(.ring-now) { outline: 0; }`));
  assert.ok(glue.includes("attributeOldValue: true"));
  assert.ok(glue.includes('modal.classList.remove("quiet")'));
});

const D = `${P} .modal.dialog`;
const DR = `${R} .modal.dialog`;

test("moderating: who slot, latch keys for lengths, cream way out beside red", () => {
  assert.deepEqual(MODERATE_DIALOGS, ["modal-moderate", "modal-timeout", "modal-leaving"]);
  assert.ok(css.includes(`${DR}.modal-moderate,\n${DR}.modal-leaving { width: min(440px, calc(100vw - 48px)); }`));
  for (const id of MODERATE_DIALOGS) assert.ok(html.includes(`id="${id}"`), id);
  assert.match(rule(`${D} > .mod-who`), /padding: 10px 14px;\n  border-radius: var\(--radius-pill\);\n  background: var\(--input-bg\);\n  box-shadow: var\(--slot\);/);
  assert.match(rule(`${D} > .mod-who > .avatar`), /width: 32px;\n  height: 32px;/);
  assert.match(rule(`${D} > .timeout-choices`), /grid-template-columns: repeat\(3, minmax\(0, 1fr\)\);\n  gap: 8px;/);
  assert.match(rule(`${D} > .timeout-choices > .key.latch`), /height: 40px;/);
  assert.ok(glue.includes('const down = choice.classList.contains("active");'));
  assert.ok(glue.includes("keys.observe(grid, { childList: true })"));
  assert.deepEqual(dialogAnswerClasses(["plain", "danger"]), ["key cream", "key danger"]);
});

test("leaving Commy: icon in the title, address capsule, red dots, trust switch", () => {
  assert.equal(leavingTitleIcon(["modal", "modal-leaving"]), null);
  assert.equal(leavingTitleIcon(["modal", "modal-leaving", "warn"]), "triangle-alert");
  assert.equal(leavingTitleIcon(["modal", "modal-leaving", "block"]), "ban");
  assert.match(rule(`${D}.modal-leaving > h2 > .i`), /color: var\(--danger-text\);/);
  assert.match(rule(`${D} > .leaving-host`), /border-radius: var\(--radius-pill\);/);
  assert.match(rule(`${D} > .leaving-host`), /font: 400 15px\/1\.2 var\(--font-mono\);/);
  assert.match(rule(`${D} > .leaving-spelled`), /font: 400 12\.5px\/1\.3 var\(--font-mono\);/);
  assert.match(rule(`${D} > .leaving-notes > li::before`), /background: var\(--danger-text\);/);
  assert.match(rule(`${D} > .leaving-notes`), /list-style: none;/);
  assert.ok(css.includes(`${D}.modal-leaving { border: 0; }`));
  assert.match(rule(`${D} > .leaving-trust`), /min-height: 44px;/);
  assert.ok(glue.includes(":scope > .leaving-trust > input[type='checkbox']"));
  assert.match(rule(`${D} input.switch:checked`), /background: var\(--accent\);/);
});

test("picking people: rows on the slab, search with its icon, glass invite keys", () => {
  assert.deepEqual(PEOPLE_DIALOGS, ["modal-invite", "modal-forward", "modal-voice-invite", "modal-new-dm", "modal-group"]);
  for (const id of [...PEOPLE_DIALOGS, ...PEOPLE_LISTS, ...PEOPLE_SEARCHES, ...Object.keys(INVITE_KEYS)]) assert.ok(html.includes(`id="${id}"`), id);
  assert.equal(inviteRowKey("Invite", false), "key sm");
  assert.equal(inviteRowKey("Sent", true), "sent");
  assert.equal(inviteRowKey("Sent", false), "key sm");
  assert.deepEqual(INVITE_KEYS, { "invite-link-copy": "key primary", "invite-link-plain": "key", "invite-copy": "key", "invite-code-copy": "key" });
  assert.ok(css.includes(`${DR}#modal-invite { width: min(560px, calc(100vw - 48px)); }`));
  assert.match(rule(`${D} > .people-list > .person-row`), /min-height: 54px;/);
  assert.match(rule(`${D} > .people-list > .person-row`), /border-radius: var\(--radius-pill\);/);
  assert.match(rule(`${D} > .people-list > .person-row > .sent > .i`), /color: var\(--green\);/);
  assert.match(rule(`${D} > .dfind > .i`), /left: 18px;/);
  assert.match(rule(`${D} > .dfind > input`), /padding-left: 44px;/);
  assert.ok(glue.includes('wrap.appendChild(input);'));
  assert.equal(css.includes(".dfind { display: contents; }"), false);
});

test("invite box, lengths and the group picker follow the people drawing", () => {
  assert.match(rule(`${D} > #invite-text`), /font: 400 13\.5px\/1\.5 var\(--font-mono\);/);
  assert.match(rule(`${D} > #invite-text`), /height: 46px;/);
  assert.match(rule(`${D} > .invite-actions`), /grid-template-columns: 1fr 1fr;/);
  assert.match(rule(`${D} > .invite-expiry > .segmented > .key.latch`), /height: 40px;/);
  assert.match(rule(`${D}#modal-group > .people-list > .person-row.picked`), /box-shadow: inset 0 0 0 1\.5px var\(--accent-lit\);/);
  assert.match(rule(`${D}#modal-group > .people-list > .person-row.in-group`), /opacity: \.45;/);
  assert.ok(app.includes("if (target.server) row.dataset.server = target.server;"));
  assert.ok(glue.includes('studioIconMarkup("chevron-right", "go")'));
});

test("making things: ten dialogs on the slab at their widths", () => {
  assert.equal(MAKING_DIALOGS.length, 10);
  for (const id of [...MAKING_DIALOGS, ...Object.keys(MAKING_KEYS), ...MAKING_ROW_KEYS.map(([id]) => id), ...Object.keys(MAKING_FIELD_ICONS), ...MAKING_SELECTS]) assert.ok(html.includes(`id="${id}"`), id);
  const M = `${R} .modal.dialog.make`;
  assert.ok(css.includes(`${M} { width: min(440px, calc(100vw - 48px)); }`));
  assert.ok(css.includes(`${M}#modal-event,\n${M}#modal-add-bot { width: min(560px, calc(100vw - 48px)); }`));
  assert.match(rule(`${M}#modal-catalog`), /width: min\(640px, calc\(100vw - 48px\)\);/);
  assert.ok(glue.includes('modal.classList.toggle("make", roomy && MAKING_DIALOGS.includes(modal.id));'));
});

test("making things: keys, fields with icons and selects with a chevron", () => {
  assert.deepEqual(studioKeyNames("key sm primary"), { key: true, sm: true, sq: false, primary: true });
  assert.deepEqual(studioKeyNames(""), { key: false, sm: false, sq: false, primary: false });
  assert.deepEqual(studioKeyNames("key sm primary", false), { key: false, sm: false, sq: false, primary: false });
  assert.ok(glue.includes("function studioKeyDress(button, classes, roomy = true) {"));
  assert.equal(MAKING_KEYS["create-server-open"], "key primary");
  assert.equal(MAKING_KEYS["join-server-save"], "key");
  assert.equal(MAKING_KEYS["catalog-add"], "key sm primary");
  assert.equal(MAKING_FIELD_ICONS["join-ticket-input"], "link");
  assert.equal(MAKING_FIELD_ICONS["username-input"], "at-sign");
  assert.equal(MAKING_FIELD_ICONS["event-start"], "calendar-days");
  assert.deepEqual(MAKING_SELECTS, ["event-channel", "poll-duration"]);
  assert.ok(glue.includes('studioFieldIcon(select, "chevron-down", "dsel")'));
  assert.equal(css.includes(".dsel { display: contents; }"), false);
});

test("making things: kinds and starting points light like pick rows", () => {
  const M = `${P} .modal.dialog.make`;
  assert.match(rule(`${M} .kind-option`), /border-radius: 22px;/);
  assert.match(rule(`${M} .kind-option.active`), /box-shadow: inset 0 0 0 1\.5px var\(--accent-lit\);/);
  assert.match(rule(`${M} .kind-option.active .kind-icon`), /background: var\(--accent-strong\);/);
  assert.match(rule(`${M} .kind-radio`), /display: none;/);
  assert.match(rule(`${M} .template-tile`), /border-radius: 20px;/);
  assert.match(rule(`${M} .template-tile[aria-checked="true"]`), /box-shadow: inset 0 0 0 1\.5px var\(--accent-lit\);/);
  assert.match(rule(`${M} .forum-pick-tags > .access-chip.picked,\n${M} .catalog-chips > .catalog-chip.active`), /background: var\(--bg-active\);/);
});

test("making things: bot steps, the trim bar and the catalog follow the drawing", () => {
  const M = `${P} .modal.dialog.make`;
  assert.match(rule(`${M} .bot-step::before`), /width: 26px;/);
  assert.match(rule(`${M} .bot-code-row,\n${M} .bot-commands > .bot-code-row`), /height: 44px;/);
  assert.match(rule(`${M} .sound-trim`), /border-radius: 18px;/);
  assert.match(rule(`${M} .sound-window`), /box-shadow: inset 0 0 0 2px var\(--accent-lit\);/);
  assert.match(rule(`${M} .catalog-grid`), /grid-template-columns: repeat\(8, minmax\(0, 1fr\)\);/);
  assert.match(rule(`${M} .catalog-tile`), /border-radius: 16px;/);
  assert.match(rule(`${M} .catalog-pick`), /border-radius: 999px;/);
});

test("making things: wave bars run edge to edge, selected text is ultramarine, observers start once", () => {
  assert.match(rule(`${P} .modal.dialog.make .sound-wave`), /inset: 12px 0;/);
  assert.ok(parts.includes('html[data-look="studio"] ::selection { background: var(--accent-strong); color: var(--accent-ink); }'));
  const invite = glue.slice(glue.indexOf("function studioInviteParts()"), glue.indexOf("function studioLeavingTitle("));
  assert.equal(invite.includes("MutationObserver"), false);
  assert.equal(invite.includes("studioMakingParts"), false);
  const start = glue.slice(glue.indexOf("function studioDialogs()"));
  assert.ok(start.includes("new MutationObserver(studioMakingKeys)"));
});

test("a server's settings, pins, activities and sharing follow the drawing", () => {
  const E = `${P} .modal.dialog.serve`;
  const ER = `${R} .modal.dialog.serve`;
  assert.deepEqual(SERVER_DIALOGS, ["modal-server-notify", "modal-join-sound", "modal-pet-model", "modal-pet-manner", "modal-pet-speech", "modal-pet-voice", "modal-activities", "modal-pins", "modal-share"]);
  for (const id of [...SERVER_DIALOGS, ...SERVER_LISTS, ...LATCH_ROWS]) assert.ok(html.includes(`id="${id}"`), id);
  assert.ok(glue.includes('modal.classList.toggle("serve", roomy && SERVER_DIALOGS.includes(modal.id));'));
  assert.ok(css.includes(`${ER} { width: min(440px, calc(100vw - 48px)); gap: 12px; }`));
  assert.ok(css.includes(`${ER}#modal-pins { width: min(560px, calc(100vw - 48px)); }`));
  assert.ok(css.includes(`${ER}#modal-share { width: min(640px, calc(100vw - 48px)); }`));
  assert.match(rule(`${E} .notify-level`), /border-radius: 22px;/);
  assert.match(rule(`${E} .notify-level.picked`), /box-shadow: inset 0 0 0 1\.5px var\(--accent-lit\);/);
  assert.match(rule(`${E} .notify-level > .notify-mark`), /display: none;/);
  assert.match(rule(`${E} .activity-card[aria-checked="true"] .activity-card-icon`), /background: var\(--accent-strong\);/);
  assert.match(rule(`${E} .pin-row`), /border-radius: 18px;/);
  assert.match(rule(`${E} .share-tab.active`), /outline: var\(--ring-on\);/);
  assert.match(rule(`${E} .share-card.picked`), /box-shadow: inset 0 0 0 2px var\(--accent-lit\);/);
  assert.match(rule(`${E} .share-quality > .segmented`), /grid-template-columns: repeat\(3, minmax\(0, 1fr\)\);/);
  assert.match(rule(`${E} .share-quality > .segmented.with-ultra`), /grid-template-columns: repeat\(4, minmax\(0, 1fr\)\);/);
  assert.ok(glue.includes('studioIconMarkup("pin")'));
});

test("sign in, claim and the incoming call follow the drawing", () => {
  const F = `${P} .modal.dialog.dc`;
  const FR = `${R} .modal.dialog.dc`;
  assert.deepEqual(SIGNIN_DIALOGS, ["modal-signin", "modal-claim", "modal-call"]);
  for (const id of [...SIGNIN_DIALOGS, ...Object.keys(SIGNIN_KEYS), ...SIGNIN_ERRORS, "signin-server-select", "signin-server-input", "signin-wait", "claim-retry-row", "call-avatar"]) assert.ok(html.includes(`id="${id}"`), id);
  assert.ok(glue.includes('modal.classList.toggle("dc", roomy && SIGNIN_DIALOGS.includes(modal.id));'));
  assert.equal(SIGNIN_KEYS["signin-go"], "key primary");
  assert.equal(SIGNIN_KEYS["call-accept"], "key sq primary");
  assert.equal(SIGNIN_KEYS["call-decline"], "key sq");
  assert.equal(dialogStarState("modal-signin", false, false), "idle");
  assert.equal(dialogStarState("modal-signin", true, false), "waiting");
  assert.equal(dialogStarState("modal-claim", false, false), "idle");
  assert.equal(dialogStarState("modal-claim", false, true), "unimpressed");
  assert.equal(dialogStarState("modal-call", false, false), null);
  assert.match(rule(FR), /width: min\(440px, calc\(100vw - 48px\)\);/);
  assert.match(rule(FR), /padding: 30px 28px 26px;/);
  assert.match(rule(`${F} > .dstar`), /--star-size: 64px;/);
  assert.match(rule(`${F} > .signin-logo`), /display: none;/);
  assert.match(rule(`${F} > .signin-wait > .signin-code`), /font: 600 26px\/1 var\(--font-mono\);/);
  assert.match(rule(`${F} > .signin-wait .signin-spinner`), /background: var\(--yellow\);/);
  assert.match(rule(`${F} > .signin-error:not(.hidden)`), /color: var\(--danger-text\);/);
  assert.match(rule(`${F} > .signin-server`), /border-top: 1px solid var\(--line\);/);
  assert.match(rule(`${FR}.call-modal`), /padding: 30px 24px 28px;/);
  assert.match(rule(`${F} > .call-avatar`), /width: 112px;/);
  assert.match(rule(`${F} > .call-actions > .call-btn.decline.key.sq`), /color: var\(--danger-text\);/);
  assert.ok(css.includes("@media (prefers-reduced-motion: reduce) {\n  " + F + " > .call-avatar,"));
  assert.ok(glue.includes('studioIconMarkup(box.classList.contains("good") ? "mail-check" : "circle-alert")'), "a problem gets the alert icon and a sent email the mail icon");
  assert.ok(glue.includes('studioIconMarkup("globe", "lead")'));
  const start = glue.slice(glue.indexOf("function studioDialogs()"));
  assert.ok(start.includes("new MutationObserver(studioSigninParts)"));
  const signin = glue.slice(glue.indexOf("function studioSigninParts()"), glue.indexOf("function studioInviteParts()"));
  assert.equal(signin.includes("MutationObserver"), false);
});

test("every window on a computer has a round close key in its top corner, and the ones that must be answered do not", () => {
  const key = rule(`${P}:not(.mobile-app) .modal > .modal-close`);
  assert.match(key, /position: absolute;\n  top: 14px;\n  right: 14px;/);
  assert.match(key, /width: 32px;\n  height: 32px;/);
  assert.match(key, /border-radius: 50%;\n  background: var\(--k-plain\);/);
  assert.match(read("../styles/styles.css"), /\.modal-close \{ display: none; \}/);
  assert.ok(css.includes(`${R} .modal.dialog > h2 { padding-right: 36px; }`));
  assert.ok(app.includes('const MODALS_WITHOUT_CLOSE = ["modal-call", "modal-signin", "modal-claim", "modal-username"];'));
  assert.ok(app.includes('return !MODALS_WITHOUT_CLOSE.includes(id) && !MODALS_WITH_OWN_CLOSE.includes(id);'));
  assert.match(app, /\n  placeModalClose\(\$\(id\)\);\n/);
  assert.ok(app.includes("modalCloseKey.onclick = hideModals;"));
});

test("a window with its own close key in its header never gets the round one too", () => {
  const own = JSON.parse(app.match(/const MODALS_WITH_OWN_CLOSE = (\[[^\]]*\]);/)[1]);
  const modalMarkup = at => {
    let depth = 0;
    for (const tag of html.slice(at).matchAll(/<\/?div\b/g)) {
      depth += tag[0] === "<div" ? 1 : -1;
      if (depth === 0) return html.slice(at, at + tag.index);
    }
    return html.slice(at);
  };
  const withOwnKey = [...html.matchAll(/<div class="modal[ "][^>]*id="([^"]+)"/g)]
    .filter(match => /<button class="icon-btn"[^>]*title="Close"/.test(modalMarkup(match.index)))
    .map(match => match[1]);
  assert.deepEqual(withOwnKey, ["modal-bot-store", "modal-catalog"]);
  assert.deepEqual(own, withOwnKey);
});

test("a long poll scrolls its options inside the dialog", () => {
  assert.match(rule(`${R} .modal.dialog.make .poll-rows`), /flex: 0 1 auto; max-height: max\(108px, calc\(100vh - 520px\)\); margin-inline: -4px; padding: 4px; overflow-y: auto;/);
});
