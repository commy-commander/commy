import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { asData, gifOf } from "./moving-gif.mjs";
import { openReach } from "./reach-page.mjs";

const ELSEWHERE = "https://pictures.example/cat.gif";

let onLayout;
let close;

before(async () => {
  ({ onLayout, close } = await openReach());
});

after(() => close());

const turnSwitch = (page, on) => page.evaluate(wanted => {
  const less = document.getElementById("reduced-motion-toggle");
  less.checked = wanted;
  less.dispatchEvent(new Event("change"));
}, on);

const makeRoom = page => page.evaluate(() => {
  const room = el("div");
  room.id = "test-room";
  room.style.cssText = "position: fixed; top: 40%; left: 40%; z-index: 99999";
  document.body.append(room);
});

const post = async page => {
  await makeRoom(page);
  await page.evaluate(sources => {
    window.loads = 0;
    for (const [id, src] of Object.entries(sources)) {
      const button = el("button", "test-holder");
      button.id = `${id}-key`;
      const img = el("img");
      img.id = id;
      img.style.width = img.style.height = "40px";
      img.onload = () => { window.loads += 1; };
      img.src = src;
      button.append(img);
      document.getElementById("test-room").append(button);
    }
  }, { moving: asData(gifOf(2)), still: asData(gifOf(1)) });
};

const held = (page, id) => page.waitForFunction(at => document.getElementById(at).srcset.startsWith("blob:"), id);
const plays = (page, id) => page.waitForFunction(at => !document.getElementById(at).srcset, id);
const colour = (page, id) => page.evaluate(async at => {
  const img = document.getElementById(at);
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1;
  const pen = canvas.getContext("2d");
  pen.drawImage(img, 0, 0, 1, 1);
  return [...pen.getImageData(0, 0, 1, 1).data];
}, id);

test("a moving picture holds its first frame while less motion is asked for, and moves again after", () => onLayout("desktop", async page => {
  await post(page);
  await page.waitForTimeout(100);
  assert.equal(await page.evaluate(() => document.getElementById("moving").srcset), "");
  await turnSwitch(page, true);
  await held(page, "moving");
  assert.deepEqual(await colour(page, "moving"), [255, 0, 0, 255]);
  assert.equal(await page.evaluate(() => document.getElementById("still").srcset), "");
  await turnSwitch(page, false);
  await plays(page, "moving");
}));

test("it plays while hovered or focused by keyboard, without telling the app it loaded again", () => onLayout("desktop", async page => {
  await turnSwitch(page, true);
  await post(page);
  await held(page, "moving");
  await page.waitForTimeout(100);
  const loads = await page.evaluate(() => window.loads);
  await page.hover("#moving-key");
  await plays(page, "moving");
  await page.hover("#still-key");
  await held(page, "moving");
  await page.keyboard.press("Shift");
  await page.evaluate(() => document.getElementById("moving-key").focus());
  await plays(page, "moving");
  await page.evaluate(() => document.activeElement.blur());
  await held(page, "moving");
  await page.waitForTimeout(100);
  assert.equal(await page.evaluate(() => window.loads), loads);
}));

test("a new picture in the same place is never hidden behind the old one's first frame", () => onLayout("desktop", async page => {
  await turnSwitch(page, true);
  await post(page);
  await held(page, "moving");
  await page.evaluate(src => { document.getElementById("moving").src = src; }, asData(gifOf(1)));
  await plays(page, "moving");
}));

test("on a phone it plays when tapped and stops at the next tap", () => onLayout("iphone", async page => {
  await turnSwitch(page, true);
  await post(page);
  await held(page, "moving");
  await page.tap("#moving-key");
  await plays(page, "moving");
  await page.tap("#moving-key");
  await held(page, "moving");
}));

test("a picture from another site is covered by its first frame and still opens large", () => onLayout("desktop", async page => {
  await page.route(ELSEWHERE, route => route.fulfill({ contentType: "image/gif", body: gifOf(2) }));
  await turnSwitch(page, true);
  await makeRoom(page);
  await page.evaluate(url => {
    loadedImageLinks.add(url);
    document.getElementById("test-room").append(renderImageEmbed(url));
  }, ELSEWHERE);
  const cover = page.locator("#test-room .still-cover");
  await cover.waitFor();
  assert.equal(await page.locator("#test-room img").isVisible(), false);
  assert.equal((await cover.boundingBox()).width, 1);
  await cover.hover();
  await cover.waitFor({ state: "detached" });
  await page.mouse.move(1, 1);
  await cover.waitFor();
  await cover.dispatchEvent("click");
  assert.equal(await page.evaluate(() => document.getElementById("lightbox").classList.contains("hidden")), false);
  await turnSwitch(page, false);
  assert.equal(await cover.count(), 0);
}));

test("a held picture in the chat says it is a GIF, and the tag goes while it plays", () => onLayout("desktop", async page => {
  await turnSwitch(page, true);
  await makeRoom(page);
  await page.evaluate(src => {
    const message = el("div", "msg");
    const body = el("div", "msg-body");
    message.append(body);
    for (const side of [120, 24]) {
      const img = chatImage({ filename: `${side}.gif`, blob: String(side) }, src);
      img.style.width = img.style.height = `${side}px`;
      body.append(img);
    }
    document.getElementById("test-room").append(message);
  }, asData(gifOf(2)));
  const tag = page.locator("#test-room .still-tag");
  await tag.waitFor();
  assert.equal(await tag.count(), 1);
  const picture = await page.locator("#test-room img").first().boundingBox();
  const spot = await tag.boundingBox();
  assert.deepEqual([spot.x - picture.x, picture.y + picture.height - spot.y - spot.height], [8, 8]);
  await page.locator("#test-room img").first().hover();
  await tag.waitFor({ state: "detached" });
  await page.mouse.move(1, 1);
  await tag.waitFor();
  await page.evaluate(() => document.querySelector("#test-room img").remove());
  await tag.waitFor({ state: "detached" });
}));
