import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { openReach } from "./reach-page.mjs";

let onLayout;
let close;

before(async () => {
  ({ onLayout, close } = await openReach());
});

after(() => close());

const edit = async page => {
  await page.evaluate(() => {
    if (studioSlim()) setPhonePane("chat");
    startEditMessage(state.renderedMessages.filter(isOwnMessage).at(-1).id);
  });
  await page.waitForSelector(".msg-editor button", { state: "visible" });
};
const keys = page => page.evaluate(() => [...document.querySelectorAll(".msg-editor button")].map(node => ({ words: node.textContent, height: node.getBoundingClientRect().height })));

for (const layout of ["iphone", "ipad", "android"]) {
  test(`editing a message on ${layout} has Cancel and Save keys and names no keyboard keys`, () => onLayout(layout, async page => {
    await edit(page);
    const shown = await keys(page);
    assert.deepEqual(shown.map(key => key.words), ["Cancel", "Save"]);
    for (const key of shown) assert.ok(key.height >= 44, `${key.words} is ${key.height} px`);
    assert.doesNotMatch(await page.textContent(".msg-editor-hint"), /escape|enter/i);
  }));
}

test("on desktop Tab reaches cancel and save, and Escape there leaves the editor", () => onLayout("desktop", async page => {
  await edit(page);
  const here = () => page.evaluate(() => document.activeElement.textContent);
  await page.keyboard.press("Tab");
  assert.equal(await here(), "cancel");
  await page.keyboard.press("Tab");
  assert.equal(await here(), "save");
  await page.keyboard.press("Escape");
  await page.waitForSelector(".msg-editor", { state: "detached" });
  assert.equal(await page.evaluate(() => document.activeElement.closest(".msg") !== null), true);
}));

test("the box shows the whole message and stays in view with the keyboard up", () => onLayout("iphone", async page => {
  await page.evaluate(() => setPhonePane("chat"));
  await page.waitForTimeout(600);
  await edit(page);
  await page.waitForTimeout(700);
  const seen = await page.evaluate(() => {
    const box = document.querySelector(".msg-editor textarea");
    const editor = document.querySelector(".msg-editor").getBoundingClientRect();
    const log = document.querySelector("#messages").getBoundingClientRect();
    return { hidden: box.scrollHeight - box.clientHeight, up: document.documentElement.classList.contains("keyboard-up"), above: log.top - editor.top, below: editor.bottom - log.bottom };
  });
  assert.equal(seen.up, true);
  assert.ok(seen.hidden <= 1, `${seen.hidden} px of the message is hidden`);
  assert.ok(seen.above <= 1 && seen.below <= 1, JSON.stringify(seen));
}));
