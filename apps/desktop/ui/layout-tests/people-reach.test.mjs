import test, { before, after } from "node:test";
import assert from "node:assert/strict";
import { openReach, focused, stops, focusStop, CHANNELS, PEOPLE } from "./reach-page.mjs";

let reach;
const onLayout = (name, run) => reach.onLayout(name, run);

before(async () => {
  reach = await openReach();
});

after(() => reach.close());

test("a person in the people list opens with Enter and says if they are online", () => onLayout("desktop", async page => {
  await focusStop(page, PEOPLE);
  await page.keyboard.press("ArrowDown");
  assert.match(await focused(page), /^ash, Online/);
  await page.keyboard.press("Enter");
  await page.waitForSelector("#member-card:not(.hidden)");
}));

test("a person in a voice room opens their menu next to their row", () => onLayout("desktop", async page => {
  await page.evaluate(() => document.querySelector("#channel-list .voice-user[data-reach]").focus());
  await page.keyboard.press("Enter");
  await page.waitForSelector("#member-menu:not(.hidden)");
  const near = await page.evaluate(() => {
    const row = document.querySelector("#channel-list .voice-user[data-reach]").getBoundingClientRect();
    const menu = document.getElementById("member-menu").getBoundingClientRect();
    return menu.left >= row.left && menu.left <= row.right;
  });
  assert.ok(near);
}));

test("messages people sent directly are reached the same way", () => onLayout("desktop", async page => {
  await page.evaluate(() => enterDmMode());
  await page.waitForSelector(`${CHANNELS} .dm-thread [data-reach], ${CHANNELS} .dm-thread[data-reach]`);
  assert.equal((await stops(page, CHANNELS)).length, 1);
  await focusStop(page, CHANNELS);
  await page.keyboard.press("End");
  const last = await focused(page);
  assert.ok(last);
  await page.keyboard.press("Enter");
  await page.waitForFunction(name => state.currentDm && name.startsWith(state.currentDm.name), last);
}));

test("on a phone a friend request and every chat in Messages can be reached", () => onLayout("iphone", async page => {
  await page.evaluate(async () => { await enterDmMode(false); phoneStep("back"); });
  await page.waitForSelector(`${CHANNELS} .pt-wait`);
  await page.waitForFunction(at => document.querySelectorAll(`${at} .pt-wait [data-reach]`).length > 0, CHANNELS);
  const missed = await page.evaluate(at => [...document.querySelectorAll(`${at} .dm-thread`)].filter(row => row.onclick && !row.matches("[data-reach]") && !row.querySelector("[data-reach]")).length, CHANNELS);
  assert.equal(missed, 0);
  assert.equal((await stops(page, CHANNELS)).length, 1);
}));
