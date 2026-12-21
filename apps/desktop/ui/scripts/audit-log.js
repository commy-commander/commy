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

const CHANNEL_KIND_WORDS = { get text() { return t("ui.text-channel"); }, voice: "voice channel", stage: "stage channel", announcement: "announcement channel", category: "category", forum: "forum channel" };

const VOICE_MODERATION_WORDS = {
  muted: "server-muted",
  deafened: "server-deafened",
  "muted and deafened": "server-muted and deafened",
};

function auditGroup(kind) {
  return AUDIT_GROUP_OF[kind] || "server";
}

function tipJarText(url) {
  return String(url).replace(/^https:\/\//, "");
}

function auditStrong(text) {
  return { text, strong: true };
}

function auditCount(n, one, many) {
  return `${n} ${n === 1 ? one : many}`;
}

function describeAudit(entry) {
  const label = entry.label || null;
  const detail = entry.detail || null;
  const member = auditStrong(label || "a member");
  const channel = auditStrong(label || "a channel");
  const role = auditStrong(label || "a role");
  const named = fallback => auditStrong(label || fallback);
  const count = Number(detail);
  switch (entry.kind) {
    case "owner_transfer": return ["handed the server to ", member];
    case "server_rename": return label ? ["renamed the server from ", auditStrong(label), " to ", auditStrong(detail || "")] : ["renamed the server to ", auditStrong(detail || "")];
    case "server_images": return [`changed the server ${detail || "images"}`];
    case "server_public": return [detail === "on" ? t("ui.made-the-server-public") : t("ui.made-the-server-private")];
    case "game_tags": return detail ? ["set the server's games to ", auditStrong(detail)] : ["cleared the server's games"];
    case "rules": return [detail === "removed" ? t("ui.removed-the-server-rules") : t("ui.updated-the-server-rules")];
    case "onboarding": return [detail === "removed" ? t("ui.removed-the-onboarding-questions") : t("ui.updated-the-onboarding-questions")];
    case "auto_mod": return ["changed the auto moderation rules"];
    case "afk_channel": return label ? ["set the AFK channel to ", channel] : ["turned off the AFK channel"];
    case "afk_timeout": return detail ? [`set the server AFK timer to ${auditCount(count, "minute", "minutes")}`] : ["turned off the server AFK timer"];
    case "expressions": return ["changed who can share emoji and upload sounds"];
    case "sound_sharing": return [detail === "on" ? t("ui.let-members-play-this-server-s-sounds-in") : t("ui.stopped-sharing-this-server-s-sounds")];
    case "expression_switch": {
      const what = t(`ui.audit-switch-${String(entry.target || "").replace(/_/g, "-")}`);
      return [t(detail === "on" ? "ui.turned-on-switch" : "ui.turned-off-switch", { what })];
    }
    case "join_sounds": return [detail === "on" ? t("ui.turned-on-join-sounds-in-voice-channels") : t("ui.turned-off-join-sounds-in-voice-channels")];
    case "server_tag": return detail ? ["set the server tag to ", auditStrong(detail)] : ["removed the server tag"];
    case "server_pet": return detail ? ["named the server astronaut ", auditStrong(detail)] : ["said goodbye to the server astronaut"];
    case "upload_limit": return detail ? ["limited files to ", auditStrong(detail)] : ["removed the file size limit"];
    case "text_to_speech": return [detail === "on" ? "turned on text-to-speech messages" : t("ui.turned-off-text-to-speech-messages")];
    case "tip_jar": return detail ? ["set the tip jar to ", auditStrong(tipJarText(detail))] : ["removed the tip jar"];
    case "blocked_homes": return detail ? ["blocked people from ", auditStrong(String(detail))] : ["unblocked every server"];
    case "day_keys": return detail === "off" ? ["turned off daily keys"] : ["turned on daily keys, with new members reading back ", auditStrong(auditCount(Number(detail), "day", "days"))];
    case "sync_host": return detail ? ["moved syncing to ", auditStrong(String(detail).replace(/^https:\/\//, ""))] : ["moved syncing back to Commy.chat"];
    case "file_store": return detail ? ["turned on file backup at ", auditStrong(String(detail).replace(/^https:\/\//, ""))] : ["turned off file backup"];
    case "gif_key": return detail ? ["gave GIF search a ", auditStrong(detail === "giphy" ? "GIPHY" : "KLIPY"), " key"] : ["removed the GIF search key"];
    case "game_db": return detail === "set" ? ["connected the IGDB game database"] : ["disconnected the IGDB game database"];
    case "join_approval": return [detail === "on" ? t("ui.asked-new-people-to-wait-until-a") : t("ui.let-new-people-join-straight-away")];
    case "join_admit": return ["let ", member, " in"];
    case "join_turn_away": return ["turned away ", member];
    case "activities": return [detail === "on" ? t("ui.turned-on-activities-in-voice-channels") : t("ui.turned-off-activities-in-voice-channels")];
    case "channel_create": return [`created the ${CHANNEL_KIND_WORDS[detail] || "channel"} `, channel];
    case "channel_delete": return label ? ["deleted the channel ", channel] : ["deleted a channel"];
    case "channel_rename": return ["renamed the channel ", channel, " to ", auditStrong(detail || "")];
    case "channel_retention": return detail ? ["set messages in ", channel, ` to disappear after ${auditCount(count, "day", "days")}`] : ["turned off disappearing messages in ", channel];
    case "channel_move": return ["moved the channel ", channel];
    case "channel_limit": return count > 0 ? [`set a limit of ${auditCount(count, "person", "people")} in `, channel] : ["removed the people limit in ", channel];
    case "channel_slow_mode": return count > 0 ? [`set slow mode to ${auditCount(count, "second", "seconds")} in `, channel] : ["turned off slow mode in ", channel];
    case "channel_banner": return [detail === "removed" ? t("ui.removed-the-banner-of") : t("ui.changed-the-banner-of"), channel];
    case "channel_color": return [detail ? "changed the color of " : "removed the color of ", channel];
    case "channel_kind": return ["turned ", channel, ` into a ${CHANNEL_KIND_WORDS[detail] || "channel"}`];
    case "channel_activity": return detail === "plex" ? ["made ", channel, " a Plex channel"] : detail === "watch" ? ["made ", channel, " a Watch together channel"] : ["made ", channel, " a plain voice channel"];
    case "forum_tags": return count > 0 ? [`set ${auditCount(count, "post tag", "post tags")} in `, channel] : ["removed the post tags in ", channel];
    case "forum_post_edit": return ["changed the post ", auditStrong(detail || "a post"), " in ", channel];
    case "channel_access": return detail === "private" ? ["made ", channel, " private"] : detail === "send" ? ["limited who can send in ", channel] : ["opened ", channel, " to everyone"];
    case "channel_sensitive": return detail === "on" ? ["made ", channel, " age-restricted"] : ["removed the age restriction from ", channel];
    case "voice_status_set": return detail ? ["set the status of ", channel, " to ", auditStrong(detail)] : ["cleared the status of ", channel];
    case "role_create": return ["created the role ", role];
    case "role_update": return ["updated the role ", role];
    case "role_delete": return label ? ["deleted the role ", role] : ["deleted a role"];
    case "role_assign": return ["gave ", member, " the ", auditStrong(detail || "a"), " role"];
    case "role_unassign": return ["took the ", auditStrong(detail || "a"), " role from ", member];
    case "member_kick": return ["kicked ", member];
    case "member_ban": return detail ? ["banned ", member, ` for ${detail}`] : ["banned ", member];
    case "member_unban": return ["unbanned ", member];
    case "voice_move": return ["moved ", member, " to ", auditStrong(detail || "another voice channel")];
    case "voice_disconnect": return ["disconnected ", member, " from voice"];
    case "voice_moderate": return VOICE_MODERATION_WORDS[detail] ? [`${VOICE_MODERATION_WORDS[detail]} `, member] : ["lifted the server mute on ", member];
    case "stage_speaker": return detail === "speaker" ? ["invited ", member, " to speak on the stage"] : ["moved ", member, " to the stage audience"];
    case "member_timeout": return detail ? ["timed out ", member, ` for ${detail}`] : ["timed out ", member];
    case "member_timeout_clear": return ["removed the timeout on ", member];
    case "member_nickname": return detail ? ["changed ", member, "'s nickname to ", auditStrong(detail)] : ["cleared ", member, "'s nickname"];
    case "emoji_add": return ["added the emoji ", auditStrong(`:${label || "emoji"}:`)];
    case "emoji_remove": return ["removed the emoji ", auditStrong(`:${label || "emoji"}:`)];
    case "sticker_add": return ["added the sticker ", named("a sticker")];
    case "sticker_remove": return ["removed the sticker ", named("a sticker")];
    case "emoticon_add": return ["added the emoticon ", auditStrong(`:${label || "emoticon"}`)];
    case "emoticon_remove": return ["removed the emoticon ", auditStrong(`:${label || "emoticon"}`)];
    case "expression_sharing": return [detail ? `let members use this server's ${detail} in other servers and DMs` : "stopped sharing this server's stickers and emoticons"];
    case "sound_add": return ["added the sound ", named("a sound")];
    case "sound_remove": return ["removed the sound ", named("a sound")];
    case "event_create": return ["scheduled the event ", named("an event")];
    case "event_update": return ["updated the event ", named("an event")];
    case "event_delete": return ["cancelled the event ", named("an event")];
    case "message_pin": return ["pinned a message in ", channel];
    case "message_unpin": return ["unpinned a message in ", channel];
    case "poll_close": return ["closed a poll in ", channel];
    case "message_delete": return detail ? ["deleted a message by ", member, " in ", auditStrong(detail)] : ["deleted a message by ", member];
    case "thread_rename": return detail ? ["named a thread in ", channel, " ", auditStrong(detail)] : ["cleared a thread's name in ", channel];
    case "thread_archive": return [detail === "on" ? t("ui.archived-a-thread-in") : t("ui.reopened-a-thread-in"), channel];
    case "thread_lock": return [detail === "on" ? t("ui.locked-a-thread-in") : t("ui.unlocked-a-thread-in"), channel];
    case "invite_create": return ["created the invite ", named("a link")];
    case "invite_revoke": return detail ? ["revoked the invite ", named("a link"), " made by ", auditStrong(detail)] : ["revoked the invite ", named("a link")];
    case "invite_background": return [detail === "removed" ? t("ui.removed-the-invite-background") : t("ui.changed-the-invite-background")];
    case "bot_commands": return count > 0 ? [`registered ${auditCount(count, "slash command", "slash commands")}`] : ["removed its slash commands"];
    default: return ["made a change"];
  }
}

function auditParts(entry) {
  return [auditStrong(entry.by_name || "Someone"), " ", ...describeAudit(entry)].map(part => (typeof part === "string" ? { text: part } : part));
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
    ["Kind", auditGroupLabel(entry.kind)],
    ["By", entry.by_name || "Someone"],
    ["When", auditWhen(entry.at, locale)],
  ];
}

function auditActors(entries) {
  const seen = new Map();
  for (const e of entries || []) if (!seen.has(e.by)) seen.set(e.by, e.by_name || "Someone");
  return [...seen].map(([id, name]) => ({ id, name })).sort((a, b) => a.name.localeCompare(b.name));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { AUDIT_FILTERS, auditGroup, auditGroupLabel, auditWhen, auditKey, auditFacts, describeAudit, auditParts, auditText, filterAudit, auditActors };
}
