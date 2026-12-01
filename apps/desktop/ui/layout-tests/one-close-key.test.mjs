import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout } from "./sweep.mjs";

async function closeKeysPerWindow(page) {
  return page.evaluate(async () => {
    const label = t("settings.close");
    const shownCloseKeys = modal => [...modal.querySelectorAll("button")].filter(button => {
      const box = button.getBoundingClientRect();
      const iconOnly = button.querySelector("svg") && !button.textContent.trim();
      const named = (button.title || button.getAttribute("aria-label") || "") === label;
      return box.width > 0 && box.height > 0 && getComputedStyle(button).visibility !== "hidden" && iconOnly && named;
    }).length;
    const counts = {};
    for (const modal of document.querySelectorAll("#modal-backdrop > .modal")) {
      hideModals();
      showModal(modal.id);
      await new Promise(done => setTimeout(done, 60));
      counts[modal.id] = shownCloseKeys(modal);
    }
    hideModals();
    return counts;
  });
}

test("every window shows at most one close key", async () => {
  await withBrowser(async (browser, url) => {
    for (const [name, layout] of Object.entries(LAYOUTS)) {
      const page = await openLayout(browser, url, layout);
      await openRustHangout(page);
      const counts = await closeKeysPerWindow(page);
      assert.ok(Object.keys(counts).length > 40, name);
      const doubled = Object.entries(counts).filter(([, count]) => count > 1).map(([id]) => id);
      assert.deepEqual(doubled, [], name);
      assert.deepEqual(page.uiErrors, [], name);
      await page.context().close();
    }
  });
});

test("the emoji.gg window keeps its own close key and no round one on a computer", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openRustHangout(page);
    const keys = await page.evaluate(async () => {
      showModal("modal-catalog");
      await new Promise(done => setTimeout(done, 60));
      const modal = document.getElementById("modal-catalog");
      const shown = node => Boolean(node) && node.getBoundingClientRect().width > 0;
      return { own: shown(document.getElementById("catalog-close")), round: shown(modal.querySelector(":scope > .modal-close")) };
    });
    assert.deepEqual(keys, { own: true, round: false });
    await page.context().close();
  });
});
