import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { joinVoiceRoom, settle } from "./sweep.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { acrossFold, offScreen, tapTargets, textUnderControls } from "./ux-bench/screen-checks.mjs";

async function onLayout(name, run) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openOn(browser, ui.url, LAYOUTS[name]);
    await page.evaluate(async () => {
      const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
      server.needs_rules = false;
      await selectServer(server.id);
      hideModals();
    });
    await settle(page, 300);
    await run(page, LAYOUTS[name]);
  } finally {
    await browser.close();
    await ui.close();
  }
}

test("on a 720 px tall screen the server menu still fits once its rows load", async () => {
  await onLayout("duo", async page => {
    await page.evaluate(() => openServerMenu(state.currentServer, 60, 180));
    await settle(page, 400);
    assert.deepEqual(await offScreen(page), []);
  });
});

test("on the unfolded Duo, dialogs, toasts and the member card stay on one side of the fold", async () => {
  await onLayout("duo", async (page, layout) => {
    await page.evaluate(() => document.getElementById("invite-btn").click());
    await settle(page, 400);
    assert.deepEqual(await acrossFold(page, layout.hinge), [], "Invite People");
    await page.evaluate(() => { hideModals(); toast("ferris started Tic-tac-toe. Click to join."); });
    await settle(page, 300);
    assert.deepEqual(await acrossFold(page, layout.hinge), [], "toast");
    await page.evaluate(() => {
      document.querySelectorAll(".toast").forEach(node => node.remove());
      openMemberCard(fullMember(state.currentServer.members.find(member => member.id === "m1")), { getBoundingClientRect: () => ({ left: 200, top: 200, right: 240, bottom: 240, width: 40, height: 40 }) });
    });
    await settle(page, 400);
    assert.deepEqual(await acrossFold(page, layout.hinge), [], "member card");
  });
});

test("on the unfolded Duo the message request card keeps Block off its words", async () => {
  await onLayout("duo", async page => {
    await page.evaluate(() => document.getElementById("home-btn").click());
    await settle(page, 500);
    assert.ok(await page.evaluate(() => !document.getElementById("dm-request-bar").classList.contains("hidden")), "the message request card did not show");
    const under = (await textUnderControls(page)).filter(found => /Block/.test(found.what));
    assert.deepEqual(under, []);
  });
});

for (const name of ["iphone", "android"]) {
  test(`on ${name} the voice room's Voice options key is not under your picture`, async () => {
    await onLayout(name, async (page, layout) => {
      await page.evaluate(async () => {
        await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
        hideModals();
      });
      await joinVoiceRoom(page);
      await page.locator("#pt-room-chip").tap();
      await settle(page, 500);
      const missed = (await tapTargets(page, layout.minTarget)).filter(found => found.kind === "wrong-target" && /Voice options/.test(found.what));
      assert.deepEqual(missed, []);
    });
  });
}
