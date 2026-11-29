import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, giveEveryoneLongNames, spillingText, joinVoiceRoom, settle } from "./sweep.mjs";

const SCREENS = {
  "server view": async () => {},
  "server settings members": async page => {
    await page.evaluate(() => openServerSettings());
    await settle(page, 300);
    await page.evaluate(() => document.getElementById("tab-members").click());
  },
  "server settings roles": async page => {
    await page.evaluate(() => openServerSettings());
    await settle(page, 300);
    await page.evaluate(() => document.getElementById("tab-roles").click());
  },
  "member card": async page => {
    await page.evaluate(() => openMemberCard(fullMember(state.currentServer.members.find(member => member.id === "m1")), { getBoundingClientRect: () => ({ left: 200, top: 200 }) }));
  },
  "voice room": joinVoiceRoom,
  "messages": async (page, layout) => {
    if (layout.phone) await page.evaluate(() => document.querySelector(".hzn-tabs .tab[data-tab=messages]").click());
    else await page.evaluate(() => document.getElementById("home-btn").click());
  },
};

test("long names fill each name to the longest the app accepts", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openRustHangout(page);
    await giveEveryoneLongNames(page);
    const lengths = await page.evaluate(() => {
      const bytes = text => new TextEncoder().encode(text).length;
      const server = state.currentServer;
      return { server: bytes(server.name), member: bytes(server.members.find(member => member.id === "m1").name), channel: bytes(server.channels[0].name) };
    });
    assert.ok(lengths.server > 90 && lengths.server <= 100, JSON.stringify(lengths));
    assert.ok(lengths.member > 56 && lengths.member <= 64, JSON.stringify(lengths));
    assert.ok(lengths.channel > 40 && lengths.channel <= 50, JSON.stringify(lengths));
  });
});

for (const [layoutName, layout] of Object.entries(LAYOUTS)) {
  test(`with the longest names nothing runs under a key or off the screen on ${layoutName}`, async () => {
    await withBrowser(async (browser, url) => {
      const problems = [];
      for (const [screen, open] of Object.entries(SCREENS)) {
        const page = await openLayout(browser, url, layout);
        await openRustHangout(page);
        await giveEveryoneLongNames(page);
        await open(page, layout);
        await settle(page, 500);
        for (const found of await spillingText(page)) problems.push(`${screen}: "${found.text}" (${found.at}) runs under ${found.under}`);
        assert.deepEqual(page.uiErrors, [], `${screen} on ${layoutName}`);
        await page.context().close();
      }
      assert.deepEqual(problems, []);
    });
  });
}
