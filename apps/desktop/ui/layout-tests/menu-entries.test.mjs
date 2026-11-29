import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, menuEntries, repeatedEntries, sameEntryKey } from "./sweep.mjs";

const MENUS = {
  "server menu": ["server-menu", () => openServerMenu(state.currentServer, 80, 80)],
  "text channel menu": ["channel-menu", () => openChannelMenu(state.currentServer.channels.find(c => c.kind === "text"), 80, 80)],
  "voice channel menu": ["channel-menu", () => openChannelMenu(state.currentServer.channels.find(c => c.kind === "voice"), 80, 80)],
  "member menu": ["member-menu", () => openMemberMenu(state.currentServer.members.find(m => m.id === "m2"), 80, 80)],
  "message menu": ["msg-menu", () => {
    const msg = [...document.querySelectorAll(".msg")].find(node => node.querySelector(":scope > .msg-actions"));
    const bar = msg.querySelector(":scope > .msg-actions");
    openMessageMenu(messageOfActions.get(bar), msg, null, actionsOfBar.get(bar));
  }],
};

test("entry keys treat a settings entry and its short form as the same entry", () => {
  assert.equal(sameEntryKey("Notifications"), sameEntryKey("Notification Settings"));
  assert.equal(sameEntryKey("Edit Channel"), sameEntryKey("Channel Settings"));
  assert.notEqual(sameEntryKey("Mute"), sameEntryKey("Server Mute"));
  assert.notEqual(sameEntryKey("Only @mentions"), sameEntryKey("All messages"));
  assert.deepEqual(repeatedEntries(["Mark As Read", "Notifications", "Invite People", "Notification Settings"]), [["Notifications", "Notification Settings"]]);
});

for (const [layoutName, layout] of Object.entries(LAYOUTS)) {
  test(`every menu on ${layoutName} lists each entry once`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, layout);
      await openRustHangout(page);
      for (const [menuName, [menuId, open]] of Object.entries(MENUS)) {
        const entries = await menuEntries(page, menuId, open);
        assert.ok(entries && entries.length > 0, `${menuName} did not open on ${layoutName}`);
        assert.deepEqual(repeatedEntries(entries), [], `${menuName} on ${layoutName} repeats an entry: ${entries.join(" | ")}`);
        await page.evaluate(() => closeFloating());
      }
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
