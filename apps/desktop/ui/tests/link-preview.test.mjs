import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { linksIn, previewableLink, previewLayout, previewImageBox, previewSite, imageGridClass, isOnlyAPicture, splitPreviews, pictureBox, readLinkPreviewPrefs, PREVIEW_CARD_WIDTH, PREVIEW_SIDE_IMAGE, PREVIEW_IMAGE_MAX_HEIGHT } = require("../scripts/link-preview.js");

test("links lose the punctuation that ends a sentence but keep balanced brackets", () => {
  assert.deepEqual(linksIn("see https://example.org/a. and (https://example.org/b), or https://en.wikipedia.org/wiki/Rust_(language)!"), [
    "https://example.org/a",
    "https://example.org/b",
    "https://en.wikipedia.org/wiki/Rust_(language)",
  ]);
  assert.deepEqual(linksIn(""), []);
  assert.deepEqual(linksIn(undefined), []);
});

test("the first link that is not skipped gets the preview", () => {
  const skip = url => url.endsWith(".png");
  assert.equal(previewableLink("cat https://pics.example.org/cat.png then https://example.org/story", skip), "https://example.org/story");
  assert.equal(previewableLink("only https://pics.example.org/cat.png", skip), null);
  assert.equal(previewableLink("no links here"), null);
  assert.equal(previewableLink("broken https://"), null);
});

test("wide pictures sit under the text, small or square ones at the side", () => {
  assert.equal(previewLayout({ image: { width: 1200, height: 630 } }), "wide");
  assert.equal(previewLayout({ image: { width: 400, height: 400 } }), "side");
  assert.equal(previewLayout({ image: { width: 200, height: 100 } }), "side");
  assert.equal(previewLayout({ image: null }), "text");
  assert.equal(previewLayout({ image: { width: 0, height: 10 } }), "text");
  assert.equal(previewLayout({}), "text");
});

test("the picture's space is fixed from its size, so the card does not move as it loads", () => {
  assert.deepEqual(previewImageBox({ width: 80, height: 300 }, "side"), { width: PREVIEW_SIDE_IMAGE, height: PREVIEW_SIDE_IMAGE });
  const wide = previewImageBox({ width: 640, height: 336 }, "wide");
  assert.equal(wide.width, PREVIEW_CARD_WIDTH - 30);
  assert.equal(wide.height, Math.round((wide.width * 336) / 640));
  assert.equal(previewImageBox({ width: 640, height: 600 }, "wide").height, PREVIEW_IMAGE_MAX_HEIGHT);
  assert.deepEqual(previewImageBox({ width: 320, height: 160 }, "wide"), { width: 320, height: 160 });
});

test("the card names the host the link really goes to, whatever name the sender's copy gives", () => {
  assert.equal(previewSite({ site: "Your Bank", url: "https://www.example.org" }), "example.org");
  assert.equal(previewSite({ site: "", url: "https://news.example.org/a" }), "news.example.org");
  assert.equal(previewSite({ site: "Example", url: "nonsense" }), "Example");
  assert.equal(previewSite({ site: "", url: "nonsense" }), "");
});

test("two to four images share a grid", () => {
  assert.equal(imageGridClass(1), "");
  assert.equal(imageGridClass(2), "image-grid grid-2");
  assert.equal(imageGridClass(4), "image-grid grid-4");
  assert.equal(imageGridClass(9), "image-grid grid-4");
});

test("preview settings default to on and survive bad saved values", () => {
  assert.deepEqual(readLinkPreviewPrefs(null), { send: true, show: true });
  assert.deepEqual(readLinkPreviewPrefs("not json"), { send: true, show: true });
  assert.deepEqual(readLinkPreviewPrefs('{"send":false}'), { send: false, show: true });
  assert.deepEqual(readLinkPreviewPrefs('{"send":"no","show":false}'), { send: true, show: false });
});

const PICTURE = { url: "https://pics.example.org/cat.png", title: "", description: "", image: { blob: "a", width: 1600, height: 900 } };
const CARD = { url: "https://example.org/story", title: "A story", description: "", image: null };

test("a sent picture replaces the Load key of its link, and page cards stay cards", () => {
  assert.equal(isOnlyAPicture(PICTURE), true);
  assert.equal(isOnlyAPicture(CARD), false);
  assert.equal(isOnlyAPicture({ ...PICTURE, image: null }), false);
  const other = "https://other.example/dog.png";
  const split = splitPreviews([CARD, PICTURE], [other, PICTURE.url]);
  assert.deepEqual(split.cards, [CARD]);
  assert.equal(split.pictures.get(PICTURE.url), PICTURE);
  assert.deepEqual(split.links, [other, PICTURE.url]);
});

test("a picture link without an extension still shows its picture, and a page behind a picture-like link shows its card alone", () => {
  const plain = { ...PICTURE, url: "https://pics.example.org/photo-150" };
  assert.deepEqual(splitPreviews([plain], []).links, [plain.url]);
  const page = { ...CARD, url: "https://wiki.example.org/File:Cat.png" };
  assert.deepEqual(splitPreviews([page], [page.url]), { cards: [page], pictures: new Map(), links: [] });
  assert.deepEqual(splitPreviews(undefined, [PICTURE.url]), { cards: [], pictures: new Map(), links: [PICTURE.url] });
});

test("a sent picture's space is known before it loads", () => {
  assert.deepEqual(pictureBox({ width: 1600, height: 900 }), { width: 400, ratio: "1600 / 900" });
  assert.deepEqual(pictureBox({ width: 600, height: 1200 }), { width: 150, ratio: "600 / 1200" });
  assert.deepEqual(pictureBox({ width: 64, height: 64 }), { width: 64, ratio: "64 / 64" });
});
