import assert from "node:assert/strict";
import { test } from "node:test";
import { betterAuth } from "better-auth";
import { memoryAdapter } from "better-auth/adapters/memory";
import { sealedAtRest } from "../src/at-rest.js";
import { buildAuthOptions } from "../src/auth.js";
import { discoveryDocument, loadConfig } from "../src/config.js";
import {
  CODE_ALPHABET,
  CODE_LENGTH,
  clampDays,
  expiryFor,
  NEVER,
  generateCode,
  normalizeCode,
  normalizeName,
  customName,
  hashRevokeSecret,
  MAX_CUSTOM_PER_ACCOUNT,
  isPlainTicket,
  validTicket,
  MAX_WRONG_KEYS,
  MAX_WRONG_PASSWORDS,
} from "../src/invites.js";
import { randomBytes } from "node:crypto";

const ORIGIN = "http://localhost:3001";
const TICKET = "sealed1." + "AbCd-_0123456789".repeat(5);
const PLAIN_TICKET = "commy" + "abcdefgh234567".repeat(5);
const ENV = { BETTER_AUTH_SECRET: "test-secret-".repeat(4), DATABASE_URL: "postgres://unused", BETTER_AUTH_URL: ORIGIN };

function makeAuth(extraEnv = {}) {
  const options = buildAuthOptions(loadConfig({ ...ENV, ...extraEnv }), { pool: null, send: async () => {} });
  const db = { user: [], session: [], commyIdentity: [], account: [], verification: [], deviceCode: [], linkedDevice: [], deviceRequest: [], invite: [], inviteBackground: [], invitePicture: [], inviteClaim: [], doorbellRing: [] };
  options.database = sealedAtRest(memoryAdapter(db), options.secret);
  options.rateLimit = { enabled: false };
  const auth = betterAuth(options);
  const call = async (method, path, { body, cookie, query } = {}) => {
    const url = new URL(`${ORIGIN}/api/auth${path}`);
    for (const [k, v] of Object.entries(query ?? {})) url.searchParams.set(k, v);
    const headers = cookie ? { origin: ORIGIN, cookie } : {};
    if (body) headers["content-type"] = "application/json";
    const res = await auth.handler(new Request(url, { method, headers, body: body ? JSON.stringify(body) : undefined }));
    const text = await res.text();
    return { status: res.status, json: text ? JSON.parse(text) : null, setCookie: res.headers.get("set-cookie") };
  };
  const signUp = async (email) => {
    const r = await call("POST", "/sign-up/email", {
      cookie: "x=1",
      body: { email, password: "correct horse battery", name: "T" },
    });
    assert.equal(r.status, 200, JSON.stringify(r.json));
    return { cookie: r.setCookie.split(";")[0], id: r.json.user.id };
  };
  return { db, call, signUp };
}

test("codes use an unambiguous alphabet", () => {
  for (let i = 0; i < 200; i++) {
    const code = generateCode();
    assert.equal(code.length, CODE_LENGTH);
    assert.ok([...code].every((c) => CODE_ALPHABET.includes(c)));
    assert.equal(normalizeCode(code.toLowerCase()), code);
  }
  for (const bad of ["", "ABC", "ABCDEFGO", "ABCDEFG1", "ABCDEFGHJ", "../../xx", null]) {
    assert.equal(normalizeCode(bad), null);
  }
});

test("only sealed tickets are accepted", () => {
  assert.equal(validTicket(` ${TICKET} `), TICKET);
  assert.equal(validTicket(PLAIN_TICKET), null, "a plain ticket would reveal the server");
  assert.ok(isPlainTicket(PLAIN_TICKET));
  assert.equal(validTicket("sealed1.short"), null);
  assert.equal(validTicket("sealed1." + "a".repeat(30) + "+/="), null);
  assert.equal(validTicket("https://evil.example/" + "a".repeat(50)), null);
  assert.equal(validTicket("sealed1." + "a".repeat(9000)), null);
});

test("expiry is clamped by account state", () => {
  assert.equal(clampDays(undefined, false), 7);
  assert.equal(clampDays(30, false), 7);
  assert.equal(clampDays(30, true), 30);
  assert.equal(clampDays(90, true), 30);
  assert.equal(clampDays(0, true), 1);
  assert.equal(clampDays(-5, false), 1);
});

test("discovery advertises invite endpoints", () => {
  const d = discoveryDocument(loadConfig({ ...ENV, INVITES_REQUIRE_ACCOUNT: "true" }));
  assert.equal(d.invites.linkPrefix, `${ORIGIN}/i/`);
  assert.equal(d.invites.requireAccount, true);
  assert.equal(d.endpoints.resolveInvite, `${ORIGIN}/api/auth/commy/invites/resolve`);
});

test("anonymous create, dedupe, resolve and expiry", async () => {
  const { db, call } = makeAuth();
  const created = await call("POST", "/commy/invites/create", {
    body: { ticket: TICKET, serverName: "Rust Club", expiresInDays: 30 },
  });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  assert.match(created.json.url, new RegExp(`^${ORIGIN}/i/[${CODE_ALPHABET}]{8}$`));
  assert.equal(created.json.serverName, null, "a server name sent by an old client is ignored");
  assert.equal(created.json.sealed, true);
  assert.equal(db.invite[0].serverName, "", "nothing names the server");
  assert.equal(created.json.ticket, undefined, "create never echoes the ticket");
  const days = (new Date(created.json.expiresAt) - Date.now()) / 86400000;
  assert.ok(days > 6.9 && days <= 7, "anonymous links last at most 7 days");

  const again = await call("POST", "/commy/invites/create", { body: { ticket: TICKET } });
  assert.equal(again.json.code, created.json.code);
  assert.equal(db.invite.length, 1);

  const resolved = await call("GET", "/commy/invites/resolve", { query: { code: created.json.code.toLowerCase() } });
  assert.equal(resolved.status, 200);
  assert.equal(resolved.json.ticket, TICKET);
  assert.equal(resolved.json.serverName, null);

  db.invite[0].expiresAt = new Date(Date.now() - 1000);
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: created.json.code } })).status, 404);
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: "nope" } })).status, 404);
});

test("expiry choices map to fixed lengths", () => {
  const now = new Date("2026-10-16T12:00:00Z");
  assert.equal(expiryFor("15m", now).toISOString(), "2026-10-16T12:15:00.000Z");
  assert.equal(expiryFor("1h", now).toISOString(), "2026-10-16T13:00:00.000Z");
  assert.equal(expiryFor("4h", now).toISOString(), "2026-10-16T16:00:00.000Z");
  assert.equal(expiryFor("12h", now).toISOString(), "2026-10-17T00:00:00.000Z");
  assert.equal(expiryFor("1d", now).toISOString(), "2026-10-17T12:00:00.000Z");
  assert.equal(expiryFor("30d", now).toISOString(), "2026-11-15T12:00:00.000Z");
  assert.equal(expiryFor("never", now), NEVER);
  assert.equal(expiryFor("90d", now), null);
  assert.equal(expiryFor("__proto__", now), null);
});

test("creators pick the expiry, never for signed in creators, and the row holds nothing else new", async () => {
  const { db, call, signUp } = makeAuth({ INVITES_MAX_PERMANENT: "2" });
  const hour = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, expiresIn: "1h" } });
  assert.equal(hour.status, 200, JSON.stringify(hour.json));
  const mins = (new Date(hour.json.expiresAt) - Date.now()) / 60000;
  assert.ok(mins > 59 && mins <= 60);
  assert.equal(hour.json.permanent, false);

  const month = await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "a", expiresIn: "30d" } });
  assert.ok((new Date(month.json.expiresAt) - Date.now()) / 86400000 > 29.9, "anonymous apps may pick 30 days");

  const anonymous = await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "b", expiresIn: "never" } });
  assert.equal(anonymous.status, 401, "a link that never expires needs an account");
  assert.match(anonymous.json.message, /Sign in/);
  assert.equal(db.invite.length, 2);

  const { cookie, id } = await signUp("forever@example.test");
  const forever = await call("POST", "/commy/invites/create", { cookie, body: { ticket: TICKET + "b", expiresIn: "never" } });
  assert.equal(forever.status, 200, JSON.stringify(forever.json));
  assert.equal(forever.json.expiresAt, null);
  assert.equal(forever.json.permanent, true);
  const row = db.invite.find((r) => r.code === forever.json.code);
  assert.deepEqual(Object.keys(row).sort(), ["code", "createdAt", "createdBy", "expiresAt", "id", "serverName", "ticket"]);
  assert.equal(row.serverName, "");
  assert.equal(row.createdBy, id);
  assert.equal(row.ticket, TICKET + "b", "only the sealed invite, nothing readable");

  await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "c", expiresIn: "1d" } });
  const resolved = await call("GET", "/commy/invites/resolve", { query: { code: forever.json.code } });
  assert.equal(resolved.status, 200);
  assert.equal(resolved.json.expiresAt, null);

  assert.equal((await call("POST", "/commy/invites/create", { cookie, body: { ticket: TICKET + "d", expiresIn: "never" } })).status, 200);
  const full = await call("POST", "/commy/invites/create", { cookie, body: { ticket: TICKET + "e", expiresIn: "never" } });
  assert.equal(full.status, 403, "permanent links are capped");
  assert.equal((await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "f", expiresIn: "2y" } })).status, 400);
});

test("invalid and plain tickets are refused", async () => {
  const { db, call } = makeAuth();
  const r = await call("POST", "/commy/invites/create", { body: { ticket: "javascript:alert(1)" } });
  assert.equal(r.status, 400);
  const plain = await call("POST", "/commy/invites/create", { body: { ticket: PLAIN_TICKET, serverName: "Rust Club" } });
  assert.equal(plain.status, 400);
  assert.match(plain.json.message, /Update Commy/);
  assert.equal(db.invite.length, 0);
});

test("plain invites made before sealing still resolve until they expire", async () => {
  const { db, call } = makeAuth();
  const now = new Date();
  db.invite.push({
    id: "old", code: "AB23CD45", ticket: PLAIN_TICKET, serverName: "Rust Club", createdBy: null,
    createdAt: now, expiresAt: new Date(now.getTime() + 86400000),
  });
  const r = await call("GET", "/commy/invites/resolve", { query: { code: "AB23CD45" } });
  assert.equal(r.status, 200);
  assert.equal(r.json.ticket, PLAIN_TICKET);
  assert.equal(r.json.serverName, "Rust Club");
  assert.equal(r.json.sealed, false);
});

test("servers can require an account, and only the creator can revoke", async () => {
  const { call, signUp } = makeAuth({ INVITES_REQUIRE_ACCOUNT: "true" });
  assert.equal((await call("POST", "/commy/invites/create", { body: { ticket: TICKET } })).status, 401);

  const alice = (await signUp("alice@example.test")).cookie;
  const bob = (await signUp("bob@example.test")).cookie;

  const created = await call("POST", "/commy/invites/create", { cookie: alice, body: { ticket: TICKET, expiresInDays: 30 } });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  const days = (new Date(created.json.expiresAt) - Date.now()) / 86400000;
  assert.ok(days > 29.9, "signed in users get the longer expiry");

  await call("POST", "/commy/invites/revoke", { cookie: bob, body: { code: created.json.code } });
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: created.json.code } })).status, 200);
  await call("POST", "/commy/invites/revoke", { cookie: alice, body: { code: created.json.code } });
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: created.json.code } })).status, 404);
});

const SECRET = "r".repeat(43);
const BACKGROUND = "sealed1." + "Bg-_0123456789xyz".repeat(10);

test("custom names are short and plain, and may be eight characters long", () => {
  assert.equal(normalizeName(" Pixel-Pioneers "), "pixel-pioneers");
  assert.equal(customName("team42"), "team42");
  assert.equal(customName("Gabagool"), "gabagool");
  assert.equal(customName("partyzzz"), "partyzzz");
  for (const bad of ["ab", "-lead", "trail-", "two--dashes", "has space", "a".repeat(33), "ünïcode", null]) {
    assert.equal(normalizeName(bad), null, String(bad));
  }
  assert.equal(normalizeName("admin"), "admin");
  assert.equal(customName("admin"), null, "reserved names can still be looked up but never claimed");
});

test("signed in creators claim a custom name, keep it, and nobody else can take it", async () => {
  const { db, call, signUp } = makeAuth();
  const body = { ticket: TICKET, expiresIn: "30d", code: "Pixel-Pioneers", revokeHash: hashRevokeSecret(SECRET) };
  assert.equal((await call("POST", "/commy/invites/create", { body })).status, 401, "a custom name needs an account");

  const alice = await signUp("alice@example.test");
  const bob = await signUp("bob@example.test");
  const created = await call("POST", "/commy/invites/create", { cookie: alice.cookie, body });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  assert.equal(created.json.url, `${ORIGIN}/i/pixel-pioneers`);
  assert.equal(db.invite[0].custom, true);

  const resolved = await call("GET", "/commy/invites/resolve", { query: { code: "PIXEL-pioneers" } });
  assert.equal(resolved.status, 200);
  assert.equal(resolved.json.ticket, TICKET);
  assert.equal(resolved.json.hasBackground, false);

  const stolen = await call("POST", "/commy/invites/create", { cookie: bob.cookie, body: { ...body, ticket: TICKET + "x" } });
  assert.equal(stolen.status, 409);
  const moved = await call("POST", "/commy/invites/create", { cookie: alice.cookie, body: { ...body, ticket: TICKET + "y", expiresIn: "1d" } });
  assert.equal(moved.status, 200);
  assert.equal(db.invite.length, 1, "the owner points the same name at a new invite");
  assert.equal(db.invite[0].ticket, TICKET + "y");

  for (const code of ["admin", "x"]) {
    assert.equal((await call("POST", "/commy/invites/create", { cookie: alice.cookie, body: { ...body, code } })).status, 400, code);
  }
  for (let i = 1; i < MAX_CUSTOM_PER_ACCOUNT; i++) {
    const r = await call("POST", "/commy/invites/create", { cookie: alice.cookie, body: { ...body, ticket: `${TICKET}${i}`, code: `name-${i}` } });
    assert.equal(r.status, 200, JSON.stringify(r.json));
  }
  const over = await call("POST", "/commy/invites/create", { cookie: alice.cookie, body: { ...body, code: "one-too-many" } });
  assert.equal(over.status, 403);

  db.invite.find((r) => r.code === "pixel-pioneers").expiresAt = new Date(Date.now() - 1000);
  const after = await call("POST", "/commy/invites/create", { cookie: bob.cookie, body: { ...body, ticket: TICKET + "z" } });
  assert.equal(after.status, 200, "an expired name is free again");
});

test("an eight character name that reads like a code still opens its own invite", async () => {
  const { db, call, signUp } = makeAuth();
  const alice = await signUp("alice@example.test");
  const bob = await signUp("bob@example.test");
  const body = { ticket: TICKET, expiresIn: "30d", code: "PartyZZZ", revokeHash: hashRevokeSecret(SECRET) };
  const created = await call("POST", "/commy/invites/create", { cookie: alice.cookie, body });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  assert.equal(created.json.url, `${ORIGIN}/i/partyzzz`);
  for (const code of ["partyzzz", "PARTYZZZ", "PartyZZZ"]) {
    const resolved = await call("GET", "/commy/invites/resolve", { query: { code } });
    assert.equal(resolved.status, 200, code);
    assert.equal(resolved.json.code, "partyzzz");
  }
  const gabagool = await call("POST", "/commy/invites/create", { cookie: alice.cookie, body: { ...body, ticket: TICKET + "g", code: "gabagool" } });
  assert.equal(gabagool.status, 200, JSON.stringify(gabagool.json));
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: "gabagool" } })).json.ticket, TICKET + "g");

  db.invite.push({ ...db.invite[0], id: "random", code: "KQ7M3N4P", custom: false, createdBy: bob.id, ticket: TICKET + "r" });
  const clash = await call("POST", "/commy/invites/create", { cookie: alice.cookie, body: { ...body, ticket: TICKET + "c", code: "kq7m3n4p" } });
  assert.equal(clash.status, 409, "a name cannot take over a random code");

  await call("POST", "/commy/invites/revoke", { cookie: alice.cookie, body: { code: "PARTYZZZ" } });
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: "partyzzz" } })).status, 404);
});

test("whoever holds the revoke secret can revoke, without an account", async () => {
  const { db, call } = makeAuth();
  const created = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, expiresIn: "7d", revokeHash: hashRevokeSecret(SECRET) } });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  assert.equal(db.invite[0].revokeHash, hashRevokeSecret(SECRET), "only a hash of the secret is kept");
  assert.equal((await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "a", revokeHash: "nope" } })).status, 400);

  const wrong = await call("POST", "/commy/invites/revoke", { body: { code: created.json.code, secret: "s".repeat(43) } });
  assert.equal(wrong.status, 403, "a wrong secret is refused so the maker knows the link still works");
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: created.json.code } })).status, 200);
  await call("POST", "/commy/invites/revoke", { body: { code: created.json.code, secret: SECRET } });
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: created.json.code } })).status, 404);

  const old = await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "b" } });
  await call("POST", "/commy/invites/revoke", { body: { code: old.json.code, secret: SECRET } });
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: old.json.code } })).status, 200, "links made without a hash need their creator");
});

test("posting someone else's ticket again never takes over its revoke key or expiry", async () => {
  const { db, call } = makeAuth();
  const created = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, expiresIn: "7d", revokeHash: hashRevokeSecret(SECRET) } });
  const before = db.invite.find((r) => r.code === created.json.code).expiresAt;
  const other = "o".repeat(43);
  const repost = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, expiresIn: "30d", revokeHash: hashRevokeSecret(other) } });
  assert.equal(repost.status, 200);
  assert.notEqual(repost.json.code, created.json.code, "a different revoke key gets its own link");
  const row = db.invite.find((r) => r.code === created.json.code);
  assert.equal(row.revokeHash, hashRevokeSecret(SECRET));
  assert.equal(String(row.expiresAt), String(before));
  const same = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, expiresIn: "30d", revokeHash: hashRevokeSecret(SECRET) } });
  assert.equal(same.json.code, created.json.code, "the maker can refresh their own link");
  assert.equal((await call("POST", "/commy/invites/revoke", { body: { code: created.json.code, secret: other } })).status, 403);
  assert.equal((await call("POST", "/commy/invites/revoke", { body: { code: created.json.code, secret: SECRET } })).status, 200);
});

test("an invite background is stored sealed, needs an account and goes with its link", async () => {
  const { db, call, signUp } = makeAuth();
  const body = { ticket: TICKET, expiresIn: "7d", background: BACKGROUND, revokeHash: hashRevokeSecret(SECRET) };
  assert.equal((await call("POST", "/commy/invites/create", { body })).status, 401);
  const { cookie } = await signUp("bg@example.test");
  assert.equal((await call("POST", "/commy/invites/create", { cookie, body: { ...body, background: "data:image/png;base64,AAAA" } })).status, 400);
  assert.equal((await call("POST", "/commy/invites/create", { cookie, body: { ...body, background: "sealed1." + "a".repeat(700000) } })).status, 400);

  const created = await call("POST", "/commy/invites/create", { cookie, body });
  assert.equal(created.status, 200, JSON.stringify(created.json));
  assert.deepEqual(Object.keys(db.inviteBackground[0]).sort(), ["code", "data", "expiresAt", "id"]);
  const resolved = await call("GET", "/commy/invites/resolve", { query: { code: created.json.code } });
  assert.equal(resolved.json.hasBackground, true);
  const fetched = await call("GET", "/commy/invites/background", { query: { code: created.json.code } });
  assert.equal(fetched.status, 200);
  assert.equal(fetched.json.background, BACKGROUND);

  const plain = await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "p" } });
  assert.equal((await call("GET", "/commy/invites/background", { query: { code: plain.json.code } })).status, 404);

  await call("POST", "/commy/invites/revoke", { body: { code: created.json.code, secret: SECRET } });
  assert.equal(db.inviteBackground.length, 0, "revoking drops the background too");
  assert.equal((await call("GET", "/commy/invites/background", { query: { code: created.json.code } })).status, 404);

  const again = await call("POST", "/commy/invites/create", { cookie, body: { ...body, ticket: TICKET + "q" } });
  db.invite.find((r) => r.code === again.json.code).expiresAt = new Date(Date.now() - 1000);
  db.inviteBackground[0].expiresAt = new Date(Date.now() - 1000);
  assert.equal((await call("GET", "/commy/invites/background", { query: { code: again.json.code } })).status, 404);
  await call("POST", "/commy/invites/create", { body: { ticket: TICKET + "r" } });
  assert.equal(db.inviteBackground.length, 0, "expired backgrounds are swept");
});

const CARD = "sealed1." + "CaRd-_0123456789".repeat(5);
const proof = () => randomBytes(32).toString("hex");
const claimId = () => randomBytes(16).toString("base64url");

async function keyedInvite(call, extra = {}) {
  const key = proof();
  const code = generateCode();
  const made = await call("POST", "/commy/invites/create", {
    body: { ticket: TICKET, card: CARD, keyHash: hashRevokeSecret(key), inviteCode: code, expiresIn: "1d", ...extra },
  });
  assert.equal(made.status, 200, JSON.stringify(made.json));
  return { key, code, made };
}

const open = (call, code, key) => call("GET", "/commy/invites/open", { query: { code, proof: key } });
const claim = (call, code, key, id, password) =>
  call("GET", "/commy/invites/claim", { query: { code, proof: key, claim: id, ...(password ? { password } : {}) } });

test("a short-key invite keeps its ticket until someone proves they hold the key", async () => {
  const { db, call } = makeAuth();
  const { key, code, made } = await keyedInvite(call);
  assert.equal(made.json.code, code, "the app picks the code its key is locked to");
  assert.equal(made.json.keyed, true);
  assert.equal(db.invite[0].keyHash, hashRevokeSecret(key));

  const old = await call("GET", "/commy/invites/resolve", { query: { code } });
  assert.equal(old.status, 400);
  assert.match(old.json.message, /Update Commy/);
  const stub = await call("GET", "/commy/invites/resolve", { query: { code, v: "2" } });
  assert.equal(stub.status, 200);
  assert.equal(stub.json.keyed, true);
  assert.equal(stub.json.ticket, undefined);
  assert.equal(stub.json.card, undefined);

  const wrong = await open(call, code, proof());
  assert.equal(wrong.status, 404);
  assert.equal(db.invite[0].wrongKeys, 1);
  const opened = await open(call, code, key);
  assert.equal(opened.status, 200);
  assert.equal(opened.json.card, CARD);
  assert.equal(opened.json.ticket, undefined, "a preview never hands out the ticket");
  assert.equal(opened.json.needsPassword, false);
  assert.equal(opened.json.usesLeft, null);

  for (let i = 0; i < 3; i++) assert.equal((await claim(call, code, key, claimId())).json.ticket, TICKET, "no limit means no limit");
  assert.equal((await claim(call, code, proof(), claimId())).status, 404);
});

test("the server picture rides sealed with a short-key invite, without an account, and goes with its link", async () => {
  const { db, call } = makeAuth();
  const PICTURE = "sealed1." + "PiCt-_0123456789".repeat(5);
  const bad = await call("POST", "/commy/invites/create", {
    body: { ticket: TICKET + "x", card: CARD, keyHash: hashRevokeSecret(proof()), inviteCode: generateCode(), picture: "data:image/png;base64,AAAA" },
  });
  assert.equal(bad.status, 400);
  const huge = await call("POST", "/commy/invites/create", {
    body: { ticket: TICKET + "y", card: CARD, keyHash: hashRevokeSecret(proof()), inviteCode: generateCode(), picture: "sealed1." + "a".repeat(400000) },
  });
  assert.equal(huge.status, 400);

  const { key, code } = await keyedInvite(call, { picture: PICTURE });
  assert.deepEqual(Object.keys(db.invitePicture[0]).sort(), ["code", "data", "expiresAt", "id"]);
  assert.equal((await open(call, code, key)).json.picture, PICTURE);
  assert.equal((await open(call, code, proof())).json.picture, undefined, "the picture needs the key");
  const stub = await call("GET", "/commy/invites/resolve", { query: { code, v: "2" } });
  assert.equal(stub.json.picture, undefined);
  const plain = await keyedInvite(call);
  assert.equal((await open(call, plain.code, plain.key)).json.picture, null);

  db.invite.find((r) => r.code === code).expiresAt = new Date(Date.now() - 1000);
  db.invitePicture[0].expiresAt = new Date(Date.now() - 1000);
  await keyedInvite(call);
  assert.equal(db.invitePicture.length, 0, "expired pictures are swept");

  const kept = await keyedInvite(call, { picture: PICTURE, revokeHash: hashRevokeSecret(SECRET) });
  assert.equal(db.invitePicture.length, 1);
  assert.equal((await call("POST", "/commy/invites/revoke", { body: { code: kept.code, secret: SECRET } })).status, 200);
  assert.equal(db.invitePicture.length, 0, "revoking drops the picture too");
});

test("a one-person invite stops working for everyone after the first person", async () => {
  const { db, call } = makeAuth();
  const { key, code } = await keyedInvite(call, { maxUses: 1 });
  assert.equal((await open(call, code, key)).json.usesLeft, 1);
  const first = claimId();
  assert.equal((await claim(call, code, key, first)).json.ticket, TICKET);
  assert.equal((await claim(call, code, key, first)).json.ticket, TICKET, "the same person can ask again after a dropped reply");
  const secondPerson = await claim(call, code, key, claimId());
  assert.equal(secondPerson.status, 410);
  assert.equal(secondPerson.json.ticket, undefined);
  assert.equal((await open(call, code, key)).json.usesLeft, 0);
  assert.equal(db.inviteClaim.length, 1);
  assert.equal((await claim(call, code, key, "short")).status, 400);
});

test("use limits are counted per person", async () => {
  const { call } = makeAuth();
  const { key, code } = await keyedInvite(call, { maxUses: 3 });
  for (let i = 0; i < 3; i++) assert.equal((await claim(call, code, key, claimId())).status, 200);
  assert.equal((await claim(call, code, key, claimId())).status, 410);
});

test("an invite password is checked before a use is spent and gives up after a few wrong tries", async () => {
  const { db, call } = makeAuth();
  const password = proof();
  const { key, code } = await keyedInvite(call, { maxUses: 1, passwordHash: hashRevokeSecret(password) });
  assert.equal((await open(call, code, key)).json.needsPassword, true);
  const missing = await claim(call, code, key, claimId());
  assert.equal(missing.status, 403);
  assert.match(missing.json.message, /needs a password/);
  for (let i = 1; i < MAX_WRONG_PASSWORDS; i++) {
    const wrong = await claim(call, code, key, claimId(), proof());
    assert.equal(wrong.status, 403);
    assert.match(wrong.json.message, new RegExp(`${MAX_WRONG_PASSWORDS - i} tr`));
  }
  assert.equal(db.inviteClaim.length, 0, "wrong passwords spend no uses");
  assert.equal((await claim(call, code, key, claimId(), password)).json.ticket, TICKET);

  const second = await keyedInvite(call, { passwordHash: hashRevokeSecret(password) });
  for (let i = 0; i < MAX_WRONG_PASSWORDS; i++) await claim(call, second.code, second.key, claimId(), proof());
  assert.equal((await claim(call, second.code, second.key, claimId(), password)).status, 404, "the invite is gone");
});

test("too many wrong keys end the invite", async () => {
  const { db, call } = makeAuth();
  const { key, code } = await keyedInvite(call);
  db.invite[0].wrongKeys = MAX_WRONG_KEYS - 1;
  assert.equal((await open(call, code, proof())).status, 404);
  assert.equal((await open(call, code, key)).status, 404);
  assert.equal(db.invite.length, 0);
});

test("limits and passwords need a short key, and codes chosen by the app are checked", async () => {
  const { call } = makeAuth();
  assert.equal((await call("POST", "/commy/invites/create", { body: { ticket: TICKET, maxUses: 1 } })).status, 400);
  assert.equal((await call("POST", "/commy/invites/create", { body: { ticket: TICKET, passwordHash: hashRevokeSecret("x") } })).status, 400);
  const noCard = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, keyHash: hashRevokeSecret("x"), inviteCode: generateCode() } });
  assert.equal(noCard.status, 400);
  const badCode = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, card: CARD, keyHash: hashRevokeSecret("x"), inviteCode: "../../x" } });
  assert.equal(badCode.status, 400);
  const { code } = await keyedInvite(call);
  const clash = await call("POST", "/commy/invites/create", { body: { ticket: TICKET, card: CARD, keyHash: hashRevokeSecret("y"), inviteCode: code } });
  assert.equal(clash.status, 409);
  assert.equal((await call("POST", "/commy/invites/create", { body: { ticket: TICKET, card: CARD, keyHash: "nothex", inviteCode: generateCode() } })).status, 400);
});

test("revoking a short-key invite clears who used it", async () => {
  const { db, call } = makeAuth();
  const revoke = "revoke-secret";
  const { key, code } = await keyedInvite(call, { maxUses: 2, revokeHash: hashRevokeSecret(revoke) });
  await claim(call, code, key, claimId());
  assert.equal(db.inviteClaim.length, 1);
  assert.equal((await call("POST", "/commy/invites/revoke", { body: { code, secret: revoke } })).status, 200);
  assert.equal(db.invite.length, 0);
  assert.equal(db.inviteClaim.length, 0);
});

test("a custom name can carry a short key, a limit and a background", async () => {
  const { db, call, signUp } = makeAuth();
  const { cookie } = await signUp("keyed-custom@example.com");
  const key = proof();
  const background = "sealed1." + "BgBg-_0123456789".repeat(5);
  const made = await call("POST", "/commy/invites/create", {
    cookie,
    body: { ticket: TICKET, card: CARD, keyHash: hashRevokeSecret(key), code: "pixel-pioneers", maxUses: 5, background, expiresIn: "4h" },
  });
  assert.equal(made.status, 200, JSON.stringify(made.json));
  assert.equal(made.json.code, "pixel-pioneers");
  assert.equal(made.json.keyed, true);
  assert.equal(db.invite[0].maxUses, 5);
  assert.equal((await call("GET", "/commy/invites/background", { query: { code: "pixel-pioneers" } })).status, 404, "a short-key background needs the key");
  const bg = await call("GET", "/commy/invites/background", { query: { code: "pixel-pioneers", proof: key } });
  assert.equal(bg.json.background, background);
  assert.equal((await open(call, "pixel-pioneers", key)).json.hasBackground, true);
});

test("a custom link that is just a name tells apps so, and a password lock gives up after a few wrong tries", async () => {
  const { db, call, signUp } = makeAuth();
  const { cookie } = await signUp("name-only@example.com");
  const nameProof = proof();
  const made = await call("POST", "/commy/invites/create", {
    cookie,
    body: { ticket: TICKET, card: CARD, keyHash: hashRevokeSecret(nameProof), code: "pixel-pioneers", nameOnly: true, maxUses: 5 },
  });
  assert.equal(made.status, 200, JSON.stringify(made.json));
  assert.equal(made.json.url, `${ORIGIN}/i/pixel-pioneers`);
  const stub = await call("GET", "/commy/invites/resolve", { query: { code: "pixel-pioneers", v: "2" } });
  assert.deepEqual([stub.json.keyed, stub.json.nameOnly, stub.json.needsPassword, stub.json.ticket], [true, true, false, undefined]);
  assert.equal((await claim(call, "pixel-pioneers", nameProof, claimId())).json.ticket, TICKET);

  const lock = proof();
  const locked = await call("POST", "/commy/invites/create", {
    cookie,
    body: { ticket: TICKET + "b", card: CARD, keyHash: hashRevokeSecret(lock), code: "secret-club", nameOnly: true, passwordLocked: true },
  });
  assert.equal(locked.status, 200, JSON.stringify(locked.json));
  assert.equal((await call("GET", "/commy/invites/resolve", { query: { code: "secret-club", v: "2" } })).json.needsPassword, true);
  for (let i = 1; i < MAX_WRONG_PASSWORDS; i++) {
    const wrong = await open(call, "secret-club", proof());
    assert.equal(wrong.status, 403);
    assert.match(wrong.json.message, new RegExp(`That password is not right. ${MAX_WRONG_PASSWORDS - i} tr`));
  }
  const opened = await open(call, "secret-club", lock);
  assert.equal(opened.status, 200);
  assert.equal(opened.json.needsPassword, false, "the password was the lock, so there is nothing more to ask");
  assert.equal((await open(call, "secret-club", proof())).status, 403);
  assert.equal(db.invite.some((r) => r.code === "secret-club"), false, "too many wrong passwords end the invite");
});

test("only custom names can be just a name, and only those lock with their password", async () => {
  const { call, signUp } = makeAuth();
  const { cookie } = await signUp("name-only-rules@example.com");
  const create = (body) => call("POST", "/commy/invites/create", { cookie, body: { ticket: TICKET, card: CARD, keyHash: hashRevokeSecret(proof()), ...body } });
  assert.equal((await create({ inviteCode: generateCode(), nameOnly: true })).status, 400);
  assert.equal((await create({ inviteCode: generateCode(), passwordLocked: true })).status, 400);
  assert.equal((await create({ code: "pixel-pioneers", nameOnly: true, passwordHash: hashRevokeSecret("x") })).status, 400);
});
