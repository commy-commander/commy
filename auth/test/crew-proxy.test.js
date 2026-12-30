import assert from "node:assert/strict";
import { test } from "node:test";
import { betterAuth } from "better-auth";
import { memoryAdapter } from "better-auth/adapters/memory";
import { sealedAtRest } from "../src/at-rest.js";
import { crewNodeLookup, MAX_TALK_CHARS } from "../src/crew-proxy.js";
import { anyOf } from "../src/relay-access.js";
import { buildAuthOptions } from "../src/auth.js";
import { discoveryDocument, loadConfig } from "../src/config.js";

const ORIGIN = "http://localhost:3001";
const SECRET = "test-secret-".repeat(4);
const BASE = { BETTER_AUTH_SECRET: SECRET, DATABASE_URL: "postgres://unused", BETTER_AUTH_URL: ORIGIN };
const CREW = { ...BASE, CREW_URL: "https://commy.test/crew", CREW_INTERNAL_URL: "http://crew:47700" };

const BOT_KEY = "a1".repeat(32);

function fakeCrew(answers = {}) {
  const asked = [];
  const reply = (status, body, type = "application/json") => new Response(typeof body === "string" ? body : JSON.stringify(body), { status, headers: { "content-type": type } });
  const fetchImpl = async (url, init = {}) => {
    asked.push({ url, method: init.method, body: init.body ? JSON.parse(init.body) : null, redirect: init.redirect });
    const path = new URL(url).pathname;
    const answer = answers[path];
    if (answer instanceof Error) throw answer;
    if (answer) return reply(...answer);
    if (path === "/healthz") return reply(200, { ok: true });
    if (path === "/bots") return reply(200, { bots: [{ name: "Airlock", slug: "airlock", user: "u-airlock", key: BOT_KEY }, { name: "Hatch", slug: "hatch", user: "u-hatch", key: "nonsense" }, { name: 5 }] });
    if (path === "/install") return reply(202, { status: "joining", bot: "Airlock", server: "s-1" });
    return reply(404, { error: "not found" });
  };
  return { asked, fetchImpl };
}

function server(env, crew = fakeCrew()) {
  const config = loadConfig(env);
  const options = buildAuthOptions(config, { pool: null, send: async () => {}, crewFetch: crew.fetchImpl });
  options.database = sealedAtRest(memoryAdapter({ user: [], session: [], account: [], verification: [] }), options.secret);
  options.rateLimit = { enabled: false };
  const auth = betterAuth(options);
  const call = async (method, path, body) => {
    const headers = { "content-type": "application/json" };
    const res = await auth.handler(new Request(`${ORIGIN}/api/auth${path}`, { method, headers, ...(body ? { body: JSON.stringify(body) } : {}) }));
    const text = await res.text();
    return { status: res.status, headers: res.headers, json: text ? JSON.parse(text) : null };
  };
  return { config, call, crew };
}

const INSTALL = { bot: "Airlock", sealed: "b".repeat(900) };
const OPEN = { bot: "Airlock", invite: `commy${"b".repeat(640)}`, request: { bot: "Airlock", server: "s-1", by: "u-1", at: 1, signature: "x" } };

test("the apps reach the store's bots through the account server, not the public crew address", () => {
  const { config } = server(CREW);
  const doc = discoveryDocument(config);
  assert.equal(doc.endpoints.crew, `${ORIGIN}/api/auth/commy/crew`);
  assert.equal(doc.features.crew, true);
  assert.equal(config.crewTarget, "http://crew:47700");
  assert.equal(loadConfig({ ...BASE, CREW_URL: "https://elsewhere.test/crew" }).crewTarget, "https://elsewhere.test/crew");
  const off = discoveryDocument(loadConfig(BASE));
  assert.equal(off.endpoints.crew, null);
  assert.equal(off.features.crew, false);
  assert.equal(loadConfig({ ...BASE, CREW_INTERNAL_URL: "http://crew:47700" }).crewTarget, null, "the internal address alone turns nothing on");
  assert.throws(() => loadConfig({ ...CREW, CREW_INTERNAL_URL: "crew:47700" }), /CREW_INTERNAL_URL/);
});

test("the roster and installs are passed to the crew service and its answers come back", async () => {
  const { call, crew } = server(CREW);
  assert.deepEqual((await call("GET", "/commy/crew/healthz")).json, { ok: true });
  const roster = await call("GET", "/commy/crew/bots");
  assert.equal(roster.status, 200);
  assert.deepEqual(roster.json, { bots: [{ name: "Airlock", slug: "airlock", user: "u-airlock", key: BOT_KEY }, { name: "Hatch", slug: "hatch", user: "u-hatch", key: null }] });
  const added = await call("POST", "/commy/crew/install", INSTALL);
  assert.equal(added.status, 202);
  assert.deepEqual(added.json, { status: "joining", bot: "Airlock" }, "the answer does not name the server");
  const sent = crew.asked.find((a) => a.url === "http://crew:47700/install");
  assert.deepEqual(sent.body, INSTALL);
  const before = crew.asked.length;
  const open = await call("POST", "/commy/crew/install", OPEN);
  assert.equal(open.status, 400);
  assert.match(open.json.error, /Update Commy/);
  assert.equal(crew.asked.length, before, "an invite that is not locked for the bot is never passed on");
  await call("POST", "/commy/crew/install", { ...OPEN, ...INSTALL });
  assert.deepEqual(crew.asked.at(-1).body, INSTALL, "nothing readable rides along with a locked request");
  assert.equal((await call("POST", "/commy/crew/install", { bot: "Airlock", sealed: "b".repeat(24001) })).status, 400);
  assert.ok(crew.asked.every((a) => a.redirect === "manual"), "a sign-in page in front of the crew is never followed");
});

test("a refusal keeps the crew's reason, and anything that is not the crew answering says so", async () => {
  const refused = server(CREW, fakeCrew({ "/install": [400, { error: "the invite is for another server" }] }));
  assert.deepEqual((await refused.call("POST", "/commy/crew/install", INSTALL)).json, { error: "the invite is for another server" });
  const busy = server(CREW, fakeCrew({ "/install": [429, { error: "too many requests; try again in a minute" }] }));
  assert.equal((await busy.call("POST", "/commy/crew/install", INSTALL)).status, 429);
  const gate = server(CREW, fakeCrew({ "/install": [302, "<html>sign in</html>", "text/html"], "/bots": [200, "<html>sign in</html>", "text/html"] }));
  const blocked = await gate.call("POST", "/commy/crew/install", INSTALL);
  assert.equal(blocked.status, 502);
  assert.match(blocked.json.error, /isn't answering/);
  assert.equal((await gate.call("GET", "/commy/crew/bots")).status, 502);
  const down = server(CREW, fakeCrew({ "/install": new Error("connect ECONNREFUSED"), "/healthz": new Error("down") }));
  assert.equal((await down.call("POST", "/commy/crew/install", INSTALL)).status, 502);
  assert.equal((await down.call("GET", "/commy/crew/healthz")).status, 502);
  const odd = await server(CREW).call("POST", "/commy/crew/install", { bot: "Airlock" });
  assert.equal(odd.status, 400);
});

test("a pet's settings pass through locked, and only known answers come back", async () => {
  const talk = (answer) => server(CREW, fakeCrew({ "/talk": answer })).call("POST", "/commy/crew/talk", { sealed: "b".repeat(300), readable: "x" });
  const page = "https://openrouter.ai/auth?callback_url=x&state=y";
  assert.deepEqual((await talk([200, { status: "ok", page }])).json, { status: "ok", page });
  assert.equal((await talk([200, { status: "ok", page: "https://elsewhere.test/auth" }])).status, 502, "only OpenRouter's own page is passed on");
  const look = { status: "ok", connected: true, talking: true, account: "ok", model: "a/b", manner: "Talk like a pirate.\n".repeat(20), by: "u-1", used: 0.5, limit: 5, left: 4.5, choices: [{ id: "a/b", name: "B", about: "Quick", price: 0.21 }], voice: "a/loud", voices: [{ id: "a/loud", name: "Loud", about: "Quick", price: 0.03 }] };
  assert.deepEqual((await talk([200, { ...look, key: "sk-or-secret", choices: [...look.choices, { name: "no id" }] }])).json, look);
  assert.equal((await talk([409, { status: "joining" }])).status, 409);
  assert.deepEqual((await talk([403, { error: "this needs Manage Server" }])).json, { error: "this needs Manage Server" });
  assert.equal((await talk([404, { error: "not found" }])).status, 502);
  assert.equal((await talk(new Error("down"))).status, 502);
  const { call, crew } = server(CREW, fakeCrew({ "/talk": [200, look] }));
  await call("POST", "/commy/crew/talk", { sealed: "abc", readable: "x" });
  assert.deepEqual(crew.asked.at(-1).body, { sealed: "abc" });
  assert.equal((await call("POST", "/commy/crew/talk", { sealed: "b".repeat(MAX_TALK_CHARS + 1) })).status, 400);
});

test("without CREW_URL there is no crew route", async () => {
  const { call, crew } = server(BASE);
  assert.equal((await call("GET", "/commy/crew/bots")).status, 404);
  assert.equal(crew.asked.length, 0);
});

test("the store's own bots are let onto the relay, and nothing else the crew says is", async () => {
  const bot = "9a".repeat(32);
  let clock = 0;
  let calls = 0;
  const crew = fakeCrew({ "/nodes": [200, { nodes: [bot, "not-a-node", 7, "AB".repeat(32)] }] });
  const counted = async (url, init) => {
    calls += 1;
    return crew.fetchImpl(url, init);
  };
  const isCrew = crewNodeLookup({ target: "http://crew:47700/", fetchImpl: counted, now: () => clock });
  assert.equal(await isCrew(bot), true);
  assert.equal(await isCrew("ab".repeat(32)), false, "ids are taken exactly as the crew lists them");
  assert.equal(crew.asked[0].url, "http://crew:47700/nodes");
  assert.equal(crew.asked[0].redirect, "manual");
  assert.equal(calls, 1, "a stranger right after a fetch does not ask again");
  clock += 31_000;
  await isCrew("cd".repeat(32));
  assert.equal(calls, 2);
  assert.equal(await anyOf(async () => false, isCrew)(bot), true);
  assert.equal(await crewNodeLookup({ target: null })(bot), false);
  const down = crewNodeLookup({ target: "http://crew:47700", fetchImpl: fakeCrew({ "/nodes": new Error("down") }).fetchImpl });
  assert.equal(await down(bot), false);
});
