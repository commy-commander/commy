import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const registered = {};
globalThis.AudioWorkletProcessor = class {
  constructor() {
    this.sent = [];
    this.port = { postMessage: batch => this.sent.push(Array.from(batch)) };
  }
};
globalThis.registerProcessor = (name, made) => { registered[name] = made; };
require("../scripts/watch-sound-tap.js");

const block = (value, frames = 128) => new Float32Array(frames).fill(value);

test("the movie plays on unchanged while a mono copy is collected", () => {
  const Tap = registered["watch-sound-tap"];
  assert.ok(Tap);
  const tap = new Tap();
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
  for (let i = 0; i < 8; i++) tap.process([[block(0.25), block(0.75)]], [out]);
  assert.equal(tap.sent.length, 1);
  assert.equal(tap.sent[0].length, 960);
  assert.ok(tap.sent[0].every(sample => sample === 0.5));
  assert.equal(tap.filled, 8 * 128 - 960);
});

test("a mono movie fills both speakers and silence sends nothing", () => {
  const Tap = registered["watch-sound-tap"];
  const tap = new Tap();
  const out = [new Float32Array(128), new Float32Array(128)];
  tap.process([[block(0.2)]], [out]);
  assert.deepEqual(Array.from(out[1]), Array.from(block(0.2)));
  assert.equal(tap.process([[]], [out]), true);
  assert.equal(tap.process([], [out]), true);
});
