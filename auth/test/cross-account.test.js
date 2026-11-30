import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { betterAuth } from "better-auth";
import { memoryAdapter } from "better-auth/adapters/memory";
import { getAuthTables } from "better-auth/db";
import { sealedAtRest } from "../src/at-rest.js";
import { buildAuthOptions } from "../src/auth.js";
import { loadConfig } from "../src/config.js";

const ORIGIN = "http://localhost:3001";
const PASSWORD = "correct horse battery staple";

const ENV = {
  BETTER_AUTH_SECRET: "cross-account-secret-".repeat(3),
  DATABASE_URL: "postgres://unused",
  BETTER_AUTH_URL: ORIGIN,
  LISTING: "on",
  BOT_LISTING: "on",
  LISTING_REVIEW_EMAIL: "review@commy.test",
};

const OWNER_FIELD = {
  user: "id",
  session: "userId",
  account: "userId",
  deviceCode: "userId",
  linkedDevice: "userId",
  invite: "createdBy",
  listedBot: "ownerId",
  directoryListing: "createdBy",
  vaultItem: "userId",
  vaultEarlier: "userId",
  twoFactor: "userId",
  passkey: "userId",
  commyMove: "userId",
  commyIdentity: "userId",
  commyPassBucket: "userId",
};

const NOT_PROBED = {
  "/ok": "health check with no account data",
  "/error": "static error page",
};

const SHARED_ON_PURPOSE = {
  invite: "anyone holding an invite code may resolve it",
  directoryListing: "listings are a public directory",
};

const OPENS_ITS_OWN_ROW = {
  deviceCode: ["userCode", "deviceCode"],
};

const SAME_VALUE_AS = {
  "directoryListing.code": "invite.code",
};

const DROP_IN_SESSION_FIELDS = new Set(["updatedAt", "lastSeenAt", "seenAt", "lastPolledAt"]);

function marker() {
  return `b-${randomBytes(6).toString("hex")}`;
}

function emptyTables(options) {
  return Object.fromEntries(Object.values(getAuthTables(options)).map((table) => [table.modelName, []]));
}

function noFetch() {
  return Promise.resolve(new Response("", { status: 404 }));
}

function makeServer() {
  const config = loadConfig(ENV);
  const listing = { checker: { check: async () => ({ ok: false, problems: ["offline"] }) }, onChange: () => {} };
  const options = buildAuthOptions(config, { pool: null, send: async () => {}, fetch: noFetch, listing, botProbes: {} });
  options.database = sealedAtRest(memoryAdapter(emptyTables(options)), options.secret);
  options.rateLimit = { enabled: false };
  return betterAuth(options);
}

async function request(auth, method, path, { body, query, token } = {}) {
  const url = new URL(`${ORIGIN}/api/auth${path}`);
  for (const [key, value] of Object.entries(query ?? {})) url.searchParams.set(key, String(value));
  const headers = { origin: ORIGIN };
  if (token) headers.authorization = `Bearer ${token}`;
  if (body !== undefined) headers["content-type"] = "application/json";
  const res = await auth.handler(new Request(url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body), redirect: "manual" }));
  const text = await res.text();
  return { status: res.status, text, headers: [...res.headers].map(([k, v]) => `${k}: ${v}`).join("\n") };
}

async function signUp(auth, label) {
  const email = `${label}-${randomBytes(4).toString("hex")}@example.com`;
  const res = await request(auth, "POST", "/sign-up/email", { body: { email, password: PASSWORD, name: label } });
  assert.equal(res.status, 200, res.text);
  const signIn = await request(auth, "POST", "/sign-in/email", { body: { email, password: PASSWORD } });
  assert.equal(signIn.status, 200, signIn.text);
  const token = /set-auth-token: (\S+)/.exec(signIn.headers)?.[1];
  assert.ok(token, "sign-in returns a bearer token");
  return { email, id: JSON.parse(signIn.text).user.id, token };
}

async function stillSignedIn(auth, account) {
  const res = await request(auth, "GET", "/get-session", { token: account.token });
  return res.status === 200 && JSON.parse(res.text || "null")?.user?.id === account.id;
}

function fakeValue(type, field, ownerId, ownerField) {
  if (field === ownerField) return ownerId;
  if (type === "number") return 1;
  if (type === "boolean") return false;
  if (type === "date") return new Date(Date.now() + 3600_000);
  if (type === "string[]") return [marker()];
  if (type === "number[]") return [1];
  if (type === "json") return { note: marker() };
  return marker();
}

async function seedOwnedRows(ctx, owner) {
  const seeded = {};
  for (const [model, ownerField] of Object.entries(OWNER_FIELD)) {
    if (model === "user" || !ctx.tables[model]) continue;
    const data = {};
    for (const [field, spec] of Object.entries(ctx.tables[model].fields)) {
      const [sourceModel, sourceField] = SAME_VALUE_AS[`${model}.${field}`]?.split(".") ?? [];
      data[spec.fieldName ?? field] = sourceModel
        ? seeded[sourceModel][sourceField]
        : fakeValue(Array.isArray(spec.type) ? "string" : spec.type, field, owner.id, ownerField);
    }
    seeded[model] = data;
    await ctx.adapter.create({ model, data });
  }
}

async function rowsOwnedBy(ctx, ownerId) {
  const rows = {};
  for (const [model, ownerField] of Object.entries(OWNER_FIELD)) {
    if (!ctx.tables[model]) continue;
    rows[model] = await ctx.adapter.findMany({ model, where: [{ field: ownerField, value: ownerId }] });
  }
  return rows;
}

function stable(rows) {
  const copy = {};
  for (const [model, list] of Object.entries(rows)) {
    copy[model] = list
      .map((row) => Object.fromEntries(Object.entries(row).filter(([k]) => !DROP_IN_SESSION_FIELDS.has(k)).map(([k, v]) => [k, v instanceof Date ? v.toISOString() : v])))
      .sort((a, b) => String(a.id).localeCompare(String(b.id)));
  }
  return JSON.stringify(copy);
}

function secretsIn(rows, owner) {
  const found = [{ value: owner.email, where: "user.email", row: null }, { value: owner.token, where: "session token", row: null }];
  for (const [model, list] of Object.entries(rows)) {
    if (SHARED_ON_PURPOSE[model]) continue;
    for (const row of list) {
      for (const [field, value] of Object.entries(row)) {
        if (typeof value === "string" && value.length >= 12) found.push({ value, where: `${model}.${field}`, row });
      }
    }
  }
  return found;
}

function rowsOpenedBy(input, rows) {
  const sent = JSON.stringify(input);
  const opened = new Set();
  for (const [model, fields] of Object.entries(OPENS_ITS_OWN_ROW)) {
    for (const row of rows[model] ?? []) if (fields.some((field) => row[field] && sent.includes(row[field]))) opened.add(row);
  }
  return opened;
}

const NAMES_A_ROW = /^(id|name|slug|code|ticket|identity|commyUser|nodeId|userCode|deviceCode|credentialID|token|key)$|Id$/;

function probeValues(rows, owner) {
  const values = new Set([owner.id, owner.email, owner.token]);
  for (const list of Object.values(rows)) {
    for (const row of list) {
      for (const [field, value] of Object.entries(row)) if (NAMES_A_ROW.test(field) && typeof value === "string") values.add(value);
    }
  }
  return [...values];
}

function fieldNames(schema) {
  const shape = schema?.shape ?? schema?._zod?.def?.shape ?? schema?._zod?.def?.in?.shape ?? schema?._zod?.def?.innerType?.shape;
  return shape ? Object.keys(shape) : [];
}

function methodsOf(endpoint) {
  const method = endpoint.options?.method ?? "GET";
  return (Array.isArray(method) ? method : [method]).filter((m) => m !== "*");
}

function inputsFor(endpoint, method, values) {
  const fields = method === "GET" ? fieldNames(endpoint.options?.query) : fieldNames(endpoint.options?.body);
  const params = [...endpoint.path.matchAll(/:(\w+)/g)].map((m) => m[1]);
  const names = [...new Set([...fields, ...params])].filter((name) => !/password/i.test(name));
  const inputs = [{}];
  for (const name of names) for (const value of values) inputs.push({ [name]: value });
  if (names.length > 1) for (const value of values) inputs.push(Object.fromEntries(names.map((name) => [name, value])));
  return { inputs, params };
}

function pathWith(path, params, input) {
  let filled = path;
  for (const param of params) filled = filled.replace(`:${param}`, encodeURIComponent(input[param] ?? "x"));
  return filled;
}

function leaksIn(text, secrets, input, opened) {
  const sent = JSON.stringify(input);
  return secrets.filter(({ value, row }) => text.includes(value) && !sent.includes(value) && !opened.has(row)).map(({ where }) => where);
}

test("no endpoint shows or changes another account's data", { timeout: 600_000 }, async () => {
  const auth = makeServer();
  const ctx = await auth.$context;
  const owner = await signUp(auth, "owner");
  await seedOwnedRows(ctx, owner);

  const endpoints = Object.entries(auth.api).filter(([, ep]) => ep?.path && !NOT_PROBED[ep.path]);
  const problems = [];
  let other = await signUp(auth, "other");

  for (const [name, endpoint] of endpoints) {
    const before = await rowsOwnedBy(ctx, owner.id);
    const secrets = secretsIn(before, owner);
    const values = probeValues(before, owner);
    if (!(await stillSignedIn(auth, other))) other = await signUp(auth, "other");
    for (const method of methodsOf(endpoint)) {
      const { inputs, params } = inputsFor(endpoint, method, values);
      for (const input of inputs) {
        for (const token of [other.token, null]) {
          const path = pathWith(endpoint.path, params, input);
          const res = await request(auth, method, path, method === "GET" ? { query: input, token } : { body: input, token });
          const leaks = leaksIn(`${res.headers}\n${res.text}`, secrets, input, rowsOpenedBy(input, before));
          if (leaks.length) problems.push(`${method} ${endpoint.path} (${name}) ${token ? "signed in as another account" : "signed out"} with ${JSON.stringify(input)} showed ${leaks.join(", ")}`);
        }
      }
    }
    const after = await rowsOwnedBy(ctx, owner.id);
    if (stable(before) !== stable(after)) problems.push(`${endpoint.path} (${name}) changed another account's rows`);
  }

  assert.deepEqual([...new Set(problems)], []);
});

test("every path in NOT_PROBED still exists", async () => {
  const auth = makeServer();
  const unknown = Object.keys(NOT_PROBED).filter((path) => !Object.values(auth.api).some((ep) => ep?.path === path));
  assert.deepEqual(unknown, [], "NOT_PROBED lists paths that no longer exist");
});

test("every table that belongs to one account is named with its owner field", async () => {
  const auth = makeServer();
  const ctx = await auth.$context;
  const ownerless = [];
  for (const [model, table] of Object.entries(ctx.tables)) {
    if (OWNER_FIELD[model]) continue;
    const fields = Object.keys(table.fields);
    if (fields.some((f) => /^(userId|createdBy|ownerId|owner)$/.test(f))) ownerless.push(model);
  }
  assert.deepEqual(ownerless, [], "add these tables to OWNER_FIELD so the cross-account test covers them");
});

const SRC = new URL("../src/", import.meta.url);
const QUERY_CALL = /\b\w*[Aa]dapter\s*\.\s*(findOne|findMany|update|updateMany|delete|deleteMany|count)\s*\(/g;

const REVIEWED_QUERIES = {
  "account-deletion.js deleteMany (model chosen at run time) by (field chosen at run time)": "deletes every table's rows whose owner field is the account being deleted",
  "bot-listing.js findOne listedBot by slug": "callers check ownerId before acting (owned()) or only read the public entry",
  "bot-listing.js update listedBot by slug": "only called after owned() or a review token check",
  "bot-listing.js delete listedBot by slug": "only called after owned() or a review token check",
  "bot-listing.js findMany listedBot by nothing": "review and store pages filter to approved listings",
  "devices.js findOne linkedDevice by nodeId": "re-linking needs a signature from the device's own node key",
  "devices.js update linkedDevice by id": "row came from the nodeId lookup above, after the node key signature check",
  "relay-access.js findOne linkedDevice by nodeId": "only answers whether the node is linked to some account",
  "relay-ticket.js findOne linkedDevice by nodeId": "checks device.userId against the session before issuing",
  "directory.js findOne directoryListing by code": "checks createdBy against the session before changing it",
  "directory.js update directoryListing by id": "row came from the code lookup above, after the createdBy check",
  "directory.js deleteMany directoryListing by code": "unlist checks createdBy first; list drops listings whose invite is gone",
  "directory.js findMany invite by code": "checks which listed invite codes are still live; only the codes and expiry are used",
  "directory.js findMany directoryListing by category": "Discover is a public directory",
  "invites.js findOne invite by code": "the invite code is the capability to read an invite",
  "invites.js findOne invite by ticket": "sameMaker() checks createdBy before reusing the row",
  "invites.js update invite by id": "row came from a lookup that checked createdBy",
  "invites.js deleteMany invite by code": "removeInvite() is only called after a revoke hash or createdBy check",
  "invites.js deleteMany invite by expiresAt": "drops expired invites for everyone",
  "invites.js count invite by expiresAt": "counts permanent invites across the instance for the limit",
  "moved.js findOne commyMove by identity": "a move is public once recorded and changing it needs the identity key's signature",
  "moved.js update commyMove by identity": "checkMoveRequest() verified the identity key's signature",
  "moved.js deleteMany commyMove by identity": "checkMoveRequest() verified the identity key's signature",
  "passes.js update commyPassBucket by id": "row came from the userId lookup just above",
  "suspension.js findMany commyIdentity by commyUser": "admin suspension tool",
  "suspension.js update commyIdentity by id": "row came from the commyUser and userId lookup just above",
  "suspension.js findMany user by id": "only reads suspension flags for accounts that made a listing or invite",
  "suspension.js findMany user by nothing": "admin suspension tool lists suspended accounts",
  "unverified-cleanup.js findMany user by createdAt,emailVerified": "background cleanup of stale unverified accounts",
  "vault.js deleteMany vaultEarlier by id": "ids came from the userId and name lookup just above",
  "vault.js update vaultItem by id,version": "row came from the userId and name lookup just above",
};

function closingParen(source, open) {
  let depth = 0;
  for (let i = open; i < source.length; i++) {
    if (source[i] === "(") depth++;
    if (source[i] === ")" && --depth === 0) return i;
  }
  return source.length;
}

function bracketAfter(source, start) {
  const open = source.indexOf("[", start);
  if (open < 0) return "";
  let depth = 0;
  for (let i = open; i < source.length; i++) {
    if (source[i] === "[") depth++;
    if (source[i] === "]" && --depth === 0) return source.slice(open, i + 1);
  }
  return "";
}

function whereText(source, args) {
  const named = /\bwhere:\s*([A-Za-z_$][\w$]*)\s*[,}]/.exec(args)?.[1] ?? (/[{,]\s*where\s*[,}]/.test(args) ? "where" : null);
  if (!named) return args;
  const definition = new RegExp(`const ${named}\\s*=`).exec(source);
  return definition ? bracketAfter(source, definition.index) : "";
}

function modelOf(source, args) {
  const literal = /\bmodel:\s*"(\w+)"/.exec(args)?.[1];
  if (literal) return literal;
  const constant = /\bmodel:\s*([A-Z_][A-Z0-9_]*)\b/.exec(args)?.[1];
  const value = constant && new RegExp(`const ${constant}\\s*=\\s*"(\\w+)"`).exec(source)?.[1];
  return value ?? "(model chosen at run time)";
}

function queriesIn(file, source) {
  const found = [];
  for (const match of source.matchAll(QUERY_CALL)) {
    const open = match.index + match[0].length - 1;
    const args = source.slice(open + 1, closingParen(source, open));
    if (/^\s*\{\s*\.\.\./.test(args)) continue;
    const where = whereText(source, args);
    const fields = [...new Set([...where.matchAll(/field:\s*"(\w+)"/g)].map((m) => m[1]))].sort();
    const dynamicField = /field(?:\s*[,}])/.test(where) && !fields.length;
    found.push({
      key: `${file} ${match[1]} ${modelOf(source, args)} by ${dynamicField ? "(field chosen at run time)" : fields.join(",") || "nothing"}`,
      model: modelOf(source, args),
      fields,
      line: source.slice(0, match.index).split("\n").length,
    });
  }
  return found;
}

function allQueries() {
  return readdirSync(SRC)
    .filter((file) => file.endsWith(".js"))
    .flatMap((file) => queriesIn(file, readFileSync(new URL(file, SRC), "utf8")));
}

function scopedToOwner({ model, fields }) {
  const owner = OWNER_FIELD[model];
  return !owner || fields.includes(owner);
}

test("queries on an account's own tables filter by that account, or are reviewed", () => {
  const unreviewed = allQueries()
    .filter((query) => !scopedToOwner(query) && !REVIEWED_QUERIES[query.key])
    .map((query) => `${query.key} (line ${query.line})`);
  assert.deepEqual(unreviewed, [], "filter these by the owner field, or add them to REVIEWED_QUERIES with the reason they are safe");
});

test("every reviewed query still exists", () => {
  const keys = new Set(allQueries().map((query) => query.key));
  assert.deepEqual(Object.keys(REVIEWED_QUERIES).filter((key) => !keys.has(key)), []);
});
