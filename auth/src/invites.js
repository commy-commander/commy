import { createHash, randomInt, timingSafeEqual } from "node:crypto";
import * as z from "zod";
import { APIError, createAuthEndpoint, getSessionFromCtx } from "better-auth/api";
import { suspendedAmong } from "./suspension.js";
import { COMMY_NET_SEALED_FORMAT } from "./vault.js";

const MODEL = "invite";
const BACKGROUND_MODEL = "inviteBackground";
const PICTURE_MODEL = "invitePicture";
const CLAIM_MODEL = "inviteClaim";
const MINUTE_MS = 60 * 1000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;
export const EXPIRY_CHOICES = {
  "15m": 15 * MINUTE_MS,
  "1h": HOUR_MS,
  "4h": 4 * HOUR_MS,
  "12h": 12 * HOUR_MS,
  "1d": DAY_MS,
  "7d": 7 * DAY_MS,
  "30d": 30 * DAY_MS,
  never: null,
};
export const MAX_USES = 1000;
export const MAX_WRONG_KEYS = 1000;
export const MAX_WRONG_PASSWORDS = 5;
const CLAIM_ATTEMPTS = 4;
export const NEVER = new Date("9999-12-31T23:59:59.000Z");
export const DEFAULT_MAX_PERMANENT = 20000;
export const CODE_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
export const CODE_LENGTH = 8;
export const MAX_TICKET_LENGTH = 8192;
export const MAX_BACKGROUND_LENGTH = 600_000;
export const MAX_PICTURE_LENGTH = 360_000;
export const MAX_CUSTOM_PER_ACCOUNT = 10;
export const NAME_MIN = 3;
export const NAME_MAX = 32;
export const RESERVED_NAMES = new Set([
  "admin", "commy", "support", "help", "staff", "official", "moderator", "mod", "team", "security", "login",
  "account", "download", "docs", "privacy", "invite", "invites",
]);
const REVOKE_HASH = /^[0-9a-f]{64}$/;
const PROOF_HASH = REVOKE_HASH;
const PROOF = /^[0-9a-f]{64}$/;
const CLAIM_ID = /^[A-Za-z0-9_-]{16,200}$/;
const NOT_FOUND = "This invite is invalid or has expired";
const UPDATE_COMMY = "Update Commy to open this invite link";
const NAME = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const OLDER_APP_ANONYMOUS_MAX_DAYS = 7;
const OLDER_APP_SIGNED_IN_MAX_DAYS = 30;
const SEALED_INVITES_STORE_NO_SERVER_NAME = "";
const CODE = new RegExp(`^[${CODE_ALPHABET}]{${CODE_LENGTH}}$`);

export function generateCode() {
  let code = "";
  for (let i = 0; i < CODE_LENGTH; i++) code += CODE_ALPHABET[randomInt(CODE_ALPHABET.length)];
  return code;
}

export function normalizeCode(value) {
  const code = String(value ?? "").trim().toUpperCase();
  return CODE.test(code) ? code : null;
}

export function normalizeName(value) {
  const name = String(value ?? "").trim().toLowerCase();
  return name.length >= NAME_MIN && name.length <= NAME_MAX && NAME.test(name) ? name : null;
}

export function customName(value) {
  const name = normalizeName(value);
  return name && !RESERVED_NAMES.has(name) ? name : null;
}

export function normalizeLinkCode(value) {
  return normalizeCode(value) ?? normalizeName(value);
}

export function linkCodeSpellings(value) {
  const code = normalizeCode(value);
  const name = normalizeName(value);
  return [...new Set([code, name].filter(Boolean))];
}

export async function findInvite(adapter, value) {
  for (const code of linkCodeSpellings(value)) {
    const row = await adapter.findOne({ model: MODEL, where: [{ field: "code", value: code }] });
    if (row) return row;
  }
  return null;
}

export function hashRevokeSecret(secret) {
  return createHash("sha256").update(String(secret)).digest("hex");
}

export function sameMaker(existing, createdBy, revokeHash) {
  if (createdBy !== null) return existing.createdBy === createdBy;
  return existing.createdBy == null && (existing.revokeHash ?? null) === revokeHash;
}

export function revokeSecretMatches(secret, hash) {
  if (!secret || !REVOKE_HASH.test(hash ?? "")) return false;
  return timingSafeEqual(Buffer.from(hashRevokeSecret(secret)), Buffer.from(hash));
}

export function proofMatches(proof, hash) {
  if (!PROOF.test(String(proof ?? "")) || !PROOF_HASH.test(hash ?? "")) return false;
  return timingSafeEqual(Buffer.from(hashRevokeSecret(proof)), Buffer.from(hash));
}

export function optionalHash(value, message) {
  if (value === undefined) return null;
  const hash = String(value).toLowerCase();
  if (!PROOF_HASH.test(hash)) throw new APIError("BAD_REQUEST", { message });
  return hash;
}

export function isKeyed(row) {
  return PROOF_HASH.test(row?.keyHash ?? "");
}

export function usesLeft(row, claims) {
  return row.maxUses == null ? null : Math.max(row.maxUses - claims, 0);
}

export function validBackground(value) {
  const background = String(value ?? "").trim();
  return background.length <= MAX_BACKGROUND_LENGTH && COMMY_NET_SEALED_FORMAT.test(background) ? background : null;
}

export function validPicture(value) {
  const picture = String(value ?? "").trim();
  return picture.length <= MAX_PICTURE_LENGTH && COMMY_NET_SEALED_FORMAT.test(picture) ? picture : null;
}

export function validTicket(value) {
  const ticket = String(value ?? "").trim();
  return ticket.length <= MAX_TICKET_LENGTH && COMMY_NET_SEALED_FORMAT.test(ticket) ? ticket : null;
}

export function isPlainTicket(value) {
  return /^commy[a-z2-7]{40,}$/.test(String(value ?? "").trim());
}

export function clampDays(value, signedIn) {
  const max = signedIn ? OLDER_APP_SIGNED_IN_MAX_DAYS : OLDER_APP_ANONYMOUS_MAX_DAYS;
  const days = Number.isFinite(value) ? Math.round(value) : OLDER_APP_ANONYMOUS_MAX_DAYS;
  return Math.min(Math.max(days, 1), max);
}

export function expiryFor(choice, now = new Date()) {
  if (!Object.hasOwn(EXPIRY_CHOICES, choice)) return null;
  const ms = EXPIRY_CHOICES[choice];
  return ms === null ? NEVER : new Date(now.getTime() + ms);
}

export function isPermanent(expiresAt) {
  return new Date(expiresAt).getTime() >= NEVER.getTime();
}

export const commyInvites = ({ serverUrl, requireAccount = false, maxPermanent = DEFAULT_MAX_PERMANENT }) => ({
  id: "commy-invites",
  schema: {
    [MODEL]: {
      fields: {
        code: { type: "string", required: true, unique: true },
        ticket: { type: "string", required: true, index: true },
        serverName: { type: "string", required: true },
        createdBy: { type: "string", required: false, index: true },
        createdAt: { type: "date", required: true },
        expiresAt: { type: "date", required: true, index: true },
        revokeHash: { type: "string", required: false },
        custom: { type: "boolean", required: false },
        keyHash: { type: "string", required: false },
        passwordHash: { type: "string", required: false },
        card: { type: "string", required: false },
        maxUses: { type: "number", required: false },
        wrongKeys: { type: "number", required: false },
        wrongPasswords: { type: "number", required: false },
        nameOnly: { type: "boolean", required: false },
        passwordLocked: { type: "boolean", required: false },
      },
    },
    [CLAIM_MODEL]: {
      fields: {
        slot: { type: "string", required: true, unique: true },
        code: { type: "string", required: true, index: true },
        claimHash: { type: "string", required: true },
        createdAt: { type: "date", required: true },
        expiresAt: { type: "date", required: true, index: true },
      },
    },
    [BACKGROUND_MODEL]: {
      fields: {
        code: { type: "string", required: true, unique: true },
        data: { type: "string", required: true },
        expiresAt: { type: "date", required: true, index: true },
      },
    },
    [PICTURE_MODEL]: {
      fields: {
        code: { type: "string", required: true, unique: true },
        data: { type: "string", required: true },
        expiresAt: { type: "date", required: true, index: true },
      },
    },
  },
  endpoints: {
    createCommyInvite: createAuthEndpoint(
      "/commy/invites/create",
      {
        method: "POST",
        body: z.object({
          ticket: z.string(),
          expiresIn: z.enum(Object.keys(EXPIRY_CHOICES)).optional(),
          expiresInDays: z.number().optional(),
          revokeHash: z.string().optional(),
          code: z.string().optional(),
          background: z.string().optional(),
          picture: z.string().optional(),
          inviteCode: z.string().optional(),
          keyHash: z.string().optional(),
          card: z.string().optional(),
          passwordHash: z.string().optional(),
          maxUses: z.number().int().min(1).max(MAX_USES).optional(),
          nameOnly: z.boolean().optional(),
          passwordLocked: z.boolean().optional(),
        }),
      },
      async (ctx) => {
        const session = await getSessionFromCtx(ctx).catch(() => null);
        if (requireAccount && !session) {
          throw new APIError("UNAUTHORIZED", { message: "Sign in to create invite links on this server" });
        }
        if (ctx.body.expiresIn === "never" && !session) {
          throw new APIError("UNAUTHORIZED", { message: "Sign in to create invite links that never expire" });
        }
        if (isPlainTicket(ctx.body.ticket)) {
          throw new APIError("BAD_REQUEST", { message: "Update Commy to share invite links" });
        }
        const ticket = validTicket(ctx.body.ticket);
        if (!ticket) throw new APIError("BAD_REQUEST", { message: "That is not a Commy invite" });
        const revokeHash = ctx.body.revokeHash === undefined ? null : ctx.body.revokeHash.toLowerCase();
        if (revokeHash !== null && !REVOKE_HASH.test(revokeHash)) {
          throw new APIError("BAD_REQUEST", { message: "That revoke key is not valid" });
        }
        const wantsName = ctx.body.code !== undefined;
        const name = wantsName ? customName(ctx.body.code) : null;
        if (wantsName && !name) {
          throw new APIError("BAD_REQUEST", { message: "That custom name is not allowed. Pick another one." });
        }
        const background = ctx.body.background === undefined ? null : validBackground(ctx.body.background);
        if (ctx.body.background !== undefined && !background) {
          throw new APIError("BAD_REQUEST", { message: "That invite background is not valid" });
        }
        const picture = ctx.body.picture === undefined ? null : validPicture(ctx.body.picture);
        if (ctx.body.picture !== undefined && !picture) {
          throw new APIError("BAD_REQUEST", { message: "That server picture is not valid" });
        }
        if ((name || background) && !session) {
          throw new APIError("UNAUTHORIZED", { message: "Sign in to pick a custom name or background for invite links" });
        }
        const keyHash = optionalHash(ctx.body.keyHash, "That invite key is not valid");
        const passwordHash = optionalHash(ctx.body.passwordHash, "That invite password is not valid");
        const card = ctx.body.card === undefined ? null : validTicket(ctx.body.card);
        if (keyHash && !card) throw new APIError("BAD_REQUEST", { message: "That invite is missing its card" });
        if (!keyHash && (passwordHash || ctx.body.maxUses !== undefined || ctx.body.inviteCode !== undefined)) {
          throw new APIError("BAD_REQUEST", { message: "Use limits and passwords need a short invite key" });
        }
        const nameOnly = ctx.body.nameOnly === true;
        const passwordLocked = ctx.body.passwordLocked === true;
        if (nameOnly && (!name || !keyHash || passwordHash)) {
          throw new APIError("BAD_REQUEST", { message: "Links with only a name need a custom name and no separate password" });
        }
        if (passwordLocked && !nameOnly) throw new APIError("BAD_REQUEST", { message: "Only links with just a name lock with their password" });
        const chosenCode = keyHash && !name ? normalizeCode(ctx.body.inviteCode) : null;
        if (keyHash && !name && !chosenCode) throw new APIError("BAD_REQUEST", { message: "That invite code is not valid" });
        const keyed = keyHash
          ? { keyHash, card, passwordHash, maxUses: ctx.body.maxUses ?? null, wrongKeys: 0, wrongPasswords: 0, nameOnly, passwordLocked }
          : { keyHash: null, card: null, passwordHash: null, maxUses: null, wrongKeys: 0, wrongPasswords: 0, nameOnly: false, passwordLocked: false };

        const adapter = ctx.context.adapter;
        const now = new Date();
        await adapter.deleteMany({ model: MODEL, where: [{ field: "expiresAt", operator: "lt", value: now }] });
        await adapter.deleteMany({ model: BACKGROUND_MODEL, where: [{ field: "expiresAt", operator: "lt", value: now }] });
        await adapter.deleteMany({ model: PICTURE_MODEL, where: [{ field: "expiresAt", operator: "lt", value: now }] });
        await adapter.deleteMany({ model: CLAIM_MODEL, where: [{ field: "expiresAt", operator: "lt", value: now }] });

        const createdBy = session?.user.id ?? null;
        const expiresAt = ctx.body.expiresIn
          ? expiryFor(ctx.body.expiresIn, now)
          : new Date(now.getTime() + clampDays(ctx.body.expiresInDays, Boolean(session)) * DAY_MS);
        if (isPermanent(expiresAt)) {
          const permanent = await adapter.count({
            model: MODEL,
            where: [{ field: "expiresAt", operator: "gte", value: NEVER }],
          });
          if (permanent >= maxPermanent) {
            throw new APIError("FORBIDDEN", {
              message: "This server holds too many links that never expire. Pick an expiry instead.",
            });
          }
        }
        const extra = revokeHash ? { revokeHash } : {};
        const storeExtras = async (code) => {
          await adapter.deleteMany({ model: BACKGROUND_MODEL, where: [{ field: "code", value: code }] });
          await adapter.deleteMany({ model: PICTURE_MODEL, where: [{ field: "code", value: code }] });
          await adapter.deleteMany({ model: CLAIM_MODEL, where: [{ field: "code", value: code }] });
          if (background) await adapter.create({ model: BACKGROUND_MODEL, data: { code, data: background, expiresAt } });
          if (picture) await adapter.create({ model: PICTURE_MODEL, data: { code, data: picture, expiresAt } });
        };
        const reply = (row) => ctx.json({ ...publicInvite(row, serverUrl), keyed: isKeyed(row) });

        if (name) {
          const taken = await findInvite(adapter, name);
          if (taken && (taken.createdBy !== createdBy || !taken.custom)) {
            throw new APIError("CONFLICT", { message: "That name is taken. Pick another one." });
          }
          if (!taken) {
            const mine = await adapter.count({
              model: MODEL,
              where: [
                { field: "createdBy", value: createdBy },
                { field: "custom", value: true },
              ],
            });
            if (mine >= MAX_CUSTOM_PER_ACCOUNT) {
              throw new APIError("FORBIDDEN", { message: `You can hold up to ${MAX_CUSTOM_PER_ACCOUNT} custom invite names. Revoke one first.` });
            }
          }
          const fields = { ticket, expiresAt, createdAt: now, custom: true, revokeHash: revokeHash ?? null, ...keyed };
          const row = taken
            ? (await adapter.update({ model: MODEL, where: [{ field: "id", value: taken.id }], update: fields })) ?? { ...taken, ...fields }
            : await adapter.create({
                model: MODEL,
                data: { code: name, serverName: SEALED_INVITES_STORE_NO_SERVER_NAME, createdBy, ...fields },
              });
          await storeExtras(name);
          return reply(row);
        }

        if (chosenCode) {
          if (await findInvite(adapter, chosenCode)) {
            throw new APIError("CONFLICT", { message: "Could not make an invite link. Try again." });
          }
          const created = await adapter.create({
            model: MODEL,
            data: { code: chosenCode, ticket, serverName: SEALED_INVITES_STORE_NO_SERVER_NAME, createdBy, createdAt: now, expiresAt, ...extra, ...keyed },
          });
          await storeExtras(chosenCode);
          return reply(created);
        }

        const existing = await adapter.findOne({ model: MODEL, where: [{ field: "ticket", value: ticket }] });
        if (existing && !existing.custom && sameMaker(existing, createdBy, revokeHash)) {
          const updated = await adapter.update({
            model: MODEL,
            where: [{ field: "id", value: existing.id }],
            update: { expiresAt, ...extra },
          });
          await storeExtras(existing.code);
          return reply(updated ?? { ...existing, expiresAt, ...extra });
        }

        for (let attempt = 0; attempt < 5; attempt++) {
          const code = generateCode();
          const clash = await findInvite(adapter, code);
          if (clash) continue;
          const created = await adapter.create({
            model: MODEL,
            data: { code, ticket, serverName: SEALED_INVITES_STORE_NO_SERVER_NAME, createdBy, createdAt: now, expiresAt, ...extra },
          });
          await storeExtras(code);
          return reply(created);
        }
        throw new APIError("INTERNAL_SERVER_ERROR", { message: "Could not allocate an invite code" });
      },
    ),

    resolveCommyInvite: createAuthEndpoint(
      "/commy/invites/resolve",
      { method: "GET", query: z.object({ code: z.string(), v: z.string().optional() }) },
      async (ctx) => {
        const row = await liveInvite(ctx.context.adapter, ctx.query.code);
        if (isKeyed(row)) {
          if (ctx.query.v !== "2") throw new APIError("BAD_REQUEST", { message: UPDATE_COMMY });
          return ctx.json({
            ...publicInvite(row, serverUrl),
            keyed: true,
            nameOnly: Boolean(row.nameOnly),
            needsPassword: Boolean(row.passwordLocked || row.passwordHash),
          });
        }
        const background = await ctx.context.adapter.findOne({
          model: BACKGROUND_MODEL,
          where: [{ field: "code", value: row.code }],
        });
        return ctx.json({ ...publicInvite(row, serverUrl), ticket: row.ticket, hasBackground: Boolean(background) });
      },
    ),

    openCommyInvite: createAuthEndpoint(
      "/commy/invites/open",
      { method: "GET", query: z.object({ code: z.string(), proof: z.string().max(200), password: z.string().max(200).optional() }) },
      async (ctx) => {
        const adapter = ctx.context.adapter;
        const row = await unlockedInvite(adapter, ctx.query.code, ctx.query.proof);
        if (ctx.query.password !== undefined) await checkPassword(adapter, row, ctx.query.password);
        const background = await adapter.findOne({ model: BACKGROUND_MODEL, where: [{ field: "code", value: row.code }] });
        const picture = await adapter.findOne({ model: PICTURE_MODEL, where: [{ field: "code", value: row.code }] });
        const claims = await adapter.count({ model: CLAIM_MODEL, where: [{ field: "code", value: row.code }] });
        ctx.setHeader("cache-control", "no-store");
        return ctx.json({
          ...publicInvite(row, serverUrl),
          keyed: true,
          card: row.card,
          hasBackground: Boolean(background),
          needsPassword: Boolean(row.passwordHash),
          maxUses: row.maxUses ?? null,
          usesLeft: usesLeft(row, claims),
          picture: picture?.data ?? null,
        });
      },
    ),

    claimCommyInvite: createAuthEndpoint(
      "/commy/invites/claim",
      {
        method: "GET",
        query: z.object({ code: z.string(), proof: z.string().max(200), claim: z.string().max(200), password: z.string().max(200).optional() }),
      },
      async (ctx) => {
        const adapter = ctx.context.adapter;
        const row = await unlockedInvite(adapter, ctx.query.code, ctx.query.proof);
        if (!CLAIM_ID.test(ctx.query.claim)) throw new APIError("BAD_REQUEST", { message: "That invite request is not valid" });
        await checkPassword(adapter, row, ctx.query.password);
        await claimUse(adapter, row, hashRevokeSecret(ctx.query.claim));
        ctx.setHeader("cache-control", "no-store");
        const invite = publicInvite(row, serverUrl);
        return ctx.json({ code: invite.code, ticket: row.ticket, expiresAt: invite.expiresAt, permanent: invite.permanent });
      },
    ),

    commyInviteBackground: createAuthEndpoint(
      "/commy/invites/background",
      { method: "GET", query: z.object({ code: z.string(), proof: z.string().max(200).optional() }) },
      async (ctx) => {
        const row = isKeyedCode(await findInvite(ctx.context.adapter, ctx.query.code))
          ? await unlockedInvite(ctx.context.adapter, ctx.query.code, ctx.query.proof)
          : await liveInvite(ctx.context.adapter, ctx.query.code);
        const background = await ctx.context.adapter.findOne({
          model: BACKGROUND_MODEL,
          where: [{ field: "code", value: row.code }],
        });
        if (!background) throw new APIError("NOT_FOUND", { message: "This invite has no background" });
        return ctx.json({ background: background.data });
      },
    ),

    revokeCommyInvite: createAuthEndpoint(
      "/commy/invites/revoke",
      { method: "POST", body: z.object({ code: z.string(), secret: z.string().max(200).optional() }) },
      async (ctx) => {
        const adapter = ctx.context.adapter;
        const row = await findInvite(adapter, ctx.body.code);
        if (ctx.body.secret === undefined) {
          const session = await getSessionFromCtx(ctx);
          if (!session) throw new APIError("UNAUTHORIZED", { message: "Sign in to revoke invite links" });
          if (row && row.createdBy !== session.user.id) {
            throw new APIError("FORBIDDEN", { message: "Only the account that made this invite can revoke it this way" });
          }
          if (row) await removeInvite(adapter, row.code);
        } else if (row && revokeSecretMatches(ctx.body.secret, row.revokeHash)) {
          await removeInvite(adapter, row.code);
        } else if (row) {
          throw new APIError("FORBIDDEN", { message: "That revoke key does not match this invite" });
        }
        return ctx.json({ success: true });
      },
    ),
  },
});

async function liveInvite(adapter, value) {
  const row = await findInvite(adapter, value);
  if (!row || new Date(row.expiresAt) < new Date() || (await madeBySuspendedAccount(adapter, row))) {
    throw new APIError("NOT_FOUND", { message: NOT_FOUND });
  }
  return row;
}

function isKeyedCode(row) {
  return Boolean(row) && isKeyed(row);
}

async function bump(adapter, row, field) {
  const count = (row[field] ?? 0) + 1;
  await adapter.update({ model: MODEL, where: [{ field: "id", value: row.id }], update: { [field]: count } });
  return count;
}

async function unlockedInvite(adapter, value, proof) {
  const row = await liveInvite(adapter, value);
  if (!isKeyed(row)) throw new APIError("NOT_FOUND", { message: NOT_FOUND });
  if (proofMatches(proof, row.keyHash)) return row;
  if (row.passwordLocked) await wrongPassword(adapter, row);
  if ((await bump(adapter, row, "wrongKeys")) >= MAX_WRONG_KEYS) await removeInvite(adapter, row.code);
  throw new APIError("NOT_FOUND", { message: NOT_FOUND });
}

async function checkPassword(adapter, row, password) {
  if (!row.passwordHash) return;
  if (password === undefined) throw new APIError("FORBIDDEN", { message: "This invite needs a password" });
  if (proofMatches(password, row.passwordHash)) return;
  await wrongPassword(adapter, row);
}

async function wrongPassword(adapter, row) {
  const wrong = await bump(adapter, row, "wrongPasswords");
  if (wrong >= MAX_WRONG_PASSWORDS) {
    await removeInvite(adapter, row.code);
    throw new APIError("FORBIDDEN", { message: "Too many wrong passwords, so this invite stopped working. Ask for a new link." });
  }
  const left = MAX_WRONG_PASSWORDS - wrong;
  throw new APIError("FORBIDDEN", { message: `That password is not right. ${left} ${left === 1 ? "try" : "tries"} left.` });
}

async function claimUse(adapter, row, claimHash) {
  const mine = await adapter.findOne({
    model: CLAIM_MODEL,
    where: [
      { field: "code", value: row.code },
      { field: "claimHash", value: claimHash },
    ],
  });
  if (mine) return;
  for (let attempt = 0; attempt < CLAIM_ATTEMPTS; attempt++) {
    const claims = await adapter.count({ model: CLAIM_MODEL, where: [{ field: "code", value: row.code }] });
    if (usesLeft(row, claims) === 0) {
      throw new APIError("GONE", { message: "This invite was already used. Ask for a new link." });
    }
    const slot = row.maxUses == null ? `${row.code}#${claimHash}` : `${row.code}#${claims}`;
    const claimed = await adapter
      .create({ model: CLAIM_MODEL, data: { slot, code: row.code, claimHash, createdAt: new Date(), expiresAt: row.expiresAt } })
      .then(() => true)
      .catch(() => false);
    if (claimed) return;
  }
  throw new APIError("CONFLICT", { message: "Too many people opened this invite at once. Try again." });
}

async function madeBySuspendedAccount(adapter, row) {
  return Boolean(row.createdBy) && (await suspendedAmong(adapter, [row.createdBy])).has(row.createdBy);
}

export async function removeInvite(adapter, code) {
  await adapter.deleteMany({ model: MODEL, where: [{ field: "code", value: code }] });
  await adapter.deleteMany({ model: BACKGROUND_MODEL, where: [{ field: "code", value: code }] });
  await adapter.deleteMany({ model: PICTURE_MODEL, where: [{ field: "code", value: code }] });
  await adapter.deleteMany({ model: CLAIM_MODEL, where: [{ field: "code", value: code }] });
}

export function publicInvite(row, serverUrl) {
  const permanent = isPermanent(row.expiresAt);
  return {
    code: row.code,
    url: `${serverUrl}/i/${row.code}`,
    serverName: row.serverName || null,
    sealed: COMMY_NET_SEALED_FORMAT.test(row.ticket ?? ""),
    expiresAt: permanent ? null : row.expiresAt,
    permanent,
  };
}
