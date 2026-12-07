import { pathToFileURL } from "node:url";
import { KEEP_NIGHTLIES, NIGHTLY, isNightlyVersion, nightliesToPrune } from "./nightly.mjs";
import { INDEX, MANIFEST, PUBLIC_BASE, credentialsFrom, encodeKey, sendToR2, xmlValues } from "./publish.mjs";

export const KEEP_FINALS = 3;
export const KEEP_CANDIDATES = 3;
export const MIN_AGE_DAYS = 3;
export const CHANNELS = ["stable", "rc", NIGHTLY];
export const POINTERS = CHANNELS.flatMap((channel) => [`${channel}/${MANIFEST}`, `${channel}/${INDEX}`]);
export const STREAM_DECK_PLUGIN = "commy-soundboard.streamDeckPlugin";
export const KEPT_FILES = [STREAM_DECK_PLUGIN, `${STREAM_DECK_PLUGIN}.sig`];

const DAY_MS = 24 * 60 * 60 * 1000;
const RELEASE_FOLDER = /^v(\d+)\.(\d+)\.(\d+)(?:-rc\.(\d+))?$/;

export function releaseFolder(name) {
  const match = RELEASE_FOLDER.exec(name ?? "");
  if (!match) return null;
  const [major, minor, patch, candidate] = match.slice(1);
  return { name, core: [major, minor, patch].map(Number), candidate: candidate === undefined ? null : Number(candidate) };
}

export function newestFirst(a, b) {
  for (let i = 0; i < 3; i++) {
    if (a.core[i] !== b.core[i]) return b.core[i] - a.core[i];
  }
  if (a.candidate === b.candidate) return 0;
  if (a.candidate === null) return -1;
  if (b.candidate === null) return 1;
  return b.candidate - a.candidate;
}

export function folderOf(key) {
  const parts = String(key ?? "").split("/");
  if (parts[0] === NIGHTLY && parts.length > 2) return `${NIGHTLY}/${parts[1]}`;
  return parts.length > 1 && parts[0] ? parts[0] : null;
}

export function keptForever(key) {
  return KEPT_FILES.includes(String(key ?? "").split("/").pop());
}

export function foldersIn(objects) {
  const folders = new Map();
  for (const object of objects) {
    const name = folderOf(object.key);
    if (!name || keptForever(object.key)) continue;
    const folder = folders.get(name) ?? { name, keys: [], bytes: 0, newest: "" };
    folder.keys.push(object.key);
    folder.bytes += object.size;
    if (object.lastModified > folder.newest) folder.newest = object.lastModified;
    folders.set(name, folder);
  }
  return folders;
}

function pointedUrls(pointer) {
  const platforms = Object.values(pointer?.platforms ?? {}).map((entry) => entry?.url);
  const assets = (pointer?.assets ?? []).map((asset) => asset?.browser_download_url);
  return [...platforms, ...assets].filter((url) => typeof url === "string");
}

export function pinnedFolders(pointers) {
  const prefix = `${PUBLIC_BASE}/`;
  const folders = pointers
    .flatMap(pointedUrls)
    .filter((url) => url.startsWith(prefix))
    .map((url) => folderOf(url.slice(prefix.length)))
    .filter(Boolean);
  return new Set(folders);
}

function outdatedFolders(names, { keepFinals, keepCandidates, keepNightlies }) {
  const releases = names.map(releaseFolder).filter(Boolean).sort(newestFirst);
  const finals = releases.filter((release) => release.candidate === null).map((release) => release.name);
  const candidates = releases.filter((release) => release.candidate !== null).map((release) => release.name);
  const nightlyPrefix = `${NIGHTLY}/`;
  const nightlies = names.filter((name) => name.startsWith(nightlyPrefix)).map((name) => name.slice(nightlyPrefix.length)).filter(isNightlyVersion);
  return [
    ...finals.slice(Math.max(keepFinals, 1)),
    ...candidates.slice(Math.max(keepCandidates, 1)),
    ...nightliesToPrune(nightlies, keepNightlies).map((version) => `${nightlyPrefix}${version}`),
  ];
}

export function prunePlan({
  objects,
  pinned,
  now,
  keepFinals = KEEP_FINALS,
  keepCandidates = KEEP_CANDIDATES,
  keepNightlies = KEEP_NIGHTLIES,
  minAgeDays = MIN_AGE_DAYS,
}) {
  const folders = foldersIn(objects);
  const cutoff = now.getTime() - minAgeDays * DAY_MS;
  const settled = (folder) => Date.parse(folder.newest) < cutoff;
  const remove = outdatedFolders([...folders.keys()], { keepFinals, keepCandidates, keepNightlies })
    .map((name) => folders.get(name))
    .filter((folder) => !pinned.has(folder.name) && settled(folder));
  const removing = new Set(remove.map((folder) => folder.name));
  const keep = [...folders.values()].filter((folder) => !removing.has(folder.name));
  return { keep, remove };
}

export function objectsIn(listing) {
  return [...listing.matchAll(/<Contents>([\s\S]*?)<\/Contents>/g)].map(([, body]) => ({
    key: xmlValues(body, "Key")[0],
    size: Number(xmlValues(body, "Size")[0] ?? 0),
    lastModified: xmlValues(body, "LastModified")[0] ?? "",
  }));
}

export function continuationOf(listing) {
  if (!/<IsTruncated>true<\/IsTruncated>/.test(listing)) return null;
  return xmlValues(listing, "NextContinuationToken")[0] ?? null;
}

function queryString(params) {
  return `?${params.map(([name, value]) => `${encodeURIComponent(name)}=${encodeURIComponent(value)}`).join("&")}`;
}

async function listEverything(credentials) {
  const objects = [];
  let token = null;
  do {
    const params = [["list-type", "2"], ...(token ? [["continuation-token", token]] : [])];
    const response = await sendToR2(credentials, { method: "GET", path: "", query: queryString(params), what: "listing the bucket" });
    const listing = await response.text();
    objects.push(...objectsIn(listing));
    token = continuationOf(listing);
  } while (token);
  return objects;
}

async function readPointer(credentials, key) {
  const response = await sendToR2(credentials, { method: "GET", path: `/${encodeKey(key)}`, what: `reading ${key}` });
  return JSON.parse(await response.text());
}

export async function readPinned(credentials, objects) {
  const present = new Set(objects.map((object) => object.key));
  if (!present.has(`stable/${MANIFEST}`)) throw new Error(`stable/${MANIFEST} is missing, so nothing is pruned`);
  const pointers = [];
  for (const key of POINTERS.filter((pointer) => present.has(pointer))) pointers.push(await readPointer(credentials, key));
  return pinnedFolders(pointers);
}

const gigabytes = (bytes) => `${(bytes / 1e9).toFixed(2)} GB`;
const totalBytes = (folders) => folders.reduce((sum, folder) => sum + folder.bytes, 0);

async function removeFolder(credentials, folder, log) {
  for (const key of folder.keys) {
    await sendToR2(credentials, { method: "DELETE", path: `/${encodeKey(key)}`, what: `removing ${key}` });
  }
  log(`removed ${folder.name} (${folder.keys.length} files, ${gigabytes(folder.bytes)})`);
}

export async function prune({ env = process.env, remove = false, now = new Date(), log = console.log }) {
  const credentials = credentialsFrom(env);
  const objects = await listEverything(credentials);
  const pinned = await readPinned(credentials, objects);
  const plan = prunePlan({ objects, pinned, now });
  log(`kept by the channel pointers: ${[...pinned].sort().join(", ")}`);
  log(`keeping ${plan.keep.length} folders (${gigabytes(totalBytes(plan.keep))}): ${plan.keep.map((folder) => folder.name).sort().join(", ")}`);
  log(`${remove ? "removing" : "would remove"} ${plan.remove.length} folders (${gigabytes(totalBytes(plan.remove))})`);
  for (const folder of plan.remove) {
    if (remove) await removeFolder(credentials, folder, log);
    else log(`would remove ${folder.name} (${folder.keys.length} files, ${gigabytes(folder.bytes)})`);
  }
  return plan;
}

const isMain = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isMain) {
  prune({ remove: process.argv.slice(2).includes("--delete") }).catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
