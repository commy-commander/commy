import assert from "node:assert/strict";
import { test } from "node:test";
import { betterAuth } from "better-auth";
import { memoryAdapter } from "better-auth/adapters/memory";
import { sealedAtRest } from "../src/at-rest.js";
import { buildAuthOptions } from "../src/auth.js";
import { discoveryDocument, loadConfig } from "../src/config.js";
import {
  botDelistToken,
  botSlug,
  checkBot,
  cleanCommands,
  cleanInstallUrl,
  isCrewName,
  openBotToken,
  pictureKind,
  STATUS,
} from "../src/bot-listing.js";

const ORIGIN = "http://localhost:3001";
const SECRET = "test-secret-".repeat(4);
const ENV = { BETTER_AUTH_SECRET: SECRET, DATABASE_URL: "postgres://unused", BETTER_AUTH_URL: ORIGIN, BOT_LISTING: "on", LISTING_REVIEW_EMAIL: "review@commy.test" };
const INSTALL = "https://bots.example.org/stellar";
const BOT_KEY = "5e".repeat(32);
const PNG = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.alloc(40, 7)]);

function botProbes({ health = { ok: true }, bots = [{ name: "Stellar", user: "u-stellar", key: BOT_KEY }], privacy = 200, install = { status: 202, json: { status: "joining" } } } = {}) {
  const posted = [];
  return {
    posted,
    getJson: async (url) => {
      if (url === `${INSTALL}/healthz`) return health ? { status: 200, json: health } : { status: 404, json: null };
      if (url === `${INSTALL}/bots`) return { status: 200, json: { bots } };
      throw new Error("unreachable");
    },
    getPage: async () => ({ status: privacy }),
    postJson: async (url, body) => {
      posted.push({ url, body });
      return install;
    },
  };
}

const FORM = {
  name: "Stellar",
  maker: "Nebula Labs",
  tagline: "Star charts for your server",
  about: "Look up <b>constellations</b> and planets with /sky.",
  category: "fun",
  commands: ["/sky", "planet", "sky"],
  needs: "Send Messages",
  keeps: "Each member's favourite star, until the bot is removed.",
  installUrl: INSTALL,
  support: "help@nebula.example.org",
  privacy: "https://nebula.example.org/privacy",
  picture: PNG.toString("base64"),
};

async function botServer(probes = botProbes()) {
  const config = loadConfig(ENV);
  const sent = [];
  const send = async (mail) => sent.push(mail);
  const options = buildAuthOptions(config, { pool: null, send, botProbes: probes });
  const db = { user: [], session: [], commyIdentity: [], account: [], verification: [], deviceCode: [], linkedDevice: [], deviceRequest: [], invite: [], inviteBackground: [], invitePicture: [], inviteClaim: [], doorbellRing: [], listedBot: [] };
  options.database = sealedAtRest(memoryAdapter(db), options.secret);
  options.rateLimit = { enabled: false };
  const auth = betterAuth(options);
  const call = async (method, path, body, token = null) => {
    const url = new URL(`${ORIGIN}/api/auth${path}`);
    if (method === "GET") for (const [k, v] of Object.entries(body ?? {})) url.searchParams.set(k, v);
    const headers = { "content-type": "application/json", origin: ORIGIN, ...(token ? { cookie: token } : {}) };
    const res = await auth.handler(new Request(url, { method, headers, ...(method === "POST" ? { body: JSON.stringify(body) } : {}) }));
    const type = res.headers.get("content-type") ?? "";
    const raw = Buffer.from(await res.arrayBuffer());
    return { status: res.status, headers: res.headers, raw, json: type.includes("json") && raw.length ? JSON.parse(raw.toString("utf8")) : null };
  };
  const signUp = async (email) => {
    const res = await auth.handler(
      new Request(`${ORIGIN}/api/auth/sign-up/email`, {
        method: "POST",
        headers: { origin: ORIGIN, "content-type": "application/json" },
        body: JSON.stringify({ email, password: "correct horse battery", name: email.split("@")[0] }),
      }),
    );
    assert.equal(res.status, 200);
    return res.headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
  };
  return { auth, call, sent, db, signUp };
}

test("names, addresses, commands and pictures are checked before anything is saved", () => {
  assert.equal(botSlug("  Stellar  Charts! "), "stellar-charts");
  assert.ok(isCrewName("orbit-fm") && isCrewName("AIRLOCK") && !isCrewName("Stellar"));
  assert.equal(cleanInstallUrl("https://bots.example.org/stellar/"), INSTALL);
  for (const bad of ["http://bots.example.org", "https://bots.example.org:8443", "https://u:p@bots.example.org", "https://localhost/x", "https://box.lan", "https://bots.example.org/?a=1", "nope"]) {
    assert.equal(cleanInstallUrl(bad), null, bad);
  }
  assert.deepEqual(cleanCommands(["/Sky", "planet", "sky"]), ["sky", "planet"]);
  assert.equal(cleanCommands(["bad name"]), null);
  assert.equal(cleanCommands(Array.from({ length: 26 }, (_, i) => `c${i}`)), null);
  assert.equal(pictureKind(PNG), "image/png");
  assert.equal(pictureKind(Buffer.from([0xff, 0xd8, 0xff, 0xe0])), "image/jpeg");
  assert.equal(pictureKind(Buffer.from("<svg>")), null);
});

test("each missing piece fails its own check", async () => {
  const good = await checkBot({ ...FORM, installUrl: INSTALL }, { probes: botProbes(), picture: "x" });
  assert.ok(good.passed);
  assert.equal(good.user, "u-stellar");
  assert.equal(good.key, BOT_KEY);
  const keyless = await checkBot({ ...FORM, installUrl: INSTALL }, { probes: botProbes({ bots: [{ name: "Stellar", user: "u-stellar", key: "short" }] }), picture: "x" });
  assert.deepEqual(keyless.checks.filter((c) => !c.ok).map((c) => c.id), ["roster"], "a bot that gives no key cannot be sent a locked invite, so it is not listed");
  assert.match(keyless.checks.find((c) => c.id === "roster").detail, /without its key/);
  const broken = await checkBot({ ...FORM, support: "nobody" }, { probes: botProbes({ health: null, bots: [{ name: "Other" }], privacy: 404 }), picture: null });
  assert.deepEqual(broken.checks.filter((c) => !c.ok).map((c) => c.id), ["health", "roster", "support", "privacy", "picture"]);
});

test("discovery points at the bot list only when bot listings are on", () => {
  const on = discoveryDocument(loadConfig(ENV));
  assert.equal(on.endpoints.botList, `${ORIGIN}/api/auth/commy/bot-list`);
  assert.equal(on.endpoints.botInstall, `${ORIGIN}/api/auth/commy/bots/install`);
  assert.equal(on.endpoints.botReport, `${ORIGIN}/api/auth/commy/bots/report`);
  assert.equal(on.features.botListing, true);
  const off = discoveryDocument(loadConfig({ ...ENV, BOT_LISTING: "off" }));
  assert.equal(off.endpoints.botList, undefined);
  assert.equal(off.features.botListing, false);
});

test("a developer lists a bot, it is reviewed, served, installed through the account server and can be delisted", async () => {
  const probes = botProbes();
  const { call, sent, signUp, db } = await botServer(probes);
  const dev = await signUp("dev@nebula.example.org");
  const member = await signUp("member@example.org");

  assert.equal((await call("GET", "/commy/bots/mine", null)).status, 401);
  assert.equal((await call("POST", "/commy/bots/save", { ...FORM, name: "Airlock" }, dev)).status, 400, "crew names are taken");
  const silent = await call("POST", "/commy/bots/save", { ...FORM, keeps: "  " }, dev);
  assert.equal(silent.status, 400, "a listing says what the bot keeps");
  assert.match(silent.json.message, /what your bot keeps and for how long/);
  const saved = await call("POST", "/commy/bots/save", FORM, dev);
  assert.equal(saved.status, 200, JSON.stringify(saved.json));
  assert.equal(saved.json.bot.slug, "stellar");
  assert.deepEqual(saved.json.bot.commands, ["sky", "planet"]);
  assert.equal(saved.json.bot.about, "Look up bconstellations/b and planets with /sky.");
  assert.equal(saved.json.bot.status, STATUS.draft);
  assert.equal(saved.json.bot.keeps, "Each member's favourite star, until the bot is removed.");
  assert.equal((await call("POST", "/commy/bots/save", FORM, member)).status, 409, "another developer can't take the name");
  assert.equal((await call("POST", "/commy/bots/submit", { slug: "stellar" }, member)).status, 404, "only the owner sends it");

  const submitted = await call("POST", "/commy/bots/submit", { slug: "stellar" }, dev);
  assert.equal(submitted.json.passed, true, JSON.stringify(submitted.json));
  assert.equal(sent[0].to, "review@commy.test");
  assert.deepEqual((await call("GET", "/commy/bot-list")).json.bots, [], "nothing is shown before review");

  assert.equal((await call("GET", "/commy/bots/picture", { slug: "stellar" }, dev)).headers.get("content-type"), "image/png", "the owner sees the picture before review");
  assert.equal((await call("GET", "/commy/bots/picture", { slug: "stellar" }, member)).status, 404);
  const token = new URL(sent[0].url).searchParams.get("token");
  const review = await call("GET", "/commy/bots/review", { token });
  assert.deepEqual((await call("GET", review.json.bot.picture.replace(/\?.*/, ""), { token })).raw, PNG, "the reviewer sees it too");
  assert.equal(review.json.kind, "review");
  assert.equal(review.json.bot.installUrl, INSTALL);
  assert.equal((await call("POST", "/commy/bots/decide", { token, decision: "delist" })).status, 400);
  const approved = await call("POST", "/commy/bots/decide", { token, decision: "approve" });
  assert.equal(approved.json.status, STATUS.approved);
  assert.equal(sent[1].to, "dev@nebula.example.org");
  assert.equal((await call("POST", "/commy/bots/decide", { token, decision: "approve" })).status, 404, "a link works once");

  const listed = await call("GET", "/commy/bot-list");
  assert.match(listed.headers.get("cache-control"), /max-age=300/);
  const [entry] = listed.json.bots;
  assert.equal(entry.name, "Stellar");
  assert.equal(entry.maker, "Nebula Labs");
  assert.equal(entry.user, "u-stellar");
  assert.equal(entry.key, BOT_KEY, "the app locks the invite with the key that was reviewed");
  assert.equal(entry.installUrl, undefined, "the install address stays on the server");
  assert.equal(entry.picture.split("?")[0], `${ORIGIN}/api/auth/commy/bot-list/picture`);
  const picture = await call("GET", "/commy/bot-list/picture", { slug: "stellar" });
  assert.equal(picture.headers.get("content-type"), "image/png");
  assert.deepEqual(picture.raw, PNG);

  const edited = await call("POST", "/commy/bots/save", { slug: "stellar", ...FORM, tagline: "Brand new words", picture: undefined }, dev);
  assert.equal(edited.json.bot.status, STATUS.draft);
  assert.equal(edited.json.bot.live, true);
  assert.equal((await call("GET", "/commy/bot-list")).json.bots[0].tagline, "Star charts for your server", "edits wait for review");
  assert.equal((await call("POST", "/commy/bots/save", { slug: "stellar", ...FORM, name: "Stellar Two" }, dev)).status, 400, "a listed bot keeps its name");

  const sealed = "c".repeat(900);
  assert.equal((await call("POST", "/commy/bots/install", { slug: "stellar", sealed })).status, 401);
  const installed = await call("POST", "/commy/bots/install", { slug: "stellar", sealed }, member);
  assert.deepEqual(installed.json, { status: "joining", bot: "Stellar" });
  assert.deepEqual(probes.posted[0], { url: `${INSTALL}/install`, body: { bot: "Stellar", sealed } }, "only the locked request is passed on");
  const request = { bot: "Stellar", server: "s1", by: "u1", at: 1, sig: "x" };
  const open = await call("POST", "/commy/bots/install", { slug: "stellar", invite: `commy${"a".repeat(640)}`, request }, member);
  assert.equal(open.status, 400);
  assert.match(open.json.message, /Update Commy/);
  await call("POST", "/commy/bots/install", { slug: "stellar", sealed, invite: "commy-readable", request, sync: "https://sync.example.org" }, member);
  assert.deepEqual(probes.posted.at(-1).body, { bot: "Stellar", sealed }, "nothing readable rides along with a locked request");
  assert.equal(probes.posted.length, 2, "an invite that is not locked is never passed on");

  assert.equal((await call("POST", "/commy/bots/report", { slug: "stellar", reason: "  " }, member)).status, 400);
  assert.equal((await call("POST", "/commy/bots/report", { slug: "stellar", reason: "It posts spam" }, member)).status, 200);
  assert.match(sent[2].body, /It posts spam/);
  const delist = new URL(sent[2].url).searchParams.get("token");
  assert.equal(openBotToken(SECRET, delist).k, "delist");
  assert.equal((await call("POST", "/commy/bots/decide", { token: delist, decision: "approve" })).status, 400);
  assert.equal((await call("POST", "/commy/bots/decide", { token: delist, decision: "delist", note: "Spam" })).json.status, STATUS.delisted);
  assert.deepEqual((await call("GET", "/commy/bot-list")).json.bots, []);
  assert.equal((await call("GET", "/commy/bot-list/picture", { slug: "stellar" })).status, 404);
  assert.equal((await call("POST", "/commy/bots/install", { slug: "stellar", sealed }, member)).status, 404);
  assert.equal(db.listedBot[0].livePicture, null);
});

test("a failing bot keeps its checks, and a developer lists up to five bots and can remove them", async () => {
  const probes = botProbes({ health: null });
  const { call, sent, signUp } = await botServer(probes);
  const dev = await signUp("dev@nebula.example.org");
  await call("POST", "/commy/bots/save", FORM, dev);
  const failed = await call("POST", "/commy/bots/submit", { slug: "stellar" }, dev);
  assert.equal(failed.json.passed, false);
  assert.equal(sent.length, 0);
  const mine = await call("GET", "/commy/bots/mine", null, dev);
  assert.deepEqual(mine.json.bots[0].checks.filter((c) => !c.ok).map((c) => c.id), ["health"]);
  for (let i = 2; i <= 5; i++) assert.equal((await call("POST", "/commy/bots/save", { ...FORM, name: `Stellar ${i}` }, dev)).status, 200);
  assert.equal((await call("POST", "/commy/bots/save", { ...FORM, name: "Stellar 6" }, dev)).status, 400, "five bots each");
  assert.equal((await call("POST", "/commy/bots/remove", { slug: "stellar-5" }, dev)).status, 200);
  assert.equal((await call("GET", "/commy/bots/mine", null, dev)).json.bots.length, 4);
  assert.equal(botDelistToken(SECRET, { slug: "stellar" }).split(".").length, 2);
});
