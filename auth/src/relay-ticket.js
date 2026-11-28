import * as z from "zod";
import { APIError, createAuthEndpoint, sessionMiddleware } from "better-auth/api";
import { normalizeNodeId } from "./devices.js";
import { isHomeOrigin } from "./home-keys.js";
import { signedWith } from "./server-key.js";
import { isSuspended, suspendedRefusal } from "./suspension.js";

export const RELAY_TICKET_PATH = "/commy/relay-ticket";
export const TICKET_PURPOSE = "relay-ticket";
export const TICKET_VERSION = "v1";
export const TICKET_DAYS = 30;
const DAY_MS = 24 * 60 * 60 * 1000;
const CLOCK_SLACK_MS = 60 * 60 * 1000;
const MAX_TICKET_LENGTH = 1024;
const EXPIRES = /^\d{1,15}$/;
const BASE64URL = /^[A-Za-z0-9_-]+$/;

export function ticketPayload(node, expires) {
  return `${node}\n${expires}`;
}

export function issueTicket(serverKey, home, node, now = Date.now()) {
  const expires = now + TICKET_DAYS * DAY_MS;
  const sig = serverKey.sign(TICKET_PURPOSE, home, ticketPayload(node, expires));
  const ticket = [TICKET_VERSION, Buffer.from(home).toString("base64url"), node, expires, sig].join(".");
  return { ticket, expires };
}

export function readTicket(text) {
  const raw = String(text ?? "").trim();
  if (!raw || raw.length > MAX_TICKET_LENGTH) return null;
  const parts = raw.split(".");
  if (parts.length !== 5 || parts[0] !== TICKET_VERSION) return null;
  const [, homeText, nodeText, expiresText, sig] = parts;
  const node = normalizeNodeId(nodeText);
  if (!BASE64URL.test(homeText) || !node || !EXPIRES.test(expiresText)) return null;
  return { home: Buffer.from(homeText, "base64url").toString("utf8"), node, expires: Number(expiresText), sig: sig.toLowerCase() };
}

function hostOf(home) {
  try {
    return new URL(home).hostname;
  } catch {
    return "";
  }
}

export async function checkTicket(text, { ownHome, keyOf, blocks = () => false, now = Date.now() }) {
  const ticket = readTicket(text);
  if (!ticket) return { admit: false, reason: "unreadable" };
  if (ticket.expires <= now) return { admit: false, reason: "expired" };
  if (ticket.expires > now + TICKET_DAYS * DAY_MS + CLOCK_SLACK_MS) return { admit: false, reason: "lasts too long" };
  const own = ticket.home === ownHome;
  if (!own && !isHomeOrigin(ticket.home)) return { admit: false, reason: "not a public home" };
  if (!own && blocks(hostOf(ticket.home))) return { admit: false, reason: "blocked home" };
  const key = await keyOf(ticket.home).catch(() => null);
  if (!key?.public) return { admit: false, reason: "home publishes no server key" };
  if (!signedWith(key.public, TICKET_PURPOSE, ticket.home, ticketPayload(ticket.node, ticket.expires), ticket.sig)) {
    return { admit: false, reason: "not signed by its home" };
  }
  return { admit: true, own, home: ticket.home, node: ticket.node, expires: ticket.expires };
}

export const commyRelayTicket = ({ serverKey, home, abuseContact }) => ({
  id: "commy-relay-ticket",
  endpoints: {
    issueRelayTicket: createAuthEndpoint(
      RELAY_TICKET_PATH,
      { method: "POST", use: [sessionMiddleware], body: z.object({ nodeId: z.string() }) },
      async (ctx) => {
        const node = normalizeNodeId(ctx.body.nodeId);
        if (!node) throw new APIError("BAD_REQUEST", { message: "nodeId must be a 64 character hex iroh node id" });
        const userId = ctx.context.session.user.id;
        if (isSuspended(await ctx.context.internalAdapter.findUserById(userId))) throw suspendedRefusal(abuseContact);
        const device = await ctx.context.adapter.findOne({ model: "linkedDevice", where: [{ field: "nodeId", value: node }] });
        if (device?.userId !== userId) throw new APIError("FORBIDDEN", { message: "Link this device to your account first" });
        ctx.setHeader("Cache-Control", "no-store");
        return ctx.json(issueTicket(serverKey, home, node));
      },
    ),
  },
});
