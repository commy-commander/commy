import { englishSource } from "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const {
  PERMISSION_HINTS, EVERYONE_CHAT_ACCESS, RESTRICTION_NAMES, HISTORY_NOTICE, LINK_EMBED_OFF,
  permissionHint, isRestriction, switchOn, namesToSave, grantedNames, everyoneLacks, canEmbedLinks, canReadHistory, canCreateThreads, canSendPolls, canCreateEvents,
  showsEmbeds, threadEntryShown, historyWindow,
  PERMISSION_CATEGORIES, PERMISSION_PRESETS, categorizedPermissions, heldCount, groupState, toggledGroup, matchedPresets, memberRoleSplit,
} = require("../scripts/permissions.js");

const repo = join(import.meta.dirname, "..", "..", "..", "..");
const read = (...path) => readFileSync(join(repo, ...path), "utf8");
const appSource = englishSource(read("apps", "desktop", "ui", "scripts", "app.js"));
const viewSource = read("crates", "commy-view", "src", "lib.rs");
const rolesSource = read("crates", "commy-view", "src", "roles.rs");

const editable = [...(/pub const EDITABLE_PERMISSIONS[\s\S]*?\];/.exec(viewSource)[0]).matchAll(/\("([a-z_]+)", Permissions::([A-Z_]+)\)/g)].map(m => [m[1], m[2]]);
const labels = [...(/const PERMISSION_LABELS = \[([\s\S]*?)\n\];/.exec(appSource)[1]).matchAll(/\["([a-z_]+)", "([^"]+)"\]/g)].map(m => [m[1], m[2]]);
const grouped = categorizedPermissions();

test("the six restrictions take bits 36 to 41 in order and sit in the editor under positive names", () => {
  const core = read("crates", "commy-core", "src", "permissions.rs");
  const names = new Map(editable);
  const constants = { send_polls: "NO_SEND_POLLS", use_voice_filters: "NO_VOICE_FILTERS" };
  for (const [name, bit] of [["embed_links", 36], ["read_message_history", 37], ["create_threads", 38], ["send_polls", 39], ["create_events", 40], ["use_voice_filters", 41]]) {
    const constant = constants[name] || `NO_${name.toUpperCase()}`;
    assert.ok(core.includes(`pub const ${constant}: Permissions = Permissions(1 << ${bit});`), `${constant} is bit ${bit}`);
    assert.equal(names.get(name), constant, `${name} maps to the inverted bit`);
    assert.ok(isRestriction(name));
  }
  assert.deepEqual(RESTRICTION_NAMES, ["embed_links", "read_message_history", "create_threads", "send_polls", "create_events", "use_voice_filters"]);
  assert.ok(core.includes("pub const RESTRICTIONS: Permissions"));
  assert.ok(!isRestriction("manage_events") && !isRestriction("attach_files"));
  for (const [name, constant] of editable) assert.equal(constant.startsWith("NO_"), isRestriction(name), `${name} is listed as a restriction exactly when its bit is one`);
});

test("switches read positive: a restriction is on when its bit is clear, and saving inverts it back", () => {
  const held = new Set(["manage_messages", "send_polls"]);
  assert.equal(switchOn(held, "manage_messages"), true);
  assert.equal(switchOn(held, "pin_messages"), false);
  assert.equal(switchOn(held, "send_polls"), false, "the bit is set, so the switch is off");
  assert.equal(switchOn(held, "embed_links"), true, "no bit, so allowed");
  assert.equal(switchOn(["send_polls"], "send_polls"), false);
  assert.deepEqual(namesToSave([["manage_messages", true], ["pin_messages", false], ["send_polls", false], ["embed_links", true]]), ["manage_messages", "send_polls"]);
  assert.deepEqual(namesToSave([]), []);
  assert.deepEqual(grantedNames(["manage_messages", "send_polls", "embed_links"]), ["manage_messages"]);
  assert.deepEqual(grantedNames(null), []);
});

test("every editable permission has a label, a one-line hint and a place in the roles form", () => {
  const labelNames = new Map(labels);
  for (const [name] of editable) {
    assert.ok(labelNames.has(name), `${name} has a label`);
    assert.ok(labelNames.get(name).length <= 40, `${name} label is short`);
    const hint = permissionHint(name);
    assert.ok(hint.length > 0 && hint.length <= 90 && !hint.includes("\n"), `${name} has a one-line hint`);
  }
  for (const name of RESTRICTION_NAMES) {
    assert.ok(grouped.includes(name), `${name} is in a group`);
  }
  assert.equal(labels.length, editable.length);
  assert.equal(Object.keys(PERMISSION_HINTS).length, editable.length);
  assert.equal(permissionHint("made_up"), "");
  const category = key => PERMISSION_CATEGORIES.find(c => c.key === key).names;
  for (const name of ["embed_links", "read_message_history", "create_threads", "send_polls"]) assert.ok(category("chat").includes(name), `${name} is a chat permission`);
  assert.equal(category("server").indexOf("manage_events"), category("server").indexOf("create_events") + 1, "create events sits next to manage events");
  assert.ok(category("voice").includes("use_voice_filters"), "voice filters sit with the voice permissions");
});

test("the everyone switches name settings the backend knows and flags the view reports", () => {
  const backend = /fn role_access_permission[\s\S]*?\n\}/.exec(rolesSource)[0];
  const struct = /pub struct ChatRestrictions \{([\s\S]*?)\}/.exec(viewSource)[1];
  const labelNames = new Map(labels);
  assert.equal(EVERYONE_CHAT_ACCESS.length, 6);
  for (const spec of EVERYONE_CHAT_ACCESS) {
    assert.ok(backend.includes(`"${spec.key}" =>`), `${spec.key} is a known access setting`);
    assert.ok(struct.includes(`pub ${spec.field}: bool`), `${spec.field} is reported`);
    assert.ok(labelNames.has(spec.permission));
    assert.ok(spec.title && spec.sub && !spec.sub.includes("\n"));
  }
  const spec = EVERYONE_CHAT_ACCESS[0];
  assert.equal(everyoneLacks(null, spec), false);
  assert.equal(everyoneLacks({}, spec), false);
  assert.equal(everyoneLacks({ chat_restricted: { embed_links: true } }, spec), true);
  assert.equal(everyoneLacks({ chat_restricted: { embed_links: false } }, spec), false);
});

test("the gates read the server view and default to allowed", () => {
  for (const [can, flag] of [[canEmbedLinks, "can_embed_links"], [canReadHistory, "can_read_history"], [canCreateThreads, "can_create_threads"], [canSendPolls, "can_send_polls"]]) {
    assert.equal(can(null), true);
    assert.equal(can({}), true);
    assert.equal(can({ [flag]: true }), true);
    assert.equal(can({ [flag]: false }), false);
  }
  assert.equal(canCreateEvents(null), true);
  assert.equal(canCreateEvents({ can_create_events: false }), false);
  assert.equal(canCreateEvents({ can_create_events: false, can_manage_events: true }), true, "managing events covers creating");
  assert.equal(canCreateEvents({ can_create_events: true, can_manage_events: false }), true);
});

test("messages hide their cards when the author may not embed, and threads stay reachable once they exist", () => {
  assert.equal(showsEmbeds({ embeds: false }), false);
  assert.equal(showsEmbeds({ embeds: true }), true);
  assert.equal(showsEmbeds({}), true, "older views without the flag keep their cards");
  assert.equal(threadEntryShown({ replies: 0, meta: null, canCreate: true }), true);
  assert.equal(threadEntryShown({ replies: 0, meta: null, canCreate: false }), false);
  assert.equal(threadEntryShown({ replies: 2, meta: null, canCreate: false }), true);
  assert.equal(threadEntryShown({ replies: 0, meta: { name: "plans" }, canCreate: false }), true);
  assert.equal(threadEntryShown({}), true);
});

test("without history only messages from after the channel was opened remain", () => {
  const at = ms => new Date(1_700_000_000_000 + ms).toISOString();
  const messages = [{ id: "a", created_at: at(0) }, { id: "b", created_at: at(5_000) }, { id: "c", created_at: at(9_000) }];
  assert.deepEqual(historyWindow(messages, 1_700_000_000_000 + 5_000).map(m => m.id), ["b", "c"]);
  assert.deepEqual(historyWindow(messages, 1_700_000_000_000 + 9_001), []);
  assert.deepEqual(historyWindow(messages, null), [], "a channel never opened shows nothing");
  assert.deepEqual(historyWindow(null, 1), []);
  assert.equal(HISTORY_NOTICE, "You can see new messages only");
  assert.ok(LINK_EMBED_OFF.title && LINK_EMBED_OFF.sub);
});

test("every editable permission but Administrator sits in exactly one category, so saving a role keeps them all", () => {
  const names = editable.map(([name]) => name).filter(name => name !== "administrator");
  assert.deepEqual([...grouped].sort(), [...names].sort());
  assert.equal(new Set(grouped).size, grouped.length, "no permission is listed twice");
  for (const name of ["add_emojis", "add_stickers", "add_emoticons", "use_external_emojis", "manage_expressions"]) {
    assert.ok(PERMISSION_CATEGORIES.find(c => c.key === "assets").names.includes(name), `${name} is a custom asset`);
  }
  for (const c of PERMISSION_CATEGORIES) assert.ok(c.title && c.sub && c.names.length, `${c.key} has words and permissions`);
});

test("presets only name permissions the editor shows, and Admin covers everything a Moderator has", () => {
  const known = new Set(grouped);
  assert.deepEqual(PERMISSION_PRESETS.map(p => p.key), ["member", "moderator", "admin", "assets"]);
  for (const preset of PERMISSION_PRESETS) {
    assert.ok(preset.title && preset.sub, `${preset.key} has words`);
    for (const name of preset.names) assert.ok(known.has(name), `${preset.key} names ${name}, which the editor shows`);
    assert.ok(!preset.names.includes("administrator"), "Administrator stays its own switch");
  }
  const preset = key => PERMISSION_PRESETS.find(p => p.key === key).names;
  for (const name of preset("moderator")) assert.ok(preset("admin").includes(name), `Admin includes ${name}`);
  assert.ok(PERMISSION_PRESETS.length <= 4, "no more than four presets in a row");
});

test("a preset or category switch turns the whole group on, or off when it is all on already", () => {
  const group = ["kick_members", "ban_members", "move_members"];
  assert.equal(groupState(new Set(), group), "off");
  assert.equal(groupState(new Set(["ban_members"]), group), "some");
  assert.equal(groupState(new Set(group), group), "on");
  assert.equal(heldCount(new Set(["ban_members", "send_polls"]), group), 1);
  assert.deepEqual([...toggledGroup(new Set(["send_polls", "ban_members"]), group)].sort(), ["ban_members", "kick_members", "move_members", "send_polls"]);
  assert.deepEqual([...toggledGroup(new Set(["send_polls", ...group]), group)], ["send_polls"], "an all-on group switches off and leaves the rest alone");
  const assets = PERMISSION_PRESETS.find(p => p.key === "assets").names;
  const member = PERMISSION_PRESETS.find(p => p.key === "member").names;
  assert.deepEqual(matchedPresets(new Set([...member, ...assets])).map(p => p.key), ["member", "assets"], "presets stack");
  assert.deepEqual(matchedPresets(new Set(["send_polls"])), []);
});

test("the role form saves every switch the permission editor shows, Administrator included", () => {
  const form = /function roleForm\(server, role, onClose\) \{[\s\S]*?\n\}/.exec(appSource)[0];
  const editor = /function rolePermissionEditor\(role\) \{[\s\S]*?\n\}/.exec(appSource)[0];
  assert.ok(form.includes("const perms = rolePermissionEditor(role);"));
  assert.ok(form.includes("namesToSave(perms.switches())"));
  assert.ok(editor.includes('.concat([["administrator", admin.input.checked]])'));
  assert.ok(editor.includes("PERMISSION_CATEGORIES.map(category => permissionCategory("));
  assert.ok(editor.includes("PERMISSION_PRESETS.map(preset => permissionPresetKey("));
  assert.ok(!appSource.includes("PERMISSION_GROUPS"));
});

test("a member row lists only the roles they hold and offers the rest through Add role", () => {
  const roles = [{ id: "a", name: "Admin" }, { id: "m", name: "Mod" }, { id: "g", name: "Guest" }];
  assert.deepEqual(memberRoleSplit(roles, ["m"]), { held: [roles[1]], addable: [roles[0], roles[2]] });
  assert.deepEqual(memberRoleSplit(roles, undefined), { held: [], addable: roles });
  assert.deepEqual(memberRoleSplit(roles, ["a", "m", "g", "gone"]), { held: roles, addable: [] }, "a role that no longer exists is not shown");
});

test("Members and bot cards edit roles with removable chips and an Add role menu, not a toggle per role", () => {
  const members = /function renderMemberSettings\(server\) \{[\s\S]*?\n\}/.exec(appSource)[0];
  const card = /function botCard\(server, bot\) \{[\s\S]*?\n\}/.exec(appSource)[0];
  const chips = /function memberRoleChips\(server, member, changed\) \{[\s\S]*?\n\}/.exec(appSource)[0];
  assert.ok(members.includes("memberRoleChips(server, member, reopenServerSettings)"));
  assert.ok(card.includes("memberRoleChips(server, member, reopenServerSettings)"));
  assert.ok(!members.includes("roleChip(role, held, true)"));
  assert.ok(chips.includes("memberRoleSplit(server.roles, member.roles)"));
  assert.ok(chips.includes("removableRoleChip(role, () => setMemberRole(server, member, role, false, changed))"));
  assert.ok(chips.includes("addRoleButton(member, addable, role => setMemberRole(server, member, role, true, changed))"));
});
