import http from "node:http";
import { getMigrations } from "better-auth/db/migration";
import { toNodeHandler } from "better-auth/node";
import pg from "pg";
import { sealExistingRows } from "./at-rest.js";
import { createAuth } from "./auth.js";
import { discoveryDocument, featureSummary, loadConfig, wellKnownFiles } from "./config.js";
import { dropDeviceNames } from "./devices.js";
import { createHomeKeys } from "./home-keys.js";
import { createRequestHandler } from "./http.js";
import { createLinkBlocklist } from "./link-blocklist.js";
import { createChecker, oldestFor } from "./listing-checks.js";
import { createListingStore } from "./listing.js";
import { widenMoveTimes } from "./moved.js";
import { startListingRechecks } from "./listing-rechecks.js";
import { createServerBlocklist } from "./server-blocklist.js";
import { createServerList } from "./server-list.js";
import { createPages } from "./pages.js";
import { anyOf, createRelayAccess, linkedDeviceLookup, relayAccessToken } from "./relay-access.js";
import { crewNodeLookup } from "./crew-proxy.js";
import { checkTicket } from "./relay-ticket.js";
import { createWebClient, WEB_PATH } from "./web-client.js";
import { connectRedis } from "./redis.js";
import { startUnverifiedSweeps } from "./unverified-cleanup.js";

const config = loadConfig();
const SEAL_ONCE_OLDER_CONTAINERS_HAVE_STOPPED_MS = 10 * 60 * 1000;

async function retryUntilDatabaseReady(work, attempts) {
  for (let i = 1; ; i++) {
    try {
      await work();
      return;
    } catch (err) {
      if (i >= attempts) throw err;
      console.warn(`[auth] database not ready (${err.code ?? err.message}), retrying`);
      await new Promise((r) => setTimeout(r, 2000));
    }
  }
}

async function fixOldColumns(old) {
  await dropDeviceNames(old);
  if (await widenMoveTimes(old)) console.log("[auth] move times now hold millisecond timestamps");
}

async function fixOldColumnsBeforeBetterAuthStarts(attempts = 30) {
  const old = new pg.Pool({ connectionString: config.schemaDatabaseUrl, max: 1 });
  try {
    await retryUntilDatabaseReady(() => fixOldColumns(old), attempts);
  } finally {
    await old.end();
  }
}

await fixOldColumnsBeforeBetterAuthStarts();
const redis = config.redisUrl ? connectRedis(config.redisUrl) : null;
redis?.ready.then(() => console.log("[auth] redis connected"));
const serverBlocklist = createServerBlocklist({ listKey: config.listKey, origin: config.baseURL, serverKey: config.serverKey, file: config.serverBlocklistFile });
const listingChecker = createChecker({ oldest: oldestFor(config), blocked: serverBlocklist.blocks });
let serverList = null;
const refreshServerList = () => serverList?.refresh();
const { auth, options, pool, send } = createAuth(config, { redis, listing: { checker: listingChecker, onChange: refreshServerList } });
if (config.listing.enabled) {
  serverList = createServerList({
    listKey: config.listKey,
    origin: config.baseURL,
    blocked: serverBlocklist.blocks,
    loadRows: async () => createListingStore((await auth.$context).adapter).shown(),
  });
}

function sealRowsFromOlderServers() {
  sealExistingRows(pool, config.secret)
    .then((sealed) => sealed && console.log(`[auth] encrypted ${sealed} stored values written by an older auth server`))
    .catch((err) => console.warn(`[auth] encrypting older rows failed, retrying at the next start: ${err.message}`));
}

async function migrate(attempts = 30) {
  const owner = new pg.Pool({ connectionString: config.schemaDatabaseUrl, max: 2 });
  try {
    await retryUntilDatabaseReady(async () => {
      const { toBeCreated, toBeAdded, runMigrations } = await getMigrations({ ...options, database: owner });
      if (toBeCreated.length || toBeAdded.length) {
        console.log(`[auth] applying schema: ${toBeCreated.length} new tables, ${toBeAdded.length} altered`);
        await runMigrations();
      }
    }, attempts);
  } finally {
    await owner.end();
  }
}

const linkBlocklist = createLinkBlocklist({ sources: config.linkBlocklistSources });
await serverBlocklist.start();
const discovery = discoveryDocument(config);
const webClient = createWebClient();
const pages = createPages({ auth, config, discovery, trustedProxies: config.trustedProxies, webApp: webClient.enabled ? `${WEB_PATH}/` : null });
if (pages.enabled) await pages.ready;
else config.warnings.push(pages.reason);
const ticketHomes = createHomeKeys({ ownHome: config.baseURL, ownKey: config.serverKey.published, ownSync: config.syncUrl });
const relayAccess = createRelayAccess({
  token: relayAccessToken(process.env),
  isLinked: anyOf(linkedDeviceLookup(auth.$context), crewNodeLookup({ target: config.crewTarget })),
  checkTicket: (ticket) => checkTicket(ticket, { ownHome: config.baseURL, keyOf: ticketHomes.keyOf, blocks: serverBlocklist.blocks }),
});
if (!webClient.enabled) config.warnings.push(webClient.reason);

const server = http.createServer(
  createRequestHandler({
    authHandler: toNodeHandler(auth),
    basePath: config.basePath,
    discovery: JSON.stringify(discovery),
    pool,
    redis,
    linkBlocklist,
    serverBlocklist,
    serverList,
    pages,
    webClient,
    relayAccess,
    trustedProxies: config.trustedProxies,
    wellKnown: wellKnownFiles(config),
  }),
);

await migrate();
server.listen(config.port, "0.0.0.0", () => {
  console.log(`[auth] listening on :${config.port}, public URL ${config.baseURL}`);
  console.log(`[auth] ${featureSummary(config)}`);
  for (const warning of config.warnings) console.warn(`[auth] ${warning}`);
  setTimeout(sealRowsFromOlderServers, SEAL_ONCE_OLDER_CONTAINERS_HAVE_STOPPED_MS).unref();
  linkBlocklist.start();
  serverList?.start();
});
const stopListingRechecks = config.listing.enabled
  ? startListingRechecks(auth.$context, { checker: listingChecker, send, instance: config.instanceName, onChange: refreshServerList })
  : () => {};
const stopUnverifiedSweeps = config.smtp ? startUnverifiedSweeps(auth.$context) : () => {};

for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => {
    server.close();
    linkBlocklist.stop();
    serverList?.stop();
    stopListingRechecks();
    stopUnverifiedSweeps();
    Promise.allSettled([pool.end(), redis?.close()]).then(() => process.exit(0));
  });
}
