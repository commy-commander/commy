import { createHash, createHmac, timingSafeEqual } from "node:crypto";
import https from "node:https";
import * as z from "zod";
import { APIError, createAuthEndpoint, sessionMiddleware } from "better-auth/api";
import { isHomeOrigin, publicOnlyLookup } from "./home-keys.js";
import { cleanText } from "./listing.js";
import { contactKind } from "./listing-checks.js";
import { MAX_SEALED_CHARS, UPDATE_APP } from "./crew-proxy.js";

export const MODEL = "listedBot";
export const MINE_PATH = "/commy/bots/mine";
export const SAVE_PATH = "/commy/bots/save";
export const SUBMIT_PATH = "/commy/bots/submit";
export const REMOVE_PATH = "/commy/bots/remove";
export const REVIEW_PATH = "/commy/bots/review";
export const DECIDE_PATH = "/commy/bots/decide";
export const REPORT_PATH = "/commy/bots/report";
export const INSTALL_PATH = "/commy/bots/install";
export const BOT_REPORT_PATH = REPORT_PATH;
export const BOT_INSTALL_PATH = INSTALL_PATH;
export const BOT_LIST_PATH = "/commy/bot-list";
export const PICTURE_PATH = "/commy/bot-list/picture";
export const OWN_PICTURE_PATH = "/commy/bots/picture";
export const REVIEW_PICTURE_PATH = "/commy/bots/review/picture";
export const DEVELOPER_PAGE = "/bots/developer";
export const BOT_REVIEW_PAGE = "/bots/review";
export const STATUS = { draft: "draft", review: "review", approved: "approved", rejected: "rejected", delisted: "delisted" };
export const CATEGORIES = ["moderation", "welcome", "fun", "music", "utilities"];
export const CREW_NAMES = ["Airlock", "Hatch", "Patches", "Altitude", "Orbit FM", "Moonrock", "Mission Control", "Supply Drop", "Holo", "Telemetry"];
export const CHECK_IDS = ["address", "health", "roster", "support", "privacy", "picture"];
export const MAX_BOTS_PER_DEVELOPER = 5;
export const MAX_PICTURE_BYTES = 256 * 1024;
export const MAX_COMMANDS = 25;
const MAX_NAME = 32;
const MAX_MAKER = 60;
const MAX_TAGLINE = 80;
const MAX_ABOUT = 600;
const MAX_NEEDS = 160;
const MAX_KEEPS = 300;
const REVIEW_DAYS = 30;
const DAY_MS = 24 * 60 * 60 * 1000;
const FETCH_TIMEOUT_MS = 10000;
const INSTALL_TIMEOUT_MS = 20000;
const MAX_BODY_BYTES = 64 * 1024;
const LIST_CACHE_SECONDS = 300;
const COMMAND = /^[a-z0-9-]{1,32}$/;

export function botSlug(name) {
  return String(name ?? "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 40);
}

const plain = (text) => String(text ?? "").toLowerCase().replace(/[^a-z0-9]/g, "");

export function isCrewName(name) {
  return CREW_NAMES.some((crew) => plain(crew) === plain(name));
}

export function cleanInstallUrl(input) {
  let url;
  try {
    url = new URL(String(input ?? "").trim());
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || url.username || url.password || url.port || url.search || url.hash) return null;
  if (!isHomeOrigin(url.origin)) return null;
  return `${url.origin}${url.pathname.replace(/\/+$/, "")}`;
}

export function pictureKind(bytes) {
  if (bytes.length >= 8 && bytes.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]))) return "image/png";
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return "image/jpeg";
  return null;
}

export function cleanCommands(list) {
  const names = [...new Set((Array.isArray(list) ? list : []).map((name) => String(name).trim().replace(/^\//, "").toLowerCase()).filter(Boolean))];
  if (names.length > MAX_COMMANDS || names.some((name) => !COMMAND.test(name))) return null;
  return names;
}

const listOf = (text) => String(text ?? "").split(",").filter(Boolean);

export function publicEntry(row) {
  return {
    slug: row.slug,
    name: row.name,
    maker: row.maker,
    tagline: row.tagline,
    about: row.about,
    category: row.category,
    commands: listOf(row.commands),
    needs: row.needs ?? null,
    keeps: row.keeps ?? null,
    support: row.support,
    privacy: row.privacy,
    user: row.botUser ?? null,
    key: row.botKey ?? null,
    picture: row.pictureHash ? `${PICTURE_PATH}?slug=${encodeURIComponent(row.slug)}&v=${row.pictureHash}` : null,
  };
}

export function liveEntry(row) {
  if (!row.live || row.status === STATUS.delisted) return null;
  try {
    return JSON.parse(row.live);
  } catch {
    return null;
  }
}

export function ownerView(row) {
  return {
    ...publicEntry(row),
    picture: row.pictureHash ? `${OWN_PICTURE_PATH}?slug=${encodeURIComponent(row.slug)}&v=${row.pictureHash}` : null,
    installUrl: row.installUrl,
    status: row.status,
    live: Boolean(liveEntry(row)),
    reason: row.reason ?? null,
    checks: reportOf(row),
    submittedAt: row.submittedAt ? new Date(row.submittedAt).getTime() : null,
    listedAt: row.listedAt ? new Date(row.listedAt).getTime() : null,
  };
}

function reportOf(row) {
  try {
    return JSON.parse(row.report ?? "[]");
  } catch {
    return [];
  }
}

function signToken(secret, purpose, fields, now) {
  const payload = Buffer.from(JSON.stringify({ ...fields, e: now + REVIEW_DAYS * DAY_MS })).toString("base64url");
  const mac = createHmac("sha256", secret).update(`${purpose}\n${payload}`).digest("base64url");
  return `${payload}.${mac}`;
}

function openToken(secret, purpose, token, now) {
  const [payload, mac] = String(token ?? "").split(".");
  if (!payload || !mac) return null;
  const expected = createHmac("sha256", secret).update(`${purpose}\n${payload}`).digest();
  const given = Buffer.from(mac, "base64url");
  if (given.length !== expected.length || !timingSafeEqual(given, expected)) return null;
  try {
    const fields = JSON.parse(Buffer.from(payload, "base64url").toString("utf8"));
    return typeof fields.s === "string" && Number.isSafeInteger(fields.e) && fields.e > now ? fields : null;
  } catch {
    return null;
  }
}

export const botReviewToken = (secret, row, now = Date.now()) => signToken(secret, "bot-review", { s: row.slug, a: new Date(row.submittedAt).getTime(), k: "review" }, now);
export const botDelistToken = (secret, row, now = Date.now()) => signToken(secret, "bot-review", { s: row.slug, a: 0, k: "delist" }, now);
export const openBotToken = (secret, token, now = Date.now()) => openToken(secret, "bot-review", token, now);

function request(method, url, { body = null, timeout = FETCH_TIMEOUT_MS, lookup = publicOnlyLookup } = {}) {
  return new Promise((resolve, reject) => {
    const data = body === null ? null : Buffer.from(JSON.stringify(body));
    const headers = { accept: "application/json", "user-agent": "Commy Store", ...(data ? { "content-type": "application/json", "content-length": data.length } : {}) };
    const req = https.request(url, { method, lookup, timeout, headers }, (res) => {
      let size = 0;
      const chunks = [];
      res.on("data", (chunk) => {
        size += chunk.length;
        if (size > MAX_BODY_BYTES) return req.destroy(new Error("answered with too much"));
        chunks.push(chunk);
      });
      res.on("end", () => {
        const text = Buffer.concat(chunks).toString("utf8");
        let json = null;
        try {
          json = text ? JSON.parse(text) : null;
        } catch {}
        resolve({ status: res.statusCode, type: String(res.headers["content-type"] ?? ""), json });
      });
    });
    req.on("timeout", () => req.destroy(new Error("timed out")));
    req.on("error", reject);
    if (data) req.write(data);
    req.end();
  });
}

export const liveBotProbes = {
  getJson: (url) => request("GET", url),
  getPage: (url) => request("GET", url),
  postJson: (url, body) => request("POST", url, { body, timeout: INSTALL_TIMEOUT_MS }),
};

const pass = (id, detail) => ({ id, ok: true, detail });
const fail = (id, detail) => ({ id, ok: false, detail });

export async function checkBot(row, { probes = liveBotProbes, picture = null } = {}) {
  const checks = [];
  let user = null;
  let key = null;
  const install = cleanInstallUrl(row.installUrl);
  checks.push(install ? pass("address", install) : fail("address", "The install address must be a public https:// address without a port."));
  if (install) {
    const health = await probes.getJson(`${install}/healthz`).catch((err) => ({ status: 0, error: err.message }));
    checks.push(health.status === 200 && health.json?.ok === true ? pass("health", "It answers.") : fail("health", `${install}/healthz must answer {"ok": true}${health.error ? ` (${health.error})` : ""}.`));
    const roster = await probes.getJson(`${install}/bots`).catch(() => ({ status: 0 }));
    const named = (roster.json?.bots ?? []).find((bot) => plain(bot?.name) === plain(row.name));
    user = typeof named?.user === "string" && /^[A-Za-z0-9_-]{1,64}$/.test(named.user) ? named.user : null;
    key = typeof named?.key === "string" && /^[0-9a-f]{64}$/.test(named.key) ? named.key : null;
    if (!named) checks.push(fail("roster", `${install}/bots must list a bot named ${row.name}.`));
    else if (!key) checks.push(fail("roster", `${install}/bots lists ${row.name} without its key. Update the bot kit it runs on, so invites can be locked for it.`));
    else checks.push(pass("roster", user ? `It runs ${row.name}.` : `It runs ${row.name}, but has not joined a server yet.`));
  } else {
    checks.push(fail("health", "Fix the install address first."), fail("roster", "Fix the install address first."));
  }
  checks.push(contactKind(row.support) ? pass("support", row.support) : fail("support", "Give an email address or an https:// page where people can get help."));
  const privacy = /^https:\/\/[^\s"<>]+$/.test(String(row.privacy ?? "")) ? await probes.getPage(row.privacy).catch(() => ({ status: 0 })) : null;
  checks.push(privacy?.status === 200 ? pass("privacy", row.privacy) : fail("privacy", "Give the https:// address of a privacy page that says what the bot keeps."));
  checks.push(picture ? pass("picture", "A picture is set.") : fail("picture", `Add a square PNG or JPEG up to ${MAX_PICTURE_BYTES / 1024} KB.`));
  return { passed: checks.every((check) => check.ok), checks, user, key };
}

export function createBotStore(adapter) {
  const find = (slug) => adapter.findOne({ model: MODEL, where: [{ field: "slug", value: slug }] });
  return {
    find,
    mine: (ownerId) => adapter.findMany({ model: MODEL, where: [{ field: "ownerId", value: ownerId }], limit: 100 }),
    all: () => adapter.findMany({ model: MODEL, limit: 10000 }),
    create: (row) => adapter.create({ model: MODEL, data: row }),
    change: (slug, update) => adapter.update({ model: MODEL, where: [{ field: "slug", value: slug }], update }),
    remove: (slug) => adapter.delete({ model: MODEL, where: [{ field: "slug", value: slug }] }),
  };
}

export async function liveBots(adapter) {
  const rows = await createBotStore(adapter).all();
  return rows
    .map(liveEntry)
    .filter(Boolean)
    .sort((a, b) => a.name.localeCompare(b.name));
}

function pictureResponse(stored, cache) {
  const bytes = stored ? Buffer.from(stored, "base64") : null;
  if (!bytes || !pictureKind(bytes)) throw new APIError("NOT_FOUND", { message: "No picture." });
  return new Response(bytes, {
    headers: { "content-type": pictureKind(bytes), "cache-control": cache, "x-content-type-options": "nosniff", "content-security-policy": "default-src 'none'" },
  });
}

const saveBody = z.object({
  slug: z.string().max(60).optional(),
  name: z.string().max(100),
  maker: z.string().max(200),
  tagline: z.string().max(200),
  about: z.string().max(2000),
  category: z.enum(CATEGORIES),
  commands: z.array(z.string().max(40)).max(50),
  needs: z.string().max(400).optional(),
  keeps: z.string().max(600).optional(),
  installUrl: z.string().max(300),
  support: z.string().max(300),
  privacy: z.string().max(300),
  picture: z.string().max(Math.ceil((MAX_PICTURE_BYTES * 4) / 3) + 8).optional(),
});

export const commyBotListing = ({ config, send, probes = liveBotProbes, now = () => Date.now() }) => {
  const instance = config.instanceName;
  const reviewEmail = config.listing.reviewEmail;
  const pageUrl = (path, query) => `${config.baseURL}${path}?${new URLSearchParams(query)}`;

  async function ownerEmail(ctx, row) {
    const user = await ctx.context.adapter.findOne({ model: "user", where: [{ field: "id", value: row.ownerId }] });
    return user?.email ?? null;
  }

  async function tellOwner(ctx, row, subject, body) {
    const to = await ownerEmail(ctx, row);
    if (to) await send({ to, subject, heading: subject, body, actionLabel: "Open your bots", url: pageUrl(DEVELOPER_PAGE, {}) });
  }

  async function owned(ctx, slug) {
    const row = await createBotStore(ctx.context.adapter).find(String(slug ?? ""));
    if (!row || row.ownerId !== ctx.context.session.user.id) throw new APIError("NOT_FOUND", { message: "You have no bot by that name." });
    return row;
  }

  async function reviewed(ctx, token) {
    const opened = openBotToken(config.secret, token, now());
    const row = opened && (await createBotStore(ctx.context.adapter).find(opened.s));
    const fresh =
      row &&
      (opened.k === "delist" ? Boolean(liveEntry(row)) : row.status === STATUS.review && new Date(row.submittedAt).getTime() === opened.a);
    if (!fresh) throw new APIError("NOT_FOUND", { message: "That review link has expired, is not valid, or was already used." });
    return { row, kind: opened.k };
  }

  return {
    id: "commy-bot-listing",
    schema: {
      [MODEL]: {
        fields: {
          slug: { type: "string", required: true, unique: true },
          ownerId: { type: "string", required: true, index: true },
          name: { type: "string", required: true },
          maker: { type: "string", required: true },
          tagline: { type: "string", required: true },
          about: { type: "string", required: true },
          category: { type: "string", required: true },
          commands: { type: "string", required: false },
          needs: { type: "string", required: false },
          keeps: { type: "string", required: false },
          installUrl: { type: "string", required: true },
          support: { type: "string", required: true },
          privacy: { type: "string", required: true },
          picture: { type: "string", required: false },
          pictureHash: { type: "string", required: false },
          livePicture: { type: "string", required: false },
          botUser: { type: "string", required: false },
          botKey: { type: "string", required: false },
          status: { type: "string", required: true, index: true },
          live: { type: "string", required: false },
          report: { type: "string", required: false },
          reason: { type: "string", required: false },
          createdAt: { type: "date", required: true },
          submittedAt: { type: "date", required: false },
          listedAt: { type: "date", required: false },
          delistedAt: { type: "date", required: false },
        },
      },
    },
    rateLimit: [
      { pathMatcher: (path) => [SAVE_PATH, SUBMIT_PATH, REMOVE_PATH].includes(path), window: 3600, max: 30 },
      { pathMatcher: (path) => [REVIEW_PATH, DECIDE_PATH].includes(path), window: 600, max: 20 },
      { pathMatcher: (path) => path === REPORT_PATH, window: 3600, max: 10 },
      { pathMatcher: (path) => path === INSTALL_PATH, window: 60, max: 10 },
    ],
    endpoints: {
      myBots: createAuthEndpoint(MINE_PATH, { method: "GET", use: [sessionMiddleware] }, async (ctx) => {
        const rows = await createBotStore(ctx.context.adapter).mine(ctx.context.session.user.id);
        return ctx.json({ bots: rows.map(ownerView), max: MAX_BOTS_PER_DEVELOPER });
      }),
      saveBot: createAuthEndpoint(SAVE_PATH, { method: "POST", body: saveBody, use: [sessionMiddleware] }, async (ctx) => {
        const store = createBotStore(ctx.context.adapter);
        const ownerId = ctx.context.session.user.id;
        const body = ctx.body;
        const name = cleanText(body.name, MAX_NAME);
        if (!name || name.length < 2) throw new APIError("BAD_REQUEST", { message: "A bot's name is 2 to 32 characters." });
        if (isCrewName(name)) throw new APIError("BAD_REQUEST", { message: `${name} is one of ${instance}'s own bots. Pick another name.` });
        const commands = cleanCommands(body.commands);
        if (!commands) throw new APIError("BAD_REQUEST", { message: `List up to ${MAX_COMMANDS} commands, each made of lowercase letters, digits and dashes.` });
        const fields = {
          name,
          maker: cleanText(body.maker, MAX_MAKER) ?? "",
          tagline: cleanText(body.tagline, MAX_TAGLINE) ?? "",
          about: cleanText(body.about, MAX_ABOUT) ?? "",
          category: body.category,
          commands: commands.join(","),
          needs: cleanText(body.needs, MAX_NEEDS),
          keeps: cleanText(body.keeps, MAX_KEEPS),
          installUrl: String(body.installUrl).trim(),
          support: String(body.support).trim(),
          privacy: String(body.privacy).trim(),
        };
        if (!fields.maker || !fields.tagline || !fields.about) throw new APIError("BAD_REQUEST", { message: "Fill in who makes it, the one-line description and the full description." });
        if (!fields.keeps) throw new APIError("BAD_REQUEST", { message: "Say what your bot keeps and for how long. If it keeps nothing, say so." });
        if (body.picture !== undefined) {
          const bytes = Buffer.from(body.picture, "base64");
          if (bytes.length > MAX_PICTURE_BYTES || !pictureKind(bytes)) throw new APIError("BAD_REQUEST", { message: `The picture must be a PNG or JPEG up to ${MAX_PICTURE_BYTES / 1024} KB.` });
          fields.picture = bytes.toString("base64");
          fields.pictureHash = createHash("sha256").update(bytes).digest("hex").slice(0, 16);
        }
        const slug = botSlug(name);
        if (!slug) throw new APIError("BAD_REQUEST", { message: "A bot's name needs some letters or digits." });
        const held = body.slug ? await owned(ctx, body.slug) : null;
        const clash = await store.find(slug);
        if (clash && clash.slug !== held?.slug) throw new APIError("CONFLICT", { message: "Another bot already has that name." });
        if (held && held.slug !== slug && liveEntry(held)) throw new APIError("BAD_REQUEST", { message: "A listed bot keeps its name. Remove it and add it again to rename it." });
        const update = { ...fields, slug, status: STATUS.draft, report: null, reason: null };
        if (held) {
          await store.change(held.slug, update);
        } else {
          const mine = await store.mine(ownerId);
          if (mine.length >= MAX_BOTS_PER_DEVELOPER) throw new APIError("BAD_REQUEST", { message: `You can list up to ${MAX_BOTS_PER_DEVELOPER} bots.` });
          await store.create({ ...update, ownerId, createdAt: new Date(now()) });
        }
        return ctx.json({ bot: ownerView(await store.find(slug)) });
      }),
      submitBot: createAuthEndpoint(SUBMIT_PATH, { method: "POST", body: z.object({ slug: z.string().max(60) }), use: [sessionMiddleware] }, async (ctx) => {
        const row = await owned(ctx, ctx.body.slug);
        if (row.status === STATUS.review) throw new APIError("CONFLICT", { message: "This bot is already waiting for review." });
        const result = await checkBot(row, { probes, picture: row.picture });
        const store = createBotStore(ctx.context.adapter);
        if (!result.passed) {
          await store.change(row.slug, { report: JSON.stringify(result.checks) });
          return ctx.json({ passed: false, checks: result.checks });
        }
        const submittedAt = new Date(now());
        await store.change(row.slug, { status: STATUS.review, report: JSON.stringify(result.checks), botUser: result.user, botKey: result.key, submittedAt, reason: null });
        const fresh = { ...row, submittedAt };
        if (reviewEmail) {
          await send({
            to: reviewEmail,
            subject: `Bot listing: ${row.name}`,
            heading: `${row.name} asks to be in the Store`,
            body: `${row.maker} sent ${row.name} for review. It passed every check. Review the listing and approve or reject it.`,
            actionLabel: "Review the listing",
            url: pageUrl(BOT_REVIEW_PAGE, { token: botReviewToken(config.secret, fresh, now()) }),
          });
        }
        return ctx.json({ passed: true, checks: result.checks });
      }),
      removeBot: createAuthEndpoint(REMOVE_PATH, { method: "POST", body: z.object({ slug: z.string().max(60) }), use: [sessionMiddleware] }, async (ctx) => {
        const row = await owned(ctx, ctx.body.slug);
        await createBotStore(ctx.context.adapter).remove(row.slug);
        return ctx.json({ ok: true });
      }),
      readBotReview: createAuthEndpoint(REVIEW_PATH, { method: "GET", query: z.object({ token: z.string().max(1000) }) }, async (ctx) => {
        const { row, kind } = await reviewed(ctx, ctx.query.token);
        const shown = kind === "delist" ? liveEntry(row) : publicEntry(row);
        const picture = (kind === "delist" ? row.livePicture : row.picture) ? `${REVIEW_PICTURE_PATH}?token=${encodeURIComponent(ctx.query.token)}` : null;
        return ctx.json({ kind, bot: { ...shown, picture, installUrl: row.installUrl, checks: reportOf(row), reason: row.reason ?? null } });
      }),
      decideBotReview: createAuthEndpoint(
        DECIDE_PATH,
        { method: "POST", body: z.object({ token: z.string().max(1000), decision: z.enum(["approve", "reject", "delist"]), note: z.string().max(500).optional() }) },
        async (ctx) => {
          const { row, kind } = await reviewed(ctx, ctx.body.token);
          const store = createBotStore(ctx.context.adapter);
          const note = cleanText(ctx.body.note, 500);
          const wanted = kind === "delist" ? ["delist"] : ["approve", "reject"];
          if (!wanted.includes(ctx.body.decision)) throw new APIError("BAD_REQUEST", { message: "That link is for another kind of decision." });
          if (ctx.body.decision === "approve") {
            await store.change(row.slug, { status: STATUS.approved, live: JSON.stringify(publicEntry(row)), livePicture: row.picture ?? null, listedAt: new Date(now()), delistedAt: null, reason: note });
            await tellOwner(ctx, row, `${row.name} is in the Store`, `${row.name} is now listed in ${instance}'s Store. Edits you make later go live after another review.`);
            return ctx.json({ ok: true, status: STATUS.approved });
          }
          if (ctx.body.decision === "reject") {
            await store.change(row.slug, { status: STATUS.rejected, reason: note });
            await tellOwner(ctx, row, `${row.name} was not listed`, `${row.name} was not added to ${instance}'s Store.${note ? ` The reviewer wrote: ${note}` : ""} You can change it and send it again.`);
            return ctx.json({ ok: true, status: STATUS.rejected });
          }
          await store.change(row.slug, { status: STATUS.delisted, live: null, livePicture: null, delistedAt: new Date(now()), reason: note });
          await tellOwner(ctx, row, `${row.name} was taken out of the Store`, `${row.name} is no longer listed in ${instance}'s Store.${note ? ` The reviewer wrote: ${note}` : ""}`);
          return ctx.json({ ok: true, status: STATUS.delisted });
        },
      ),
      reportBot: createAuthEndpoint(
        REPORT_PATH,
        { method: "POST", body: z.object({ slug: z.string().max(60), reason: z.string().max(1000) }), use: [sessionMiddleware] },
        async (ctx) => {
          const row = await createBotStore(ctx.context.adapter).find(ctx.body.slug);
          const reason = cleanText(ctx.body.reason, 1000);
          if (!row || !liveEntry(row)) throw new APIError("NOT_FOUND", { message: "That bot is not in the store." });
          if (!reason) throw new APIError("BAD_REQUEST", { message: "Say what is wrong with the bot." });
          if (reviewEmail) {
            await send({
              to: reviewEmail,
              subject: `Bot report: ${row.name}`,
              heading: `Someone reported ${row.name}`,
              body: `A member wrote: ${reason}`,
              actionLabel: "Review and delist if needed",
              url: pageUrl(BOT_REVIEW_PAGE, { token: botDelistToken(config.secret, row, now()) }),
            });
          }
          return ctx.json({ ok: true });
        },
      ),
      installListedBot: createAuthEndpoint(
        INSTALL_PATH,
        { method: "POST", body: z.object({ slug: z.string().max(60), sealed: z.string().min(1).max(MAX_SEALED_CHARS).optional() }), use: [sessionMiddleware] },
        async (ctx) => {
          const row = await createBotStore(ctx.context.adapter).find(ctx.body.slug);
          const entry = row && liveEntry(row);
          const install = row && cleanInstallUrl(row.installUrl);
          if (!entry || !install) throw new APIError("NOT_FOUND", { message: "That bot is not in the store." });
          if (!ctx.body.sealed) throw new APIError("BAD_REQUEST", { message: UPDATE_APP });
          const asked = { bot: entry.name, sealed: ctx.body.sealed };
          const answer = await probes.postJson(`${install}/install`, asked).catch(() => null);
          if (!answer) throw new APIError("BAD_GATEWAY", { message: `${entry.name} did not answer. Try again later, or ask its maker.` });
          const status = ["joining", "already"].includes(answer.json?.status) ? answer.json.status : null;
          if (answer.status >= 200 && answer.status < 300 && status) return ctx.json({ status, bot: entry.name });
          const error = typeof answer.json?.error === "string" ? cleanText(answer.json.error, 200) : null;
          throw new APIError("BAD_REQUEST", { message: error ? `${entry.name} said: ${error}` : `${entry.name} could not join.` });
        },
      ),
      botList: createAuthEndpoint(BOT_LIST_PATH, { method: "GET" }, async (ctx) => {
        const api = `${config.baseURL}${config.basePath}`;
        const bots = (await liveBots(ctx.context.adapter)).map((bot) => ({ ...bot, picture: bot.picture ? `${api}${bot.picture}` : null }));
        return new Response(JSON.stringify({ bots }), { headers: { "content-type": "application/json", "cache-control": `public, max-age=${LIST_CACHE_SECONDS}` } });
      }),
      ownBotPicture: createAuthEndpoint(OWN_PICTURE_PATH, { method: "GET", query: z.object({ slug: z.string().max(60), v: z.string().max(40).optional() }), use: [sessionMiddleware] }, async (ctx) => {
        const row = await owned(ctx, ctx.query.slug);
        return pictureResponse(row.picture, "private, max-age=3600");
      }),
      reviewBotPicture: createAuthEndpoint(REVIEW_PICTURE_PATH, { method: "GET", query: z.object({ token: z.string().max(1000) }) }, async (ctx) => {
        const { row, kind } = await reviewed(ctx, ctx.query.token);
        return pictureResponse(kind === "delist" ? row.livePicture : row.picture, "private, no-store");
      }),
      botPicture: createAuthEndpoint(PICTURE_PATH, { method: "GET", query: z.object({ slug: z.string().max(60), v: z.string().max(40).optional() }) }, async (ctx) => {
        const row = await createBotStore(ctx.context.adapter).find(ctx.query.slug);
        const entry = row && liveEntry(row);
        if (!entry?.picture || !row.livePicture) throw new APIError("NOT_FOUND", { message: "No picture." });
        return pictureResponse(row.livePicture, "public, max-age=86400");
      }),
    },
  };
};
