import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const { AUDIT_FILTERS, auditGroup, auditGroupLabel, auditWhen, auditKey, auditFacts, describeAudit, auditParts, auditText, filterAudit, auditActors } = require("../scripts/audit-log.js");

const repo = join(import.meta.dirname, "..", "..", "..", "..");
const rustKinds = () => {
  const source = readFileSync(join(repo, "crates", "commy-core", "src", "audit.rs"), "utf8");
  const body = /pub enum AuditKind \{([\s\S]*?)\}/.exec(source)[1];
  return [...body.matchAll(/^\s*([A-Z][A-Za-z]*),/gm)].map(m => m[1].replace(/([a-z])([A-Z])/g, "$1_$2").toLowerCase());
};

const entry = (kind, fields = {}) => ({ at: 1, by: "u1", by_name: "Mia", kind, target: null, label: null, detail: null, ...fields });

test("every kind the core records reads as a sentence and sits in a filter group", () => {
  const kinds = rustKinds();
  assert.ok(kinds.length > 30);
  const groups = new Set(AUDIT_FILTERS.map(([id]) => id));
  for (const kind of kinds) {
    const text = auditText(entry(kind, { label: "x", detail: "1" }));
    assert.notEqual(text, "Mia made a change", kind);
    assert.ok(groups.has(auditGroup(kind)), kind);
  }
});

test("pinning an activity to a voice channel names what it plays", () => {
  assert.equal(auditText(entry("channel_activity", { label: "Movie Night", detail: "plex" })), "Mia made Movie Night a Plex channel");
  assert.equal(auditText(entry("channel_activity", { label: "Movie Night", detail: "watch" })), "Mia made Movie Night a Watch together channel");
  assert.equal(auditText(entry("channel_activity", { label: "Movie Night", detail: "voice" })), "Mia made Movie Night a plain voice channel");
  assert.equal(auditGroup("channel_activity"), "channels");
});

test("timeouts read with their length and their lifting", () => {
  assert.equal(auditText(entry("member_timeout", { label: "Mia", detail: "10 minutes" })), "Mia timed out Mia for 10 minutes");
  assert.equal(auditText(entry("member_timeout", { label: "Mia" })), "Mia timed out Mia");
  assert.equal(auditText(entry("member_timeout_clear", { label: "Mia" })), "Mia removed the timeout on Mia");
  assert.equal(auditGroup("member_timeout"), "members");
  assert.equal(auditGroup("member_timeout_clear"), "members");
});

test("sentences name the actor, the target and the change", () => {
  assert.equal(auditText(entry("member_ban", { label: "Theo" })), "Mia banned Theo");
  assert.equal(auditText(entry("channel_rename", { label: "general", detail: "lobby" })), "Mia renamed the channel general to lobby");
  assert.equal(auditText(entry("server_rename", { label: "Old", detail: "New" })), "Mia renamed the server from Old to New");
  assert.equal(auditText(entry("owner_transfer", { label: "Theo" })), "Mia handed the server to Theo");
  assert.equal(auditText(entry("role_assign", { label: "Sam", detail: "mods" })), "Mia gave Sam the mods role");
  assert.equal(auditText(entry("role_unassign", { label: "Sam", detail: "mods" })), "Mia took the mods role from Sam");
  assert.equal(auditText(entry("channel_create", { label: "hangout", detail: "voice" })), "Mia created the voice channel hangout");
  assert.equal(auditText(entry("channel_retention", { label: "news", detail: "7" })), "Mia set messages in news to disappear after 7 days");
  assert.equal(auditText(entry("channel_retention", { label: "news" })), "Mia turned off disappearing messages in news");
  assert.equal(auditText(entry("channel_limit", { label: "Duo", detail: "1" })), "Mia set a limit of 1 person in Duo");
  assert.equal(auditText(entry("channel_limit", { label: "Duo", detail: "0" })), "Mia removed the people limit in Duo");
  assert.equal(auditText(entry("channel_slow_mode", { label: "general", detail: "30" })), "Mia set slow mode to 30 seconds in general");
  assert.equal(auditText(entry("channel_slow_mode", { label: "general", detail: "0" })), "Mia turned off slow mode in general");
  assert.equal(auditText(entry("thread_rename", { label: "general", detail: "Raid night" })), "Mia named a thread in general Raid night");
  assert.equal(auditText(entry("thread_rename", { label: "general" })), "Mia cleared a thread's name in general");
  assert.equal(auditText(entry("thread_archive", { label: "general", detail: "on" })), "Mia archived a thread in general");
  assert.equal(auditText(entry("thread_archive", { label: "general", detail: "off" })), "Mia reopened a thread in general");
  assert.equal(auditText(entry("thread_lock", { label: "general", detail: "on" })), "Mia locked a thread in general");
  assert.equal(auditText(entry("thread_lock", { label: "general", detail: "off" })), "Mia unlocked a thread in general");
  assert.equal(auditText(entry("channel_create", { label: "ideas", detail: "forum" })), "Mia created the forum channel ideas");
  assert.equal(auditText(entry("forum_tags", { label: "ideas", detail: "3" })), "Mia set 3 post tags in ideas");
  assert.equal(auditText(entry("forum_tags", { label: "ideas", detail: "0" })), "Mia removed the post tags in ideas");
  assert.equal(auditText(entry("forum_post_edit", { label: "ideas", detail: "Dark mode" })), "Mia changed the post Dark mode in ideas");
  assert.equal(auditText(entry("sticker_add", { label: "party" })), "Mia added the sticker party");
  assert.equal(auditText(entry("emoticon_remove", { label: "shrug" })), "Mia removed the emoticon :shrug");
  assert.equal(auditText(entry("expression_sharing", { detail: "stickers and emoticons" })), "Mia let members use this server's stickers and emoticons in other servers and DMs");
  assert.equal(auditText(entry("expression_sharing", { detail: "" })), "Mia stopped sharing this server's stickers and emoticons");
  assert.equal(auditText(entry("voice_moderate", { label: "Sam", detail: "muted" })), "Mia server-muted Sam");
  assert.equal(auditText(entry("voice_moderate", { label: "Sam", detail: "cleared" })), "Mia lifted the server mute on Sam");
  assert.equal(auditText(entry("member_nickname", { label: "Sam", detail: "Sammy" })), "Mia changed Sam's nickname to Sammy");
  assert.equal(auditText(entry("member_nickname", { label: "Sam" })), "Mia cleared Sam's nickname");
  assert.equal(auditGroup("member_nickname"), "members");
  assert.equal(auditText(entry("voice_move", { label: "Sam", detail: "Lounge" })), "Mia moved Sam to Lounge");
  assert.equal(auditText(entry("voice_disconnect", { label: "Sam" })), "Mia disconnected Sam from voice");
  assert.equal(auditText(entry("onboarding", { detail: "set" })), "Mia updated the onboarding questions");
  assert.equal(auditText(entry("onboarding", { detail: "removed" })), "Mia removed the onboarding questions");
  assert.equal(auditGroup("onboarding"), "server");
  assert.equal(auditText(entry("voice_status_set", { label: "General", detail: "Ranked grind" })), "Mia set the status of General to Ranked grind");
  assert.equal(auditText(entry("voice_status_set", { label: "General" })), "Mia cleared the status of General");
  assert.equal(auditGroup("voice_status_set"), "channels");
  assert.equal(auditText(entry("message_delete", { label: "Nova", detail: "general" })), "Mia deleted a message by Nova in general");
  assert.equal(auditText(entry("channel_access", { label: "mods", detail: "private" })), "Mia made mods private");
  assert.equal(auditText(entry("channel_access", { label: "news", detail: "send" })), "Mia limited who can send in news");
  assert.equal(auditText(entry("channel_access", { label: "news", detail: "open" })), "Mia opened news to everyone");
  assert.equal(auditText(entry("emoji_add", { label: "wave" })), "Mia added the emoji :wave:");
  assert.equal(auditText(entry("server_public", { detail: "off" })), "Mia made the server private");
  assert.equal(auditText(entry("afk_timeout", { detail: "15" })), "Mia set the server AFK timer to 15 minutes");
  assert.equal(auditText(entry("invite_create", { label: "pixel-pioneers" })), "Mia created the invite pixel-pioneers");
  assert.equal(auditText(entry("invite_revoke", { label: "KQ7M3N4P", detail: "Theo" })), "Mia revoked the invite KQ7M3N4P made by Theo");
  assert.equal(auditText(entry("invite_background", { detail: "removed" })), "Mia removed the invite background");
  assert.equal(auditText(entry("bot_commands", { label: "Tidy", detail: "2" })), "Mia registered 2 slash commands");
  assert.equal(auditText(entry("bot_commands", { label: "Tidy", detail: "1" })), "Mia registered 1 slash command");
  assert.equal(auditText(entry("bot_commands", { label: "Tidy", detail: "0" })), "Mia removed its slash commands");
});

test("missing names fall back to plain words instead of blanks", () => {
  assert.equal(auditText(entry("member_kick")), "Mia kicked a member");
  assert.equal(auditText(entry("channel_delete")), "Mia deleted a channel");
  assert.equal(auditText({ ...entry("role_delete"), by_name: "" }), "Someone deleted a role");
  assert.equal(auditText(entry("something_new")), "Mia made a change");
});

test("names are marked so the page can set them apart", () => {
  const parts = auditParts(entry("member_ban", { label: "Theo" }));
  assert.deepEqual(parts, [{ text: "Mia", strong: true }, { text: " " }, { text: "banned " }, { text: "Theo", strong: true }]);
  assert.ok(describeAudit(entry("auto_mod")).every(p => typeof p === "string"));
});

test("filters narrow by group and by who acted, and actors list once each by name", () => {
  const log = [
    entry("member_ban", { by: "a", by_name: "Zed" }),
    entry("channel_delete", { by: "b", by_name: "Ann" }),
    entry("role_assign", { by: "a", by_name: "Zed" }),
  ];
  assert.equal(filterAudit(log).length, 3);
  assert.deepEqual(filterAudit(log, { group: "members" }).map(e => e.kind), ["member_ban", "role_assign"]);
  assert.deepEqual(filterAudit(log, { by: "b" }).map(e => e.kind), ["channel_delete"]);
  assert.deepEqual(filterAudit(log, { group: "channels", by: "a" }), []);
  assert.deepEqual(auditActors(log), [{ id: "b", name: "Ann" }, { id: "a", name: "Zed" }]);
  assert.deepEqual(filterAudit(null), []);
});

test("search keys are logged without the key itself", () => {
  assert.equal(auditText(entry("gif_key", { detail: "giphy" })), "Mia gave GIF search a GIPHY key");
  assert.equal(auditText(entry("gif_key", {})), "Mia removed the GIF search key");
  assert.equal(auditText(entry("game_db", { detail: "set" })), "Mia connected the IGDB game database");
  assert.equal(auditText(entry("game_db", { detail: "removed" })), "Mia disconnected the IGDB game database");
});

test("a row's details name its kind, who made it and the full date", () => {
  const at = Date.UTC(2026, 10, 18, 23, 36);
  const facts = auditFacts(entry("role_assign", { at, label: "Theo", detail: "Moderator" }), "en-US");
  assert.deepEqual(facts.map(([term]) => term), ["Kind", "By", "When"]);
  assert.equal(facts[0][1], "Members");
  assert.equal(facts[1][1], "Mia");
  assert.equal(facts[2][1], auditWhen(at, "en-US"));
  assert.match(facts[2][1], /2026/);
  assert.match(facts[2][1], /November/);
  assert.equal(auditFacts(entry("auto_mod", { by_name: "" }))[1][1], "Someone");
});

test("every kind has a readable group label from the filter list", () => {
  const labels = new Set(AUDIT_FILTERS.map(([, label]) => label));
  for (const kind of rustKinds()) assert.ok(labels.has(auditGroupLabel(kind)), kind);
  assert.equal(auditGroupLabel("message_pin"), "Messages");
  assert.equal(auditGroupLabel("not_a_kind"), "Server settings");
});

test("each row has its own key so only the tapped one opens", () => {
  const a = entry("role_assign", { at: 5, label: "Theo", detail: "Moderator" });
  const b = entry("role_unassign", { at: 5, label: "Theo", detail: "Moderator" });
  const c = entry("role_assign", { at: 5, label: "Theo", detail: "Helper" });
  assert.equal(auditKey(a), auditKey({ ...a }));
  assert.notEqual(auditKey(a), auditKey(b));
  assert.notEqual(auditKey(a), auditKey(c));
});
