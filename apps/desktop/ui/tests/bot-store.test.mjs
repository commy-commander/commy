import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const {
  STORE_CATEGORIES, STORE_BOTS, storeAvatar, storeBots, storeBot, storeText, storeRosterUser, storeRosterKey, storeServerChoices, storePreferredChoice, storeChoiceLabel, storeSelfCommands, storeJoinStage, storeJoinSteps, storeJoinTitle, storeJoinNote, STORE_JOIN_SLOW_MS, STORE_ADDONS, ADDON_FILTER, storeFilters, addonOn, storeAddonChoices, storeAddonChoiceLabel, storePetChoices, storePetChoiceLabel, storeAddonOutcome, storeAddonLine, storeAddonSteps, storeAddonTry, storeChannelChoices, storeScopePlan, storeVoicePicked, storeRoleNote, storeAskToJoin, storeFacts, STORE_JOIN_GIVE_UP_MS, storeBanned, storeAddError,
  listedStoreBots, storeMadeBy, storeSupport, storeWebLink, storeByLine, storeCardCategory, storeCardNote, storeSearch, storeResultsLine,
} = require("../scripts/bot-store.js");
const english = require("../scripts/locales/en.js");
const spanish = require("../scripts/locales/es.js");

const repo = join(import.meta.dirname, "..", "..", "..", "..");
const crewReadme = readFileSync(join(repo, "crates", "commy-crew", "README.md"), "utf8");
const crewSource = name => readFileSync(join(repo, "crates", "commy-crew", "src", `${name}.rs`), "utf8");

test("the store lists the ten crew bots, each in a known category", () => {
  assert.equal(STORE_BOTS.length, 10);
  assert.equal(new Set(STORE_BOTS.map(b => b.slug)).size, 10);
  for (const bot of STORE_BOTS) assert.ok(STORE_CATEGORIES.includes(bot.category), bot.slug);
  assert.deepEqual(STORE_BOTS.filter(b => !b.ready).map(b => b.name), []);
});

test("every bot that is ready runs in the crew service under the same name", () => {
  const crew = crewSource("lib");
  for (const bot of STORE_BOTS.filter(b => b.ready)) {
    const module = bot.slug.replace(/-/g, "_");
    assert.ok(crew.includes(`${module}::NAME`), `${bot.name} is not in the crew`);
    assert.ok(crewSource(module).includes(`pub const NAME: &str = "${bot.name}";`), `${bot.name} has another name in the crew`);
  }
});

test("the commands shown for a bot are the ones its section of the crew guide lists", () => {
  for (const bot of STORE_BOTS.filter(b => b.ready)) {
    const section = crewReadme.split(/^## /m).find(part => part.startsWith(`${bot.name}\n`));
    assert.ok(section, `no guide section for ${bot.name}`);
    const listed = [...section.matchAll(/^\| `\/([a-z-]+)/gm)].map(m => m[1]);
    assert.deepEqual(bot.commands, listed, bot.name);
  }
});

test("every bot has its words in each language, and the ready ones say what role they need", () => {
  for (const bot of STORE_BOTS) {
    const parts = bot.ready ? ["tagline", "about", "needs", "keeps"] : ["tagline", "about"];
    for (const part of parts) {
      const key = `store.${bot.slug}.${part}`;
      assert.ok(english[key], `missing English ${key}`);
      assert.ok(spanish[key], `missing Spanish ${key}`);
    }
  }
  for (const category of STORE_CATEGORIES) assert.ok(english[`store.cat.${category}`]);
  assert.match(storeText(storeBot("airlock"), "needs"), /Ban Members/);
});

test("ready bots come first, and a category shows only its bots", () => {
  const all = storeBots();
  assert.ok(all.every((b, i) => i === 0 || Number(all[i - 1].ready) >= Number(b.ready)));
  assert.deepEqual(storeBots("welcome").map(b => b.name), ["Hatch", "Patches"]);
  assert.deepEqual(storeBots("music").map(b => b.name), ["Orbit FM", "Spotify"]);
  assert.equal(storeBot("nope"), null);
});

test("the server picker offers servers you may add bots to and marks the ones the bot is already in", () => {
  const servers = [
    { id: "s1", name: "Zeta", can_manage_server: true, members: [{ id: "u1" }] },
    { id: "s2", name: "Alpha", can_manage_server: false, members: [] },
    { id: "s3", name: "Mid", can_manage_server: true, members: [{ id: "bot-hatch" }] },
    { id: "s4", name: "Chat", group: true, can_manage_server: true, members: [] },
    { id: "s5", name: "Helpers", can_manage_server: false, can_add_bots: true, members: [] },
  ];
  const roster = { available: true, bots: [{ name: "Hatch", slug: "hatch", user: "bot-hatch" }] };
  const user = storeRosterUser(roster, storeBot("hatch"));
  assert.equal(user, "bot-hatch");
  assert.equal(storeRosterUser(roster, storeBot("airlock")), null);
  const choices = storeServerChoices(servers, user);
  assert.deepEqual(choices.map(c => c.id), ["s5", "s1", "s2", "s3"]);
  assert.deepEqual(choices.map(storeChoiceLabel), ["Helpers", "Zeta", "Alpha (needs Add Bots)", "Mid (already added)"]);
  assert.equal(storeServerChoices(servers, null).find(c => c.id === "s3").here, false);
});

test("the server picker opens on the server you have open when the bot can join it", () => {
  const servers = [
    { id: "a", name: "Alpha", can_manage_server: true, members: [] },
    { id: "n", name: "Reach 12121200 2", can_manage_server: true, members: [] },
    { id: "h", name: "Home", can_manage_server: true, members: [{ id: "bot" }] },
    { id: "v", name: "Visitors", can_manage_server: false, members: [] },
  ];
  const choices = storeServerChoices(servers, "bot");
  assert.equal(storePreferredChoice(choices, "n").id, "n");
  assert.equal(storePreferredChoice(choices, "h").id, "a", "a server the bot is already in falls back to the first open one");
  assert.equal(storePreferredChoice(choices, "v").id, "a", "a server you can't add bots to falls back to the first open one");
  assert.equal(storePreferredChoice(choices, null).id, "a");
  assert.equal(storePreferredChoice(storeServerChoices([servers[3]], "bot"), "v"), null);
  const addons = storeAddonChoices(servers, "tuner");
  assert.equal(storePreferredChoice(addons, "h", c => c.can).id, "h", "add-ons only need the permission");
});

test("running it yourself gives the crew commands with a folder per bot", () => {
  assert.deepEqual(storeSelfCommands(storeBot("supply-drop"), "commyABC"), {
    create: 'commy-crew --data ./supply-drop init "Supply Drop"',
    join: "commy-crew --data ./supply-drop join commyABC",
    run: "commy-crew --data ./supply-drop run",
  });
  assert.match(storeSelfCommands(storeBot("airlock"), "").create, / init Airlock$/);
  assert.match(storeSelfCommands(storeBot("airlock"), "").join, /INVITE-CODE$/);
});

test("the join card walks from sent to ready, and says so when it is slow", () => {
  const airlock = storeBot("airlock");
  assert.equal(storeJoinStage({ joined: false, startedAt: 0, now: 1000 }), "joining");
  assert.equal(storeJoinStage({ joined: false, startedAt: 0, now: STORE_JOIN_SLOW_MS + 1 }), "slow");
  assert.equal(storeJoinStage({ joined: true, startedAt: 0, now: STORE_JOIN_SLOW_MS + 1 }), "joined");
  assert.deepEqual(storeJoinSteps("joining", "Base").map(s => s.state), ["done", "now", "todo"]);
  assert.deepEqual(storeJoinSteps("slow", "Base").map(s => s.state), ["done", "now", "todo"]);
  assert.deepEqual(storeJoinSteps("joined", "Base").map(s => s.state), ["done", "done", "done"]);
  assert.equal(storeJoinSteps("joining", "Base")[1].label, "Connecting to Base");
  assert.equal(storeJoinTitle("joining", airlock, "Base"), "Airlock is joining Base");
  assert.equal(storeJoinTitle("joined", airlock, "Base"), "Airlock joined Base");
  assert.match(storeJoinNote("slow", "Base"), /a device that's in Base/);
  assert.notEqual(storeJoinNote("joining", "Base"), storeJoinNote("joined", "Base"));
});

test("every bot has its own picture, and the crew bots wear the same one in servers", () => {
  for (const bot of STORE_BOTS) {
    const picture = join(import.meta.dirname, "..", storeAvatar(bot));
    assert.ok(existsSync(picture), `no picture for ${bot.name}`);
    assert.match(readFileSync(picture, "utf8"), /^<svg /);
    if (bot.ready) assert.ok(existsSync(join(repo, "crates", "commy-crew", "avatars", `${bot.slug}.png`)), `${bot.name} has no picture to wear`);
  }
});

const listing = (extra = {}) => ({
  slug: "stellar",
  name: "Stellar",
  maker: "Night Sky Club",
  tagline: "Tonight's sky.",
  about: "Posts what you can see tonight.",
  category: "fun",
  commands: ["sky", "planet"],
  needs: null,
  support: "help@example.org",
  privacy: "https://example.org/privacy",
  user: "bot-stellar",
  picture: "https://commy.chat/api/auth/commy/bot-list/picture?slug=stellar&v=ab12",
  ...extra,
});

test("bots from other developers show with their own words, maker and picture", () => {
  const [stellar] = listedStoreBots([listing()]);
  assert.equal(stellar.listed, true);
  assert.equal(storeText(stellar, "tagline"), "Tonight's sky.");
  assert.equal(storeText(stellar, "needs"), "");
  assert.equal(storeMadeBy(stellar), "Made by Night Sky Club");
  assert.equal(storeMadeBy(storeBot("airlock")), "Made by Commy");
  assert.equal(storeAvatar(stellar), "https://commy.chat/api/auth/commy/bot-list/picture?slug=stellar&v=ab12");
  assert.equal(storeAvatar(listedStoreBots([listing({ picture: null })])[0]), "images/bots/listed.svg");
  assert.ok(existsSync(join(import.meta.dirname, "..", "images", "bots", "listed.svg")));
  assert.deepEqual(stellar.support, { kind: "email", text: "help@example.org" });
  assert.equal(storeRosterUser({ bots: [] }, stellar), "bot-stellar");
});

test("a listing can't pass as a crew bot, and odd fields are dropped", () => {
  const bots = listedStoreBots([
    listing({ slug: "airlock", name: "Airlock" }),
    listing({ slug: "orbit", name: "orbit fm" }),
    listing({ slug: "Bad Slug" }),
    listing({ slug: "stellar" }),
    listing({ slug: "stellar", name: "Stellar Two" }),
    listing({ slug: "odd", name: "Odd", category: "spam", commands: ["ok", "Not OK", 5], privacy: "javascript:alert(1)", picture: "http://plain.example/p.png", support: "ftp://example.org" }),
    null,
    "text",
  ]);
  assert.deepEqual(bots.map(b => b.slug), ["stellar", "odd"]);
  const odd = bots[1];
  assert.equal(odd.category, "utilities");
  assert.deepEqual(odd.commands, ["ok"]);
  assert.equal(odd.privacy, null);
  assert.equal(odd.picture, null);
  assert.equal(odd.support, null);
  assert.deepEqual(listedStoreBots("nope"), []);
});

test("support is an email to copy or a web page to open", () => {
  assert.deepEqual(storeSupport(" https://example.org/help "), { kind: "link", text: "https://example.org/help" });
  assert.equal(storeSupport("not an address"), null);
  assert.equal(storeWebLink("https://user:pw@example.org/"), null);
});

test("developer bots sit after the ready crew bots, and their category filters them too", () => {
  const listed = listedStoreBots([listing(), listing({ slug: "beacon", name: "Beacon", category: "utilities" })]);
  const all = storeBots(null, listed);
  assert.deepEqual(all.slice(-2).map(b => b.name), ["Beacon", "Stellar"]);
  assert.deepEqual(storeBots("utilities", listed).map(b => b.name), ["Telemetry", "Mission Control", "Beacon"]);
  assert.equal(storeBot("stellar", listed).name, "Stellar");
  assert.equal(storeBot("stellar"), null);
});

test("the channel picker lists categories with their channels under them", () => {
  const view = { channels: [
    { id: "c2", name: "music", kind: "category", parent: null, position: 2 },
    { id: "t1", name: "general", kind: "text", parent: null, position: 0 },
    { id: "v1", name: "Lounge", kind: "voice", parent: "c2", position: 1 },
    { id: "t2", name: "requests", kind: "text", parent: "c2", position: 0 },
    { id: "d1", name: "files", kind: "drive", parent: null, position: 1 },
  ] };
  assert.deepEqual(storeChannelChoices(view).map(c => [c.id, c.inside]), [["t1", false], ["c2", false], ["t2", true], ["v1", true]]);
  assert.deepEqual(storeChannelChoices(null), []);
});

test("adding a bot plans its channels and a role only when it can", () => {
  const airlock = storeBot("airlock");
  const fm = storeBot("orbit-fm");
  const base = { botUser: "u-bot", run: "commy", where: "all", picked: [], canManageRoles: true };
  assert.deepEqual(storeScopePlan({ ...base, bot: fm }), { scope: false, channels: [], role: null, error: null }, "every channel and no role needed: nothing to set");
  const choices = storeChannelChoices({ channels: [
    { id: "t1", name: "general", kind: "text", parent: null, position: 0 },
    { id: "c2", name: "music", kind: "category", parent: null, position: 1 },
    { id: "v1", name: "Lounge", kind: "voice", parent: "c2", position: 0 },
    { id: "t2", name: "requests", kind: "text", parent: "c2", position: 1 },
  ] });
  assert.deepEqual(storeScopePlan({ ...base, bot: fm, where: "some", picked: ["v1", "v1", "t2"], choices }).channels, ["v1", "t2"]);
  assert.match(storeScopePlan({ ...base, bot: fm, where: "some", picked: [] }).error, /at least one channel/);
  assert.match(storeScopePlan({ ...base, bot: fm, where: "some", picked: ["t1", "t2"], choices }).error, /Orbit FM plays in voice channels/, "a music bot with only text channels would have nowhere to play");
  assert.equal(storeScopePlan({ ...base, bot: fm, where: "some", picked: ["t1", "c2"], choices }).error, null, "a picked category counts its voice channels");
  assert.equal(storeScopePlan({ ...base, bot: airlock, where: "some", picked: ["t1"], choices }).error, null, "only voice bots need a voice channel");
  assert.equal(storeVoicePicked(choices, ["v1"]), true);
  assert.equal(storeVoicePicked(choices, []), false);
  assert.deepEqual(storeScopePlan({ ...base, bot: airlock }).role, ["manage_messages", "time_out_members", "kick_members", "ban_members"]);
  assert.equal(storeScopePlan({ ...base, bot: airlock, canManageRoles: false }).role, null);
  assert.equal(storeScopePlan({ ...base, bot: airlock, run: "self" }).scope, false, "a bot you run yourself has no id yet");
  assert.equal(storeScopePlan({ ...base, bot: airlock, botUser: null }).scope, false);
  assert.equal(storeRoleNote(fm, true), "");
  assert.match(storeRoleNote(airlock, true), /a role called Airlock/);
  assert.match(storeRoleNote(airlock, false), /Manage Roles/);
  assert.ok(STORE_BOTS.every(b => Array.isArray(b.perms)), "every Commy bot says what its role needs");
});

test("add-ons sit in the Store beside bots, with their own filter once one is listed", () => {
  const tuner = { slug: "tuner", name: "Tuner", category: "music", tint: "#2fd06a" };
  assert.deepEqual(STORE_ADDONS.filter(a => !/^[a-z0-9]+(-[a-z0-9]+)*$/.test(a.slug) || !STORE_CATEGORIES.includes(a.category)), [], "every listed add-on has a plain slug and a known category");
  assert.deepEqual(storeFilters([]), [null, ...STORE_CATEGORIES], "no add-ons, no filter");
  assert.deepEqual(storeFilters([tuner]).slice(-1), [ADDON_FILTER]);
  assert.deepEqual(storeBots("music", [], [tuner]).map(b => b.name), ["Orbit FM", "Tuner"]);
  assert.deepEqual(storeBots(ADDON_FILTER, [], [tuner]).map(b => b.name), ["Tuner"]);
  assert.deepEqual(storeBots("fun", [], [tuner]).filter(b => b.addon), []);
  const found = storeBot("tuner", [], [tuner]);
  assert.equal(found.addon, true);
  assert.equal(found.ready, true);
  assert.deepEqual(found.commands, []);
  assert.equal(storeAvatar(found), "images/addons/tuner.svg");
  assert.equal(storeMadeBy(found), "Made by Commy");
  assert.equal(storeBot("airlock", [], [{ ...tuner, slug: "airlock" }]).addon, undefined, "a bot's slug is never taken over by an add-on");
});

test("an add-on is on per server, and only where you may change it", () => {
  const servers = [
    { id: "s1", name: "Base", can_add_bots: true, addons: ["tuner"] },
    { id: "s2", name: "Annex", can_add_bots: true, addons: [] },
    { id: "s3", name: "Visitors", can_add_bots: false },
    { id: "g1", name: "Group", group: true, can_add_bots: true },
  ];
  assert.equal(addonOn(servers[0], "tuner"), true);
  assert.equal(addonOn(servers[1], "tuner"), false);
  assert.equal(addonOn(servers[2], "tuner"), false, "an older view with no list reads as off");
  assert.equal(addonOn(null, "tuner"), false);
  const choices = storeAddonChoices(servers, "tuner");
  assert.deepEqual(choices.map(c => [c.id, c.can, c.on]), [["s2", true, false], ["s1", true, true], ["s3", false, false]]);
  assert.equal(storeAddonChoiceLabel(choices[0]), "Annex");
  assert.equal(storeAddonChoiceLabel(choices[1]), "Base (on)");
  assert.equal(storeAddonChoiceLabel(choices[2]), "Visitors (needs Add Bots)");
  assert.equal(storeAddonOutcome({ name: "Tuner" }, "Base", true), "Tuner is on in Base.");
  assert.equal(storeAddonOutcome({ name: "Tuner" }, "Base", false), "Tuner is off in Base.");
});

test("Spotify is listed as an add-on under Music with its own picture and texts", () => {
  const spotify = storeBot("spotify");
  assert.equal(spotify.addon, true);
  assert.equal(spotify.category, "music");
  assert.equal(storeAvatar(spotify), "images/addons/spotify.svg");
  assert.deepEqual(storeBots(ADDON_FILTER).map(b => b.name), ["Cosmo", "Spotify"]);
  assert.match(storeText(spotify, "about"), /not by Spotify/);
  assert.match(storeText(spotify, "needs"), /Premium/);
});

test("Cosmo is listed as an add-on, and a server has it when a pet lives there", () => {
  const cosmo = storeBot("cosmo");
  assert.equal(cosmo.addon, true);
  assert.equal(cosmo.pet, true);
  assert.equal(storeAvatar(cosmo), "images/addons/cosmo.svg");
  assert.match(storeText(cosmo, "about"), /astronaut or a moon/);
  assert.equal(storeAddonLine(cosmo, "needs"), "");
  const choices = storePetChoices([
    { id: "s1", name: "Base", can_manage_server: true, pet: null },
    { id: "s2", name: "Annex", can_manage_server: true, pet: { name: "Nova" } },
    { id: "s3", name: "Attic", can_manage_server: false, can_add_bots: true, pet: null },
    { id: "s4", name: "Friends", can_manage_server: true, group: true },
  ]);
  assert.deepEqual(choices.map(c => [c.id, c.can, c.on]), [["s2", true, true], ["s1", true, false], ["s3", false, false]]);
  assert.deepEqual(choices.map(storePetChoiceLabel), ["Annex (has Nova)", "Base", "Attic (needs Manage Server)"]);
});

test("the Spotify add-on says how to use it, step by step", () => {
  const spotify = storeBot("spotify");
  const steps = storeAddonSteps(spotify);
  assert.equal(steps.length, 4);
  assert.match(steps[0], /voice channel/);
  assert.match(steps[1], /Activities.*Listen together/);
  assert.match(steps[2], /Spotify tab/);
  assert.match(steps[3], /Start listening/);
  assert.match(storeAddonLine(spotify, "also"), /Listen together key/);
  assert.deepEqual(storeAddonSteps(storeBot("airlock")), [], "bots have commands, not steps");
  assert.deepEqual(storeAddonSteps({ slug: "tuner", name: "Tuner", addon: true }), [], "an add-on with no steps shows none");
  assert.deepEqual(storeAddonSteps(null), []);
});

test("an add-on that is on offers a way to try it, or says where to go first", () => {
  const spotify = storeBot("spotify");
  const on = { id: "s1", name: "Base", can: true, on: true };
  const off = { id: "s2", name: "Annex", can: true, on: false };
  assert.deepEqual(storeAddonTry(spotify, on, "s1"), { label: "Open Listen together", hint: "" });
  assert.deepEqual(storeAddonTry(spotify, on, "s9"), { label: "", hint: "To try it now, join a voice channel in Base." });
  assert.deepEqual(storeAddonTry(spotify, on, null), { label: "", hint: "To try it now, join a voice channel in Base." });
  assert.match(storeAddonTry(spotify, on, "s1", true).hint, /already has an activity/);
  assert.equal(storeAddonTry(spotify, on, "s1", true).label, "");
  assert.equal(storeAddonTry(spotify, on, "s9", true).hint, "To try it now, join a voice channel in Base.");
  assert.deepEqual(storeAddonTry(spotify, off, "s2"), { label: "", hint: "" });
  assert.deepEqual(storeAddonTry(spotify, null, "s1"), { label: "", hint: "" });
  assert.deepEqual(storeAddonTry({ slug: "tuner", name: "Tuner", addon: true }, on, "s1"), { label: "", hint: "" });
});

test("adding a bot where people ask to join lets it in, and says who can do that", () => {
  const bot = storeBot("airlock");
  const open = { id: "s1", join_approval: false, can_answer_joins: false };
  const asks = { id: "s2", join_approval: true, can_answer_joins: true };
  assert.deepEqual(storeAskToJoin({ view: open, bot, botUser: "u1", run: "commy" }), { block: "", note: "" });
  assert.deepEqual(storeAskToJoin({ view: null, bot, botUser: "u1", run: "commy" }), { block: "", note: "" });
  const lets = storeAskToJoin({ view: asks, bot, botUser: "u1", run: "commy" });
  assert.equal(lets.block, "");
  assert.match(lets.note, /Adding Airlock lets it in/);
  assert.match(storeAskToJoin({ view: { ...asks, can_answer_joins: false }, bot, botUser: "u1", run: "listed" }).block, /Ask someone who lets new people in/);
  assert.match(storeAskToJoin({ view: asks, bot, botUser: null, run: "commy" }).block, /couldn't tell which bot/);
  assert.match(storeAskToJoin({ view: asks, bot, botUser: null, run: "self" }).block, /run yourself can't join it yet/);
  for (const key of ["store.ask-lets-in", "store.ask-need", "store.ask-unknown", "store.ask-self"]) {
    assert.ok(english[key], `missing English ${key}`);
    assert.ok(spanish[key], `missing Spanish ${key}`);
  }
});

test("a bot that saves little says so without denying its one-day copy or what removal deletes", () => {
  const ends = slug => storeFacts({ bot: storeBot(slug), run: "commy", where: "all" }).slice(-3);
  assert.deepEqual(ends("orbit-fm"), [
    "It keeps a copy of the messages it can read for one day.",
    "Apart from that one-day copy it saves nothing, and the queue is forgotten when it stops. A radio station you play sees a request from the computer that runs the bot, not from you.",
    "Remove it and it deletes its copy of your server at once. Anything else it saved is deleted 30 days later, in case you add it back.",
  ]);
  assert.match(ends("telemetry")[1], /Apart from that one-day copy it saves no message text\.$/);
  for (const bot of storeBots().filter(bot => bot.ready && !bot.addon)) {
    const [day, own, removed] = ends(bot.slug);
    assert.match(day, /for one day/);
    assert.doesNotMatch(own, /^It saves (nothing|no )|\. It saves (nothing|no )/, bot.slug);
    assert.match(removed, /Anything else it saved is deleted 30 days later/);
  }
  assert.match(spanish["store.orbit-fm.keeps"], /^Aparte de esa copia de un día no guarda nada,/);
  assert.match(spanish["store.telemetry.keeps"], /Aparte de esa copia de un día no guarda texto de mensajes\.$/);
  assert.match(spanish["store.fact-removed"], /Cualquier otra cosa que haya guardado se borra 30 días después/);
});

test("a bot's page says who runs it, what it reads and what it keeps", () => {
  const airlock = storeBot("airlock");
  const all = storeFacts({ bot: airlock, run: "commy", where: "all" });
  assert.match(all[0], /^Commy runs it/);
  assert.match(all[1], /every channel that everyone can see/);
  assert.ok(all.some(line => /private channel stays locked/.test(line)));
  assert.ok(all.some(line => /never sees direct messages/.test(line)));
  assert.ok(all.some(line => /for one day/.test(line)));
  assert.ok(all.some(line => /newest 5000 cases/.test(line)));
  assert.match(all.at(-1), /deleted 30 days later/);

  const some = storeFacts({ bot: airlock, run: "commy", where: "some" });
  assert.match(some[1], /only the channels you pick/);
  assert.match(some[2], /keys for those channels only, so it cannot open the others/);
  assert.match(some[3], /an older app could still hand it the server key/);
  assert.ok(!some.some(line => /every channel that everyone can see/.test(line)));

  const own = storeFacts({ bot: airlock, run: "self", where: "some" });
  assert.match(own[0], /^You run it/);
  assert.match(own[1], /every channel that everyone can see/);

  const [stellar] = listedStoreBots([listing({ keeps: "Your town, until you remove the bot." })]);
  const theirs = storeFacts({ bot: stellar, run: "listed", where: "all" });
  assert.match(theirs[0], /^Night Sky Club runs it on their own computers\. Commy does not run it\./);
  assert.equal(theirs.at(-1), "Night Sky Club says it keeps: Your town, until you remove the bot.");
  assert.ok(!theirs.some(line => /30 days/.test(line)), "Commy makes no promise for someone else's bot");
  const limited = storeFacts({ bot: stellar, run: "listed", where: "some" });
  assert.deepEqual(limited.slice(1, 4), some.slice(1, 4), "the keys hold someone else's bot to its channels too");

  const [quiet] = listedStoreBots([listing()]);
  assert.equal(quiet.keeps, "");
  assert.match(storeFacts({ bot: quiet, run: "listed", where: "all" }).at(-1), /has not said what it keeps/);
  assert.equal(listedStoreBots([listing({ keeps: "x".repeat(400) })])[0].keeps.length, 300);

  assert.deepEqual(storeFacts({ bot: storeBot("spotify"), run: "commy", where: "all" }), []);
  assert.deepEqual(storeFacts({ bot: null, run: "commy", where: "all" }), []);

  const keys = Object.keys(english).filter(key => key.startsWith("store.fact"));
  assert.ok(keys.length >= 14);
  for (const key of keys) assert.ok(spanish[key], `missing Spanish ${key}`);
});

test("a join that takes three minutes stops waiting, says what to do and offers another try", () => {
  const airlock = storeBot("airlock");
  assert.equal(storeJoinStage({ joined: false, startedAt: 0, now: STORE_JOIN_GIVE_UP_MS - 1 }), "slow");
  assert.equal(storeJoinStage({ joined: false, startedAt: 0, now: STORE_JOIN_GIVE_UP_MS }), "stalled");
  assert.equal(storeJoinStage({ joined: true, startedAt: 0, now: STORE_JOIN_GIVE_UP_MS }), "joined");
  assert.deepEqual(storeJoinSteps("stalled", "Base").map(s => s.state), ["done", "stuck", "todo"]);
  assert.equal(storeJoinTitle("stalled", airlock, "Base"), "Airlock hasn't joined Base yet");
  const note = storeJoinNote("stalled", "Base", airlock);
  assert.match(note, /a device that's in Base/);
  assert.match(note, /stays good for a day/);
  const [stellar] = listedStoreBots([listing()]);
  assert.match(storeJoinNote("stalled", "Base", stellar), /Night Sky Club runs Stellar/);
  assert.match(storeJoinNote("slow", "Base", airlock), /a device that's in Base/);
});

test("a banned bot is caught before the request is sent", () => {
  const airlock = storeBot("airlock");
  const view = { id: "s1", name: "Base", banned: [{ id: "u1", name: "Airlock" }] };
  assert.match(storeBanned({ view, bot: airlock, botUser: "u1", run: "commy" }), /Airlock is banned from Base\. Unban it in Server settings, under Bans & Kicks/);
  assert.equal(storeBanned({ view, bot: airlock, botUser: "u2", run: "commy" }), "");
  assert.equal(storeBanned({ view, bot: airlock, botUser: null, run: "commy" }), "");
  assert.equal(storeBanned({ view, bot: airlock, botUser: "u1", run: "self" }), "");
  assert.equal(storeBanned({ view: { id: "s1", name: "Base" }, bot: airlock, botUser: "u1", run: "commy" }), "");
});

test("a refused request says why in plain words and what to do next", () => {
  const airlock = storeBot("airlock");
  const [stellar] = listedStoreBots([listing()]);
  assert.match(storeAddError("the request is too old", airlock), /date or time on your device/);
  assert.match(storeAddError("Stellar said: the request is too old", stellar), /^Stellar turned the request down/);
  assert.match(storeAddError("that invite code doesn't work", airlock), /couldn't read the invite/);
  assert.match(storeAddError("no bot by that name", airlock), /Airlock isn't running right now/);
  assert.match(storeAddError("too many bots are joining right now; try again in a few minutes", airlock), /Wait a minute/);
  assert.match(storeAddError("too many requests; try again in a minute", airlock), /Wait a minute/);
  assert.match(storeAddError("The Store isn't answering right now. Try again in a minute.", airlock), /^The Store isn't answering/);
  assert.match(storeAddError("Couldn't reach the Store. Check your connection and try again.", airlock), /Check your connection/);
  assert.match(storeAddError("Stellar did not answer. Try again later, or ask its maker.", stellar), /Night Sky Club runs it/);
  assert.match(storeAddError("This bot can't take a locked invite yet", airlock), /^Airlock needs an update/);
  assert.match(storeAddError("Stellar said: this request was not locked for the bot; update Commy and try again", stellar), /^Stellar needs an update/);
  assert.match(storeAddError("this bot can't open that request; try again", airlock), /needs an update/);
  assert.match(storeAddError("This server is still syncing, so a bot can't join yet. Try again in a minute.", { name: "Luna" }), /still syncing, so Luna can't join yet/);
  assert.equal(storeAddError("Pick at least one channel.", airlock), "Pick at least one channel.");
  assert.equal(storeAddError("", airlock), "The Store couldn't add that bot. Try again.");
  const keys = Object.keys(english).filter(key => key.startsWith("store.err-") || key.startsWith("store.join-stalled") || key === "store.add-banned" || key === "store.try-again");
  assert.equal(keys.length, 15);
  for (const key of keys) assert.ok(spanish[key], `missing Spanish ${key}`);
});

test("the key an invite is locked with comes from the roster or the listing, and only if it is a key", () => {
  const key = "0f".repeat(32);
  const roster = { bots: [{ name: "Hatch", slug: "hatch", user: "u-hatch", key }, { name: "Airlock", slug: "airlock", user: "u-airlock", key: "not a key" }, { name: "Patches", slug: "patches", user: "u-patches" }] };
  assert.equal(storeRosterKey(roster, storeBot("hatch")), key);
  assert.equal(storeRosterKey(roster, storeBot("airlock")), null);
  assert.equal(storeRosterKey(roster, storeBot("patches")), null);
  assert.equal(storeRosterKey(null, storeBot("hatch")), null);
  const [stellar] = listedStoreBots([{ ...listing(), key }]);
  assert.equal(storeRosterKey({ bots: [] }, stellar), key);
  const [plain] = listedStoreBots([{ ...listing(), key: key.toUpperCase() }]);
  assert.equal(storeRosterKey({ bots: [] }, plain), null);
});

test("a Store card says who made the bot, its category, and how many commands it has", () => {
  const airlock = storeBot("airlock");
  const spotify = storeBot("spotify");
  const [listed] = listedStoreBots([{ slug: "stellar", name: "Stellar", maker: "Night Sky Club", category: "fun", tagline: "Tonight's sky.", commands: ["sky"] }]);
  assert.equal(storeByLine(airlock), "By Commy");
  assert.equal(storeByLine(listed), "By Night Sky Club");
  assert.equal(storeByLine({ ...listed, maker: "" }), "By Stellar");
  assert.equal(storeCardCategory(airlock), "Moderation");
  assert.equal(storeCardCategory(spotify), "Music add-on");
  assert.equal(storeCardNote(airlock), "10 commands");
  assert.equal(storeCardNote(listed), "1 command");
  assert.equal(storeCardNote(spotify), "Add-on");
  assert.equal(storeCardNote({ ...listed, commands: [] }), "");
  assert.equal(storeCardNote({ ...airlock, ready: false }), "Coming soon");
});

test("Store search matches every typed word against names, text, category, maker and commands", () => {
  const [listed] = listedStoreBots([{ slug: "stellar", name: "Stellar", maker: "Night Sky Club", category: "fun", tagline: "Tonight's sky.", commands: ["sky"] }]);
  const all = storeBots(null, [listed]);
  const names = q => storeSearch(all, q).map(bot => bot.name);
  assert.deepEqual(names(""), all.map(bot => bot.name));
  assert.deepEqual(names("   "), all.map(bot => bot.name));
  assert.deepEqual(names("music"), ["Orbit FM", "Spotify"]);
  assert.deepEqual(names("MUSIC  add-on"), ["Spotify"]);
  assert.deepEqual(names("night sky"), ["Stellar"]);
  assert.deepEqual(names("/giveaway"), ["Supply Drop"]);
  assert.deepEqual(names("timeouts bans"), ["Airlock"]);
  assert.deepEqual(names("zzzz"), []);
  assert.ok(names("commy").length === all.length - 1 && !names("commy").includes("Stellar"));
});

test("the results line counts what a search found and stays away without a search", () => {
  assert.equal(storeResultsLine(2, " music "), "2 results for “music”");
  assert.equal(storeResultsLine(1, "sky"), "1 result for “sky”");
  assert.equal(storeResultsLine(0, "zzzz"), "");
  assert.equal(storeResultsLine(13, ""), "");
});

test("the new Store page words exist in English and Spanish", () => {
  for (const key of ["store.search", "store.search-label", "store.by-commy", "store.by-name", "store.addon-in", "store.commands-one", "store.commands-many", "store.results-one", "store.results-many", "store.none-title", "store.view-name"]) {
    assert.ok(english[key], key);
    assert.ok(spanish[key] && spanish[key] !== english[key], key);
  }
  assert.match(english["store.sub"], /^Bots and add-ons made by Commy\. /);
  assert.match(english["store.sub-listed"], /^Bots and add-ons made by Commy and by other developers\. /);
});
