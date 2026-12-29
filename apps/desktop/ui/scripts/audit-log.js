const AUDIT_FILTERS = [
  ["all", t("ui.all-actions")],
  ["server", t("ui.server-settings-2")],
  ["channels", t("ui.channels-2")],
  ["roles", t("ui.roles")],
  ["members", t("ui.members")],
  ["messages", t("ui.messages")],
  ["expressions", t("ui.emoji-stickers-and-sounds")],
  ["events", t("ui.events")],
  ["invites", t("ui.invites")],
];

const AUDIT_GROUP_OF = {
  server_rename: "server",
  owner_transfer: "server",
  server_images: "server",
  server_public: "server",
  game_tags: "server",
  rules: "server",
  onboarding: "server",
  auto_mod: "server",
  afk_channel: "server",
  afk_timeout: "server",
  expressions: "expressions",
  sound_sharing: "expressions",
  activities: "server",
  join_sounds: "expressions",
  expression_switch: "expressions",
  server_tag: "server",
  tip_jar: "server",
  file_store: "server",
  sync_host: "server",
  day_keys: "server",
  blocked_homes: "members",
  gif_key: "server",
  game_db: "server",
  server_pet: "server",
  upload_limit: "server",
  text_to_speech: "server",
  join_approval: "members",
  join_admit: "members",
  join_turn_away: "members",
  channel_create: "channels",
  channel_delete: "channels",
  channel_rename: "channels",
  channel_retention: "channels",
  channel_move: "channels",
  channel_limit: "channels",
  channel_slow_mode: "channels",
  channel_banner: "channels",
  channel_color: "channels",
  channel_kind: "channels",
  channel_activity: "channels",
  forum_tags: "channels",
  forum_post_edit: "messages",
  role_create: "roles",
  role_update: "roles",
  role_delete: "roles",
  role_assign: "members",
  role_unassign: "members",
  member_kick: "members",
  member_ban: "members",
  member_unban: "members",
  voice_moderate: "members",
  member_timeout: "members",
  member_timeout_clear: "members",
  member_nickname: "members",
  voice_move: "members",
  voice_disconnect: "members",
  stage_speaker: "members",
  emoji_add: "expressions",
  emoji_remove: "expressions",
  sound_add: "expressions",
  sound_remove: "expressions",
  event_create: "events",
  event_update: "events",
  event_delete: "events",
  message_pin: "messages",
  message_unpin: "messages",
  poll_close: "messages",
  message_delete: "messages",
  thread_rename: "messages",
  thread_archive: "messages",
  thread_lock: "messages",
  invite_create: "invites",
  invite_revoke: "invites",
  invite_background: "invites",
  sticker_add: "expressions",
  sticker_remove: "expressions",
  emoticon_add: "expressions",
  emoticon_remove: "expressions",
  expression_sharing: "expressions",
  channel_access: "channels",
  channel_sensitive: "channels",
  voice_status_set: "channels",
  bot_commands: "server",
};

const AUDIT_CHANNEL_KINDS = ["text", "voice", "stage", "announcement", "category", "forum"];
const AUDIT_IMAGES = { icon: "icon", banner: "banner", "icon and banner": "both" };
const AUDIT_SHARED = { stickers: "stickers", emoticons: "emoticons", "stickers and emoticons": "both" };
const AUDIT_VOICE_MODERATION = { muted: "muted", deafened: "deafened", "muted and deafened": "both" };
const AUDIT_LENGTH = /^(\d+) (week|day|hour|minute|second)s?$/;

function auditGroup(kind) {
  return AUDIT_GROUP_OF[kind] || "server";
}

function withoutScheme(url) {
  return String(url).replace(/^https:\/\//, "");
}

function auditStrong(text) {
  return { text, strong: true };
}

function auditLine(name, words = {}) {
  return t(`audit.${name}`).split(/\{(\w+)\}/).map((piece, at) => (at % 2 ? words[piece] : piece)).filter(piece => piece !== "");
}

function auditCounted(name, count, words) {
  return auditLine(`${name}.${pluralForm(count)}`, { ...words, count: numberText(count) });
}

function auditSwitch(name, detail) {
  return auditLine(`${name}.${detail === "on" ? "on" : "off"}`);
}

function auditUpdated(name, detail, words) {
  return auditLine(`${name}.${detail === "removed" ? "removed" : "set"}`, words);
}

function auditEither(name, given, words) {
  return auditLine(`${name}.${given ? "set" : "removed"}`, words);
}

function auditLength(detail) {
  const [, count, unit] = AUDIT_LENGTH.exec(detail) || [];
  return unit ? durationText(Number(count), unit) : detail;
}

function auditChannelKind(name, detail, channel) {
  return auditLine(`${name}.${AUDIT_CHANNEL_KINDS.includes(detail) ? detail : "channel"}`, { channel });
}

function describeAudit(entry) {
  const label = entry.label || null;
  const detail = entry.detail || null;
  const named = fallback => auditStrong(label || t(`audit.${fallback}`));
  const detailed = fallback => auditStrong(detail || t(`audit.${fallback}`));
  const given = { value: auditStrong(detail || "") };
  const member = named("a-member");
  const channel = named("a-channel");
  const role = named("a-role");
  const count = Number(detail);
  switch (entry.kind) {
    case "owner_transfer": return auditLine("owner-transfer", { member });
    case "server_rename": return auditLine(label ? "server-rename-from" : "server-rename", { from: auditStrong(label), to: auditStrong(detail || "") });
    case "server_images": return auditLine(`server-images.${AUDIT_IMAGES[detail] || "images"}`);
    case "server_public": return auditSwitch("server-public", detail);
    case "game_tags": return auditEither("game-tags", detail, given);
    case "rules": return auditUpdated("rules", detail);
    case "onboarding": return auditUpdated("onboarding", detail);
    case "auto_mod": return auditLine("auto-mod");
    case "afk_channel": return auditEither("afk-channel", label, { channel });
    case "afk_timeout": return detail ? auditCounted("afk-timeout", count) : auditLine("afk-timeout.removed");
    case "expressions": return auditLine("expressions");
    case "sound_sharing": return auditSwitch("sound-sharing", detail);
    case "expression_switch": {
      const what = t(`ui.audit-switch-${String(entry.target || "").replace(/_/g, "-")}`);
      return [t(detail === "on" ? "ui.turned-on-switch" : "ui.turned-off-switch", { what })];
    }
    case "join_sounds": return auditSwitch("join-sounds", detail);
    case "server_tag": return auditEither("server-tag", detail, given);
    case "server_pet": return auditEither("server-pet", detail, given);
    case "upload_limit": return auditEither("upload-limit", detail, given);
    case "text_to_speech": return auditSwitch("text-to-speech", detail);
    case "tip_jar": return auditEither("tip-jar", detail, { value: auditStrong(withoutScheme(detail)) });
    case "blocked_homes": return auditEither("blocked-homes", detail, given);
    case "day_keys": return detail === "off" ? auditLine("day-keys.off") : auditLine("day-keys.on", { length: auditStrong(durationText(count, "day")) });
    case "sync_host": return auditEither("sync-host", detail, { value: auditStrong(withoutScheme(detail)) });
    case "file_store": return auditEither("file-store", detail, { value: auditStrong(withoutScheme(detail)) });
    case "gif_key": return auditEither("gif-key", detail, { value: auditStrong(detail === "giphy" ? "GIPHY" : "KLIPY") });
    case "game_db": return auditEither("game-db", detail === "set");
    case "join_approval": return auditSwitch("join-approval", detail);
    case "join_admit": return auditLine("join-admit", { member });
    case "join_turn_away": return auditLine("join-turn-away", { member });
    case "activities": return auditSwitch("activities", detail);
    case "channel_create": return auditChannelKind("channel-create", detail, channel);
    case "channel_delete": return auditLine(label ? "channel-delete" : "channel-delete-unnamed", { channel });
    case "channel_rename": return auditLine("channel-rename", { channel, ...given });
    case "channel_retention": return detail ? auditLine("channel-retention.set", { channel, length: durationText(count, "day") }) : auditLine("channel-retention.removed", { channel });
    case "channel_move": return auditLine("channel-move", { channel });
    case "channel_limit": return count > 0 ? auditCounted("channel-limit", count, { channel }) : auditLine("channel-limit.removed", { channel });
    case "channel_slow_mode": return count > 0 ? auditLine("channel-slow-mode.set", { channel, length: durationText(count, "second") }) : auditLine("channel-slow-mode.removed", { channel });
    case "channel_banner": return auditUpdated("channel-banner", detail, { channel });
    case "channel_color": return auditEither("channel-color", detail, { channel });
    case "channel_kind": return auditChannelKind("channel-kind", detail, channel);
    case "channel_activity": return auditLine(`channel-activity.${detail === "plex" || detail === "watch" ? detail : "voice"}`, { channel });
    case "forum_tags": return count > 0 ? auditCounted("forum-tags", count, { channel }) : auditLine("forum-tags.removed", { channel });
    case "forum_post_edit": return auditLine("forum-post-edit", { channel, post: detailed("a-post") });
    case "channel_access": return auditLine(`channel-access.${detail === "private" || detail === "send" ? detail : "open"}`, { channel });
    case "channel_sensitive": return auditEither("channel-sensitive", detail === "on", { channel });
    case "voice_status_set": return auditEither("voice-status", detail, { channel, ...given });
    case "role_create": return auditLine("role-create", { role });
    case "role_update": return auditLine("role-update", { role });
    case "role_delete": return auditLine(label ? "role-delete" : "role-delete-unnamed", { role });
    case "role_assign": return detail ? auditLine("role-assign", { member, ...given }) : auditLine("role-assign-unnamed", { member });
    case "role_unassign": return detail ? auditLine("role-unassign", { member, ...given }) : auditLine("role-unassign-unnamed", { member });
    case "member_kick": return auditLine("member-kick", { member });
    case "member_ban": return detail ? auditLine("member-ban-for", { member, length: auditLength(detail) }) : auditLine("member-ban", { member });
    case "member_unban": return auditLine("member-unban", { member });
    case "voice_move": return auditLine("voice-move", { member, channel: detailed("another-voice-channel") });
    case "voice_disconnect": return auditLine("voice-disconnect", { member });
    case "voice_moderate": return auditLine(`voice-moderate.${AUDIT_VOICE_MODERATION[detail] || "lifted"}`, { member });
    case "stage_speaker": return auditLine(`stage-speaker.${detail === "speaker" ? "speaker" : "audience"}`, { member });
    case "member_timeout": return detail ? auditLine("member-timeout-for", { member, length: auditLength(detail) }) : auditLine("member-timeout", { member });
    case "member_timeout_clear": return auditLine("member-timeout-clear", { member });
    case "member_nickname": return auditEither("member-nickname", detail, { member, ...given });
    case "emoji_add": return auditLine("emoji-add", { name: auditStrong(`:${label || "emoji"}:`) });
    case "emoji_remove": return auditLine("emoji-remove", { name: auditStrong(`:${label || "emoji"}:`) });
    case "sticker_add": return auditLine("sticker-add", { name: named("a-sticker") });
    case "sticker_remove": return auditLine("sticker-remove", { name: named("a-sticker") });
    case "emoticon_add": return auditLine("emoticon-add", { name: auditStrong(`:${label || "emoticon"}`) });
    case "emoticon_remove": return auditLine("emoticon-remove", { name: auditStrong(`:${label || "emoticon"}`) });
    case "expression_sharing": return auditLine(`expression-sharing.${AUDIT_SHARED[detail] || "none"}`);
    case "sound_add": return auditLine("sound-add", { name: named("a-sound") });
    case "sound_remove": return auditLine("sound-remove", { name: named("a-sound") });
    case "event_create": return auditLine("event-create", { name: named("an-event") });
    case "event_update": return auditLine("event-update", { name: named("an-event") });
    case "event_delete": return auditLine("event-delete", { name: named("an-event") });
    case "message_pin": return auditLine("message-pin", { channel });
    case "message_unpin": return auditLine("message-unpin", { channel });
    case "poll_close": return auditLine("poll-close", { channel });
    case "message_delete": return detail ? auditLine("message-delete-in", { member, channel: auditStrong(detail) }) : auditLine("message-delete", { member });
    case "thread_rename": return auditEither("thread-rename", detail, { channel, ...given });
    case "thread_archive": return auditLine(`thread-archive.${detail === "on" ? "on" : "off"}`, { channel });
    case "thread_lock": return auditLine(`thread-lock.${detail === "on" ? "on" : "off"}`, { channel });
    case "invite_create": return auditLine("invite-create", { name: named("a-link") });
    case "invite_revoke": return auditLine(detail ? "invite-revoke-by" : "invite-revoke", { name: named("a-link"), member: auditStrong(detail) });
    case "invite_background": return auditUpdated("invite-background", detail);
    case "bot_commands": return count > 0 ? auditCounted("bot-commands", count) : auditLine("bot-commands.removed");
    default: return auditLine("other");
  }
}

function auditParts(entry) {
  return [auditStrong(entry.by_name || t("ui.someone")), " ", ...describeAudit(entry)].map(part => (typeof part === "string" ? { text: part } : part));
}

function auditText(entry) {
  return auditParts(entry).map(part => part.text).join("");
}

function filterAudit(entries, { group = "all", by = "" } = {}) {
  return (entries || []).filter(e => (group === "all" || auditGroup(e.kind) === group) && (!by || e.by === by));
}

function auditGroupLabel(kind) {
  const group = auditGroup(kind);
  const found = AUDIT_FILTERS.find(([id]) => id === group);
  return found ? found[1] : t("ui.server-settings-2");
}

function auditWhen(at, locale) {
  return new Date(at).toLocaleString(locale, { weekday: "long", year: "numeric", month: "long", day: "numeric", hour: "numeric", minute: "2-digit" });
}

function auditKey(entry) {
  return [entry.at, entry.by, entry.kind, entry.target || "", entry.label || "", entry.detail || ""].join("|");
}

function auditFacts(entry, locale) {
  return [
    [t("audit.kind"), auditGroupLabel(entry.kind)],
    [t("audit.by"), entry.by_name || t("ui.someone")],
    [t("audit.when"), auditWhen(entry.at, locale)],
  ];
}

function auditActors(entries) {
  const seen = new Map();
  for (const e of entries || []) if (!seen.has(e.by)) seen.set(e.by, e.by_name || t("ui.someone"));
  return [...seen].map(([id, name]) => ({ id, name })).sort((a, b) => a.name.localeCompare(b.name));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { AUDIT_FILTERS, auditGroup, auditGroupLabel, auditWhen, auditKey, auditFacts, describeAudit, auditParts, auditText, filterAudit, auditActors };
}
