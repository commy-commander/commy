const HOME_TAG_STATES = ["official", "verified", "checking", "unverified", "lookalike", "blocked", "expired"];
const MAX_BLOCKED_HOMES = 200;

function hostBlockedText(host) {
  return t("home.host-blocked", { host: host || t("ui.some-server") });
}

function homeTagState(tag, status) {
  if (!tag) return null;
  if (status && status.blocked) return "blocked";
  if (tag.lookalike) return "lookalike";
  if (!tag.current) return "expired";
  if (!status || !status.checked) return "checking";
  return status.key === tag.key ? "verified" : "unverified";
}

function homeTagTitle(tag, state) {
  return t(`home.${HOME_TAG_STATES.includes(state) ? state : "checking"}`, { home: tag.shown });
}

function homeTagOfficial(tag, state) {
  return Boolean(tag && tag.official === true) && (state === "verified" || state === "checking");
}

function accountServerParts(view) {
  const host = (view && view.server_host) || "";
  const official = Boolean(view && view.server_verified === true);
  return { host, official };
}

function homeTagWarns(state) {
  return state === "lookalike" || state === "unverified" || state === "blocked" || state === "expired";
}

function showsHomeInChat(tag, myHome, state) {
  if (!tag) return false;
  return tag.home !== myHome || homeTagWarns(state);
}

function homesToAsk(members, known) {
  const homes = new Set();
  for (const member of members || []) {
    const home = member && member.home && member.home.home;
    if (home && !(known && known.has(home))) homes.add(home);
  }
  return [...homes].sort();
}

function cleanHomeInput(raw) {
  const text = String(raw || "").trim().toLowerCase().replace(/^https?:\/\//, "").replace(/\/.*$/, "").replace(/\.$/, "");
  const label = "[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?";
  return new RegExp(`^(${label}\\.)+[a-z][a-z0-9-]{0,61}[a-z0-9]$`).test(text) && text.length <= 253 ? text : null;
}

function withBlockedHome(homes, raw) {
  const home = cleanHomeInput(raw);
  if (!home) return { homes, error: t("ui.type-a-server-address-like-example-org") };
  if ((homes || []).includes(home)) return { homes, error: null };
  if ((homes || []).length >= MAX_BLOCKED_HOMES) return { homes, error: t("ui.you-can-block-up-to-servers", { MAX_BLOCKED_HOMES }) };
  return { homes: [...(homes || []), home].sort(), error: null };
}

function withoutBlockedHome(homes, home) {
  return (homes || []).filter(h => h !== home);
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    MAX_BLOCKED_HOMES,
    hostBlockedText, homeTagState, homeTagTitle, homeTagOfficial, accountServerParts, homeTagWarns, showsHomeInChat, homesToAsk, cleanHomeInput, withBlockedHome, withoutBlockedHome,
  };
}
