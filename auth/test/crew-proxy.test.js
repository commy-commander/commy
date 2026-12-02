import assert from "node:assert/strict";
import { test } from "node:test";
import { betterAuth } from "better-auth";
import { memoryAdapter } from "better-auth/adapters/memory";
import { sealedAtRest } from "../src/at-rest.js";
import { buildAuthOptions } from "../src/auth.js";
import { discoveryDocument, loadConfig } from "../src/config.js";

const ORIGIN = "http://localhost:3001";
const SECRET = "test-secret-".repeat(4);
const BASE = { BETTER_AUTH_SECRET: SECRET, DATABASE_URL: "postgres://unused", BETTER_AUTH_URL: ORIGIN };
const CREW = { ...BASE, CREW_URL: "https://commy.test/crew", CREW_INTERNAL_URL: "http://crew:47700" };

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
    if (path === "/bots") return reply(200, { bots: [{ name: "Airlock", slug: "airlock", user: "u-airlock" }, { name: 5 }] });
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

const INSTALL = { bot: "Airlock", invite: `commy${"b".repeat(640)}`, request: { bot: "Airlock", server: "s-1", by: "u-1", at: 1, signature: "x" } };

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
  assert.deepEqual(roster.json, { bots: [{ name: "Airlock", slug: "airlock", user: "u-airlock" }] });
  const added = await call("POST", "/commy/crew/install", INSTALL);
  assert.equal(added.status, 202);
  assert.deepEqual(added.json, { status: "joining", bot: "Airlock", server: "s-1" });
  const sent = crew.asked.find((a) => a.url === "http://crew:47700/install");
  assert.deepEqual(sent.body, INSTALL);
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

test("without CREW_URL there is no crew route", async () => {
  const { call, crew } = server(BASE);
  assert.equal((await call("GET", "/commy/crew/bots")).status, 404);
  assert.equal(crew.asked.length, 0);
});
