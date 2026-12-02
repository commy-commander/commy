import * as z from "zod";
import { createAuthEndpoint } from "better-auth/api";

export const CREW_PROXY_PATH = "/commy/crew";
export const CREW_BOTS_PATH = `${CREW_PROXY_PATH}/bots`;
export const CREW_INSTALL_PATH = `${CREW_PROXY_PATH}/install`;
export const CREW_HEALTH_PATH = `${CREW_PROXY_PATH}/healthz`;
const ASK_TIMEOUT_MS = 10000;
const INSTALL_TIMEOUT_MS = 20000;
const MAX_ANSWER_BYTES = 64 * 1024;
const ROSTER_CACHE_SECONDS = 30;
const NOT_ANSWERING = "The bot store isn't answering right now. Try again in a minute.";

const installBody = z.object({
  bot: z.string().min(1).max(64),
  invite: z.string().min(1).max(12000),
  request: z.record(z.string(), z.unknown()),
});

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

export const commyCrewProxy = ({ target, fetchImpl = fetch }) => {
  const base = target.replace(/\/+$/, "");
  return {
    id: "commy-crew-proxy",
    rateLimit: [
      { pathMatcher: (path) => path === CREW_INSTALL_PATH, window: 60, max: 10 },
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
          .map((bot) => ({ name: bot.name, slug: typeof bot.slug === "string" ? bot.slug : null, user: typeof bot.user === "string" ? bot.user : null }));
        return json(200, { bots }, `public, max-age=${ROSTER_CACHE_SECONDS}`);
      }),
      crewInstall: createAuthEndpoint(CREW_INSTALL_PATH, { method: "POST", body: installBody }, async (ctx) => {
        const init = { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(ctx.body) };
        const answer = await ask(fetchImpl, `${base}/install`, init, INSTALL_TIMEOUT_MS).catch(() => null);
        if (!answer) return json(502, { error: NOT_ANSWERING });
        const status = ["joining", "already"].includes(answer.body?.status) ? answer.body.status : null;
        if (answer.status >= 200 && answer.status < 300 && status) {
          return json(answer.status, { status, bot: String(answer.body.bot ?? ctx.body.bot), server: String(answer.body.server ?? "") });
        }
        const error = typeof answer.body?.error === "string" ? answer.body.error.slice(0, 200) : null;
        if (answer.status === 429) return json(429, { error: error ?? "Too many bots are being added right now. Try again in a minute." });
        if (answer.status >= 400 && answer.status < 500 && error) return json(400, { error });
        return json(502, { error: NOT_ANSWERING });
      }),
    },
  };
};
