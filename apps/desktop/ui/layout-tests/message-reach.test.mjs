import test, { before, after } from "node:test";
import assert from "node:assert/strict";
import { openReach, focused, focusStop, CHAT_LOG } from "./reach-page.mjs";

let reach;
const onLayout = (name, run) => reach.onLayout(name, run);

before(async () => {
  reach = await openReach();
});

after(() => reach.close());

test("a spoiler is not read out until it is opened, and Enter opens it", () => onLayout("desktop", async page => {
  const spoiler = page.locator("#messages .spoiler").first();
  assert.equal(await spoiler.getAttribute("aria-label"), "Click to reveal");
  await spoiler.focus();
  await page.keyboard.press("Enter");
  assert.equal(await spoiler.evaluate(node => node.classList.contains("revealed")), true);
  assert.equal(await spoiler.getAttribute("aria-label"), null);
}));

test("the chat is one stop for Tab, on the newest message, and the arrows read back from there", () => onLayout("desktop", async page => {
  const ids = await page.evaluate(() => [...document.querySelectorAll("#messages .msg[data-id]")].map(row => row.dataset.id));
  const stop = () => page.evaluate(() => [...document.querySelectorAll("#messages .msg[tabindex='0']")].map(row => row.dataset.id));
  assert.deepEqual(await stop(), [ids.at(-1)]);
  await focusStop(page, CHAT_LOG);
  await page.keyboard.press("ArrowUp");
  assert.deepEqual(await stop(), [ids.at(-2)]);
  assert.match(await focused(page), /^sleepy, .*free gifts/);
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => Boolean(document.activeElement.closest(".msg-actions"))), true);
}));

test("Enter on a message opens its actions, on desktop and on a phone", async () => {
  for (const [layout, menu] of [["desktop", ".pop-menu:not(.hidden), .ctx-menu:not(.hidden)"], ["iphone", "#pt-hold-rows"]]) {
    await onLayout(layout, async page => {
      if (layout === "iphone") await page.evaluate(() => phoneStep("open"));
      await page.waitForSelector(`${CHAT_LOG} .msg[tabindex="0"]`);
      await focusStop(page, CHAT_LOG);
      await page.keyboard.press("ArrowUp");
      await page.keyboard.press("Enter");
      await page.waitForSelector(menu);
    });
  }
});

test("a message keeps focus when the chat is drawn again, and its hidden words stay hidden", () => onLayout("desktop", async page => {
  await page.evaluate(() => document.querySelector("#messages .msg:has(.spoiler)").focus());
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowDown");
  const said = await focused(page);
  const hidden = await page.evaluate(() => document.querySelector("#messages .spoiler").textContent);
  assert.match(said, /Click to reveal/);
  assert.equal(said.includes(hidden), false);
  await page.evaluate(() => renderMessages(state.renderedMessages));
  assert.equal(await focused(page), said);
}));

test("the person who wrote a message can be opened with the keyboard", () => onLayout("desktop", async page => {
  await page.evaluate(() => document.querySelector("#messages .msg:has(.msg-author)").focus());
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowUp");
  for (let step = 0; step < 12 && !await page.evaluate(() => document.activeElement.matches(".msg-author")); step += 1) await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#member-card:not(.hidden)");
}));

test("a short notice is said aloud", () => onLayout("desktop", async page => {
  await page.evaluate(() => toast("Copied"));
  await page.waitForFunction(() => document.getElementById("said-aloud").textContent === "Copied");
}));

test("a message reached with the arrows keeps its action bar clear of the header", () => onLayout("desktop", async page => {
  await focusStop(page, CHAT_LOG);
  await page.keyboard.press("Home");
  for (let i = 0; i < 2; i += 1) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowUp");
  const gap = await page.evaluate(() => document.activeElement.querySelector(".msg-actions").getBoundingClientRect().top - document.querySelector("#messages").getBoundingClientRect().top);
  assert.ok(gap >= 0, `the bar is ${-gap} px under the header`);
}));
