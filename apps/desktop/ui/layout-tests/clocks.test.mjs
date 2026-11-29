import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, joinVoiceRoom, shownClocks, clockTexts, settle } from "./sweep.mjs";

const TICKS_WITHIN_MS = 2300;

for (const layoutName of ["desktop", "narrowDesktop", "iphone"]) {
  test(`every running clock on screen counts up in the ${layoutName} voice room`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, LAYOUTS[layoutName]);
      await openRustHangout(page);
      await joinVoiceRoom(page);
      const clocks = await shownClocks(page);
      await settle(page, TICKS_WITHIN_MS);
      const later = await clockTexts(page);
      const frozen = clocks.filter(clock => later[clock.probe] !== null && later[clock.probe] === clock.text);
      assert.deepEqual(frozen.map(clock => `${clock.where} stuck at ${clock.text}`), []);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
