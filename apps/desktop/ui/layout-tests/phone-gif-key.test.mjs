import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, settle } from "./sweep.mjs";

async function openPhoneChat(page) {
  await openRustHangout(page);
  await page.evaluate(() => {
    setPhonePane("chat");
    document.getElementById("gif-btn").classList.remove("hidden");
  });
  await settle(page, 400);
}

function gifKeyDrawing(page) {
  return page.evaluate(() => {
    const icon = document.querySelector("#gif-btn > .pt-fk svg[data-icon='gif']");
    const box = icon ? icon.getBoundingClientRect() : null;
    return { icon: Boolean(icon), width: box ? Math.round(box.width) : 0, height: box ? Math.round(box.height) : 0 };
  });
}

for (const phoneName of ["iphone", "android"]) {
  test(`the ${phoneName} composer GIF key keeps its icon when the phone switches between light and dark`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, LAYOUTS[phoneName]);
      await openPhoneChat(page);
      assert.deepEqual(await gifKeyDrawing(page), { icon: true, width: 20, height: 20 });

      for (const colorScheme of ["light", "dark"]) {
        await page.emulateMedia({ colorScheme });
        await settle(page);
        assert.deepEqual(await gifKeyDrawing(page), { icon: true, width: 20, height: 20 }, `GIF key lost its icon after the phone turned ${colorScheme}`);
      }
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
