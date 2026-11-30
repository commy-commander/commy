"use strict";

const STORE_CATEGORIES = ["moderation", "welcome", "fun", "music", "utilities"];

const STORE_BOTS = [
  { slug: "airlock", name: "Airlock", category: "moderation", ready: true, tint: "#e5534b", commands: ["warn", "timeout", "end-timeout", "kick", "ban", "unban", "case", "cases", "clean", "modlog"] },
  { slug: "hatch", name: "Hatch", category: "welcome", ready: true, tint: "#3fb68b", commands: ["welcome", "welcome-off", "welcome-test", "goodbye", "goodbye-off", "join-role"] },
  { slug: "patches", name: "Patches", category: "welcome", ready: true, tint: "#d68a2e", commands: ["patches", "patch", "patch-add", "patch-remove", "patch-board"] },
  { slug: "altitude", name: "Altitude", category: "fun", ready: true, tint: "#3d8bfd", commands: ["rank", "top", "level-reward", "level-reward-remove", "level-announce", "level-quiet"] },
  { slug: "supply-drop", name: "Supply Drop", category: "fun", ready: true, tint: "#c75bd6", commands: ["giveaway", "giveaways", "giveaway-end", "giveaway-reroll"] },
  { slug: "moonrock", name: "Moonrock", category: "fun", ready: true, tint: "#8a8fa3", commands: ["daily", "balance", "give", "flip", "dice", "richest", "grant"] },
  { slug: "telemetry", name: "Telemetry", category: "utilities", ready: true, tint: "#2aa7b8", commands: ["stats", "telemetry", "telemetry-off"] },
  { slug: "mission-control", name: "Mission Control", category: "utilities", ready: true, tint: "#5b6cff", commands: ["ticket", "claim", "ticket-add", "close", "tickets", "ticket-setup"] },
  { slug: "holo", name: "Holo", category: "fun", ready: true, tint: "#e0679b", commands: ["character-add", "character-picture", "characters", "say", "character-remove"] },
  { slug: "orbit-fm", name: "Orbit FM", category: "music", ready: true, tint: "#7a5cf0", commands: ["play", "radio", "queue", "np", "skip", "pause", "resume", "stop", "volume", "leave"] },
];

const LISTED_TINT = "#6b7a99";
const MAX_LISTED = 200;

function storeWebLink(raw) {
  try {
    const url = new URL(String(raw || "").trim());
    return url.protocol === "https:" && url.hostname && !url.username && !url.password ? url.href : null;
  } catch {
    return null;
  }
}

function storeSupport(raw) {
  const text = String(raw || "").trim();
  if (/^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/.test(text)) return { kind: "email", text };
  const link = storeWebLink(text);
  return link ? { kind: "link", text: link } : null;
}

function listedText(value, max) {
  return typeof value === "string" ? value.trim().slice(0, max) : "";
}

function listedStoreBots(list) {
  const taken = new Set(STORE_BOTS.flatMap(b => [b.slug, b.name.toLowerCase()]));
  const bots = [];
  for (const entry of Array.isArray(list) ? list.slice(0, MAX_LISTED) : []) {
    if (!entry || typeof entry !== "object") continue;
    const slug = listedText(entry.slug, 60);
    const name = listedText(entry.name, 32);
    if (!/^[a-z0-9-]+$/.test(slug) || !name || taken.has(slug) || taken.has(name.toLowerCase())) continue;
    taken.add(slug);
    taken.add(name.toLowerCase());
    bots.push({
      slug,
      name,
      category: STORE_CATEGORIES.includes(entry.category) ? entry.category : "utilities",
      ready: true,
      listed: true,
      tint: LISTED_TINT,
      maker: listedText(entry.maker, 60),
      tagline: listedText(entry.tagline, 80),
      about: listedText(entry.about, 600),
      needs: listedText(entry.needs, 160),
      commands: (Array.isArray(entry.commands) ? entry.commands : []).filter(c => typeof c === "string" && /^[a-z0-9-]{1,32}$/.test(c)).slice(0, 25),
      support: storeSupport(entry.support),
      privacy: storeWebLink(entry.privacy),
      picture: storeWebLink(entry.picture),
      user: typeof entry.user === "string" ? entry.user : null,
    });
  }
  return bots;
}

function storeBots(category = null, listed = []) {
  const crew = (category ? STORE_BOTS.filter(b => b.category === category) : STORE_BOTS.slice()).sort((a, b) => Number(b.ready) - Number(a.ready));
  const others = (category ? listed.filter(b => b.category === category) : listed.slice()).sort((a, b) => a.name.localeCompare(b.name));
  const ready = crew.filter(b => b.ready);
  return [...ready, ...others, ...crew.filter(b => !b.ready)];
}

function storeBot(slug, listed = []) {
  return STORE_BOTS.find(b => b.slug === slug) || listed.find(b => b.slug === slug) || null;
}

function storeAvatar(bot) {
  if (bot.listed) return bot.picture || "images/bots/listed.svg";
  return `images/bots/${bot.slug}.svg`;
}

function storeMadeBy(bot) {
  return bot.listed ? t("store.made-by-name", { name: bot.maker || bot.name }) : t("store.made-by");
}

function storeText(bot, part) {
  if (bot.listed) return bot[part] || "";
  return t(`store.${bot.slug}.${part}`);
}

function storeCategoryName(category) {
  return t(`store.cat.${category}`);
}

function storeRosterUser(roster, bot) {
  if (bot.listed) return bot.user;
  const entry = ((roster && roster.bots) || []).find(b => b.slug === bot.slug || String(b.name || "").toLowerCase() === bot.name.toLowerCase());
  return entry && entry.user ? entry.user : null;
}

function storeServerChoices(servers, botUser) {
  return (servers || [])
    .filter(s => s && !s.group)
    .map(s => ({
      id: s.id,
      name: s.name,
      can: Boolean(s.can_manage_server),
      here: Boolean(botUser) && (s.members || []).some(m => m.id === botUser),
    }))
    .sort((a, b) => Number(b.can && !b.here) - Number(a.can && !a.here) || a.name.localeCompare(b.name));
}

function storeChoiceLabel(choice) {
  if (choice.here) return t("store.server-here", { name: choice.name });
  if (!choice.can) return t("store.server-cant", { name: choice.name });
  return choice.name;
}

function storeQuote(text) {
  return /^[A-Za-z0-9._-]+$/.test(text) ? text : `"${text}"`;
}

function storeSelfCommands(bot, invite) {
  const data = `--data ./${bot.slug}`;
  return {
    create: `commy-crew ${data} init ${storeQuote(bot.name)}`,
    join: `commy-crew ${data} join ${invite || "INVITE-CODE"}`,
    run: `commy-crew ${data} run`,
  };
}

function storeAddOutcome(bot, serverName, reply) {
  const status = reply && reply.status;
  if (status === "already") return t("store.already", { name: bot.name, server: serverName });
  return t("store.joining", { name: bot.name, server: serverName });
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    STORE_CATEGORIES,
    STORE_BOTS,
    storeBots,
    storeBot,
    storeAvatar,
    storeMadeBy,
    storeSupport,
    storeWebLink,
    listedStoreBots,
    storeText,
    storeCategoryName,
    storeRosterUser,
    storeServerChoices,
    storeChoiceLabel,
    storeSelfCommands,
    storeAddOutcome,
  };
}
