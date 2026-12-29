import test, { before, after } from "node:test";
import assert from "node:assert/strict";
import { openReach, focused, stops, focusStop, CHANNELS } from "./reach-page.mjs";

let reach;
const onLayout = (name, run) => reach.onLayout(name, run);

before(async () => {
  reach = await openReach();
});

after(() => reach.close());

for (const layout of ["desktop", "ipad", "iphone"]) {
  test(`every row in the channel list can be reached and says what it is on ${layout}`, () => onLayout(layout, async page => {
    const missed = await page.evaluate(at => [...document.querySelectorAll(`${at} :is(.channel, .section-head, .voice-user)`)]
      .filter(row => row.onclick && !(row.matches("[data-reach]") || row.querySelector("[data-reach]")))
      .map(row => row.textContent), CHANNELS);
    assert.deepEqual(missed, []);
    const said = await page.evaluate(at => [...document.querySelectorAll(`${at} [data-reach]`)].map(node => node.getAttribute("aria-label")), CHANNELS);
    assert.ok(said.every(Boolean));
    assert.ok(said.some(words => /^general, unread/.test(words)), said.join(" | "));
    assert.ok(said.some(words => /^General, voice channel, 1 person/.test(words)), said.join(" | "));
  }));
}

test("Tab stops once in the channel list, on the open channel, and the arrows move from there", () => onLayout("desktop", async page => {
  assert.deepEqual(await stops(page, CHANNELS), ["welcome"]);
  await focusStop(page, CHANNELS);
  await page.keyboard.press("ArrowDown");
  assert.equal(await focused(page), "rust-help");
  assert.deepEqual(await stops(page, CHANNELS), ["rust-help"]);
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => document.activeElement.className), "channel-gear");
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => state.currentChannel.name.includes("rust-help"));
}));

test("the open channel and the open settings tab still show the ring", () => onLayout("desktop", async page => {
  const ring = node => page.evaluate(at => {
    const found = document.querySelector(at);
    (found.matches("[data-reach], button, [tabindex]") ? found : found.querySelector("[data-reach]")).focus({ focusVisible: true });
    return getComputedStyle(found).outlineStyle + getComputedStyle(found).outlineWidth;
  }, node);
  await page.keyboard.press("Tab");
  assert.equal(await ring("#channel-list .channel.active"), "solid2px");
  await page.evaluate(() => openUserSettings("appearance"));
  assert.equal(await ring("#user-settings .settings-tab.active"), "solid2px");
}));

test("the focused row keeps focus when the list is drawn again", () => onLayout("desktop", async page => {
  await focusStop(page, CHANNELS);
  await page.keyboard.press("ArrowDown");
  await page.evaluate(() => renderChannels());
  assert.equal(await focused(page), "rust-help");
  await page.keyboard.press("Home");
  await page.keyboard.press("Enter");
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("aria-expanded")), "false");
  await page.keyboard.press("Space");
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("aria-expanded")), "true");
}));

test("drawing a list never takes focus from somewhere else", () => onLayout("desktop", async page => {
  await page.evaluate(() => $("message-input").focus());
  await page.evaluate(() => { renderChannels(); renderMembers(); });
  assert.equal(await page.evaluate(() => document.activeElement.id), "message-input");
}));

test("Space after a mouse click does not press the row again", () => onLayout("desktop", async page => {
  await page.evaluate(() => {
    window.presses = 0;
    document.querySelector("#channel-list .voice-user[data-reach]").addEventListener("click", () => { window.presses += 1; }, true);
  });
  await page.locator("#channel-list .voice-user[data-reach]").first().click();
  await page.keyboard.press("Space");
  assert.equal(await page.evaluate(() => window.presses), 1);
}));
