import test, { before, after } from "node:test";
import assert from "node:assert/strict";
import { openReach, CHANNELS, PEOPLE, focusStop } from "./reach-page.mjs";

let reach;
const onLayout = (name, run) => reach.onLayout(name, run);

before(async () => {
  reach = await openReach();
});

after(() => reach.close());

const where = page => page.evaluate(() => {
  const active = document.activeElement;
  const float = active.closest("[role=menu], [role=dialog], #emoji-picker, #gif-picker");
  return { id: active.id, words: (active.getAttribute("aria-label") || active.textContent).trim(), role: active.getAttribute("role"), float: float && float.id };
});

test("Shift+F10 opens a row's menu, the arrows move in it, and Escape goes back to the row", () => onLayout("desktop", async page => {
  await focusStop(page, CHANNELS);
  const row = await where(page);
  await page.keyboard.press("Shift+F10");
  const first = await where(page);
  assert.equal(first.float, "channel-menu");
  assert.equal(first.role, "menuitem");
  await page.keyboard.press("ArrowDown");
  assert.notEqual((await where(page)).words, first.words);
  await page.keyboard.press("Home");
  assert.equal((await where(page)).words, first.words);
  await page.keyboard.press("Escape");
  assert.deepEqual(await where(page), row);
}));

test("a pop-up opened from a pop-up hands focus back to where it all started", () => onLayout("desktop", async page => {
  await focusStop(page, PEOPLE);
  await page.keyboard.press("ArrowDown");
  const row = await where(page);
  await page.keyboard.press("Enter");
  assert.deepEqual((await where(page)).float, "member-card");
  await page.evaluate(() => $("mc-more").focus());
  await page.keyboard.press("Enter");
  assert.equal((await where(page)).float, "fp-menu");
  await page.keyboard.press("Escape");
  assert.deepEqual(await where(page), row);
}));

test("Tab leaves a menu and goes round inside a pop-up", () => onLayout("desktop", async page => {
  await page.evaluate(() => $("attach-btn").focus());
  await page.keyboard.press("Enter");
  assert.equal((await where(page)).float, "composer-menu");
  await page.keyboard.press("Tab");
  assert.equal((await where(page)).id, "attach-btn");
  assert.ok(await page.evaluate(() => $("composer-menu").classList.contains("hidden")));
  await page.evaluate(() => $("user-chip").focus());
  await page.keyboard.press("Enter");
  const first = await where(page);
  await page.keyboard.press("Shift+Tab");
  assert.equal((await where(page)).float, first.float);
  await page.keyboard.press("Tab");
  assert.deepEqual(await where(page), first);
}));

test("a menu the mouse opened leaves focus alone until an arrow is pressed", () => onLayout("desktop", async page => {
  await page.locator(`${CHANNELS} .channel.active`).click({ button: "right" });
  assert.equal((await where(page)).float, null);
  await page.keyboard.press("ArrowDown");
  assert.equal((await where(page)).float, "channel-menu");
  assert.equal((await where(page)).words, "Mark As Read");
}));

test("a choice in a menu says whether it is picked", () => onLayout("desktop", async page => {
  await page.evaluate(() => $("notify-btn").focus());
  await page.keyboard.press("Enter");
  const picked = await page.evaluate(() => [document.activeElement.getAttribute("role"), document.activeElement.getAttribute("aria-checked")]);
  assert.deepEqual(picked, ["menuitemradio", "true"]);
  const roles = await page.evaluate(() => [...document.querySelectorAll("#channel-notify-menu button")].map(node => node.getAttribute("role")));
  assert.ok(roles.every(role => /^menuitem/.test(role)), roles.join());
}));

test("on a phone the sheets take the keyboard and give it back", () => onLayout("iphone", async page => {
  await page.evaluate(() => phoneStep("open"));
  for (const opener of ["attach-btn", "gif-btn", "pt-chat-title"]) {
    await page.waitForFunction(id => {
      $(id).focus();
      return document.activeElement.id === id;
    }, opener);
    await page.keyboard.press("Enter");
    await page.waitForFunction(id => document.activeElement !== document.body && document.activeElement.id !== id, opener);
    await page.keyboard.press("Escape");
    await page.waitForFunction(id => document.activeElement.id === id, opener);
  }
}));
