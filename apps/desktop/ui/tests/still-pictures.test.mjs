import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { gifOf, asData } from "../layout-tests/moving-gif.mjs";

const require = createRequire(import.meta.url);
const { pictureMoves, pictureSource } = require("../scripts/still-pictures.js");

const chunk = (name, size) => {
  const head = Buffer.alloc(8);
  head.writeUInt32BE(size);
  head.write(name, 4);
  return Buffer.concat([head, Buffer.alloc(size + 4)]);
};
const png = (...names) => Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), ...names.map(name => chunk(name, 8))]);
const webp = flags => Buffer.concat([Buffer.from("RIFF\0\0\0\0WEBPVP8X\n\0\0\0"), Buffer.from([flags, 0, 0, 0])]);

test("a GIF moves only when it has more than one picture in it", () => {
  assert.equal(pictureMoves(gifOf(1)), false);
  assert.equal(pictureMoves(gifOf(2)), true);
  assert.equal(pictureMoves(gifOf(2).subarray(0, 40)), false);
});

test("moving PNG, WebP and AVIF pictures are told from still ones", () => {
  assert.equal(pictureMoves(png("IHDR", "IDAT")), false);
  assert.equal(pictureMoves(png("IHDR", "acTL", "IDAT")), true);
  assert.equal(pictureMoves(webp(0)), false);
  assert.equal(pictureMoves(webp(2)), true);
  assert.equal(pictureMoves(Buffer.from("\0\0\0 ftypavis")), true);
  assert.equal(pictureMoves(Buffer.from("\0\0\0 ftypavif")), false);
  assert.equal(pictureMoves(Buffer.from([0xff, 0xd8, 0xff, 0xe0])), false);
});

test("only pictures that could move are read, and other sites' pictures are drawn over instead", () => {
  assert.equal(pictureSource(asData(gifOf(2))), "readable");
  assert.equal(pictureSource("data:image/jpeg;base64,/9j/4AAQ"), "still");
  assert.equal(pictureSource("data:image/svg+xml;utf8,<svg/>"), "still");
  assert.equal(pictureSource("blob:tauri://localhost/1"), "readable");
  assert.equal(pictureSource(`commy-media://localhost/?u=${encodeURIComponent("https://media.example/cat.gif")}`), "readable");
  assert.equal(pictureSource(`http://commy-media.localhost/?u=${encodeURIComponent("https://media.example/cover.jpg")}`), "still");
  assert.equal(pictureSource("https://media.example/cat.gif?size=2"), "sealed");
  assert.equal(pictureSource("images/commy-star.svg"), "still");
});
