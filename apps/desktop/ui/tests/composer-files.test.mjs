import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { pasteAction, createWaitingFiles, composerReady } = require("../scripts/composer-files.js");

const picture = { name: "image.png", type: "image/png", size: 10 };
const report = { name: "report.pdf", type: "application/pdf", size: 20 };

test("pasting plain text types it and never sends", () => {
  assert.deepEqual(pasteAction({ files: [], text: "hello" }), { kind: "type" });
  assert.deepEqual(pasteAction({}), { kind: "type" });
});

test("text copied with a picture of itself pastes the text, not the picture", () => {
  assert.deepEqual(pasteAction({ files: [picture], text: "cell A1\tcell B1" }), { kind: "type" });
});

test("a pasted picture or file waits in the composer instead of sending", () => {
  assert.deepEqual(pasteAction({ files: [picture] }), { kind: "wait", files: [picture] });
  assert.deepEqual(pasteAction({ files: [picture, report], text: "  " }), { kind: "wait", files: [picture, report] });
});

test("a picture copied from a web page pastes its link", () => {
  assert.deepEqual(pasteAction({ files: [picture], imageLink: "https://example.com/cat.png" }), { kind: "link", url: "https://example.com/cat.png" });
});

test("waiting files belong to one conversation and leave only when taken or removed", () => {
  const waiting = createWaitingFiles();
  waiting.add("channel:a", [picture, report]);
  waiting.add("dm:b", [report]);
  assert.deepEqual(waiting.list("channel:a").map(item => item.file), [picture, report]);
  assert.deepEqual(waiting.list("dm:b").map(item => item.file), [report]);
  const [first] = waiting.list("channel:a");
  waiting.remove("channel:a", first.id);
  assert.deepEqual(waiting.list("channel:a").map(item => item.file), [report]);
  const taken = waiting.take("channel:a");
  assert.equal(taken.length, 1);
  assert.deepEqual(waiting.list("channel:a"), []);
  assert.equal(waiting.list("dm:b").length, 1);
});

test("files that failed to send go back in front of anything added since", () => {
  const waiting = createWaitingFiles();
  const taken = waiting.take("channel:a");
  assert.deepEqual(taken, []);
  waiting.add("channel:a", [picture]);
  const sending = waiting.take("channel:a");
  waiting.add("channel:a", [report]);
  waiting.putBack("channel:a", sending);
  assert.deepEqual(waiting.list("channel:a").map(item => item.file), [picture, report]);
});

test("no conversation means nothing waits", () => {
  const waiting = createWaitingFiles();
  assert.deepEqual(waiting.add(null, [picture]), []);
  assert.deepEqual(waiting.list(null), []);
});

test("Send lights up for text or for waiting files", () => {
  assert.equal(composerReady("", 0), false);
  assert.equal(composerReady("   ", 0), false);
  assert.equal(composerReady("hi", 0), true);
  assert.equal(composerReady("", 2), true);
});
