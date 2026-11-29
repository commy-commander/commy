import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, joinVoiceRoom, voicePanelControls, phoneRoomReaches } from "./sweep.mjs";

const PHONES_REACH_ELSEWHERE = {
  "vp-disconnect": "the room's Leave key",
  "vp-more": "the room's own More key",
  "mute-caret": "the system sound route and the Speaker key",
  "deafen-caret": "the system sound route and the Speaker key",
  "camera-caret": "the phone's front and back camera switch",
  "vp-grid": "streams show as room tiles",
  "vp-room-key": "the room opens from the voice bar",
  "vp-invite": "the server menu",
};

const IPHONE_CANNOT = { "share-btn": "iOS gives apps no screen capture" };

for (const [phoneName, cannot] of [["iphone", IPHONE_CANNOT], ["android", {}]]) {
  test(`every voice control on desktop can be reached from the ${phoneName} voice room`, async () => {
    await withBrowser(async (browser, url) => {
      const desktop = await openLayout(browser, url, LAYOUTS.desktop);
      await openRustHangout(desktop);
      await joinVoiceRoom(desktop);
      const desktopControls = await voicePanelControls(desktop);
      assert.ok(desktopControls.includes("mute-btn"), `desktop voice panel did not show: ${desktopControls.join(", ")}`);

      const phone = await openLayout(browser, url, LAYOUTS[phoneName]);
      await openRustHangout(phone);
      await joinVoiceRoom(phone);
      const { reached } = await phoneRoomReaches(phone);
      const missing = desktopControls.filter(id => !reached.includes(id) && !PHONES_REACH_ELSEWHERE[id] && !cannot[id]);
      assert.deepEqual(missing, [], `the ${phoneName} voice room has no way to reach: ${missing.join(", ")}. Add it to the room keys or More menu, or list where phones reach it.`);
      assert.deepEqual(phone.uiErrors, []);
    });
  });
}
