import test from "node:test";
import assert from "node:assert/strict";
import { withBrowser, openLayout, settle, LAYOUTS } from "./sweep.mjs";

const GRIPS = [
  { id: "stage-grip", name: "the bar under a watched stream", along: "y", open: page => page.evaluate(async () => { await watchScreen("u-ana", "Ana"); }) },
  { id: "sidebar-resize", name: "the channel list's edge", along: "x", open: async () => {} },
];

function labelState(page, id) {
  return page.evaluate(id => ({
    label: Boolean(document.querySelector(".studio-label.is-on")),
    title: document.getElementById(id).getAttribute("title"),
  }), id);
}

for (const grip of GRIPS) {
  test(`dragging ${grip.name} shows no tooltip until the drag ends`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, LAYOUTS.desktop);
      await grip.open(page);
      await settle(page, 300);
      const box = await page.locator(`#${grip.id}`).boundingBox();
      const x = box.x + box.width / 2;
      const y = box.y + box.height / 2;
      await page.mouse.move(x, y);
      await settle(page, 700);
      const title = (await labelState(page, grip.id)).title;
      await page.mouse.down();
      const [dx, dy] = grip.along === "x" ? [40, 0] : [0, 60];
      await page.mouse.move(x + dx, y + dy, { steps: 6 });
      await settle(page, 900);
      assert.deepEqual(await labelState(page, grip.id), { label: false, title: null }, "neither our label nor the system tooltip shows mid-drag");
      await page.mouse.up();
      await settle(page);
      const after = await labelState(page, grip.id);
      assert.equal(after.label, false);
      assert.ok(after.title, "the tooltip text comes back once the drag ends");
      assert.ok(title === null || title === after.title, `${title} -> ${after.title}`);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
