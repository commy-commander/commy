import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { videoPool, oneAtATime } = require("../scripts/chat-video-pool.js");

const read = (...parts) => readFileSync(new URL(`../${parts.join("/")}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const app = read("scripts", "app.js");
const html = read("index.html");

const player = (blob, { paused = true, isConnected = true } = {}) => ({ blob, paused, isConnected });

function poolWithLog() {
  const released = [];
  const pool = videoPool((video, att) => released.push([video.blob, att.blob]));
  const add = video => {
    pool.add(video, { blob: video.blob });
    return video;
  };
  return { pool, add, released };
}

test("starting one video lets the paused ones go", () => {
  const { pool, add, released } = poolWithLog();
  const a = add(player("a"));
  const b = add(player("b", { paused: false }));
  const c = add(player("c"));
  c.paused = false;
  pool.started(c);
  assert.deepEqual(released, [["a", "a"]]);
  assert.equal(pool.has(b), true);
  assert.equal(pool.has(c), true);
  assert.equal(pool.size(), 2);
});

test("a paused video that scrolls away is let go, a playing one keeps going", () => {
  const { pool, add, released } = poolWithLog();
  const playing = add(player("a", { paused: false }));
  const paused = add(player("b"));
  pool.hidden(playing);
  pool.hidden(paused);
  assert.deepEqual(released, [["b", "b"]]);
  pool.hidden(paused);
  assert.equal(released.length, 1);
});

test("videos no longer on the page are let go", () => {
  const { pool, add, released } = poolWithLog();
  add(player("a", { isConnected: false, paused: false }));
  const kept = add(player("b"));
  pool.sweep();
  assert.deepEqual(released, [["a", "a"]]);
  assert.equal(pool.has(kept), true);
});

test("a redraw takes back the video it just took off the page, once", () => {
  const { pool, add, released } = poolWithLog();
  const a = add(player("a", { isConnected: false, paused: false }));
  assert.equal(pool.detached("b"), null);
  assert.equal(pool.detached("a"), a);
  assert.equal(pool.detached("a"), null);
  a.isConnected = true;
  pool.sweep();
  assert.deepEqual(released, []);
  a.isConnected = false;
  assert.equal(pool.detached("a"), a);
});

test("a video still on the page is never taken by a redraw", () => {
  const { pool, add } = poolWithLog();
  add(player("a"));
  assert.equal(pool.detached("a"), null);
});

test("still frames are grabbed one at a time, even after one fails", async () => {
  const queue = oneAtATime();
  const order = [];
  let running = 0;
  const job = (name, fail) => async () => {
    running += 1;
    assert.equal(running, 1);
    order.push(`start ${name}`);
    await new Promise(resolve => setTimeout(resolve, 5));
    order.push(`end ${name}`);
    running -= 1;
    if (fail) throw new Error(name);
    return name;
  };
  const results = await Promise.allSettled([queue(job("a")), queue(job("b", true)), queue(job("c"))]);
  assert.deepEqual(order, ["start a", "end a", "start b", "end b", "start c", "end c"]);
  assert.deepEqual(results.map(r => r.status), ["fulfilled", "rejected", "fulfilled"]);
});

test("chat videos make no player until someone presses play", () => {
  assert.match(html, /<script src="scripts\/chat-images\.js"><\/script>\n\s*<script src="scripts\/chat-video-pool\.js"><\/script>/);
  assert.match(app, /video\.preload = "none";/);
  assert.doesNotMatch(app, /stillFrame\(/);
  const quiet = app.slice(app.indexOf("function showVideoQuietly("), app.indexOf("function videoPosterImage("));
  assert.doesNotMatch(quiet, /videoPlayer\(/);
  const render = app.slice(app.indexOf("function renderInlineVideo("), app.indexOf("function offerFindAgain("));
  assert.doesNotMatch(render, /videoPlayer\(/);
});

test("a let go video gives back its decoder", () => {
  const release = app.slice(app.indexOf("function releaseVideo("), app.indexOf("function releaseVideo(") + 600);
  assert.match(release, /video\.pause\(\);/);
  assert.match(release, /video\.removeAttribute\("src"\);/);
  assert.match(release, /video\.load\(\);/);
});
