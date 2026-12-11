import assert from "node:assert/strict";
import { test } from "node:test";
import { betterAuth } from "better-auth";
import { memoryAdapter } from "better-auth/adapters/memory";
import { sealedAtRest } from "../src/at-rest.js";
import { buildAuthOptions } from "../src/auth.js";
import { discoveryDocument, featureSummary, loadConfig } from "../src/config.js";
import {
  apicalypseString,
  cleanQuery,
  customerId,
  emojiggCatalog,
  emojiggCategory,
  emojiggSearch,
  igdbResults,
  steamOf,
  klipyRestMs,
  klipyResults,
  klipyStickerResults,
  mediaHost,
  mediaUrl,
} from "../src/media.js";

const ORIGIN = "http://localhost:3001";
const ENV = { BETTER_AUTH_SECRET: "test-secret-".repeat(4), DATABASE_URL: "postgres://unused", BETTER_AUTH_URL: ORIGIN };
const KLIPY_KEY = "klipy-test-key";

const klipyBody = {
  result: true,
  data: {
    data: [
      {
        slug: "wave",
        title: "Wave",
        file: {
          sm: { gif: { url: "https://static.klipy.com/sm.gif", width: 200, height: 100 } },
          md: { gif: { url: "https://static.klipy.com/md.gif", width: 400, height: 200 } },
        },
      },
      { title: "No files", file: {} },
      { title: "Plain http", file: { sm: { gif: { url: "http://x/sm.gif" } }, md: { gif: { url: "http://x/md.gif" } } } },
    ],
  },
};

const stickerBody = {
  result: true,
  data: {
    has_next: true,
    data: [
      {
        slug: "grrr-rawr",
        title: "Grrr Rawr",
        file: {
          hd: { webp: { url: "https://static.klipy.com/hd.webp", width: 498, height: 498, size: 900000 } },
          md: {
            webp: { url: "https://static.klipy.com/md.webp", width: 300, height: 300, size: 700000 },
            gif: { url: "https://static.klipy.com/md.gif", width: 300, height: 300, size: 400000 },
          },
          sm: { webp: { url: "https://static.klipy.com/sm.webp", width: 150, height: 120, size: 90000 } },
        },
      },
      {
        slug: "too-big",
        title: "Too big",
        file: { sm: { gif: { url: "https://static.klipy.com/big.gif", width: 150, height: 150, size: 900000 } } },
      },
      { slug: "", title: "No slug", file: { sm: { webp: { url: "https://static.klipy.com/x.webp" } } } },
    ],
  },
};

function fakeFetch(log) {
  return async (url, init = {}) => {
    const u = String(url);
    log.push({ url: u, init });
    if (u.startsWith("https://api.klipy.com/")) return Response.json(u.includes("/stickers/") ? stickerBody : klipyBody);
    if (u === "https://emoji.gg/api/") return Response.json(emojiggBody);
    if (u.startsWith("https://id.twitch.tv/")) return Response.json({ access_token: "twitch-token", expires_in: 3600 });
    if (u.startsWith("https://api.igdb.com/")) {
      return Response.json([{ id: 72, name: "Portal 2", cover: { image_id: "co1rs4" }, first_release_date: 1303171200, external_games: [{ external_game_source: 1, uid: "620" }] }]);
    }
    if (u.startsWith("https://static.klipy.com/") && u.endsWith(".gif")) {
      return new Response(GIF_BYTES, { headers: { "content-type": "image/gif" } });
    }
    if (u.startsWith("https://static.klipy.com/")) return new Response("<html>", { headers: { "content-type": "text/html" } });
    if (u.startsWith("https://images.igdb.com/")) return new Response(GIF_BYTES, { headers: { "content-type": "image/jpeg" } });
    if (/^https:\/\/[a-z0-9]+\.giphy\.com\//.test(u)) return new Response(GIF_BYTES, { headers: { "content-type": "image/gif" } });
    return new Response("not found", { status: 404 });
  };
}

const GIF_BYTES = new Uint8Array([0x47, 0x49, 0x46, 0x38, 0x39, 0x61]);

const emojiggBody = [
  { id: 3, title: "party_blob", image: "https://cdn3.emoji.gg/emojis/3_party_blob.gif", category: 6, faves: 9 },
  { id: 2, title: "cat_wave", image: "https://cdn3.emoji.gg/emojis/2_cat_wave.png", category: 17, faves: 40 },
  { id: 4, title: "spicy", image: "https://cdn3.emoji.gg/emojis/4_spicy.png", category: 9, faves: 99 },
  { id: 5, title: "elsewhere", image: "https://evil.example/emojis/5.png", category: 17, faves: 1 },
  { id: 6, title: "", image: "https://cdn3.emoji.gg/emojis/6.png", category: 17 },
  { id: 7, title: "lewd_cat", image: "https://cdn3.emoji.gg/emojis/7_lewd_cat.png", category: 17 },
];

function makeAuth(extraEnv = {}, { fetch: makeFetch = fakeFetch } = {}) {
  const log = [];
  const options = buildAuthOptions(loadConfig({ ...ENV, ...extraEnv }), { pool: null, send: async () => {}, fetch: makeFetch(log) });
  const db = { user: [], session: [], commyIdentity: [], account: [], verification: [], deviceCode: [], linkedDevice: [], deviceRequest: [], invite: [], inviteBackground: [], invitePicture: [], inviteClaim: [], doorbellRing: [] };
  options.database = sealedAtRest(memoryAdapter(db), options.secret);
  options.rateLimit = { enabled: false };
  const auth = betterAuth(options);
  const call = async (method, path, { body, cookie, query } = {}) => {
    const url = new URL(`${ORIGIN}/api/auth${path}`);
    for (const [k, v] of Object.entries(query ?? {})) url.searchParams.set(k, v);
    const headers = { origin: ORIGIN };
    if (cookie) headers.cookie = cookie;
    if (body) headers["content-type"] = "application/json";
    const res = await auth.handler(new Request(url, { method, headers, body: body ? JSON.stringify(body) : undefined }));
    const type = res.headers.get("content-type") ?? "";
    if (type.startsWith("image/")) {
      return { status: res.status, type, bytes: new Uint8Array(await res.arrayBuffer()), headers: res.headers };
    }
    const text = await res.text();
    return { status: res.status, json: text ? JSON.parse(text) : null, setCookie: res.headers.get("set-cookie") };
  };
  const signUp = async (email) => {
    const r = await call("POST", "/sign-up/email", { body: { email, password: "correct horse battery", name: "Tester" } });
    assert.equal(r.status, 200, JSON.stringify(r.json));
    return r.setCookie.split(";")[0];
  };
  return { call, signUp, log };
}

test("KLIPY results keep https renditions only", () => {
  const results = klipyResults(klipyBody);
  assert.deepEqual(results, [
    { preview: "https://static.klipy.com/sm.gif", url: "https://static.klipy.com/md.gif", ratio: 0.5, title: "Wave" },
  ]);
  assert.deepEqual(klipyResults(null), []);
  assert.deepEqual(klipyResults({ data: "nope" }), []);
});

test("KLIPY stickers send the first rendition small enough to keep", () => {
  assert.deepEqual(klipyStickerResults(stickerBody), [
    { id: "grrr-rawr", preview: "https://static.klipy.com/sm.webp", url: "https://static.klipy.com/md.gif", ratio: 0.8, title: "Grrr Rawr" },
  ]);
  assert.deepEqual(klipyStickerResults(null), []);
});

test("the emoji.gg catalog keeps safe, named, CDN-hosted emojis, most loved first", () => {
  const catalog = emojiggCatalog(emojiggBody);
  assert.deepEqual(
    catalog.map((e) => [e.id, e.title, e.animated]),
    [
      [2, "cat_wave", false],
      [3, "party_blob", true],
    ],
  );
  assert.deepEqual(emojiggCatalog({ nope: true }), []);
});

test("emoji.gg search matches every word, filters by category and pages", () => {
  const catalog = emojiggCatalog(emojiggBody);
  assert.deepEqual(emojiggSearch(catalog, { q: "Cat Wave" }).results.map((e) => e.id), [2]);
  assert.deepEqual(emojiggSearch(catalog, { q: "cat party" }).results, []);
  assert.deepEqual(emojiggSearch(catalog, { category: 6 }).results.map((e) => e.id), [3]);
  assert.deepEqual(emojiggSearch(catalog, { page: 1 }), { results: [], more: false });
  const many = Array.from({ length: 70 }, (_, i) => ({ id: i, title: `e${i}`, url: "https://cdn3.emoji.gg/emojis/x.png", animated: false, category: 1 }));
  const first = emojiggSearch(many, {});
  assert.equal(first.results.length, 60);
  assert.equal(first.more, true);
  assert.equal(emojiggSearch(many, { page: "1" }).results.length, 10);
  assert.equal(emojiggCategory("6"), 6);
  assert.equal(emojiggCategory("9"), null, "the adult category cannot be asked for");
  assert.equal(emojiggCategory("x"), null);
});

test("emoji search needs a session and loads the catalog once", async () => {
  const { call, signUp, log } = makeAuth();
  assert.equal((await call("GET", "/commy/emojis/search", { query: { q: "cat" } })).status, 401);
  assert.equal(log.length, 0);
  const cookie = await signUp("emojis@example.test");
  const r = await call("GET", "/commy/emojis/search", { cookie, query: { q: "cat" } });
  assert.equal(r.status, 200, JSON.stringify(r.json));
  assert.deepEqual(r.json.results, [{ id: 2, title: "cat_wave", url: "https://cdn3.emoji.gg/emojis/2_cat_wave.png", animated: false }]);
  assert.ok(r.json.categories.some((c) => c.name === "Reactions"));
  assert.ok(!r.json.categories.some((c) => c.id === 9));
  await call("GET", "/commy/emojis/search", { cookie, query: { category: "6" } });
  assert.equal(log.filter((l) => l.url === "https://emoji.gg/api/").length, 1);
});

test("IGDB results drop unsafe cover ids and unnamed games", () => {
  const results = igdbResults([
    {
      id: 7,
      name: " Celeste ",
      cover: { image_id: "co3byy" },
      first_release_date: 1516665600,
      external_games: [
        { external_game_source: 5, uid: "gog-celeste", url: "https://www.gog.com/game/celeste" },
        { external_game_source: 1, uid: "504230" },
      ],
    },
    { id: 8, name: "Evil", cover: { image_id: "../x" }, external_games: [{ external_game_source: 1, uid: "12; rm" }] },
    { id: 9 },
  ]);
  assert.deepEqual(results, [
    { id: 7, name: "Celeste", cover: "co3byy", year: 2018, steam: 504230 },
    { id: 8, name: "Evil", cover: null, year: null, steam: null },
  ]);
  assert.deepEqual(igdbResults({}), []);
});

test("the Steam store id comes from the Steam entry, or a Steam store link", () => {
  assert.equal(steamOf([{ url: "https://store.steampowered.com/app/367520/Hollow_Knight/" }]), 367520);
  assert.equal(steamOf([{ external_game_source: 1, uid: "0" }]), null);
  assert.equal(steamOf([{ external_game_source: 1, uid: "99999999999" }]), null);
  assert.equal(steamOf([{ url: "https://store.steampowered.com.evil.test/app/9" }]), null);
  assert.equal(steamOf([{ url: "https://store.steampowered.com/bundle/9" }]), null);
  assert.equal(steamOf(null), null);
});

test("queries are cleaned and escaped", () => {
  assert.equal(cleanQuery("  cats\n\u0000 "), "cats");
  assert.equal(cleanQuery("x".repeat(500)).length, 100);
  assert.equal(apicalypseString('Tom "Clancy" \\ x'), 'Tom \\"Clancy\\" \\\\ x');
});

test("customer ids are stable and do not reveal the account id", () => {
  const a = customerId("secret", "user-1");
  assert.equal(a, customerId("secret", "user-1"));
  assert.notEqual(a, customerId("secret", "user-2"));
  assert.notEqual(a, customerId("other", "user-1"));
  assert.ok(!a.includes("user-1"));
});

test("discovery advertises only the searches with keys", () => {
  const none = discoveryDocument(loadConfig(ENV));
  assert.deepEqual(none.features, { gifs: false, stickers: false, games: false, emojis: true, media: true, vault: true, vaultEarlier: true, folderLock: true, doorbell: true, twoFactor: true, accessCode: false, changeEmail: false, sync: false, linkBlocklist: true, adultsOnly: false, moving: true, newServerPasses: true, relayTickets: true, crew: false, botListing: false });
  const both = discoveryDocument(loadConfig({ ...ENV, KLIPY_API_KEY: KLIPY_KEY, TWITCH_CLIENT_ID: "id", TWITCH_CLIENT_SECRET: "s" }));
  assert.deepEqual(both.features, { gifs: true, stickers: true, games: true, emojis: true, media: true, vault: true, vaultEarlier: true, folderLock: true, doorbell: true, twoFactor: true, accessCode: false, changeEmail: false, sync: false, linkBlocklist: true, adultsOnly: false, moving: true, newServerPasses: true, relayTickets: true, crew: false, botListing: false });
  assert.equal(both.endpoints.gifSearch, `${ORIGIN}/api/auth/commy/gifs/search`);
  assert.equal(both.endpoints.stickerSearch, `${ORIGIN}/api/auth/commy/stickers/search`);
  assert.equal(both.endpoints.gameSearch, `${ORIGIN}/api/auth/commy/games/search`);
  assert.ok(!JSON.stringify(both).includes(KLIPY_KEY), "the key never appears in discovery");
});

test("separate IGDB credentials win over the Twitch sign-in app", () => {
  const config = loadConfig({ ...ENV, TWITCH_CLIENT_ID: "tw", TWITCH_CLIENT_SECRET: "tws", IGDB_CLIENT_ID: "ig", IGDB_CLIENT_SECRET: "igs" });
  assert.deepEqual(config.igdb, { clientId: "ig", clientSecret: "igs" });
});

test("half a client pair is off with a warning, and pasted spaces are trimmed", () => {
  const config = loadConfig({ ...ENV, TWITCH_CLIENT_ID: " tw ", TWITCH_CLIENT_SECRET: "", IGDB_CLIENT_ID: " ig\n", IGDB_CLIENT_SECRET: " igs " });
  assert.equal(config.twitch, null);
  assert.deepEqual(config.igdb, { clientId: "ig", clientSecret: "igs" });
  assert.equal(config.warnings.length, 1);
  assert.match(config.warnings[0], /TWITCH_CLIENT_SECRET is empty/);
  assert.deepEqual(loadConfig(ENV).warnings, []);
});

test("the startup summary names each optional part without its keys", () => {
  const line = featureSummary(loadConfig({ ...ENV, KLIPY_API_KEY: KLIPY_KEY, TWITCH_CLIENT_ID: "tw-id", TWITCH_CLIENT_SECRET: "tw-secret" }));
  assert.match(line, /twitch=on/);
  assert.match(line, /gifs=on/);
  assert.match(line, /games=on \(twitch app\)/);
  assert.match(line, /google=off/);
  for (const secret of [KLIPY_KEY, "tw-id", "tw-secret"]) assert.ok(!line.includes(secret));
});

test("searches without keys say they are not set up", async () => {
  const { call, signUp } = makeAuth();
  const cookie = await signUp("nokeys@example.test");
  assert.equal((await call("GET", "/commy/gifs/search", { cookie, query: { q: "cat" } })).status, 404);
  assert.equal((await call("GET", "/commy/stickers/search", { cookie, query: { q: "cat" } })).status, 404);
  assert.equal((await call("GET", "/commy/games/search", { cookie, query: { q: "portal" } })).status, 404);
});

test("GIF search needs a session and keeps the key server side", async () => {
  const { call, signUp, log } = makeAuth({ KLIPY_API_KEY: KLIPY_KEY });
  assert.equal((await call("GET", "/commy/gifs/search", { query: { q: "wave" } })).status, 401);
  assert.equal(log.length, 0, "no upstream call without a session");

  const cookie = await signUp("gifs@example.test");
  const r = await call("GET", "/commy/gifs/search", { cookie, query: { q: "wave" } });
  assert.equal(r.status, 200, JSON.stringify(r.json));
  assert.equal(r.json.results.length, 1);
  assert.equal(r.json.provider, "klipy");
  assert.ok(!JSON.stringify(r.json).includes(KLIPY_KEY));
  assert.ok(log[0].url.startsWith(`https://api.klipy.com/api/v1/${KLIPY_KEY}/gifs/search?q=wave`));
  assert.match(log[0].url, /customer_id=[0-9a-f]{32}/);

  await call("GET", "/commy/gifs/search", { cookie });
  assert.ok(log[1].url.includes("/gifs/trending?"));
  await call("GET", "/commy/gifs/search", { cookie, query: { q: "WAVE" } });
  assert.equal(log.length, 2);
});

test("sticker search uses the KLIPY key server side", async () => {
  const { call, signUp, log } = makeAuth({ KLIPY_API_KEY: KLIPY_KEY });
  assert.equal((await call("GET", "/commy/stickers/search", { query: { q: "rawr" } })).status, 401);
  assert.equal(log.length, 0);

  const cookie = await signUp("stickers@example.test");
  const r = await call("GET", "/commy/stickers/search", { cookie, query: { q: "rawr" } });
  assert.equal(r.status, 200, JSON.stringify(r.json));
  assert.deepEqual(r.json.results.map((s) => s.id), ["grrr-rawr"]);
  assert.equal(r.json.more, true);
  assert.ok(!JSON.stringify(r.json).includes(KLIPY_KEY));
  assert.ok(log[0].url.startsWith(`https://api.klipy.com/api/v1/${KLIPY_KEY}/stickers/search?q=rawr`));
  assert.match(log[0].url, /format_filter=webp%2Cgif/);

  await call("GET", "/commy/stickers/search", { cookie });
  assert.ok(log[1].url.includes("/stickers/trending?"));
  await call("GET", "/commy/gifs/search", { cookie, query: { q: "rawr" } });
  assert.ok(log[2].url.includes("/gifs/search?"), "GIF and sticker results are cached apart");

  const gifs = await call("GET", "/commy/stickers/search", { cookie, query: { q: "rawr", from: "gifs", page: "3" } });
  assert.equal(gifs.status, 200);
  assert.ok(log[3].url.includes("/gifs/search?"));
  assert.match(log[3].url, /page=3/);
  assert.match(log[3].url, /format_filter=webp%2Cgif/);
  assert.deepEqual(gifs.json.results.map((g) => g.url), ["https://static.klipy.com/md.gif"]);
  assert.equal(gifs.json.more, false);
  await call("GET", "/commy/stickers/search", { cookie, query: { q: "rawr", page: "99" } });
  assert.match(log[4].url, /page=20/);
});

function klipyThatRateLimits(log, { limited, retryAfter = null }) {
  const fallback = fakeFetch(log);
  return async (url, init) => {
    if (limited() && String(url).startsWith("https://api.klipy.com/")) {
      log.push({ url: String(url), init });
      return Response.json({ result: false }, { status: 429, headers: retryAfter ? { "retry-after": retryAfter } : {} });
    }
    return fallback(url, init);
  };
}

test("a KLIPY rate limit pauses searches, keeps earlier results and says when to retry", async (t) => {
  t.mock.method(console, "warn", () => {});
  let limited = false;
  const { call, signUp, log } = makeAuth({ KLIPY_API_KEY: KLIPY_KEY }, { fetch: (l) => klipyThatRateLimits(l, { limited: () => limited, retryAfter: "120" }) });
  const cookie = await signUp("busy@example.test");
  t.mock.timers.enable({ apis: ["Date"], now: Date.now() });

  assert.equal((await call("GET", "/commy/gifs/search", { cookie, query: { q: "wave" } })).status, 200);
  t.mock.timers.tick(31 * 60 * 1000);
  limited = true;

  const kept = await call("GET", "/commy/gifs/search", { cookie, query: { q: "wave" } });
  assert.equal(kept.status, 200, "an expired result still beats an error");
  assert.equal(kept.json.results.length, 1);
  assert.equal(log.length, 2);

  const res = await call("GET", "/commy/gifs/search", { cookie, query: { q: "dance" } });
  assert.equal(res.status, 503);
  assert.match(res.json.message, /busy right now/);
  assert.equal(log.length, 2, "no more KLIPY calls while it is resting");
  assert.equal((await call("GET", "/commy/stickers/search", { cookie, query: { q: "dance" } })).status, 503);
  assert.equal(log.length, 2, "stickers share the same key and rest too");

  t.mock.timers.tick(121 * 1000);
  limited = false;
  assert.equal((await call("GET", "/commy/gifs/search", { cookie, query: { q: "dance" } })).status, 200);
  assert.equal(log.length, 3);
});

test("identical searches at the same moment ask KLIPY once", async () => {
  const { call, signUp, log } = makeAuth({ KLIPY_API_KEY: KLIPY_KEY });
  const cookie = await signUp("together@example.test");
  const replies = await Promise.all([1, 2, 3].map(() => call("GET", "/commy/gifs/search", { cookie, query: { q: "hello" } })));
  assert.deepEqual(replies.map((r) => r.status), [200, 200, 200]);
  assert.equal(log.filter((e) => e.url.startsWith("https://api.klipy.com/")).length, 1);
});

test("the KLIPY pause follows Retry-After within sane bounds", () => {
  assert.equal(klipyRestMs(null), 60_000);
  assert.equal(klipyRestMs("abc"), 60_000);
  assert.equal(klipyRestMs("0"), 60_000);
  assert.equal(klipyRestMs("5"), 5_000);
  assert.equal(klipyRestMs("86400"), 600_000);
});

test("images have a roomier rate limit than searches", () => {
  const options = buildAuthOptions(loadConfig(ENV), { pool: null, send: async () => {} });
  assert.deepEqual(options.rateLimit.customRules["/commy/media"], { window: 60, max: 1200 });
});

test("game search reuses the Twitch app token", async () => {
  const { call, signUp, log } = makeAuth({ TWITCH_CLIENT_ID: "tw", TWITCH_CLIENT_SECRET: "tws" });
  const cookie = await signUp("games@example.test");
  assert.equal((await call("GET", "/commy/games/search", { query: { q: "portal" } })).status, 401);

  const r = await call("GET", "/commy/games/search", { cookie, query: { q: "portal" } });
  assert.equal(r.status, 200, JSON.stringify(r.json));
  assert.deepEqual(r.json.results, [{ id: 72, name: "Portal 2", cover: "co1rs4", year: 2011, steam: 620 }]);
  await call("GET", "/commy/games/search", { cookie, query: { q: "half life" } });
  assert.equal(log.filter((l) => l.url.startsWith("https://id.twitch.tv/")).length, 1, "one token for both searches");
  const igdb = log.find((l) => l.url.startsWith("https://api.igdb.com/"));
  assert.equal(igdb.init.headers["Client-ID"], "tw");
  assert.match(igdb.init.body, /^search "portal";/);
  assert.match(igdb.init.body, /external_games\.external_game_source,external_games\.uid/);

  const short = await call("GET", "/commy/games/search", { cookie, query: { q: "p" } });
  assert.deepEqual(short.json.results, []);
});

test("only GIF and cover image URLs are accepted for loading", () => {
  assert.ok(mediaUrl("https://static.klipy.com/ii/4e7b/fd/3b/5wGhb3j5.gif"));
  assert.ok(mediaUrl("https://images.igdb.com/igdb/image/upload/t_thumb/co1rs4.jpg"));
  assert.ok(mediaUrl("https://media2.giphy.com/media/v1.Y2lkPTc5MGI3NjExYWJjZGVm/200w.gif?cid=790b7611abcdef&ep=v1_gifs_search&rid=200w.gif&ct=g"));
  assert.ok(mediaUrl("https://media.giphy.com/media/3o7aD2saalBwwftBIY/giphy-downsized-medium.gif"));
  assert.ok(mediaUrl("https://media0.giphy.com/media/3o7aD2saalBwwftBIY/giphy.webp"));
  assert.ok(mediaUrl("https://i.giphy.com/3o7aD2saalBwwftBIY.gif"));
  assert.ok(mediaUrl("https://media.giphy.com/media/v1.Y2lkPTc5MGI3NjExNHB4eHQ3b2F4cHd4/l0MYt5jPR6QX5pnqM/giphy.gif"));
  assert.ok(mediaUrl("https://media1.giphy.com/media/v1.Y2lkPTc5MGI3NjEx/3o7TKSjRrfIPjeiVyM/giphy.gif?cid=790b7611&ep=v1_gifs&rid=giphy.gif&ct=g"));
  assert.ok(mediaUrl("https://media.tenor.com/x8v1oNUOmg4AAAAC/rickroll-roll.gif"));
  assert.ok(mediaUrl("https://media1.tenor.com/m/x8v1oNUOmg4AAAAC/rickroll-roll.gif"));
  assert.ok(mediaUrl("https://c.tenor.com/x8v1oNUOmg4AAAAC/tenor.gif"));
  assert.ok(mediaUrl("https://i.ytimg.com/vi/Sp0ZZuNrXh8/sddefault.jpg"));
  assert.ok(mediaUrl("https://i.ytimg.com/vi_webp/Sp0ZZuNrXh8/hqdefault.webp"));
  assert.ok(mediaUrl("https://i9.ytimg.com/vi/Sp0ZZuNrXh8/hq720.jpg?sqp=-oaymwEcCNAFEJQDSFXyq4qpAw4IARUAAIhCGAFwAcABBg&rs=AOn4CLA"));
  assert.ok(mediaUrl("https://img.youtube.com/vi/Sp0ZZuNrXh8/hqdefault.jpg"));
  assert.ok(mediaUrl("https://img.youtube.com/vi_webp/Sp0ZZuNrXh8/hqdefault.webp"));
  assert.ok(mediaUrl("https://cdn3.emoji.gg/emojis/4384_falco_stare.png"));
  assert.ok(mediaUrl("https://cdn3.emoji.gg/emojis/9025-party-blob.gif"));
  assert.equal(mediaUrl("https://cdn3.emoji.gg/stickers/790374-smile.png"), null);
  assert.equal(mediaUrl("https://cdn3.emoji.gg/emojis/x.png?size=1"), null);
  for (const bad of [
    "https://media10.giphy.com/media/3o7aD2saalBwwftBIY/giphy.gif",
    "https://api.giphy.com/v1/gifs/search",
    "https://giphy.com/gifs/3o7aD2saalBwwftBIY",
    "https://media1.giphy.com/media/3o7aD2saalBwwftBIY/giphy.mp4",
    "https://media1.giphy.com/media/3o7aD2saalBwwftBIY/giphy.gif?" + "x".repeat(300),
    "https://media1.giphy.com/media/3o7aD2saalBwwftBIY/giphy.gif#frag",
    "https://media1.giphy.com/media/a/b/c/giphy.gif",
    "https://media1.giphy.com/media/v1.x/../giphy.gif",
    "https://tenor.com/view/rickroll-roll-gif-4726",
    "https://media.tenor.com/x8v1oNUOmg4AAAAC/rickroll-roll.gif?size=2",
    "https://media.tenor.com/x8v1oNUOmg4AAAAC/rickroll-roll.mp4",
    "https://media.tenor.com.evil.example/x8v1oNUOmg4AAAAC/a.gif",
    "https://i.ytimg.com/vi/short/sddefault.jpg",
    "https://i.ytimg.com/an/Sp0ZZuNrXh8/sddefault.jpg",
    "https://i.ytimg.com/vi/Sp0ZZuNrXh8/sddefault.png",
    "https://i.ytimg.com/vi/Sp0ZZuNrXh8/../sddefault.jpg",
    "https://i.ytimg.com.evil.example/vi/Sp0ZZuNrXh8/sddefault.jpg",
    "https://www.youtube.com/vi/Sp0ZZuNrXh8/hqdefault.jpg",
    "https://img.youtube.com.evil.example/vi/Sp0ZZuNrXh8/hqdefault.jpg",
    "https://user:pw@media1.giphy.com/media/3o7aD2saalBwwftBIY/giphy.gif",
    "http://static.klipy.com/a.gif",
    "https://api.klipy.com/api/v1/key/gifs/search",
    "https://static.klipy.com.evil.example/a.gif",
    "https://user:pw@static.klipy.com/a.gif",
    "https://static.klipy.com:8443/a.gif",
    "https://static.klipy.com/a%2F..%2Fb.gif",
    "https://images.igdb.com/igdb/image/upload/t_thumb/co1rs4.jpg?x=1",
    "https://images.igdb.com/other/path.jpg",
    "https://169.254.169.254/latest/meta-data",
    "file:///etc/passwd",
    "not a url",
  ]) {
    assert.equal(mediaUrl(bad), null, bad);
  }
});

test("media hosts match exactly, with one pattern for the numbered GIPHY hosts", () => {
  assert.equal(mediaHost("static.klipy.com").host, "static.klipy.com");
  for (const host of ["media.giphy.com", "media0.giphy.com", "media4.giphy.com", "i.giphy.com", "media.tenor.com", "media1.tenor.com", "c.tenor.com", "i.ytimg.com", "i9.ytimg.com", "img.youtube.com"]) assert.ok(mediaHost(host), host);
  for (const host of ["klipy.com", "static.klipy.com.evil.example", "xstatic.klipy.com", "media00.giphy.com", "giphy.com", "ytimg.com", "i10.ytimg.com", "youtube.com", "www.youtube.com", ""]) {
    assert.equal(mediaHost(host), null, host);
  }
});

test("images load through the server for signed in apps only", async () => {
  const { call, signUp, log } = makeAuth();
  const gif = "https://static.klipy.com/ii/4e7b/fd/3b/5wGhb3j5.gif";
  assert.equal((await call("GET", "/commy/media", { query: { u: gif } })).status, 401);
  assert.equal(log.length, 0, "no upstream call without a session");

  const cookie = await signUp("media@example.test");
  const r = await call("GET", "/commy/media", { cookie, query: { u: gif } });
  assert.equal(r.status, 200);
  assert.equal(r.type, "image/gif");
  assert.deepEqual(r.bytes, GIF_BYTES);
  assert.equal(r.headers.get("x-content-type-options"), "nosniff");
  assert.equal(log[0].init.redirect, "error", "redirects never leave the allowed hosts");

  await call("GET", "/commy/media", { cookie, query: { u: gif } });
  assert.equal(log.length, 1);

  const cover = await call("GET", "/commy/media", { cookie, query: { u: "https://images.igdb.com/igdb/image/upload/t_thumb/co1rs4.jpg" } });
  assert.equal(cover.type, "image/jpeg");
  const giphy = await call("GET", "/commy/media", { cookie, query: { u: "https://media3.giphy.com/media/3o7aD2saalBwwftBIY/200w.gif?cid=790b7611abcdef&rid=200w.gif&ct=g" } });
  assert.equal(giphy.status, 200);
  assert.equal(giphy.type, "image/gif");

  assert.equal((await call("GET", "/commy/media", { cookie, query: { u: "https://example.org/a.gif" } })).status, 400);
  const before = log.length;
  assert.equal((await call("GET", "/commy/media", { cookie, query: { u: "https://static.klipy.com/page.html" } })).status, 502);
  assert.equal(log.length, before + 1);
});
