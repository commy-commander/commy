"use strict";

const RELAY_SETTLE_MS = 15000;
const RELAY_LOG_LIMIT = 20;

const RELAY_REASONS = {
  still_trying: { get short() { return t("ui.relay-why.still-trying"); }, get long() { return t("ui.relay-why.still-trying-long"); } },
  direct_dropped: { get short() { return t("ui.relay-why.direct-dropped"); }, get long() { return t("ui.relay-why.direct-dropped-long"); } },
  browser: { get short() { return t("ui.relay-why.browser"); }, get long() { return t("ui.relay-why.browser-long"); } },
  sign_in_page: { get short() { return t("ui.relay-why.sign-in-page"); }, get long() { return t("ui.relay-why.sign-in-page-long"); } },
  your_network_blocks: { get short() { return t("ui.relay-why.your-network-blocks"); }, get long() { return t("ui.relay-why.your-network-blocks-long"); } },
  your_router_strict: { get short() { return t("ui.relay-why.your-router-strict"); }, get long() { return t("ui.relay-why.your-router-strict-long"); } },
  their_side: { get short() { return t("ui.relay-why.their-side"); }, get long() { return t("ui.relay-why.their-side-long"); } },
  not_checked: { get short() { return t("ui.relay-why.not-checked"); }, get long() { return t("ui.relay-why.not-checked-long"); } },
};

function stillSettling(link) {
  return Number.isFinite(link.linked_ms) && link.linked_ms < RELAY_SETTLE_MS;
}

function relayReason(link, me, { browser = false, wasDirect = false } = {}) {
  if (!link || link.path !== "relay") return null;
  if (browser) return "browser";
  if (wasDirect) return "direct_dropped";
  const own = me || {};
  if (own.sign_in_page) return "sign_in_page";
  if (own.direct === "blocked") return "your_network_blocks";
  if (stillSettling(link)) return "still_trying";
  if (own.direct === "limited") return "your_router_strict";
  if (own.direct === "open") return "their_side";
  return "not_checked";
}

function ownNetworkReason(check, { browser = false } = {}) {
  if (!check || check.quality === "offline") return null;
  if (browser && check.direct === "unchecked") return "browser";
  if (check.sign_in_page) return "sign_in_page";
  if (check.direct === "blocked") return "your_network_blocks";
  if (check.direct === "limited") return "your_router_strict";
  return null;
}

function relayReasonText(reason, length = "short") {
  const words = RELAY_REASONS[reason];
  return words ? words[length] : "";
}

function createRelayLog({ limit = RELAY_LOG_LIMIT } = {}) {
  const seenDirect = new Set();
  const firstRelayed = new Map();
  const open = new Map();
  const done = [];

  const close = (user, at) => {
    const entry = open.get(user);
    if (entry) {
      entry.end = Math.max(at, entry.start);
      done.push(entry);
      while (done.length > limit) done.shift();
    }
    open.delete(user);
    firstRelayed.delete(user);
  };

  const track = (link, me, browser, at) => {
    if (link.path === "direct" || link.path === "mixed") {
      seenDirect.add(link.user);
      close(link.user, at);
      return null;
    }
    if (link.path !== "relay") return null;
    if (!firstRelayed.has(link.user)) firstRelayed.set(link.user, at);
    const reason = relayReason(link, me, { browser, wasDirect: seenDirect.has(link.user) });
    if (reason === "still_trying") return reason;
    const entry = open.get(link.user);
    if (entry) {
      entry.reason = reason;
      entry.name = link.name || entry.name;
    } else {
      open.set(link.user, { user: link.user, name: link.name || "", start: firstRelayed.get(link.user), end: null, reason });
    }
    return reason;
  };

  return {
    read(me, links, { browser = false, at = Date.now() } = {}) {
      const live = new Set(links.map(link => link.user));
      for (const user of [...open.keys(), ...firstRelayed.keys()]) {
        if (!live.has(user)) close(user, at);
      }
      for (const user of [...seenDirect]) {
        if (!live.has(user)) seenDirect.delete(user);
      }
      return links.map(link => ({ ...link, relay_reason: track(link, me, browser, at) }));
    },
    leave(at = Date.now()) {
      for (const user of [...open.keys(), ...firstRelayed.keys()]) close(user, at);
      seenDirect.clear();
    },
    entries() {
      return [...done, ...open.values()].map(entry => ({ ...entry })).sort((a, b) => b.start - a.start);
    },
  };
}

function relayClock(at) {
  return new Date(at).toLocaleTimeString(dateLocale(), { hour: "numeric", minute: "2-digit" });
}

function relayEntryWhen(entry) {
  const start = relayClock(entry.start);
  if (entry.end === null || entry.end === undefined) return t("ui.relay-log.since", { start });
  return t("ui.relay-log.from-to", { start, end: relayClock(entry.end) });
}

function connectionReportText({ view = null, reason = null, entries = [], at = Date.now(), app = "" } = {}) {
  const lines = [t("ui.relay-report.title"), t("ui.relay-report.made", { when: new Date(at).toLocaleString(dateLocale()) })];
  if (app) lines.push(app);
  lines.push("");
  if (view) {
    lines.push(t("ui.relay-report.test", { badge: view.badge, summary: view.summary }));
    lines.push(`${t("ui.direct-connections")}: ${view.direct}`);
    lines.push(`${t("ui.relay-round-trip")}: ${view.relay}`);
    if (reason) lines.push(`${t("ui.relay-why.label")}: ${relayReasonText(reason, "long")}`);
  } else {
    lines.push(t("ui.relay-report.no-test"));
  }
  lines.push("");
  lines.push(t("ui.relay-log.title"));
  if (!entries.length) lines.push(t("ui.relay-log.none"));
  for (const entry of entries) {
    lines.push(`- ${relayEntryWhen(entry)}, ${entry.name || t("ui.relay-log.someone")}: ${relayReasonText(entry.reason, "short")}`);
  }
  return lines.join("\n");
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    RELAY_SETTLE_MS, relayReason, ownNetworkReason, relayReasonText, createRelayLog, relayEntryWhen, connectionReportText,
  };
}
