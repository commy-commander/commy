import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const registered = {};
globalThis.AudioWorkletProcessor = class {
  constructor() {
    this.sent = [];
    this.port = { postMessage: piece => this.sent.push({ at: piece.at, samples: Array.from(piece.samples) }) };
  }
};
globalThis.registerProcessor = (name, made) => { registered[name] = made; };
require("../scripts/watch-sound-tap.js");

const block = (value, frames = 128) => new Float32Array(frames).fill(value);

function run(tap, inputs, out, blocks, from = 0) {
  for (let i = 0; i < blocks; i++) {
    globalThis.currentFrame = from + i * 128;
    tap.process(inputs, [out]);
  }
}

test("the movie plays on unchanged while a mono copy is collected", () => {
  const Tap = registered["watch-sound-tap"];
  assert.ok(Tap);
  const tap = new Tap();
  globalThis.currentFrame = 0;
  const left = block(0.5);
  const right = block(-0.1);
  const out = [new Float32Array(128), new Float32Array(128)];
  assert.equal(tap.process([[left, right]], [out]), true);
  assert.deepEqual(Array.from(out[0]), Array.from(left));
  assert.deepEqual(Array.from(out[1]), Array.from(right));
  assert.equal(tap.sent.length, 0);
});

test("a copy goes out every 20 ms of sound at 48 kHz", () => {
  const Tap = registered["watch-sound-tap"];
  const tap = new Tap();
  const out = [new Float32Array(128), new Float32Array(128)];
  run(tap, [[block(0.25), block(0.75)]], out, 8);
  assert.equal(tap.sent.length, 1);
  assert.equal(tap.sent[0].samples.length, 960);
  assert.ok(tap.sent[0].samples.every(sample => sample === 0.5));
  assert.equal(tap.filled, 8 * 128 - 960);
});

test("each copy says where on the sound clock it starts, and the clock keeps ticking through silence", () => {
  const Tap = registered["watch-sound-tap"];
  const tap = new Tap();
  const out = [new Float32Array(128), new Float32Array(128)];
  run(tap, [[block(0.25)]], out, 15, 4800);
  assert.deepEqual(tap.sent.map(piece => piece.at), [4800, 4800 + 960]);
  run(tap, [], out, 15, 4800 + 15 * 128);
  assert.deepEqual(tap.sent.map(piece => piece.at), [4800, 4800 + 960, 4800 + 2 * 960, 4800 + 3 * 960]);
  assert.ok(tap.sent[2].samples.every(sample => sample === 0), "a piece with nothing coming in is silent");
  assert.ok(tap.sent[3].samples.every(sample => sample === 0));
});

test("a mono movie fills both speakers and silence keeps the tap alive", () => {
  const Tap = registered["watch-sound-tap"];
  const tap = new Tap();
  const out = [new Float32Array(128), new Float32Array(128)];
  globalThis.currentFrame = 0;
  tap.process([[block(0.2)]], [out]);
  assert.deepEqual(Array.from(out[1]), Array.from(block(0.2)));
  assert.equal(tap.process([[]], [out]), true);
  assert.equal(tap.process([], [out]), true);
});
