import * as z from "zod";
import { createAuthEndpoint } from "better-auth/api";

export const CREW_PROXY_PATH = "/commy/crew";
export const CREW_BOTS_PATH = `${CREW_PROXY_PATH}/bots`;
export const CREW_INSTALL_PATH = `${CREW_PROXY_PATH}/install`;
export const CREW_TALK_PATH = `${CREW_PROXY_PATH}/talk`;
export const CREW_HEALTH_PATH = `${CREW_PROXY_PATH}/healthz`;
const ASK_TIMEOUT_MS = 10000;
const INSTALL_TIMEOUT_MS = 20000;
const MAX_ANSWER_BYTES = 64 * 1024;
const ROSTER_CACHE_SECONDS = 30;
const NOT_ANSWERING = "The Store isn't answering right now. Try again in a minute.";

export const MAX_SEALED_CHARS = 24000;
export const UPDATE_APP = "Update Commy to add bots from the Store.";
export const MAX_TALK_CHARS = 6000;
export const MAX_MANNER_CHARS = 1000;
const PET_NOT_ANSWERING = "The pet service isn't answering right now. Try again in a minute.";
const OPENROUTER_PAGE = "https://openrouter.ai/";
const BOT_KEY = /^[0-9a-f]{64}$/;

const installBody = z.object({
  bot: z.string().min(1).max(64),
  sealed: z.string().min(1).max(MAX_SEALED_CHARS).optional(),
});

const talkBody = z.object({ sealed: z.string().min(1).max(MAX_TALK_CHARS) });

const text = (value) => (typeof value === "string" ? value.slice(0, 200) : null);
const amount = (value) => (typeof value === "number" && Number.isFinite(value) ? value : null);

const options = (value) =>
  (Array.isArray(value) ? value : [])
    .filter((choice) => typeof choice?.id === "string")
    .map((choice) => ({ id: text(choice.id), name: text(choice.name), about: text(choice.about), price: amount(choice.price) }));

function talkAnswer(body) {
  if (typeof body.page === "string") return body.page.startsWith(OPENROUTER_PAGE) ? { status: "ok", page: body.page } : null;
  return {
    status: "ok",
    connected: body.connected === true,
    talking: body.talking === true,
    account: text(body.account),
    model: text(body.model),
    manner: typeof body.manner === "string" ? [...body.manner].slice(0, MAX_MANNER_CHARS).join("") : null,
    by: text(body.by),
    used: amount(body.used),
    limit: amount(body.limit),
    left: amount(body.left),
    choices: options(body.choices),
    voice: text(body.voice),
    voices: options(body.voices),
  };
}

function json(status, body, cache = "no-store") {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": cache } });
}

async function ask(fetchImpl, url, init, timeout) {
  const res = await fetchImpl(url, { ...init, redirect: "manual", signal: AbortSignal.timeout(timeout) });
  const text = await res.text();
  if (text.length > MAX_ANSWER_BYTES) throw new Error("answer too large");
  let body = null;
  try {
    body = JSON.parse(text);
  } catch {
    body = null;
  }
  return { status: res.status, body };
}

const NODES_KEEP_MS = 5 * 60 * 1000;
const NODES_RETRY_MS = 30 * 1000;
const NODE_ID = /^[0-9a-f]{64}$/;

export function crewNodeLookup({ target, fetchImpl = fetch, now = () => Date.now() }) {
  if (!target) return async () => false;
  const url = `${target.replace(/\/+$/, "")}/nodes`;
  let nodes = new Set();
  let fetchedAt = -Infinity;
  let pending = null;
  const refresh = async () => {
    const answer = await ask(fetchImpl, url, { method: "GET" }, ASK_TIMEOUT_MS).catch(() => null);
    if (answer?.status === 200 && Array.isArray(answer.body?.nodes)) {
      nodes = new Set(answer.body.nodes.filter((node) => typeof node === "string" && NODE_ID.test(node)));
    }
    fetchedAt = now();
  };
  return async (nodeId) => {
    const age = now() - fetchedAt;
    if (age > NODES_KEEP_MS || (!nodes.has(nodeId) && age > NODES_RETRY_MS)) {
      pending ??= refresh().finally(() => {
        pending = null;
      });
      await pending;
    }
    return nodes.has(nodeId);
  };
}

export const commyCrewProxy = ({ target, fetchImpl = fetch }) => {
  const base = target.replace(/\/+$/, "");
  return {
    id: "commy-crew-proxy",
    rateLimit: [
      { pathMatcher: (path) => path === CREW_INSTALL_PATH, window: 60, max: 10 },
      { pathMatcher: (path) => path === CREW_TALK_PATH, window: 60, max: 40 },
      { pathMatcher: (path) => path === CREW_BOTS_PATH || path === CREW_HEALTH_PATH, window: 60, max: 60 },
    ],
    endpoints: {
      crewHealth: createAuthEndpoint(CREW_HEALTH_PATH, { method: "GET" }, async () => {
        const answer = await ask(fetchImpl, `${base}/healthz`, { method: "GET" }, ASK_TIMEOUT_MS).catch(() => null);
        return answer?.status === 200 && answer.body?.ok === true ? json(200, { ok: true }) : json(502, { error: NOT_ANSWERING });
      }),
      crewBots: createAuthEndpoint(CREW_BOTS_PATH, { method: "GET" }, async () => {
        const answer = await ask(fetchImpl, `${base}/bots`, { method: "GET" }, ASK_TIMEOUT_MS).catch(() => null);
        if (answer?.status !== 200 || !Array.isArray(answer.body?.bots)) return json(502, { error: NOT_ANSWERING });
        const bots = answer.body.bots
          .filter((bot) => bot && typeof bot.name === "string")
          .map((bot) => ({
            name: bot.name,
            slug: typeof bot.slug === "string" ? bot.slug : null,
            user: typeof bot.user === "string" ? bot.user : null,
            key: typeof bot.key === "string" && BOT_KEY.test(bot.key) ? bot.key : null,
          }));
        return json(200, { bots }, `public, max-age=${ROSTER_CACHE_SECONDS}`);
      }),
      crewInstall: createAuthEndpoint(CREW_INSTALL_PATH, { method: "POST", body: installBody }, async (ctx) => {
        if (!ctx.body.sealed) return json(400, { error: UPDATE_APP });
        const init = { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ bot: ctx.body.bot, sealed: ctx.body.sealed }) };
        const answer = await ask(fetchImpl, `${base}/install`, init, INSTALL_TIMEOUT_MS).catch(() => null);
        if (!answer) return json(502, { error: NOT_ANSWERING });
        const status = ["joining", "already"].includes(answer.body?.status) ? answer.body.status : null;
        if (answer.status >= 200 && answer.status < 300 && status) {
          return json(answer.status, { status, bot: String(answer.body.bot ?? ctx.body.bot) });
        }
        const error = typeof answer.body?.error === "string" ? answer.body.error.slice(0, 200) : null;
        if (answer.status === 429) return json(429, { error: error ?? "Too many bots are being added right now. Try again in a minute." });
        if (answer.status >= 400 && answer.status < 500 && error) return json(400, { error });
        return json(502, { error: NOT_ANSWERING });
      }),
      crewTalk: createAuthEndpoint(CREW_TALK_PATH, { method: "POST", body: talkBody }, async (ctx) => {
        const init = { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ sealed: ctx.body.sealed }) };
        const answer = await ask(fetchImpl, `${base}/talk`, init, INSTALL_TIMEOUT_MS).catch(() => null);
        if (answer?.status === 409 && answer.body?.status === "joining") return json(409, { status: "joining" });
        const said = answer?.status === 200 && answer.body?.status === "ok" ? talkAnswer(answer.body) : null;
        if (said) return json(200, said);
        const error = answer && answer.status >= 400 && answer.status < 500 && answer.status !== 404 ? text(answer.body?.error) : null;
        return error ? json(answer.status === 429 ? 429 : 400, { error }) : json(502, { error: PET_NOT_ANSWERING });
      }),
    },
  };
};
