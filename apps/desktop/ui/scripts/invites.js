const INVITE_KEY = "[A-Za-z0-9_-]";
const TYPED_INVITE_KEY = "[0-9a-tv-z]{10}";
const INVITE_PLACE = "(?:https?:\\/\\/[a-z0-9.\\-:[\\]]+\\/i\\/|commy(?:-beta)?:\\/\\/i\\/[^\\s/]+\\/)";
const COMMY_INVITE_PLACE = "(?:https?:\\/\\/(?:[a-z0-9-]+\\.)*commy\\.chat\\/i\\/|commy(?:-beta)?:\\/\\/i\\/[^\\s/]+\\/)";
const INVITE_NAME = "[a-z0-9]+(?:-[a-z0-9]+)*";
const INVITE_LINK_RE = new RegExp(
  `\\b(?:${INVITE_PLACE}` +
  `(?:[a-hj-np-z2-9]{8}(?:#(?:${INVITE_KEY}{43}|${TYPED_INVITE_KEY})(?!${INVITE_KEY})|\\b(?!#)\\/?)` +
  `|${INVITE_NAME}#(?:${INVITE_KEY}{43}|${INVITE_KEY}{22}|${TYPED_INVITE_KEY})(?!${INVITE_KEY}))` +
  `|${COMMY_INVITE_PLACE}${INVITE_NAME}(?![#\\w-])\\/?)`,
  "i",
);
const TYPED_LINK_RE = new RegExp(`^(?:https?:\\/\\/)?([a-z0-9.\\-:[\\]]+)\\/i\\/(${INVITE_NAME})(#${INVITE_KEY}+)?\\/?$`, "i");

const INVITE_NAME_MIN = 3;
const INVITE_NAME_MAX = 32;
const RESERVED_INVITE_NAMES = new Set([
  "admin", "commy", "support", "help", "staff", "official", "moderator", "mod", "team", "security", "login",
  "account", "download", "docs", "privacy", "invite", "invites",
]);

function findInviteLink(text) {
  const m = INVITE_LINK_RE.exec(text || "");
  return m ? m[0] : null;
}

function typedInviteLink(text) {
  const m = TYPED_LINK_RE.exec(String(text || "").trim());
  return m ? `https://${m[1].toLowerCase()}/i/${m[2]}${m[3] || ""}` : null;
}

function looksLikeInviteLink(text) {
  const link = findInviteLink(text);
  return Boolean(link) && link === String(text).trim();
}

function checkInviteName(input) {
  const name = String(input || "").trim().toLowerCase();
  if (!name) return { name: "", error: null };
  const shape = name.length >= INVITE_NAME_MIN && name.length <= INVITE_NAME_MAX &&
    /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(name);
  if (!shape) return { name, error: t("ui.use-3-to-32-letters-numbers-or-single") };
  if (RESERVED_INVITE_NAMES.has(name)) return { name, error: t("ui.that-name-is-reserved-pick-another-one") };
  return { name, error: null };
}

function inviteTimeLeft(expiresAt, now = Date.now()) {
  if (expiresAt == null) return t("ui.never-expires");
  const left = expiresAt - now;
  if (left <= 0) return t("ui.expired");
  const minutes = Math.floor(left / 60e3);
  if (minutes < 1) return t("ui.less-than-a-minute-left");
  const timeLeft = (n, unit) => t("ui.time-left", { time: durationText(n, unit) });
  if (minutes < 60) return timeLeft(minutes, "minute");
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return minutes % 60 && hours < 6 ? t("ui.hours-and-minutes-left", { hours, minutes: minutes % 60 }) : timeLeft(hours, "hour");
  return timeLeft(Math.floor(hours / 24), "day");
}

function inviteLabel(invite) {
  return `${invite.origin}/i/${invite.code}`;
}

function inviteShareWay({ mobileApp, browserApp, webShare, touch }) {
  if (mobileApp) return "app";
  if (browserApp && webShare && touch) return "browser";
  return null;
}

function shareSpot(rect) {
  if (!rect || !(rect.width > 0) || !(rect.height > 0)) return null;
  return { x: Math.round(rect.left), y: Math.round(rect.top), width: Math.round(rect.width), height: Math.round(rect.height) };
}

function inviteShareTitle(serverName) {
  const name = String(serverName || "").trim();
  return name ? t("ui.join-name-on-commy", { name }) : t("ui.join-me-on-commy");
}

function inviteLinkKeyLabels(sharing) {
  return sharing
    ? { dialog: t("ui.share-invite-link"), create: t("ui.create-and-share"), row: t("ui.share") }
    : { dialog: t("ui.copy-invite-link"), create: t("ui.create-and-copy"), row: t("ui.copy-link") };
}

function sortInvites(invites) {
  return [...(invites || [])].sort((a, b) => (b.created_at - a.created_at) || inviteLabel(a).localeCompare(inviteLabel(b)));
}

const JOIN_AGAIN_AFTER_MS = 3000;

function watchAway(doc) {
  const watch = { away: Boolean(doc.hidden) };
  const note = () => {
    if (doc.hidden) watch.away = true;
  };
  doc.addEventListener("visibilitychange", note);
  watch.stop = () => doc.removeEventListener("visibilitychange", note);
  return watch;
}

function joinAgainWhenBack(doc, watch, again, later = setTimeout) {
  if (!watch.away) return false;
  const back = () => {
    if (doc.hidden) return;
    doc.removeEventListener("visibilitychange", back);
    later(again, JOIN_AGAIN_AFTER_MS);
  };
  if (doc.hidden) doc.addEventListener("visibilitychange", back);
  else later(again, JOIN_AGAIN_AFTER_MS);
  return true;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { JOIN_AGAIN_AFTER_MS, watchAway, joinAgainWhenBack, INVITE_LINK_RE, findInviteLink, looksLikeInviteLink, typedInviteLink, checkInviteName, inviteTimeLeft, inviteLabel, sortInvites, inviteShareWay, inviteShareTitle, inviteLinkKeyLabels, shareSpot };
}
