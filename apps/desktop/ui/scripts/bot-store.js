"use strict";

const STORE_CATEGORIES = ["moderation", "welcome", "fun", "music", "utilities"];

const STORE_BOTS = [
  { slug: "airlock", name: "Airlock", category: "moderation", ready: true, tint: "#e5534b", perms: ["manage_messages", "time_out_members", "kick_members", "ban_members"], commands: ["warn", "timeout", "end-timeout", "kick", "ban", "unban", "case", "cases", "clean", "modlog"] },
  { slug: "hatch", name: "Hatch", category: "welcome", ready: true, tint: "#3fb68b", perms: ["manage_roles"], commands: ["welcome", "welcome-off", "welcome-test", "goodbye", "goodbye-off", "join-role"] },
  { slug: "patches", name: "Patches", category: "welcome", ready: true, tint: "#d68a2e", perms: ["manage_roles"], commands: ["patches", "patch", "patch-add", "patch-remove", "patch-board"] },
  { slug: "altitude", name: "Altitude", category: "fun", ready: true, tint: "#3d8bfd", perms: ["manage_roles"], commands: ["rank", "top", "level-reward", "level-reward-remove", "level-announce", "level-quiet"] },
  { slug: "supply-drop", name: "Supply Drop", category: "fun", ready: true, tint: "#c75bd6", perms: [], commands: ["giveaway", "giveaways", "giveaway-end", "giveaway-reroll"] },
  { slug: "moonrock", name: "Moonrock", category: "fun", ready: true, tint: "#8a8fa3", perms: [], commands: ["daily", "balance", "give", "flip", "dice", "richest", "grant"] },
  { slug: "telemetry", name: "Telemetry", category: "utilities", ready: true, tint: "#2aa7b8", perms: [], commands: ["stats", "telemetry", "telemetry-off"] },
  { slug: "mission-control", name: "Mission Control", category: "utilities", ready: true, tint: "#5b6cff", perms: ["manage_channels", "manage_roles"], commands: ["ticket", "claim", "ticket-add", "close", "tickets", "ticket-setup"] },
  { slug: "holo", name: "Holo", category: "fun", ready: true, tint: "#e0679b", perms: ["attach_files", "manage_messages"], commands: ["character-add", "character-picture", "characters", "say", "character-remove"] },
  { slug: "orbit-fm", name: "Orbit FM", category: "music", ready: true, tint: "#7a5cf0", perms: [], voice: true, commands: ["play", "radio", "queue", "np", "skip", "pause", "resume", "stop", "volume", "leave"] },
];

const STORE_ADDONS = [
  { slug: "spotify", name: "Spotify", category: "music", tint: "#2fd06a" },
  { slug: "cosmo", name: "Cosmo", category: "fun", tint: "#ff8a3d", pet: true },
];
const ADDON_FILTER = "addons";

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
      keeps: listedText(entry.keeps, 300),
      privacy: storeWebLink(entry.privacy),
      picture: storeWebLink(entry.picture),
      user: typeof entry.user === "string" ? entry.user : null,
      key: storeBotKey(entry.key),
    });
  }
  return bots;
}

function storeAddon(entry) {
  return { ready: true, commands: [], perms: [], ...entry, addon: true };
}

function storeBots(category = null, listed = [], addons = STORE_ADDONS) {
  const extras = addons.map(storeAddon).sort((a, b) => a.name.localeCompare(b.name));
  if (category === ADDON_FILTER) return extras;
  const crew = (category ? STORE_BOTS.filter(b => b.category === category) : STORE_BOTS.slice()).sort((a, b) => Number(b.ready) - Number(a.ready));
  const others = (category ? listed.filter(b => b.category === category) : listed.slice()).sort((a, b) => a.name.localeCompare(b.name));
  const ready = crew.filter(b => b.ready);
  return [...ready, ...extras.filter(a => !category || a.category === category), ...others, ...crew.filter(b => !b.ready)];
}

function storeBot(slug, listed = [], addons = STORE_ADDONS) {
  const addon = addons.find(a => a.slug === slug);
  return STORE_BOTS.find(b => b.slug === slug) || (addon ? storeAddon(addon) : null) || listed.find(b => b.slug === slug) || null;
}

function storeFilters(addons = STORE_ADDONS) {
  return [null, ...STORE_CATEGORIES, ...(addons.length ? [ADDON_FILTER] : [])];
}

function storeAvatar(bot) {
  if (bot.addon) return `images/addons/${bot.slug}.svg`;
  if (bot.listed) return bot.picture || "images/bots/listed.svg";
  return `images/bots/${bot.slug}.svg`;
}

function addonOn(server, slug) {
  return Boolean(server && Array.isArray(server.addons) && server.addons.includes(slug));
}

function storeAddonChoices(servers, slug) {
  return (servers || [])
    .filter(s => s && !s.group)
    .map(s => ({ id: s.id, name: s.name, can: Boolean(s.can_add_bots ?? s.can_manage_server), on: addonOn(s, slug) }))
    .sort((a, b) => Number(b.can) - Number(a.can) || a.name.localeCompare(b.name));
}

function storePetChoices(servers) {
  return (servers || [])
    .filter(s => s && !s.group)
    .map(s => ({ id: s.id, name: s.name, can: Boolean(s.can_manage_server), on: Boolean(s.pet), pet: s.pet ? s.pet.name : "" }))
    .sort((a, b) => Number(b.can) - Number(a.can) || a.name.localeCompare(b.name));
}

function storePetChoiceLabel(choice) {
  if (!choice.can) return t("store.pet-cant", { name: choice.name });
  return choice.on ? t("store.pet-here", { name: choice.name, pet: choice.pet }) : choice.name;
}

function storeAddonChoiceLabel(choice) {
  if (!choice.can) return t("store.server-cant", { name: choice.name });
  return choice.on ? t("store.addon-server-on", { name: choice.name }) : choice.name;
}

function storeAddonOutcome(addon, serverName, on) {
  return on ? t("store.addon-now-on", { name: addon.name, server: serverName }) : t("store.addon-now-off", { name: addon.name, server: serverName });
}

function storeAddonLine(addon, part, vars) {
  if (!addon || !addon.addon || addon.listed) return "";
  const key = `store.${addon.slug}.${part}`;
  const text = t(key, vars);
  return text === key ? "" : text;
}

function storeAddonSteps(addon) {
  return storeAddonLine(addon, "how").split("\n").map(step => step.trim()).filter(Boolean);
}

function storeAddonTry(addon, choice, voiceServerId, busy = false) {
  const label = choice && choice.on ? storeAddonLine(addon, "try") : "";
  if (!label) return { label: "", hint: "" };
  if (!voiceServerId || voiceServerId !== choice.id) return { label: "", hint: storeAddonLine(addon, "try-hint", { server: choice.name }) };
  return busy ? { label: "", hint: storeAddonLine(addon, "try-busy") } : { label, hint: "" };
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

function storeByLine(bot) {
  return bot.listed ? t("store.by-name", { name: bot.maker || bot.name }) : t("store.by-commy");
}

function storeCardCategory(bot) {
  const category = storeCategoryName(bot.category);
  return bot.addon ? t("store.addon-in", { category, lower: category.toLocaleLowerCase(currentLanguageCode()) }) : category;
}

function storeCardNote(bot) {
  if (!bot.ready) return t("store.soon");
  if (bot.addon) return t("store.addon");
  const count = bot.commands.length;
  if (!count) return "";
  return count === 1 ? t("store.commands-one") : t("store.commands-many", { n: count });
}

function storeSearchText(text) {
  return String(text || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/\s+/g, " ").trim().toLowerCase();
}

function storeSearchWords(bot) {
  return storeSearchText([
    bot.name,
    storeText(bot, "tagline"),
    storeText(bot, "about"),
    storeCardCategory(bot),
    bot.addon ? t("store.addon") : "",
    bot.listed ? bot.maker : "Commy",
    bot.commands.map(name => `/${name}`).join(" "),
  ].join(" "));
}

function storeSearch(bots, q) {
  const words = storeSearchText(q).split(" ").filter(Boolean);
  if (!words.length) return bots;
  return bots.filter(bot => {
    const text = storeSearchWords(bot);
    return words.every(word => text.includes(word));
  });
}

function storeResultsLine(count, q) {
  const shown = String(q || "").replace(/\s+/g, " ").trim();
  if (!shown || !count) return "";
  return count === 1 ? t("store.results-one", { q: shown }) : t("store.results-many", { n: count, q: shown });
}

function storeBotKey(key) {
  return typeof key === "string" && /^[0-9a-f]{64}$/.test(key) ? key : null;
}

function storeRosterKey(roster, bot) {
  if (bot.listed) return storeBotKey(bot.key);
  const entry = ((roster && roster.bots) || []).find(b => b.slug === bot.slug || String(b.name || "").toLowerCase() === bot.name.toLowerCase());
  return entry ? storeBotKey(entry.key) : null;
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
      can: Boolean(s.can_add_bots ?? s.can_manage_server),
      here: Boolean(botUser) && (s.members || []).some(m => m.id === botUser),
    }))
    .sort((a, b) => Number(b.can && !b.here) - Number(a.can && !a.here) || a.name.localeCompare(b.name));
}

function storeAddable(choice) {
  return choice.can && !choice.here;
}

function storePreferredChoice(choices, currentId, usable = storeAddable) {
  const open = choices.filter(usable);
  return open.find(c => c.id === currentId) || open[0] || null;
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

function storeChannelChoices(view) {
  const channels = ((view && view.channels) || []).filter(c => c && c.id && c.kind !== "drive");
  const top = channels.filter(c => !c.parent || !channels.some(p => p.id === c.parent)).sort((a, b) => a.position - b.position);
  const out = [];
  for (const channel of top) {
    out.push({ id: channel.id, name: channel.name, kind: channel.kind, inside: false });
    if (channel.kind !== "category") continue;
    for (const child of channels.filter(c => c.parent === channel.id).sort((a, b) => a.position - b.position)) {
      out.push({ id: child.id, name: child.name, kind: child.kind, inside: true, parent: channel.id });
    }
  }
  return out;
}

function storeVoicePicked(choices, picked) {
  const ids = new Set(picked || []);
  return (choices || []).some(c => (c.kind === "voice" || c.kind === "stage") && (ids.has(c.id) || (c.parent && ids.has(c.parent))));
}

function storeScopePlan({ bot, botUser, run, where, picked, choices, canManageRoles }) {
  if (!bot || !botUser || run === "self") return { scope: false, channels: [], role: null, error: null };
  const channels = where === "some" ? [...new Set(picked || [])] : [];
  if (where === "some" && !channels.length) return { scope: false, channels, role: null, error: t("store.where-pick") };
  if (where === "some" && bot.voice && !storeVoicePicked(choices, channels)) return { scope: false, channels, role: null, error: t("store.where-voice", { name: bot.name }) };
  const wanted = Array.isArray(bot.perms) ? bot.perms : [];
  const role = wanted.length && canManageRoles ? wanted : null;
  return { scope: Boolean(channels.length || role), channels, role, error: null };
}

function storeRoleNote(bot, canManageRoles) {
  const wanted = Array.isArray(bot && bot.perms) ? bot.perms : [];
  if (!wanted.length) return "";
  return canManageRoles ? t("store.role-made", { name: bot.name }) : t("store.role-ask", { name: bot.name });
}

function storeAskToJoin({ view, bot, botUser, run }) {
  if (!view || !view.join_approval || !bot) return { block: "", note: "" };
  if (run === "self") return { block: t("store.ask-self"), note: "" };
  if (!botUser) return { block: t("store.ask-unknown"), note: "" };
  if (!view.can_answer_joins) return { block: t("store.ask-need"), note: "" };
  return { block: "", note: t("store.ask-lets-in", { name: bot.name }) };
}

function storeFacts({ bot, run, where }) {
  if (!bot || bot.addon) return [];
  const limited = where === "some" && run !== "self";
  const maker = bot.maker || bot.name;
  const facts = [];
  if (run === "self") facts.push(t("store.fact-run-self"));
  else facts.push(bot.listed ? t("store.fact-run-maker", { name: maker }) : t("store.fact-run-commy"));
  if (!limited) facts.push(t("store.fact-reads-all"));
  else facts.push(t("store.fact-reads-some"), t("store.fact-limit-keys"), t("store.fact-limit-older"));
  facts.push(t("store.fact-private"));
  facts.push(t("store.fact-dms"));
  if (bot.listed) {
    facts.push(bot.keeps ? t("store.fact-keeps-maker", { name: maker, text: bot.keeps }) : t("store.fact-keeps-unknown", { name: maker }));
    return facts;
  }
  facts.push(t("store.fact-keeps-day"));
  facts.push(t(`store.${bot.slug}.keeps`));
  facts.push(t("store.fact-removed"));
  return facts;
}

const STORE_JOIN_SLOW_MS = 90000;
const STORE_JOIN_GIVE_UP_MS = 180000;

function storeJoinStage({ joined, startedAt, now }) {
  if (joined) return "joined";
  const waited = now - startedAt;
  if (waited >= STORE_JOIN_GIVE_UP_MS) return "stalled";
  return waited > STORE_JOIN_SLOW_MS ? "slow" : "joining";
}

function storeJoinSteps(stage, serverName) {
  const joined = stage === "joined";
  const middle = joined ? "done" : stage === "stalled" ? "stuck" : "now";
  return [
    { label: t("store.join-sent"), state: "done" },
    { label: t("store.join-connecting", { server: serverName }), state: middle },
    { label: t("store.join-ready"), state: joined ? "done" : "todo" },
  ];
}

function storeJoinTitle(stage, bot, serverName) {
  if (stage === "stalled") return t("store.join-stalled-title", { name: bot.name, server: serverName });
  return stage === "joined" ? t("store.joined-title", { name: bot.name, server: serverName }) : t("store.join-title", { name: bot.name, server: serverName });
}

function storeJoinNote(stage, serverName, bot) {
  if (stage === "joined") return t("store.joined-note");
  if (stage === "stalled") {
    return bot && bot.listed
      ? t("store.join-stalled-maker", { name: bot.name, maker: bot.maker || bot.name })
      : t("store.join-stalled", { name: bot ? bot.name : "", server: serverName });
  }
  if (stage === "slow") return t("store.join-slow", { server: serverName });
  return t("store.join-wait");
}

function storeBanned({ view, bot, botUser, run }) {
  if (!view || !bot || !botUser || run === "self") return "";
  const banned = (view.banned || []).some(ban => ban && ban.id === botUser);
  return banned ? t("store.add-banned", { name: bot.name, server: view.name }) : "";
}

const STORE_ADD_ERRORS = [
  ["the request is too old", "store.err-clock"],
  ["that invite code doesn't work", "store.err-invite"],
  ["no bot by that name", "store.err-missing"],
  ["too many bots", "store.err-busy"],
  ["too many requests", "store.err-busy"],
  ["isn't answering right now", "store.err-down"],
  ["couldn't reach the store", "store.err-offline"],
  ["did not answer", "store.err-maker-down"],
  ["locked invite", "store.err-old-bot"],
  ["not locked for the bot", "store.err-old-bot"],
  ["can't open that request", "store.err-old-bot"],
  ["still syncing", "store.err-syncing"],
];

function storeAddError(error, bot) {
  const text = String(error || "");
  const lower = text.toLowerCase();
  const known = STORE_ADD_ERRORS.find(([part]) => lower.includes(part));
  if (!known) return text || t("store.err-other");
  const name = bot ? bot.name : "";
  return t(known[1], { name, maker: (bot && bot.maker) || name });
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    STORE_JOIN_SLOW_MS,
    STORE_JOIN_GIVE_UP_MS,
    storeBanned,
    storeAddError,
    storeJoinStage,
    storeJoinSteps,
    storeJoinTitle,
    storeJoinNote,
    STORE_ADDONS,
    ADDON_FILTER,
    storeFilters,
    addonOn,
    storeAddonChoices,
    storeAddonChoiceLabel,
    storePetChoices,
    storePetChoiceLabel,
    storeAddonOutcome,
    storeAddonLine,
    storeAddonSteps,
    storeAddonTry,
    storeChannelChoices,
    storeScopePlan,
    storeVoicePicked,
    storeRoleNote,
    storeAskToJoin,
    storeFacts,
    storeByLine,
    storeCardCategory,
    storeCardNote,
    storeSearch,
    storeResultsLine,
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
    storeRosterKey,
    storeServerChoices,
    storePreferredChoice,
    storeChoiceLabel,
    storeSelfCommands,
  };
}
