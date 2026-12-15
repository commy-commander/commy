import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

async function tapCenter(page, selector) {
  const box = await page.locator(selector).boundingBox();
  await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
}

async function joinVoiceWithActivitiesOff(page, plain = false) {
  return page.evaluate(async plain => {
    mock.plainMember = plain;
    for (const server of Object.values(mock.servers)) server.needs_rules = false;
    for (const server of state.servers) rulesPrompted.add(server.id);
    const home = Object.values(mock.servers).find(server => !server.group && (server.channels || []).some(channel => channel.kind === "voice"));
    home.activities_enabled = false;
    await selectServer(home.id);
    const room = state.currentServer.channels.find(channel => channel.kind === "voice");
    await toggleVoice(room);
    if (activityUi.run) endActivityLocally(null);
    hideModals();
    document.getElementById("toast").classList.add("hidden");
    return home.id;
  }, plain);
}

async function openRoomActivities(page) {
  await page.evaluate(() => openSheet("pt-voice-open"));
  await settle(page, 600);
  await tapCenter(page, '[data-room-key="more"]:visible');
  await settle(page, 300);
  await page.waitForFunction(() => {
    const row = document.querySelector('[data-room-menu="activities"]');
    return row && !row.classList.contains("hidden") && row.getClientRects().length > 0;
  });
  await tapCenter(page, '[data-room-menu="activities"]');
  await page.waitForFunction(() => !document.getElementById("toast").classList.contains("hidden"));
}

async function tapNoticeAndWaitForPicker(page) {
  const notice = await page.evaluate(() => document.getElementById("toast").textContent);
  await tapCenter(page, "#toast");
  await page.waitForFunction(() => !document.getElementById("modal-activities").classList.contains("hidden"), null, { timeout: 5000 });
  return notice;
}

for (const away of ["another server", "Messages"]) {
  test(`the phone room's Activities notice turns Activities on for the voice server while ${away} is open`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, LAYOUTS.iphone);
      const voiceId = await joinVoiceWithActivitiesOff(page);
      await page.evaluate(async ({ voiceId, away }) => {
        if (away === "Messages") await enterDmMode(false);
        else await selectServer(Object.values(mock.servers).find(server => server.id !== voiceId && !server.group).id);
        renderVoicePanel();
      }, { voiceId, away });
      await openRoomActivities(page);
      const notice = await tapNoticeAndWaitForPicker(page);
      assert.match(notice, /Activities are off/);
      const after = await page.evaluate(id => ({ backend: mock.servers[id].activities_enabled, voice: state.voiceServer.activities_enabled }), voiceId);
      assert.deepEqual(after, { backend: true, voice: true });
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("the phone room's Activities notice opens the picker with the voice server open", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.iphone);
    const voiceId = await joinVoiceWithActivitiesOff(page);
    await openRoomActivities(page);
    await tapNoticeAndWaitForPicker(page);
    assert.equal(await page.evaluate(id => mock.servers[id].activities_enabled, voiceId), true);
  });
});

test("a member who can't manage the voice server gets no Activities row while another server is open", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.iphone);
    const voiceId = await joinVoiceWithActivitiesOff(page, true);
    assert.ok(await page.evaluate(() => Boolean(state.voiceChannelId)));
    await page.evaluate(async voiceId => {
      await selectServer(Object.values(mock.servers).find(server => server.id !== voiceId && !server.group).id);
      renderVoicePanel();
      openSheet("pt-voice-open");
    }, voiceId);
    await settle(page, 600);
    const shown = await page.evaluate(() => !document.getElementById("vp-activities").classList.contains("hidden"));
    assert.equal(shown, false);
  });
});

test("the phone room's Activities notice still turns Activities on when tapped 8 s after it shows", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.iphone);
    const voiceId = await joinVoiceWithActivitiesOff(page);
    await openRoomActivities(page);
    await settle(page, 8000);
    assert.equal(await page.evaluate(() => document.getElementById("toast").classList.contains("hidden")), false);
    await tapNoticeAndWaitForPicker(page);
    assert.equal(await page.evaluate(id => mock.servers[id].activities_enabled, voiceId), true);
  });
});
