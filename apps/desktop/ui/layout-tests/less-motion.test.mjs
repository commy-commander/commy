import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { openReach } from "./reach-page.mjs";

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

const slides = page => page.evaluate(async () => {
  let count = 0;
  const real = document.startViewTransition.bind(document);
  document.startViewTransition = change => { count += 1; return real(change); };
  phoneStep("open");
  await new Promise(done => setTimeout(done, 700));
  phoneStep("back");
  await new Promise(done => setTimeout(done, 700));
  document.startViewTransition = real;
  return count;
});

test("the app's own switch stops the phone's page slides, on a device that has not asked for less motion", () => onLayout("iphone", async page => {
  assert.equal(await page.evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches), false);
  assert.ok(await slides(page) > 0);
  await turnSwitch(page, true);
  assert.equal(await slides(page), 0);
  assert.equal(await page.evaluate(() => studioPhone.calm), true);
}));

test("the switch turns smooth scrolling into a jump and back", () => onLayout("desktop", async page => {
  assert.equal(await page.evaluate(() => scrollPace()), "smooth");
  await turnSwitch(page, true);
  assert.equal(await page.evaluate(() => scrollPace()), "auto");
  assert.equal(await page.evaluate(() => document.getAnimations().filter(each => each.playState === "running" && each.effect.getComputedTiming().iterations === Infinity).length), 0);
  await turnSwitch(page, false);
  assert.equal(await page.evaluate(() => scrollPace()), "smooth");
}));
