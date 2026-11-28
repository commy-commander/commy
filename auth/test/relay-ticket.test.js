import assert from "node:assert/strict";
import { test } from "node:test";
import { betterAuth } from "better-auth";
import { memoryAdapter } from "better-auth/adapters/memory";
import { sealedAtRest } from "../src/at-rest.js";
import { buildAuthOptions } from "../src/auth.js";
import { discoveryDocument, loadConfig } from "../src/config.js";
import { createRelayAccess, RELAY_TICKET_CHECK_PATH, TICKET_HEADER } from "../src/relay-access.js";
import { checkTicket, issueTicket, readTicket, TICKET_DAYS } from "../src/relay-ticket.js";
import { keyFromSeed } from "../src/server-key.js";

const ORIGIN = "http://localhost:3001";
const ENV = { BETTER_AUTH_SECRET: "test-secret-".repeat(4), DATABASE_URL: "postgres://unused", BETTER_AUTH_URL: ORIGIN };
const OWN = "https://commy.chat";
const FRIENDS = "https://friends.example.org";
const NODE = "ab".repeat(32);
const DAY_MS = 24 * 60 * 60 * 1000;
const NOW = 1_800_000_000_000;
const ownKey = keyFromSeed(Buffer.alloc(32, 1));
const friendsKey = keyFromSeed(Buffer.alloc(32, 2));
const keys = { [OWN]: ownKey.published, [FRIENDS]: friendsKey.published };
const keyOf = async (home) => keys[home] ?? null;
const check = (ticket, extra = {}) => checkTicket(ticket, { ownHome: OWN, keyOf, now: NOW, ...extra });

test("a ticket names its home and device and reads back the same", () => {
  const { ticket, expires } = issueTicket(friendsKey, FRIENDS, NODE, NOW);
  assert.equal(expires, NOW + TICKET_DAYS * DAY_MS);
  assert.ok(ticket.length < 300, "it fits in a header and a websocket address");
  assert.match(ticket, /^v1\.[A-Za-z0-9_-]+\.[0-9a-f]{64}\.\d+\.[0-9a-f]{128}$/);
  assert.deepEqual({ ...readTicket(ticket), sig: undefined }, { home: FRIENDS, node: NODE, expires, sig: undefined });
  for (const bad of ["", "v1.x", "v2.a.b.c.d", `${ticket}.extra`, "x".repeat(2000)]) assert.equal(readTicket(bad), null, bad);
});

test("a ticket from another Commy home is admitted when that home signed it", async () => {
  const { ticket } = issueTicket(friendsKey, FRIENDS, NODE, NOW);
  assert.deepEqual(await check(ticket), { admit: true, own: false, home: FRIENDS, node: NODE, expires: NOW + TICKET_DAYS * DAY_MS });
  const own = issueTicket(ownKey, OWN, NODE, NOW).ticket;
  assert.equal((await check(own)).own, true);
});

test("a ticket is refused when its home did not sign it or it is out of date", async () => {
  const claimed = issueTicket(ownKey, FRIENDS, NODE, NOW).ticket;
  assert.deepEqual(await check(claimed), { admit: false, reason: "not signed by its home" });
  const swapped = issueTicket(friendsKey, FRIENDS, NODE, NOW).ticket.replace(NODE, "cd".repeat(32));
  assert.equal((await check(swapped)).reason, "not signed by its home", "the device cannot be swapped");
  const old = issueTicket(friendsKey, FRIENDS, NODE, NOW - (TICKET_DAYS + 1) * DAY_MS).ticket;
  assert.equal((await check(old)).reason, "expired");
  const early = issueTicket(friendsKey, FRIENDS, NODE, NOW + 2 * DAY_MS).ticket;
  assert.equal((await check(early)).reason, "lasts too long");
  assert.equal((await check("nope")).reason, "unreadable");
});

test("blocked, private and keyless homes get no relay", async () => {
  const friends = issueTicket(friendsKey, FRIENDS, NODE, NOW).ticket;
  assert.equal((await check(friends, { blocks: (host) => host === "friends.example.org" })).reason, "blocked home");
  const lan = issueTicket(friendsKey, "https://box.local", NODE, NOW).ticket;
  assert.equal((await check(lan)).reason, "not a public home");
  const silent = issueTicket(friendsKey, "https://silent.example.org", NODE, NOW).ticket;
  assert.equal((await check(silent)).reason, "home publishes no server key");
  const failing = await check(friends, { keyOf: async () => Promise.reject(new Error("down")) });
  assert.equal(failing.reason, "home publishes no server key");
});

test("only the relay checker holding the token can have a ticket checked", async () => {
  const token = "relay-access-token-".repeat(3);
  const access = createRelayAccess({ token, isLinked: async () => false, checkTicket: check });
  const { ticket } = issueTicket(friendsKey, FRIENDS, NODE, NOW);
  const ask = async (authorization) => {
    const sent = {};
    const req = { method: "POST", url: RELAY_TICKET_CHECK_PATH, headers: { authorization, [TICKET_HEADER]: ticket } };
    assert.equal(access.handles(req), true);
    await access.respond(req, { writeHead: (status) => (sent.status = status), end: (body) => (sent.body = JSON.parse(body)) });
    return sent;
  };
  assert.equal((await ask("Bearer wrong")).status, 401);
  const answer = await ask(`Bearer ${token}`);
  assert.equal(answer.status, 200);
  assert.equal(answer.body.admit, true);
  assert.equal(answer.body.node, NODE);
});

test("a signed-in app gets a ticket only for a device linked to its own account", async () => {
  const config = loadConfig(ENV);
  assert.equal(discoveryDocument(config).endpoints.relayTicket, `${ORIGIN}/api/auth/commy/relay-ticket`);
  assert.equal(discoveryDocument(config).features.relayTickets, true);
  const options = buildAuthOptions(config, { pool: null, send: async () => {} });
  options.database = sealedAtRest(memoryAdapter({ user: [], session: [], commyIdentity: [], account: [], verification: [], deviceCode: [], linkedDevice: [], commyMove: [] }), options.secret);
  options.rateLimit = { enabled: false };
  const auth = betterAuth(options);
  const call = async (path, { body, cookie } = {}) => {
    const headers = { "content-type": "application/json", ...(cookie ? { origin: ORIGIN, cookie } : {}) };
    const res = await auth.handler(new Request(`${ORIGIN}/api/auth${path}`, { method: "POST", headers, body: JSON.stringify(body) }));
    const text = await res.text();
    return { status: res.status, json: text ? JSON.parse(text) : null, setCookie: res.headers.get("set-cookie") };
  };
  assert.equal((await call("/commy/relay-ticket", { body: { nodeId: NODE } })).status, 401);
  const signUp = await call("/sign-up/email", { cookie: "x=1", body: { email: "a@example.org", password: "correct horse battery", name: "A" } });
  const cookie = signUp.setCookie.split(";")[0];
  assert.equal((await call("/commy/relay-ticket", { body: { nodeId: NODE }, cookie })).status, 403, "not linked yet");
  const { adapter } = await auth.$context;
  const other = await adapter.create({ model: "user", data: { name: "B", email: "b@example.org", emailVerified: true, createdAt: new Date(), updatedAt: new Date() } });
  await adapter.create({ model: "linkedDevice", data: { nodeId: "cd".repeat(32), userId: other.id, createdAt: new Date(), lastSeenAt: new Date() } });
  assert.equal((await call("/commy/relay-ticket", { body: { nodeId: "cd".repeat(32) }, cookie })).status, 403, "someone else's device");
  await adapter.create({ model: "linkedDevice", data: { nodeId: NODE, userId: signUp.json.user.id, createdAt: new Date(), lastSeenAt: new Date() } });
  const issued = await call("/commy/relay-ticket", { body: { nodeId: NODE.toUpperCase() }, cookie });
  assert.equal(issued.status, 200, JSON.stringify(issued.json));
  const admitted = await checkTicket(issued.json.ticket, { ownHome: ORIGIN, keyOf: async () => config.serverKey.published });
  assert.equal(admitted.admit, true);
  assert.equal(admitted.node, NODE);
  assert.equal(admitted.own, true);
});
