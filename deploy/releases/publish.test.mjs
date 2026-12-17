import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  IMMUTABLE,
  accountIdProblem,
  POINTER,
  contentType,
  encodeKey,
  filesPlan,
  manifestProblems,
  nightlyFolder,
  nightlyUploadPlan,
  nightlyVersionsIn,
  parseTag,
  publish,
  publishFiles,
  publishNightly,
  finalFoldersIn,
  releaseFoldersIn,
  versionsIndex,
  releaseIndex,
  signRequest,
  uploadPlan,
} from "./publish.mjs";

const files = [
  { name: "Commy_0.2.1_x64-setup.exe", size: 100 },
  { name: "Commy-Setup.exe", size: 6 },
  { name: "Commy-Setup-macOS.zip", size: 7 },
  { name: "Commy_0.2.1_universal.app.tar.gz", size: 200 },
  { name: "SHA256SUMS.txt", size: 3 },
  { name: "commy-soundboard.streamDeckPlugin", size: 4 },
  { name: "latest.json", size: 5 },
];

const manifest = (tag, version) => ({
  version,
  platforms: {
    "windows-x86_64": { url: `https://releases.commy.chat/${tag}/Commy_${version}_x64-setup.exe`, signature: "sig" },
    "darwin-aarch64": { url: `https://releases.commy.chat/${tag}/Commy_${version}_universal.app.tar.gz`, signature: "sig" },
  },
});

test("finals go to stable, release candidates to rc, test tags to no channel", () => {
  assert.deepEqual(parseTag("v0.2.1"), { tag: "v0.2.1", version: "0.2.1", prerelease: false, channel: "stable" });
  assert.deepEqual(parseTag("v0.2.1-rc.3"), { tag: "v0.2.1-rc.3", version: "0.2.1-rc.3", prerelease: true, channel: "rc" });
  assert.equal(parseTag("v0.2.1-test.1").channel, null);
  assert.equal(parseTag("v0.2.1-rc.3.test").channel, null);
});

test("anything that is not a v-prefixed version is refused", () => {
  for (const tag of ["0.2.1", "latest", "v0.2", "", undefined, "v0.2.1/../x"]) assert.throws(() => parseTag(tag));
});

test("versioned files are immutable and the channel pointers move last", () => {
  const plan = uploadPlan({ tag: "v0.2.1", files, publishedAt: "2026-11-06T20:00:00Z" });
  const keys = plan.map((step) => step.key);
  assert.deepEqual(keys.slice(0, files.length), files.map((file) => `v0.2.1/${file.name}`));
  assert.deepEqual(keys.slice(files.length), ["stable/Commy-Setup.exe", "stable/Commy-Setup-macOS.zip", "stable/commy-soundboard.streamDeckPlugin", "stable/release.json", "stable/latest.json"]);
  assert.ok(plan.slice(0, files.length).every((step) => step.cacheControl === IMMUTABLE));
  assert.ok(plan.slice(files.length).every((step) => step.cacheControl === POINTER));
});

test("a test tag uploads its files without touching a channel", () => {
  const plan = uploadPlan({ tag: "v0.2.1-test.1", files, publishedAt: "2026-11-06T20:00:00Z" });
  assert.ok(plan.every((step) => step.key.startsWith("v0.2.1-test.1/")));
});

test("without a signed manifest the channel keeps its old update pointer", () => {
  const unsigned = files.filter((file) => file.name !== "latest.json");
  const keys = uploadPlan({ tag: "v0.2.1-rc.1", files: unsigned, publishedAt: "x" }).map((step) => step.key);
  assert.ok(keys.includes("rc/release.json"));
  assert.ok(!keys.includes("rc/latest.json"));
});

test("the release index has the shape the download page reads", () => {
  const index = releaseIndex({ tag: "v0.2.1", publishedAt: "2026-11-06T20:00:00Z", files });
  assert.equal(index.tag_name, "v0.2.1");
  assert.equal(index.prerelease, false);
  assert.equal(index.html_url, "https://commy.chat/download");
  assert.deepEqual(index.assets[0], {
    name: "Commy_0.2.1_x64-setup.exe",
    browser_download_url: "https://releases.commy.chat/v0.2.1/Commy_0.2.1_x64-setup.exe",
    size: 100,
  });
});

test("a manifest that matches the release has no problems", () => {
  assert.deepEqual(manifestProblems(manifest("v0.2.1", "0.2.1"), "v0.2.1", files.map((f) => f.name)), []);
});

test("a manifest for another version or host is caught", () => {
  const names = files.map((f) => f.name);
  assert.equal(manifestProblems(manifest("v0.2.1", "0.2.0"), "v0.2.1", names).length > 0, true);
  const elsewhere = manifest("v0.2.1", "0.2.1");
  elsewhere.platforms["windows-x86_64"].url = "https://example.test/v0.2.1/Commy_0.2.1_x64-setup.exe";
  assert.match(manifestProblems(elsewhere, "v0.2.1", names).join(), /outside/);
  const missing = manifest("v0.2.1", "0.2.1");
  missing.platforms["darwin-aarch64"].url = "https://releases.commy.chat/v0.2.1/Commy_0.2.1_missing.tar.gz";
  assert.match(manifestProblems(missing, "v0.2.1", names).join(), /not in this release/);
  const unsigned = manifest("v0.2.1", "0.2.1");
  unsigned.platforms["windows-x86_64"].signature = "";
  assert.match(manifestProblems(unsigned, "v0.2.1", names).join(), /no signature/);
  assert.match(manifestProblems({ version: "0.2.1" }, "v0.2.1", names).join(), /no platforms/);
});

test("installers get their download types", () => {
  assert.equal(contentType("Commy_0.2.1_x64-setup.exe"), "application/vnd.microsoft.portable-executable");
  assert.equal(contentType("Commy_0.2.1_universal.app.tar.gz"), "application/gzip");
  assert.equal(contentType("Commy_0.2.1_amd64.deb"), "application/vnd.debian.binary-package");
  assert.equal(contentType("Commy_0.2.1_x86_64.rpm"), "application/x-rpm");
  assert.equal(contentType("Commy_0.2.1_x86_64.flatpak"), "application/vnd.flatpak");
  assert.equal(contentType("latest.json"), "application/json");
  assert.equal(contentType("commy-soundboard.streamDeckPlugin"), "application/octet-stream");
});

test("keys keep their slashes and escape everything S3 wants escaped", () => {
  assert.equal(encodeKey("v0.2.1/Commy (1).exe"), "v0.2.1/Commy%20%281%29.exe");
});

test("signatures match the published S3 signature version 4 example", () => {
  const headers = signRequest({
    method: "GET",
    url: "https://examplebucket.s3.amazonaws.com/test.txt",
    headers: { range: "bytes=0-9" },
    accessKeyId: "AKIAIOSFODNN7EXAMPLE",
    secretAccessKey: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    region: "us-east-1",
    now: new Date("2013-05-24T00:00:00Z"),
  });
  assert.equal(
    headers.authorization,
    "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41",
  );
});

test("a dry run reads the dist folder and refuses a bad manifest", async () => {
  const dir = await mkdtemp(join(tmpdir(), "commy-release-"));
  await writeFile(join(dir, "Commy_0.2.1_x64-setup.exe"), "exe");
  await writeFile(join(dir, "Commy_0.2.1_universal.app.tar.gz"), "app");
  await writeFile(join(dir, "latest.json"), JSON.stringify(manifest("v0.2.1", "0.2.1")));
  const plan = await publish({ tag: "v0.2.1", dir, dryRun: true, log: () => {} });
  assert.equal(plan.at(-1).key, "stable/latest.json");
  await writeFile(join(dir, "latest.json"), JSON.stringify(manifest("v0.2.1", "0.2.0")));
  await assert.rejects(publish({ tag: "v0.2.1", dir, dryRun: true, log: () => {} }), /refusing to publish/);
});

test("other files go under their own immutable folder", () => {
  const plan = filesPlan("tts-pack-1", [{ name: "piper_phonemize.wasm", size: 1 }]);
  assert.deepEqual(plan, [{ key: "tts-pack-1/piper_phonemize.wasm", file: "piper_phonemize.wasm", cacheControl: IMMUTABLE, contentType: "application/octet-stream" }]);
});

test("a file folder can never overwrite a channel or climb out of the bucket", () => {
  for (const folder of ["stable", "rc", "nightly", "../x", "a/b", "", undefined, ".hidden"]) assert.throws(() => filesPlan(folder, []));
});

test("a file folder dry run lists every file", async () => {
  const dir = await mkdtemp(join(tmpdir(), "commy-files-"));
  await writeFile(join(dir, "voice.onnx"), "v");
  const plan = await publishFiles({ folder: "tts-pack-1", dir, dryRun: true, log: () => {} });
  assert.deepEqual(plan.map((step) => step.key), ["tts-pack-1/voice.onnx"]);
});

test("the account ID must be the bare 32 character ID", () => {
  assert.equal(accountIdProblem("0123456789abcdef0123456789abcdef"), null);
  assert.match(accountIdProblem(" 0123456789abcdef0123456789abcdef\n"), /spaces or line breaks/);
  assert.match(accountIdProblem("0123456789abcdef"), /is 16 hex characters/);
  assert.match(accountIdProblem("https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com"), /not all hex/);
});

test("a malformed account ID is refused before any upload", async () => {
  const dir = await mkdtemp(join(tmpdir(), "commy-release-"));
  await writeFile(join(dir, "SHA256SUMS.txt"), "x");
  const env = { R2_ACCOUNT_ID: "nope", R2_ACCESS_KEY_ID: "a", R2_SECRET_ACCESS_KEY: "b" };
  await assert.rejects(publish({ tag: "v0.2.1", dir, env, log: () => {} }), /R2_ACCOUNT_ID should be/);
});

test("a real run needs the R2 credentials", async () => {
  const dir = await mkdtemp(join(tmpdir(), "commy-release-"));
  await writeFile(join(dir, "SHA256SUMS.txt"), "x");
  await assert.rejects(publish({ tag: "v0.2.1", dir, env: {}, log: () => {} }), /missing R2_ACCOUNT_ID/);
});

const nightly = "1.0.1-nightly.20261118.42";
const nightlyManifest = (version = nightly) => ({
  version,
  commit: "abc",
  platforms: {
    "windows-x86_64": { url: `https://releases.commy.chat/nightly/${nightly}/Commy_${nightly}_x64-setup.exe`, signature: "sig" },
  },
});

test("a nightly keeps its files in its own folder and moves only the nightly pointer", () => {
  const plan = nightlyUploadPlan({ version: nightly, files: [{ name: `Commy_${nightly}_x64-setup.exe` }, { name: "latest.json" }] });
  assert.deepEqual(plan.map((step) => step.key), [
    `nightly/${nightly}/Commy_${nightly}_x64-setup.exe`,
    `nightly/${nightly}/latest.json`,
    "nightly/latest.json",
  ]);
  assert.equal(plan.at(-1).cacheControl, POINTER);
  assert.ok(plan.slice(0, -1).every((step) => step.cacheControl === IMMUTABLE));
});

test("only a nightly version names a nightly folder", () => {
  assert.equal(nightlyFolder(nightly), `nightly/${nightly}`);
  for (const version of ["1.0.1", "1.0.1-rc.1", "../stable", "", undefined]) assert.throws(() => nightlyFolder(version));
});

test("a nightly dry run checks its manifest against the nightly folder", async () => {
  const dir = await mkdtemp(join(tmpdir(), "commy-nightly-"));
  await writeFile(join(dir, `Commy_${nightly}_x64-setup.exe`), "exe");
  await writeFile(join(dir, "latest.json"), JSON.stringify(nightlyManifest()));
  const plan = await publishNightly({ version: nightly, dir, dryRun: true, log: () => {} });
  assert.equal(plan.at(-1).key, "nightly/latest.json");
  await writeFile(join(dir, "latest.json"), JSON.stringify(nightlyManifest("1.0.1-nightly.20261117.41")));
  await assert.rejects(publishNightly({ version: nightly, dir, dryRun: true, log: () => {} }), /refusing to publish/);
});

test("a nightly without a signed manifest is refused", async () => {
  const dir = await mkdtemp(join(tmpdir(), "commy-nightly-"));
  await writeFile(join(dir, `Commy_${nightly}_x64-setup.exe`), "exe");
  await assert.rejects(publishNightly({ version: nightly, dir, dryRun: true, log: () => {} }), /no latest.json/);
});

test("the bucket listing yields only nightly folders", () => {
  const listing = `<?xml version="1.0"?><ListBucketResult><Prefix>nightly/</Prefix>
    <CommonPrefixes><Prefix>nightly/1.0.1-nightly.20261117.41/</Prefix></CommonPrefixes>
    <CommonPrefixes><Prefix>nightly/1.0.1-nightly.20261118.42/</Prefix></CommonPrefixes>
    <CommonPrefixes><Prefix>nightly/notes/</Prefix></CommonPrefixes></ListBucketResult>`;
  assert.deepEqual(nightlyVersionsIn(listing), ["1.0.1-nightly.20261117.41", "1.0.1-nightly.20261118.42"]);
});

test("the versions list names the newest final release folders first and skips candidates", () => {
  const listing = ["v1.2.0/", "v1.2.5/", "v1.10.0/", "v1.3.0-rc.1/", "nightly/", "stable/", "v1.1.9/"].map((prefix) => `<CommonPrefixes><Prefix>${prefix}</Prefix></CommonPrefixes>`).join("");
  assert.deepEqual(finalFoldersIn(listing), ["v1.10.0", "v1.2.5", "v1.2.0", "v1.1.9"]);
});

test("the versions list keeps the newest three releases that carry a signed manifest", async () => {
  const manifests = {
    "v1.3.0": { version: "1.3.0", pub_date: "2026-12-17T00:00:00Z", platforms: { "windows-x86_64": {} } },
    "v1.2.5": null,
    "v1.2.0": { version: "1.2.0", pub_date: "2026-11-29T05:55:02Z", platforms: { "windows-x86_64": {} } },
    "v1.1.0": { version: "1.1.1", platforms: { "windows-x86_64": {} } },
    "v1.0.2": { version: "1.0.2", platforms: { "darwin-aarch64": {} } },
    "v1.0.1": { version: "1.0.1", platforms: { "darwin-aarch64": {} } },
  };
  const fetchJson = async (url) => manifests[url.split("/").at(-2)] ?? null;
  const index = await versionsIndex(Object.keys(manifests), { fetchJson });
  assert.deepEqual(index.versions.map((entry) => entry.version), ["1.3.0", "1.2.0", "1.0.2"]);
  assert.deepEqual(index.versions[0], { version: "1.3.0", pub_date: "2026-12-17T00:00:00Z", manifest: "https://releases.commy.chat/v1.3.0/latest.json" });
});

test("the Beta versions list names the newest release candidates first and skips finals", () => {
  const listing = ["v1.3.0-rc.6/", "v1.3.0-rc.10/", "v1.3.0/", "v1.2.5-rc.3/", "v1.3.0-rc.7/", "v1.3.0-test.1/", "rc/"].map((prefix) => `<CommonPrefixes><Prefix>${prefix}</Prefix></CommonPrefixes>`).join("");
  assert.deepEqual(releaseFoldersIn(listing, "rc"), ["v1.3.0-rc.10", "v1.3.0-rc.7", "v1.3.0-rc.6", "v1.2.5-rc.3"]);
  assert.deepEqual(releaseFoldersIn(listing, "stable"), ["v1.3.0"]);
});

test("a Beta versions list entry points at the release candidate's own signed manifest", async () => {
  const fetchJson = async (url) => ({ version: url.split("/").at(-2).slice(1), platforms: { "windows-x86_64": {} } });
  const index = await versionsIndex(["v1.3.0-rc.8", "v1.3.0-rc.7"], { fetchJson });
  assert.deepEqual(index.versions.map((entry) => entry.manifest), ["https://releases.commy.chat/v1.3.0-rc.8/latest.json", "https://releases.commy.chat/v1.3.0-rc.7/latest.json"]);
});
