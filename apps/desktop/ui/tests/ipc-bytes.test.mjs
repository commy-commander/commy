import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const { bytesTravelAsText, bytesAsText, bytesForInvoke } = require("../scripts/ipc-bytes.js");
const read = (...parts) => readFileSync(new URL(`../${parts.join("/")}`, import.meta.url), "utf8");

const TABLET = "Mozilla/5.0 (Linux; Android 16; SM-X110 Build/BP2A; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/142.0.0.0 Safari/537.36";
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";
const WINDOWS = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36 Edg/142.0.0.0";

test("bytes travel as text only inside the Android app", () => {
  assert.equal(bytesTravelAsText(true, TABLET), true);
  assert.equal(bytesTravelAsText(false, TABLET), false);
  assert.equal(bytesTravelAsText(true, IPHONE), false);
  assert.equal(bytesTravelAsText(true, WINDOWS), false);
  assert.equal(bytesTravelAsText(true, undefined), false);
});

test("bytes as text read back as the same bytes, also when there are many", () => {
  assert.equal(bytesAsText(Uint8Array.of(0, 0, 128, 63)), "AACAPw==");
  assert.equal(bytesAsText(new Uint8Array(0)), "");
  const many = Uint8Array.from({ length: 100_003 }, (_, index) => (index * 31) % 256);
  assert.deepEqual(new Uint8Array(Buffer.from(bytesAsText(many), "base64")), many);
  const part = new Uint8Array(many.buffer, 5, 7);
  assert.deepEqual(new Uint8Array(Buffer.from(bytesAsText(part), "base64")), part);
});

test("the app hands bytes over whole everywhere else", () => {
  const bytes = Uint8Array.of(1, 2, 3);
  assert.equal(bytesForInvoke(bytes, true, IPHONE), bytes);
  assert.equal(bytesForInvoke(bytes, false, TABLET), bytes);
  assert.equal(bytesForInvoke(bytes, true, TABLET), "AQID");
});

test("every command that carries bytes sends them through the same door", () => {
  const scripts = ["app.js", "chat-images.js"].map(name => read("scripts", name)).join("\n");
  for (const command of ["watch_sound", "sound_play", "speech_play", "save_image"]) {
    assert.match(scripts, new RegExp(`invokeWithBytes\\("${command}"`), command);
    assert.doesNotMatch(scripts, new RegExp(`[^a-zA-Z]invoke\\("${command}"`), command);
  }
  assert.match(scripts, /bytesForInvoke\(bytes, IS_TAURI && !inBrowserApp\(\), navigator\.userAgent\)/, "the browser app keeps handing bytes over whole");
  const page = read("index.html");
  assert.ok(page.indexOf("scripts/ipc-bytes.js") > 0 && page.indexOf("scripts/ipc-bytes.js") < page.indexOf("scripts/app.js"));
});
