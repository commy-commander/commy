import { createHash, createHmac } from "node:crypto";
import { readdir, readFile, stat } from "node:fs/promises";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { NIGHTLY, isNightlyVersion, nightliesToPrune } from "./nightly.mjs";

export const PUBLIC_BASE = "https://releases.commy.chat";
export const DOWNLOAD_PAGE = "https://commy.chat/download";
export const DEFAULT_BUCKET = "commy-releases";
export const MANIFEST = "latest.json";
export const INDEX = "release.json";
export const VERSIONS = "versions.json";
export const KEEP_VERSIONS = 3;
export const CHANNEL_COPIES = ["Commy-Setup.exe", "Commy-Setup-macOS.zip", "commy-soundboard.streamDeckPlugin"];
export const IMMUTABLE = "public, max-age=31536000, immutable";
export const POINTER = "public, max-age=60, must-revalidate";

const CONTENT_TYPES = [
  [".exe", "application/vnd.microsoft.portable-executable"],
  [".zip", "application/zip"],
  [".dmg", "application/x-apple-diskimage"],
  [".tar.gz", "application/gzip"],
  [".AppImage", "application/octet-stream"],
  [".deb", "application/vnd.debian.binary-package"],
  [".rpm", "application/x-rpm"],
  [".flatpak", "application/vnd.flatpak"],
  [".json", "application/json"],
  [".txt", "text/plain; charset=utf-8"],
  [".pem", "application/x-pem-file"],
];

export function parseTag(tag) {
  const match = /^v(\d+\.\d+\.\d+)(?:-([0-9A-Za-z.-]+))?$/.exec(tag ?? "");
  if (!match) throw new Error(`not a release tag: ${tag}`);
  const pre = match[2] ?? "";
  const version = pre ? `${match[1]}-${pre}` : match[1];
  const isTestTag = pre.split(".").some((part) => part.startsWith("test"));
  const channel = isTestTag ? null : pre ? "rc" : "stable";
  return { tag, version, prerelease: pre !== "", channel };
}

export function contentType(name) {
  const found = CONTENT_TYPES.find(([suffix]) => name.endsWith(suffix));
  return found ? found[1] : "application/octet-stream";
}

export function publicUrl(key) {
  return `${PUBLIC_BASE}/${key}`;
}

export function releaseIndex({ tag, publishedAt, files }) {
  const { prerelease } = parseTag(tag);
  return {
    tag_name: tag,
    name: `Commy ${tag}`,
    html_url: DOWNLOAD_PAGE,
    published_at: publishedAt,
    prerelease,
    assets: files
      .filter((file) => file.name !== INDEX)
      .map((file) => ({ name: file.name, browser_download_url: publicUrl(`${tag}/${file.name}`), size: file.size })),
  };
}

export function manifestProblems(manifest, tag, names) {
  return manifestProblemsAt(manifest, { version: parseTag(tag).version, folder: tag, names });
}

export function manifestProblemsAt(manifest, { version, folder, names }) {
  const problems = [];
  if (manifest?.version !== version) problems.push(`${MANIFEST} says version ${manifest?.version}, the release is ${version}`);
  const platforms = Object.entries(manifest?.platforms ?? {});
  if (platforms.length === 0) problems.push(`${MANIFEST} lists no platforms`);
  const prefix = publicUrl(`${folder}/`);
  for (const [platform, entry] of platforms) {
    const url = entry?.url ?? "";
    if (!url.startsWith(prefix)) {
      problems.push(`${platform} points at ${url}, outside ${prefix}`);
    } else if (!names.includes(url.slice(prefix.length))) {
      problems.push(`${platform} points at ${url}, which is not in this release`);
    }
    if (!entry?.signature) problems.push(`${platform} has no signature`);
  }
  return problems;
}

const RELEASE_FOLDERS = {
  stable: /^v(\d+)\.(\d+)\.(\d+)$/,
  rc: /^v(\d+)\.(\d+)\.(\d+)-rc\.(\d+)$/,
};

function folderOrder(name, channel) {
  const match = RELEASE_FOLDERS[channel].exec(name);
  return match ? match.slice(1).map(Number) : null;
}

export function releaseFoldersIn(listing, channel) {
  return xmlValues(listing, "Prefix")
    .filter((prefix) => prefix.endsWith("/"))
    .map((prefix) => prefix.slice(0, -1))
    .filter((name) => folderOrder(name, channel))
    .sort((a, b) => {
      const [x, y] = [folderOrder(a, channel), folderOrder(b, channel)];
      const step = x.findIndex((part, i) => part !== y[i]);
      return step === -1 ? 0 : y[step] - x[step];
    });
}

export function finalFoldersIn(listing) {
  return releaseFoldersIn(listing, "stable");
}

export function versionEntry(folder, manifest) {
  const version = folder.slice(1);
  if (manifest?.version !== version || Object.keys(manifest?.platforms ?? {}).length === 0) return null;
  return { version, pub_date: manifest.pub_date ?? null, manifest: publicUrl(`${folder}/${MANIFEST}`) };
}

export async function versionsIndex(folders, { fetchJson, keep = KEEP_VERSIONS }) {
  const versions = [];
  for (const folder of folders) {
    if (versions.length >= keep) break;
    const entry = versionEntry(folder, await fetchJson(publicUrl(`${folder}/${MANIFEST}`)));
    if (entry) versions.push(entry);
  }
  return { versions };
}

async function fetchPublicJson(url) {
  try {
    const response = await fetch(url, { headers: { "cache-control": "no-cache" } });
    return response.ok ? await response.json() : null;
  } catch {
    return null;
  }
}

async function writeVersionsIndex(credentials, { channel, fetchJson = fetchPublicJson, log }) {
  const folders = releaseFoldersIn(await listBucket(credentials, { prefix: "v", delimiter: "/" }), channel);
  const index = await versionsIndex(folders, { fetchJson });
  if (index.versions.length === 0) throw new Error(`no ${channel} release with a manifest was found`);
  const step = { key: `${channel}/${VERSIONS}`, cacheControl: POINTER, contentType: contentType(VERSIONS) };
  await upload(credentials, step, JSON.stringify(index, null, 2));
  log(`${channel}/${VERSIONS} lists ${index.versions.map((entry) => entry.version).join(", ")}`);
}

export function nightlyFolder(version) {
  if (!isNightlyVersion(version)) throw new Error(`not a nightly version: ${version}`);
  return `${NIGHTLY}/${version}`;
}

export function nightlyUploadPlan({ version, files }) {
  const folder = nightlyFolder(version);
  const versioned = files.map((file) => ({ key: `${folder}/${file.name}`, file: file.name, cacheControl: IMMUTABLE, contentType: contentType(file.name) }));
  return [...versioned, { key: `${NIGHTLY}/${MANIFEST}`, file: MANIFEST, cacheControl: POINTER, contentType: contentType(MANIFEST) }];
}

export function uploadPlan({ tag, files, publishedAt }) {
  const { channel } = parseTag(tag);
  const names = files.map((file) => file.name);
  const versioned = files.map((file) => ({ key: `${tag}/${file.name}`, file: file.name, cacheControl: IMMUTABLE, contentType: contentType(file.name) }));
  if (!channel) return versioned;
  const copies = CHANNEL_COPIES.filter((name) => names.includes(name)).map((name) => ({
    key: `${channel}/${name}`,
    file: name,
    cacheControl: POINTER,
    contentType: contentType(name),
  }));
  const index = {
    key: `${channel}/${INDEX}`,
    body: JSON.stringify(releaseIndex({ tag, publishedAt, files }), null, 2),
    cacheControl: POINTER,
    contentType: contentType(INDEX),
  };
  const manifest = names.includes(MANIFEST)
    ? [{ key: `${channel}/${MANIFEST}`, file: MANIFEST, cacheControl: POINTER, contentType: contentType(MANIFEST) }]
    : [];
  return [...versioned, ...copies, index, ...manifest];
}

const CHANNELS = ["stable", "rc", NIGHTLY];

export function filesPlan(folder, files) {
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(folder ?? "") || CHANNELS.includes(folder)) throw new Error(`not a file folder: ${folder}`);
  return files.map((file) => ({ key: `${folder}/${file.name}`, file: file.name, cacheControl: IMMUTABLE, contentType: contentType(file.name) }));
}

const sha256 = (data) => createHash("sha256").update(data).digest("hex");
const hmac = (key, data) => createHmac("sha256", key).update(data).digest();

export function encodeKey(key) {
  return key
    .split("/")
    .map((segment) => encodeURIComponent(segment).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`))
    .join("/");
}

function amzDate(now) {
  return now.toISOString().replace(/[-:]/g, "").replace(/\.\d{3}/, "");
}

export function signRequest({ method, url, headers = {}, body = "", accessKeyId, secretAccessKey, region = "auto", now = new Date() }) {
  const target = new URL(url);
  const stamp = amzDate(now);
  const day = stamp.slice(0, 8);
  const payloadHash = sha256(body);
  const all = { ...headers, host: target.host, "x-amz-content-sha256": payloadHash, "x-amz-date": stamp };
  const lower = Object.fromEntries(Object.entries(all).map(([name, value]) => [name.toLowerCase(), String(value).trim()]));
  const signedHeaders = Object.keys(lower).sort();
  const canonicalQuery = [...target.searchParams.entries()]
    .map(([name, value]) => `${encodeURIComponent(name)}=${encodeURIComponent(value)}`)
    .sort()
    .join("&");
  const canonicalRequest = [
    method,
    target.pathname,
    canonicalQuery,
    signedHeaders.map((name) => `${name}:${lower[name]}\n`).join(""),
    signedHeaders.join(";"),
    payloadHash,
  ].join("\n");
  const scope = `${day}/${region}/s3/aws4_request`;
  const toSign = ["AWS4-HMAC-SHA256", stamp, scope, sha256(canonicalRequest)].join("\n");
  const signingKey = hmac(hmac(hmac(hmac(`AWS4${secretAccessKey}`, day), region), "s3"), "aws4_request");
  const signature = createHmac("sha256", signingKey).update(toSign).digest("hex");
  return {
    ...all,
    authorization: `AWS4-HMAC-SHA256 Credential=${accessKeyId}/${scope}, SignedHeaders=${signedHeaders.join(";")}, Signature=${signature}`,
  };
}

async function readDist(dir) {
  const names = (await readdir(dir)).sort();
  const files = [];
  for (const name of names) {
    const info = await stat(join(dir, name));
    if (info.isFile()) files.push({ name, size: info.size });
  }
  return files;
}

export function accountIdProblem(value) {
  const id = value ?? "";
  if (/^[0-9a-f]{32}$/.test(id)) return null;
  const shape = id.trim() !== id ? "has spaces or line breaks around it" : /^[0-9a-f]+$/i.test(id) ? `is ${id.length} hex characters` : `is ${id.length} characters, not all hex`;
  return `R2_ACCOUNT_ID should be the 32 lowercase hex characters of the Cloudflare account ID, but it ${shape}`;
}

export function credentialsFrom(env) {
  const missing = ["R2_ACCOUNT_ID", "R2_ACCESS_KEY_ID", "R2_SECRET_ACCESS_KEY"].filter((name) => !env[name]);
  if (missing.length) throw new Error(`missing ${missing.join(", ")}`);
  const problem = accountIdProblem(env.R2_ACCOUNT_ID);
  if (problem) throw new Error(problem);
  return {
    endpoint: `https://${env.R2_ACCOUNT_ID}.r2.cloudflarestorage.com`,
    bucket: env.R2_BUCKET || DEFAULT_BUCKET,
    accessKeyId: env.R2_ACCESS_KEY_ID,
    secretAccessKey: env.R2_SECRET_ACCESS_KEY,
  };
}

export async function sendToR2(credentials, { method, path, query = "", headers = {}, body = "", what }) {
  const url = `${credentials.endpoint}/${credentials.bucket}${path}${query}`;
  const signed = signRequest({ method, url, body, headers, accessKeyId: credentials.accessKeyId, secretAccessKey: credentials.secretAccessKey });
  const response = await fetch(url, { method, headers: signed, body: method === "PUT" ? body : undefined }).catch((error) => {
    throw new Error(`${what}: could not reach R2 (${error.cause?.code ?? error.cause?.message ?? error.message})`);
  });
  if (!response.ok) throw new Error(`${what}: R2 answered ${response.status} ${await response.text()}`);
  return response;
}

async function upload(credentials, step, body) {
  await sendToR2(credentials, {
    method: "PUT",
    path: `/${encodeKey(step.key)}`,
    headers: { "content-type": step.contentType, "cache-control": step.cacheControl },
    body,
    what: step.key,
  });
}

const XML_ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };

export function xmlValues(xml, tag) {
  return [...xml.matchAll(new RegExp(`<${tag}>([^<]*)</${tag}>`, "g"))].map((match) => match[1].replace(/&(amp|lt|gt|quot|apos);/g, (_, name) => XML_ENTITIES[name]));
}

async function listBucket(credentials, { prefix, delimiter }) {
  const params = [["delimiter", delimiter], ["list-type", "2"], ["prefix", prefix]].filter(([, value]) => value);
  const query = `?${params.map(([name, value]) => `${encodeURIComponent(name)}=${encodeURIComponent(value)}`).join("&")}`;
  const response = await sendToR2(credentials, { method: "GET", path: "", query, what: `listing ${prefix}` });
  return response.text();
}

export function nightlyVersionsIn(listing) {
  const folder = `${NIGHTLY}/`;
  return xmlValues(listing, "Prefix")
    .filter((prefix) => prefix.startsWith(folder) && prefix.endsWith("/"))
    .map((prefix) => prefix.slice(folder.length, -1))
    .filter(isNightlyVersion);
}

async function pruneNightlies(credentials, { keep, log }) {
  const versions = nightlyVersionsIn(await listBucket(credentials, { prefix: `${NIGHTLY}/`, delimiter: "/" }));
  for (const version of nightliesToPrune(versions, keep)) {
    const keys = xmlValues(await listBucket(credentials, { prefix: `${nightlyFolder(version)}/` }), "Key");
    for (const key of keys) {
      await sendToR2(credentials, { method: "DELETE", path: `/${encodeKey(key)}`, what: `removing ${key}` });
    }
    log(`removed the old nightly ${version} (${keys.length} files)`);
  }
}

const UPLOAD_ATTEMPTS = 3;
const RETRY_DELAY_MS = 2000;

async function uploadWithRetries(credentials, step, body, log) {
  for (let attempt = 1; ; attempt++) {
    try {
      return await upload(credentials, step, body);
    } catch (error) {
      if (attempt >= UPLOAD_ATTEMPTS || / answered 4\d\d /.test(error.message)) throw error;
      log(`${error.message}, trying again`);
      await new Promise((resolve) => setTimeout(resolve, RETRY_DELAY_MS * attempt));
    }
  }
}

async function uploadAll(plan, dir, { env, dryRun, log }) {
  const credentials = dryRun ? null : credentialsFrom(env);
  for (const step of plan) {
    log(`${dryRun ? "would upload" : "uploading"} ${step.key}`);
    if (!dryRun) await uploadWithRetries(credentials, step, step.body ?? (await readFile(join(dir, step.file))), log);
  }
}

async function refreshVersions(credentials, log, channels = ["stable"]) {
  for (const channel of channels) {
    await writeVersionsIndex(credentials, { channel, log }).catch((error) => log(`warning: ${channel}/${VERSIONS} was not refreshed: ${error.message}`));
  }
}

export async function publishFiles({ folder, dir, env = process.env, dryRun = false, log = console.log }) {
  const files = await readDist(dir);
  if (files.length === 0) throw new Error(`${dir} has no files`);
  const plan = filesPlan(folder, files);
  await uploadAll(plan, dir, { env, dryRun, log });
  log(`${files.length} files are under ${publicUrl(`${folder}/`)}`);
  return plan;
}

export async function publishNightly({ version, dir, env = process.env, dryRun = false, keep, log = console.log }) {
  const files = await readDist(dir);
  const names = files.map((file) => file.name);
  if (!names.includes(MANIFEST)) throw new Error(`refusing to publish ${version}: no ${MANIFEST}, so no installed app could update to it`);
  const problems = manifestProblemsAt(JSON.parse(await readFile(join(dir, MANIFEST), "utf8")), { version, folder: nightlyFolder(version), names });
  if (problems.length) throw new Error(`refusing to publish:\n${problems.join("\n")}`);
  const plan = nightlyUploadPlan({ version, files });
  await uploadAll(plan, dir, { env, dryRun, log });
  log(`${version} is live at ${publicUrl(`${NIGHTLY}/${MANIFEST}`)}`);
  if (!dryRun) {
    const credentials = credentialsFrom(env);
    await pruneNightlies(credentials, { keep, log }).catch((error) => log(`warning: old nightlies were not removed: ${error.message}`));
    await refreshVersions(credentials, log, ["stable", "rc"]);
  }
  return plan;
}

export async function publish({ tag, dir, env = process.env, dryRun = false, log = console.log }) {
  const files = await readDist(dir);
  if (files.length === 0) throw new Error(`${dir} has no files`);
  const names = files.map((file) => file.name);
  if (names.includes(MANIFEST)) {
    const problems = manifestProblems(JSON.parse(await readFile(join(dir, MANIFEST), "utf8")), tag, names);
    if (problems.length) throw new Error(`refusing to publish:\n${problems.join("\n")}`);
  } else {
    log(`warning: no ${MANIFEST}, installed apps will not update to ${tag}`);
  }
  const plan = uploadPlan({ tag, files, publishedAt: new Date().toISOString() });
  await uploadAll(plan, dir, { env, dryRun, log });
  const { channel } = parseTag(tag);
  if (!dryRun && channel) await refreshVersions(credentialsFrom(env), log, [channel]);
  log(channel ? `${tag} is live at ${publicUrl(`${channel}/${INDEX}`)}` : `${tag} uploaded under ${publicUrl(`${tag}/`)} without moving a channel`);
  return plan;
}

const isMain = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isMain) {
  const args = process.argv.slice(2);
  const dryRun = args.includes("--dry-run");
  const filesMode = args.includes("--files");
  const nightlyMode = args.includes("--nightly");
  const [name, dir] = args.filter((arg) => !["--dry-run", "--files", "--nightly"].includes(arg));
  if (!name || !dir) {
    console.error("usage: node deploy/releases/publish.mjs [--files | --nightly] <tag-folder-or-version> <dir> [--dry-run]");
    process.exit(2);
  }
  const run = filesMode
    ? publishFiles({ folder: name, dir, dryRun })
    : nightlyMode
      ? publishNightly({ version: name, dir, dryRun })
      : publish({ tag: name, dir, dryRun });
  run.catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
