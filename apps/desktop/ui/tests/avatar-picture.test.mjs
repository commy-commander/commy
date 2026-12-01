import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { AVATAR_MAX_BYTES, SERVER_AVATAR_MAX_BYTES, pictureKind, avatarPicturePlan, serverAvatarPlan, serverAvatarPickPlan, emojiPopTabs, avatarGifsOffered } = require("../scripts/avatar-picture.js");

const bytes = (text, size = text.length) => {
  const out = new Uint8Array(size);
  [...text].forEach((c, i) => { out[i] = c.charCodeAt(0); });
  return out;
};
const png = size => { const b = bytes("_PNG", size); b[0] = 0x89; return b; };
const jpeg = size => { const b = new Uint8Array(size); b.set([0xff, 0xd8, 0xff]); return b; };

test("pictures are told apart by their first bytes", () => {
  assert.equal(pictureKind(bytes("GIF89a....")), "gif");
  assert.equal(pictureKind(bytes("GIF87a....")), "gif");
  assert.equal(pictureKind(png(8)), "png");
  assert.equal(pictureKind(jpeg(8)), "jpeg");
  assert.equal(pictureKind(bytes("RIFF\0\0\0\0WEBPVP8 ")), "webp");
  assert.equal(pictureKind(bytes("<svg>")), null);
  assert.equal(pictureKind(null), null);
});

test("an animated GIF avatar is kept as it is so it keeps moving, up to the size limit", () => {
  assert.equal(avatarPicturePlan(bytes("GIF89a", 1000)), "keep");
  assert.equal(avatarPicturePlan(bytes("GIF89a", AVATAR_MAX_BYTES)), "keep");
  assert.equal(avatarPicturePlan(bytes("GIF89a", AVATAR_MAX_BYTES + 1)), "too-large");
});

test("uploaded photos are redrawn, while small still emojis keep their own pixels", () => {
  assert.equal(avatarPicturePlan(jpeg(1000)), "redraw");
  assert.equal(avatarPicturePlan(png(1000)), "redraw");
  assert.equal(avatarPicturePlan(png(1000), { keepStill: true }), "keep");
  assert.equal(avatarPicturePlan(jpeg(1000), { keepStill: true }), "keep");
  assert.equal(avatarPicturePlan(png(AVATAR_MAX_BYTES + 1), { keepStill: true }), "redraw");
  assert.equal(avatarPicturePlan(bytes("RIFF\0\0\0\0WEBPVP8 "), { keepStill: true }), "redraw");
});

test("GIF avatars are offered only where picked GIFs can be fetched", () => {
  assert.equal(avatarGifsOffered({ provider: "klipy", key: "" }, true), true);
  assert.equal(avatarGifsOffered({ provider: "klipy", key: "" }, false), false);
  assert.equal(avatarGifsOffered({ provider: "klipy", key: "k" }, false), true);
  assert.equal(avatarGifsOffered({ provider: "giphy", key: "k" }, true), false);
});

test("a GIF server avatar is kept as it is so it keeps moving, and still pictures go to the crop step", () => {
  assert.equal(SERVER_AVATAR_MAX_BYTES, 1024 * 1024);
  assert.equal(serverAvatarPlan(bytes("GIF89a", 1000)), "keep");
  assert.equal(serverAvatarPlan(bytes("GIF89a", SERVER_AVATAR_MAX_BYTES)), "keep");
  assert.equal(serverAvatarPlan(bytes("GIF89a", SERVER_AVATAR_MAX_BYTES + 1)), "too-large");
  assert.equal(serverAvatarPlan(png(2000)), "crop");
  assert.equal(serverAvatarPlan(jpeg(2000)), "crop");
  assert.equal(serverAvatarPlan(bytes("RIFF\0\0\0\0WEBPVP8 ")), "crop");
});

test("an emoji, GIF or sticker picked as a server avatar is kept when the server can store it, and redrawn when it cannot", () => {
  assert.equal(serverAvatarPickPlan(bytes("GIF89a", 2000)), "keep");
  assert.equal(serverAvatarPickPlan(bytes("GIF89a", SERVER_AVATAR_MAX_BYTES + 1)), "too-large");
  assert.equal(serverAvatarPickPlan(png(2000)), "keep");
  assert.equal(serverAvatarPickPlan(jpeg(2000)), "keep");
  assert.equal(serverAvatarPickPlan(png(SERVER_AVATAR_MAX_BYTES + 1)), "redraw");
  assert.equal(serverAvatarPickPlan(bytes("RIFF\0\0\0\0WEBPVP8 ")), "redraw");
});

test("the emoji pop shows tabs only when it offers more than emoji", () => {
  assert.deepEqual(emojiPopTabs(), []);
  assert.deepEqual(emojiPopTabs({ gifs: true }), ["emoji", "gifs"]);
  assert.deepEqual(emojiPopTabs({ pictures: true }), ["emoji", "stickers"]);
  assert.deepEqual(emojiPopTabs({ gifs: true, pictures: true }), ["emoji", "gifs", "stickers"]);
});
