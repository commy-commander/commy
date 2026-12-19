const PROFILE_WASH = "linear-gradient(180deg, color-mix(in srgb, var(--pc) 46%, transparent), color-mix(in srgb, var(--pc) 12%, transparent))";
const PROFILE_FRIEND_KEYS = {
  none: { icon: "user-plus", get title() { return t("ui.add-friend-2"); }, cls: "key sq" },
  outgoing: { icon: "clock", get title() { return t("ui.request-sent"); }, cls: "key sq mc-sent" },
  incoming: { icon: "user-check", get title() { return t("ui.accept-friend-request"); }, cls: "key sq primary mc-accept" },
};
const PROFILE_VIEW_KEY = { icon: "user", get title() { return t("ui.view-profile"); }, cls: "key sq mc-view" };
const PROFILE_VIEW_PLACES = ["card", "dm"];
const CARD_GAP = 12;
const CARD_EDGE = 8;

function profileHasBanner(member) {
  return Boolean(member && ((typeof member.banner === "string" && member.banner.startsWith("blob:")) || member.role_banner));
}

function profileSubParts(member) {
  if (!member) return [];
  return [member.username, member.pronouns].map(part => String(part || "").trim()).filter(Boolean);
}

function profileStatusParts(member, back) {
  const emoji = String((member && member.status_emoji) || "").trim();
  const words = [back, member && member.custom_status].map(part => String(part || "").trim()).filter(Boolean).join(" · ");
  return { emoji, words, shown: Boolean(emoji || words) };
}

function profileFriendKey(friendState, { me = false, bot = false } = {}) {
  if (me || bot) return null;
  return PROFILE_FRIEND_KEYS[friendState] || null;
}

function profileMenuRows({ me = false, bot = false, friend = false, reportable = false, canTimeOut = false, canNickname = false } = {}) {
  if (me) return canNickname ? ["nickname"] : [];
  const rows = bot ? [] : ["invite"];
  if (friend) rows.push("notify", "unfriend");
  rows.push("block");
  if (reportable) rows.push("report");
  if (canTimeOut) rows.push("timeout");
  return rows;
}

const READABLE_ROLE_INK = typeof CSS !== "undefined" && CSS.supports("color", "oklch(from red l c h)");

function roleInk(color, studio, readable = READABLE_ROLE_INK) {
  if (!color) return "";
  if (!studio) return `#${color}`;
  if (readable) return `oklch(from #${color} clamp(var(--role-ink-lo), l, var(--role-ink-hi)) min(c, .2) h)`;
  return `color-mix(in oklab, #${color} var(--role-ink-mix, 100%), var(--header-primary))`;
}

function profileViewKey(place) {
  return PROFILE_VIEW_PLACES.includes(place) ? PROFILE_VIEW_KEY : null;
}

function memberCardLeft(anchor, cardWidth, viewWidth, pane = null) {
  const start = pane ? pane.left : 0;
  const end = pane ? pane.right : viewWidth;
  const before = anchor.left - cardWidth - CARD_GAP;
  if (before >= start + CARD_EDGE) return before;
  const after = (anchor.right ?? anchor.left) + CARD_GAP;
  return Math.max(start + CARD_EDGE, Math.min(after, end - cardWidth - CARD_EDGE));
}

function foldPane(x, segments, fold) {
  if (fold !== "book" || !segments || segments.length !== 2) return null;
  const pane = [...segments].sort((a, b) => a.x - b.x).find(segment => x < segment.x + segment.width) || segments[segments.length - 1];
  return { left: pane.x, right: pane.x + pane.width };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { PROFILE_WASH, PROFILE_FRIEND_KEYS, profileHasBanner, profileSubParts, profileStatusParts, profileFriendKey, profileMenuRows, profileViewKey, memberCardLeft, foldPane, roleInk };
}
