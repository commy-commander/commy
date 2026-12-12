import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

const PHONES = [
  ["an iPhone", "?mobile&ios", "iPhone 13", "pans"],
  ["an Android phone", "?mobile&android", "Pixel 7", "shrinks"],
];

const DIALOGS = [
  ["Delete Server", "modal-delete-server", "delete-server-input", () => openDeleteServer(state.currentServer)],
  ["Transfer Ownership", "modal-transfer-owner", "transfer-owner-input", () => openTransferOwner({ ...state.currentServer, owner: state.user.id })],
];

async function openPhone(ui, query, device) {
  const browser = await chromium.launch();
  const context = await browser.newContext({ ...devices[device] });
  const page = await context.newPage();
  await page.goto(`${ui.url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && state.currentServer && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return { browser, page };
}

async function raiseKeyboard(page, style) {
  const full = page.viewportSize();
  const keyboard = Math.round(full.height * 0.45);
  if (style === "shrinks") await page.setViewportSize({ width: full.width, height: full.height - keyboard });
  await page.evaluate(([height, keyboard]) => {
    const root = document.documentElement;
    root.style.setProperty("--app-height", `${height - keyboard}px`);
    root.style.setProperty("--keyboard-height", `${keyboard}px`);
    root.classList.add("keyboard-up");
    revealTypingField();
  }, [full.height, keyboard]);
  await page.waitForTimeout(300);
  return full.height - keyboard;
}

function fieldInView(page, fieldId) {
  return page.evaluate(id => {
    const field = document.getElementById(id);
    const box = field.getBoundingClientRect();
    const covered = [[0.5, 0.5], [0.5, 0.95], [0.1, 0.5]].filter(([x, y]) => {
      const at = document.elementFromPoint(box.left + box.width * x, box.top + box.height * y);
      return !(at && field.contains(at));
    });
    return { top: box.top, bottom: box.bottom, height: box.height, covered: covered.length, focused: document.activeElement === field };
  }, fieldId);
}

for (const [phone, query, device, style] of PHONES) {
  for (const [name, modalId, fieldId, open] of DIALOGS) {
    test(`on ${phone} ${name} opens with the keyboard down`, async () => {
      const ui = await serveUi();
      const { browser, page } = await openPhone(ui, query, device);
      try {
        await page.evaluate(open);
        await page.waitForSelector(`#${modalId}:not(.hidden)`);
        const typing = await page.evaluate(() => document.activeElement && document.activeElement.matches(TYPING_FIELDS));
        assert.equal(typing, false, "no field takes focus by itself on a touch screen");
      } finally {
        await browser.close();
        await ui.close();
      }
    });

    test(`on ${phone} the ${name} field stays in view above the keyboard and its keys`, async () => {
      const ui = await serveUi();
      const { browser, page } = await openPhone(ui, query, device);
      try {
        await page.evaluate(open);
        await page.waitForSelector(`#${modalId}:not(.hidden)`);
        await page.tap(`#${fieldId}`);
        const visibleBottom = await raiseKeyboard(page, style);
        const seen = await fieldInView(page, fieldId);
        assert.ok(seen.focused, "the tapped field has focus");
        assert.ok(seen.height > 30, `the field is ${seen.height}px tall`);
        assert.ok(seen.bottom <= visibleBottom, `the field ends at ${seen.bottom}, the keyboard starts at ${visibleBottom}`);
        assert.equal(seen.covered, 0, "nothing sits on top of the field");
        await page.keyboard.type(await page.evaluate(() => state.currentServer.name));
        const enabled = await page.evaluate(id => !document.querySelector(`#${id} .modal-actions .btn-danger`).disabled, modalId);
        assert.ok(enabled, "typing the name arms the confirm key");
      } finally {
        await browser.close();
        await ui.close();
      }
    });
  }
}
