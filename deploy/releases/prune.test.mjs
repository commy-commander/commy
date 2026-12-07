import { test } from "node:test";
import assert from "node:assert/strict";
import { continuationOf, folderOf, keptForever, newestFirst, objectsIn, pinnedFolders, prunePlan, releaseFolder } from "./prune.mjs";

const now = new Date("2026-12-07T18:00:00Z");
const old = "2026-11-01T00:00:00Z";
const recent = "2026-12-06T00:00:00Z";

const release = (folder, lastModified = old) => [
  { key: `${folder}/Commy_x64-setup.exe`, size: 100, lastModified },
  { key: `${folder}/latest.json`, size: 1, lastModified },
];

const pointers = [
  { key: "stable/latest.json", size: 1, lastModified: old },
  { key: "rc/latest.json", size: 1, lastModified: old },
  { key: "nightly/latest.json", size: 1, lastModified: old },
  { key: "tts-pack-1/voice.onnx", size: 50, lastModified: old },
];

const removed = (plan) => plan.remove.map((folder) => folder.name);

test("release folders sort newest first with a final above its candidates", () => {
  const names = ["v1.0.0-rc.9", "v0.2.4", "v1.0.0", "v1.0.0-rc.10", "v1.2.0-rc.1"];
  const sorted = names.map(releaseFolder).sort(newestFirst).map((folder) => folder.name);
  assert.deepEqual(sorted, ["v1.2.0-rc.1", "v1.0.0", "v1.0.0-rc.10", "v1.0.0-rc.9", "v0.2.4"]);
});

test("only plain finals and release candidates count as release folders", () => {
  for (const name of ["stable", "rc", "nightly", "tts-pack-1", "v1.0.0-test.1", "v1.0", "1.0.0"]) assert.equal(releaseFolder(name), null);
});

test("each key belongs to its release folder or nightly version", () => {
  assert.equal(folderOf("v1.2.5/Commy.exe"), "v1.2.5");
  assert.equal(folderOf("nightly/1.2.1-nightly.20261206.8555/Commy.exe"), "nightly/1.2.1-nightly.20261206.8555");
  assert.equal(folderOf("nightly/latest.json"), "nightly");
  assert.equal(folderOf("latest.json"), null);
});

test("the newest finals, candidates and nightlies stay and older ones go", () => {
  const objects = [
    ...pointers,
    ...["v0.1.18", "v0.2.4", "v1.0.0", "v1.0.2", "v1.2.0", "v1.2.5"].flatMap((folder) => release(folder)),
    ...["v1.0.0-rc.2", "v1.2.5-rc.8", "v1.2.5-rc.9", "v1.2.5-rc.10", "v1.2.5-rc.11"].flatMap((folder) => release(folder)),
    ...["20261201.1", "20261202.2", "20261203.3", "20261204.4"].flatMap((stamp) => release(`nightly/1.2.1-nightly.${stamp}`)),
  ];
  const plan = prunePlan({ objects, pinned: new Set(), now, keepNightlies: 3 });
  assert.deepEqual(removed(plan).sort(), ["nightly/1.2.1-nightly.20261201.1", "v0.1.18", "v0.2.4", "v1.0.0", "v1.0.0-rc.2", "v1.2.5-rc.8"]);
  const kept = plan.keep.map((folder) => folder.name);
  for (const name of ["stable", "rc", "nightly", "tts-pack-1", "v1.2.5", "v1.2.0", "v1.0.2", "v1.2.5-rc.11"]) assert.ok(kept.includes(name), name);
});

test("a folder a channel points at is never removed", () => {
  const objects = [...pointers, ...["v0.9.0", "v1.0.0", "v1.0.1", "v1.0.2", "v1.2.0"].flatMap((folder) => release(folder))];
  const plan = prunePlan({ objects, pinned: new Set(["v1.0.0"]), now });
  assert.deepEqual(removed(plan), ["v0.9.0"]);
});

test("a folder touched in the last few days is left alone", () => {
  const objects = [...pointers, ...["v1.0.0", "v1.0.1", "v1.0.2"].flatMap((folder) => release(folder)), ...release("v0.9.0", recent)];
  const plan = prunePlan({ objects, pinned: new Set(), now, keepFinals: 2 });
  assert.deepEqual(removed(plan), ["v1.0.0"]);
});

test("a removal lists every key and the bytes it frees", () => {
  const objects = [...pointers, ...["v1.0.0", "v1.0.1", "v1.0.2", "v1.2.0"].flatMap((folder) => release(folder))];
  const [folder] = prunePlan({ objects, pinned: new Set(), now }).remove;
  assert.deepEqual(folder.keys, ["v1.0.0/Commy_x64-setup.exe", "v1.0.0/latest.json"]);
  assert.equal(folder.bytes, 101);
});

test("asking to keep none still keeps the newest of each kind", () => {
  const objects = [...pointers, ...["v1.0.0", "v1.0.1"].flatMap((folder) => release(folder))];
  assert.deepEqual(removed(prunePlan({ objects, pinned: new Set(), now, keepFinals: 0 })), ["v1.0.0"]);
});

test("update manifests and download indexes pin the folders they link to", () => {
  const pinned = pinnedFolders([
    { version: "1.2.5", platforms: { "windows-x86_64": { url: "https://releases.commy.chat/v1.2.5/Commy_1.2.5_x64-setup.exe" } } },
    { assets: [{ browser_download_url: "https://releases.commy.chat/v1.2.5-rc.11/Commy-Setup.exe" }] },
    { platforms: { "darwin-aarch64": { url: "https://releases.commy.chat/nightly/1.2.1-nightly.20261206.8555/Commy.app.tar.gz" } } },
    { platforms: { "linux-x86_64": { url: "https://example.test/v0.1.0/Commy.AppImage" } } },
    null,
  ]);
  assert.deepEqual([...pinned].sort(), ["nightly/1.2.1-nightly.20261206.8555", "v1.2.5", "v1.2.5-rc.11"]);
});

test("bucket listings are read across pages", () => {
  const page = `<ListBucketResult><IsTruncated>true</IsTruncated><Contents><Key>v1.0.0/a &amp; b.exe</Key><LastModified>2026-11-01T00:00:00.000Z</LastModified><Size>42</Size></Contents><Contents><Key>stable/latest.json</Key><LastModified>2026-12-07T00:00:00.000Z</LastModified><Size>7</Size></Contents><NextContinuationToken>abc+/=</NextContinuationToken></ListBucketResult>`;
  assert.deepEqual(objectsIn(page), [
    { key: "v1.0.0/a & b.exe", size: 42, lastModified: "2026-11-01T00:00:00.000Z" },
    { key: "stable/latest.json", size: 7, lastModified: "2026-12-07T00:00:00.000Z" },
  ]);
  assert.equal(continuationOf(page), "abc+/=");
  assert.equal(continuationOf("<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>"), null);
});

test("the Stream Deck plugin and its signature stay in every folder", () => {
  const plugin = (folder) => [
    { key: `${folder}/commy-soundboard.streamDeckPlugin`, size: 10, lastModified: old },
    { key: `${folder}/commy-soundboard.streamDeckPlugin.sig`, size: 1, lastModified: old },
  ];
  const objects = [...pointers, ...["v1.0.0", "v1.0.1", "v1.0.2", "v1.2.0"].flatMap((folder) => [...release(folder), ...plugin(folder)])];
  const [folder] = prunePlan({ objects, pinned: new Set(), now }).remove;
  assert.equal(folder.name, "v1.0.0");
  assert.deepEqual(folder.keys, ["v1.0.0/Commy_x64-setup.exe", "v1.0.0/latest.json"]);
  assert.equal(keptForever("v1.0.0/commy-soundboard.streamDeckPlugin.sig"), true);
  assert.equal(keptForever("v1.0.0/Commy-Setup.exe"), false);
});

test("a folder that only holds kept files is not counted as a release", () => {
  const objects = [
    ...pointers,
    { key: "v1.2.6/commy-soundboard.streamDeckPlugin", size: 10, lastModified: old },
    ...["v1.0.0", "v1.0.1", "v1.0.2", "v1.2.0"].flatMap((folder) => release(folder)),
  ];
  assert.deepEqual(removed(prunePlan({ objects, pinned: new Set(), now })), ["v1.0.0"]);
});
