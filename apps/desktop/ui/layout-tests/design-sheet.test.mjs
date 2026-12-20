import assert from "node:assert/strict";
import { test } from "node:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { prBody, reviewed, sheetHtml } from "./ux-bench/sheet.mjs";

const rows = [
  { feature: "store-add", about: "Add a bot from the Store", layout: "iphone", ok: true, picture: "iphone__store-add.png", dayPicture: "iphone__store-add__day.png" },
  { feature: "store-add", about: "Add a bot from the Store", layout: "desktop", ok: false, picture: "desktop__store-add.png" },
];

test("the sheet shows Night and Day side by side, grouped by device", () => {
  const html = sheetHtml(rows);
  assert.match(html, /<h2>store-add<\/h2>/);
  assert.match(html, /<h3>Phones<\/h3>.*iphone__store-add\.png.*iphone__store-add__day\.png/s);
  assert.match(html, /<h3>Desktop and web<\/h3>.*desktop \(stopped\).*No Day picture/s);
  assert.doesNotMatch(html, /<h3>Tablets<\/h3>/);
});

test("only the exact review line counts as reviewed", () => {
  assert.equal(reviewed("What changed\n\nDesign review: passed\n"), true);
  assert.equal(reviewed("design review: Passed by the guide thread"), true);
  assert.equal(reviewed("Design review: pending"), false);
  assert.equal(reviewed(""), false);
});

function prEvent(body) {
  const path = join(mkdtempSync(join(tmpdir(), "sheet-event-")), "event.json");
  writeFileSync(path, JSON.stringify({ pull_request: { number: 7, body } }));
  return path;
}

const FORGE = { GITHUB_API_URL: "https://forge.test/api/v1", GITHUB_REPOSITORY: "commy/commy", GITHUB_TOKEN: "job-token" };

test("the review line added after the run started still counts, because the body is read live", async () => {
  const asked = [];
  const fetcher = async (url, options) => {
    asked.push([url, options.headers.Authorization]);
    return { ok: true, json: async () => ({ body: "What changed\n\nDesign review: passed\n" }) };
  };
  const body = await prBody({ ...FORGE, GITHUB_EVENT_PATH: prEvent("What changed") }, fetcher);
  assert.equal(reviewed(body), true);
  assert.deepEqual(asked, [["https://forge.test/api/v1/repos/commy/commy/pulls/7", "token job-token"]]);
});

test("without the forge or when it fails, the body from the event is used", async () => {
  const path = prEvent("Design review: passed");
  assert.equal(await prBody({ GITHUB_EVENT_PATH: path }, async () => { throw new Error("not called"); }), "Design review: passed");
  assert.equal(await prBody({ ...FORGE, GITHUB_EVENT_PATH: path }, async () => ({ ok: false })), "Design review: passed");
  assert.equal(await prBody({ ...FORGE, GITHUB_EVENT_PATH: path }, async () => { throw new Error("offline"); }), "Design review: passed");
  assert.equal(await prBody({}, async () => { throw new Error("not called"); }), "");
});
