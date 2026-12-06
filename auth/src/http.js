import { nameTheClient, PRIVATE_NETWORKS, trustedProxyList } from "./client-ip.js";
import { LINK_BLOCKLIST_PATH } from "./link-blocklist.js";
import { SERVER_BLOCKLIST_PATH } from "./server-blocklist.js";
import { SERVER_LIST_PATH } from "./server-list.js";

function sendJson(res, status, body) {
  res.writeHead(status, {
    "content-type": "application/json",
    "access-control-allow-origin": "*",
    "cache-control": "public, max-age=300",
  });
  res.end(body);
}

export const ANY_SITE_READS = ["/commy/invites/resolve", "/commy/invites/open", "/commy/invites/claim", "/commy/invites/background"];

export function readableFromAnySite(req, basePath, path) {
  return (req.method === "GET" || req.method === "HEAD") && ANY_SITE_READS.some((read) => path === `${basePath}${read}`);
}

function endOnlyThisRequest(req, res, err) {
  if (!req.destroyed) console.warn(`[auth] ${req.method} ${req.url?.split("?")[0]} failed: ${err?.code ?? err?.message ?? err}`);
  if (res.headersSent || res.destroyed) res.destroy();
  else sendJson(res, 500, '{"error":"internal_error"}');
}

export function createRequestHandler({ authHandler, basePath, discovery, pool, redis, linkBlocklist = null, serverBlocklist = null, serverList = null, pages = null, webClient = null, relayAccess = null, trustedProxies = trustedProxyList(PRIVATE_NETWORKS), wellKnown = {} }) {
  async function route(req, res) {
    const path = (req.url ?? "/").split("?")[0];

    if (path === "/healthz") {
      try {
        await pool.query("select 1");
      } catch {
        return sendJson(res, 503, '{"ok":false}');
      }
      const redisOk = redis ? await redis.ping().catch(() => false) : null;
      return sendJson(res, 200, JSON.stringify(redisOk === null ? { ok: true } : { ok: true, redis: redisOk }));
    }
    if (path === "/.well-known/commy-auth.json") {
      return sendJson(res, 200, discovery);
    }
    if (Object.hasOwn(wellKnown, path)) {
      return sendJson(res, 200, wellKnown[path]);
    }
    if (linkBlocklist?.enabled && path === `${basePath}${LINK_BLOCKLIST_PATH}` && (req.method === "GET" || req.method === "HEAD")) {
      return linkBlocklist.respond(req, res);
    }
    if (serverBlocklist && path === `${basePath}${SERVER_BLOCKLIST_PATH}` && (req.method === "GET" || req.method === "HEAD")) {
      return serverBlocklist.respond(req, res);
    }
    if (serverList && path === `${basePath}${SERVER_LIST_PATH}` && (req.method === "GET" || req.method === "HEAD")) {
      return serverList.respond(req, res);
    }
    if (relayAccess?.enabled && relayAccess.handles(req)) {
      return relayAccess.respond(req, res);
    }
    if (webClient?.enabled && webClient.handles(req)) {
      return webClient.respond(req, res);
    }
    if (pages?.enabled && pages.handles(req)) {
      return pages.respond(req, res);
    }
    if (path.startsWith(basePath)) {
      nameTheClient(req, trustedProxies);
      if (readableFromAnySite(req, basePath, path)) res.setHeader("access-control-allow-origin", "*");
      return authHandler(req, res);
    }
    sendJson(res, 404, '{"error":"not_found"}');
  }

  return (req, res) => route(req, res).catch((err) => endOnlyThisRequest(req, res, err));
}
