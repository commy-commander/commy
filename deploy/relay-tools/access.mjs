import fs from "node:fs/promises";
import http from "node:http";
import path from "node:path";
import {
  Answers,
  combineAnswers,
  emptyTally,
  ENDPOINT_ID,
  Expiring,
  GuestLimits,
  guestRefusalNote,
  homeWelcome,
  letIn,
  loadAccessConfig,
  Notes,
  REFUSED_TICKET_KEEP_MS,
  refusalNote,
  tally,
  tallyReport,
  ticketCheckUrls,
  ticketParts,
  TICKET_TIMEOUT_MS,
} from "./lib.mjs";

const cfg = loadAccessConfig(process.env);
const answers = new Answers();
const notes = new Notes();
const guests = new Expiring();
const refusedTickets = new Expiring(10_000);
const limits = new GuestLimits({ perHome: cfg.devicesPerHome, total: cfg.otherHomeDevices });
const authHosts = cfg.authUrls.map((url) => new URL(url).host);
const ticketUrls = ticketCheckUrls(cfg.authUrls);
const WRITE_EVERY_MS = 60 * 1000;
let today = emptyTally(new Date());

async function askOne(url, endpoint) {
  try {
    const res = await fetch(url, {
      method: "POST",
      headers: { authorization: `Bearer ${cfg.token}`, "x-iroh-endpoint-id": endpoint },
      signal: AbortSignal.timeout(cfg.timeoutMs),
    });
    if (!res.ok) throw new Error(`auth answered ${res.status}`);
    const { linked } = await res.json();
    return typeof linked === "boolean" ? linked : undefined;
  } catch (err) {
    console.warn(`[relay-access] ${new URL(url).host} could not check an endpoint: ${err.message}`);
    return undefined;
  }
}

async function askAuth(endpoint) {
  return combineAnswers(await Promise.all(cfg.authUrls.map((url) => askOne(url, endpoint))));
}

async function linkedState(endpoint) {
  const now = Date.now();
  const kept = answers.get(endpoint, now);
  if (kept !== undefined) return kept;
  const linked = await askAuth(endpoint);
  if (linked !== undefined) answers.set(endpoint, linked, now);
  return linked;
}

async function checkTicketWith(url, ticket) {
  try {
    const res = await fetch(url, {
      method: "POST",
      headers: { authorization: `Bearer ${cfg.token}`, "x-commy-relay-ticket": ticket },
      signal: AbortSignal.timeout(TICKET_TIMEOUT_MS * 2),
    });
    if (!res.ok) throw new Error(`auth answered ${res.status}`);
    return await res.json();
  } catch (err) {
    console.warn(`[relay-access] ${new URL(url).host} could not check a ticket: ${err.message}`);
    return undefined;
  }
}

function guestRefusal(answer, now) {
  if (answer.own) return null;
  if (!homeWelcome(cfg.otherHomes, answer.home)) return "this relay takes no guests from that home";
  if (!limits.admit(answer.home, answer.node, now)) return "that home reached today's guest limit";
  return null;
}

async function admitTicket(ticket) {
  const parts = ticketParts(ticket);
  if (!parts) return false;
  const now = Date.now();
  if (guests.get(parts.node, now)) return true;
  if (refusedTickets.get(ticket, now)) return false;
  const replies = await Promise.all(ticketUrls.map((url) => checkTicketWith(url, ticket)));
  const answer = replies.find((reply) => reply?.admit === true && reply.node === parts.node);
  const refusal = answer ? guestRefusal(answer, now) : (replies.find((reply) => reply?.reason)?.reason ?? "no account server could check it");
  if (refusal) {
    refusedTickets.set(ticket, true, now + REFUSED_TICKET_KEEP_MS);
    if (notes.due(`ticket:${parts.node}`, now)) console.log(guestRefusalNote(parts.node, parts.home, refusal));
    return false;
  }
  guests.set(parts.node, answer.home, answer.expires);
  return true;
}

async function decide(endpoint) {
  if (guests.get(endpoint, Date.now())) {
    today = tally(today, new Date(), endpoint, { linked: true, allowed: true });
    return true;
  }
  const linked = await linkedState(endpoint);
  const allowed = letIn(cfg.mode, linked);
  const now = new Date();
  today = tally(today, now, endpoint, { linked, allowed });
  if (linked === false && notes.due(endpoint, now.getTime())) console.log(refusalNote(cfg.mode, endpoint, authHosts));
  return allowed;
}

async function writeReport() {
  await fs.mkdir(path.dirname(cfg.stateFile), { recursive: true });
  const tmp = `${cfg.stateFile}.tmp`;
  await fs.writeFile(tmp, JSON.stringify({ ...tallyReport(today, cfg.mode), ...limits.report() }, null, 2));
  await fs.rename(tmp, cfg.stateFile);
}

const server = http.createServer((req, res) => {
  if (req.method === "GET" && req.url === "/healthz") {
    res.writeHead(200).end("ok");
    return;
  }
  if (req.method === "POST" && (req.url ?? "").split("?")[0].endsWith("/ticket")) {
    admitTicket(String(req.headers["x-commy-relay-ticket"] ?? "")).then(
      (admitted) => res.writeHead(admitted ? 200 : 403, { "content-type": "text/plain" }).end(admitted ? "true" : "false"),
      () => res.writeHead(503, { "content-type": "text/plain" }).end("false"),
    );
    return;
  }
  const endpoint = String(req.headers["x-iroh-endpoint-id"] ?? "").trim().toLowerCase();
  if (req.method !== "POST" || !ENDPOINT_ID.test(endpoint)) {
    res.writeHead(400).end("false");
    return;
  }
  decide(endpoint).then(
    (allowed) => res.writeHead(allowed ? 200 : 403, { "content-type": "text/plain" }).end(allowed ? "true" : "false"),
    () => res.writeHead(200, { "content-type": "text/plain" }).end("true"),
  );
});

if (!cfg.token) console.warn("[relay-access] RELAY_ACCESS_TOKEN is not set, so every check fails and lets the endpoint in");
setInterval(() => writeReport().catch((err) => console.warn(`[relay-access] ${err.message}`)), WRITE_EVERY_MS).unref();
const guestPolicy = cfg.otherHomes.any ? "any home" : cfg.otherHomes.hosts.join(", ") || "no other homes";
server.listen(cfg.port, () =>
  console.log(`[relay-access] :${cfg.port} ${cfg.mode} mode, asking ${authHosts.join(", ")}; guests from ${guestPolicy}, ${cfg.devicesPerHome} a day per home, ${cfg.otherHomeDevices} in all`),
);
