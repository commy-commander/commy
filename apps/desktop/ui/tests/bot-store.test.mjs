import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const {
  STORE_CATEGORIES, STORE_BOTS, storeAvatar, storeBots, storeBot, storeText, storeRosterUser, storeServerChoices, storeChoiceLabel, storeSelfCommands, storeAddOutcome,
  listedStoreBots, storeMadeBy, storeSupport, storeWebLink,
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
    const parts = bot.ready ? ["tagline", "about", "needs"] : ["tagline", "about"];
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
  assert.deepEqual(storeBots("music").map(b => b.name), ["Orbit FM"]);
  assert.equal(storeBot("nope"), null);
});

test("the server picker offers servers you manage and marks the ones the bot is already in", () => {
  const servers = [
    { id: "s1", name: "Zeta", can_manage_server: true, members: [{ id: "u1" }] },
    { id: "s2", name: "Alpha", can_manage_server: false, members: [] },
    { id: "s3", name: "Mid", can_manage_server: true, members: [{ id: "bot-hatch" }] },
    { id: "s4", name: "Chat", group: true, can_manage_server: true, members: [] },
  ];
  const roster = { available: true, bots: [{ name: "Hatch", slug: "hatch", user: "bot-hatch" }] };
  const user = storeRosterUser(roster, storeBot("hatch"));
  assert.equal(user, "bot-hatch");
  assert.equal(storeRosterUser(roster, storeBot("airlock")), null);
  const choices = storeServerChoices(servers, user);
  assert.deepEqual(choices.map(c => c.id), ["s1", "s2", "s3"]);
  assert.deepEqual(choices.map(storeChoiceLabel), ["Zeta", "Alpha (needs Manage Server)", "Mid (already added)"]);
  assert.equal(storeServerChoices(servers, null).find(c => c.id === "s3").here, false);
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

test("the add result says whether the bot is joining or was already there", () => {
  const airlock = storeBot("airlock");
  assert.match(storeAddOutcome(airlock, "Base", { status: "joining" }), /^Airlock is joining Base\./);
  assert.equal(storeAddOutcome(airlock, "Base", { status: "already" }), "Airlock is already in Base.");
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
