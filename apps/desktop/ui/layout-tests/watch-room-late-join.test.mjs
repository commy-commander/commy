import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

const FILM = { id: "room-late-run", kind: { watch: { source: { link: { url: "https://cdn.example.com/paper-comets.mp4" } } } }, starter: "m1" };

async function enterWatchRoom(browser, url, layout, running) {
  const page = await openLayout(browser, url, layout, "moviechannel");
  await page.evaluate(async activity => {
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    const room = home.channels.find(channel => channel.name === "Movie Night");
    room.activity_channel = { kind: "watch", plex: null, autoplay_off: false };
    room.voice_user_ids = ["m1"];
    room.voice_users = ["Ferris"];
    if (activity) room.activity = { ...activity, started_at: Date.now() - 60000 };
    await selectServer(home.id);
    const view = state.currentServer.channels.find(channel => channel.name === "Movie Night");
    await selectChannel(view);
    await toggleVoice(view);
    await refreshCurrentServer();
  }, running);
  await settle(page, 600);
  return page;
}

const seen = page => page.evaluate(() => {
  const shown = id => {
    const node = document.getElementById(id);
    return Boolean(node) && node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.classList.contains("hidden");
  };
  return {
    run: activityUi.run ? activityUi.run.id : null,
    idle: shown("activity-idle"),
    joined: Boolean(activityUi.run) && isParticipant(activityUi.run, activityMe()),
    player: shown("activity-panel") && !document.getElementById("activity-panel").classList.contains("mini"),
  };
});

for (const name of ["iphone", "android", "desktop"]) {
  test(`on ${name} someone who walks into a Watch room with a link already playing sees it, not Nothing is playing`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await enterWatchRoom(browser, url, LAYOUTS[name], FILM);
      const arrived = await seen(page);
      assert.equal(arrived.run, FILM.id);
      assert.equal(arrived.idle, false, "the empty room words are gone");
      assert.equal(arrived.player, true, "the player is open");
      assert.equal(arrived.joined, true, "and a Watch room seats them in it");
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("on a phone the watch the starter hands over after you walk in replaces Nothing is playing", async () => {
  await withBrowser(async (browser, url) => {
    const page = await enterWatchRoom(browser, url, LAYOUTS.iphone, null);
    const before = await seen(page);
    assert.equal(before.run, null);
    assert.equal(before.idle, true, "an empty Watch room says nothing is playing");
    await page.evaluate(activity => {
      const home = mock.servers[state.voiceServer.id];
      const room = home.channels.find(channel => channel.name === "Movie Night");
      room.activity = { ...activity, started_at: Date.now() - 60000 };
      onActivitySet({ server: home.id, channel: room.id, by: "m1", activity: room.activity });
    }, FILM);
    await settle(page, 600);
    const after = await seen(page);
    assert.equal(after.run, FILM.id);
    assert.equal(after.idle, false);
    assert.equal(after.player, true);
    assert.equal(after.joined, true);
    await page.evaluate(activity => {
      const home = mock.servers[state.voiceServer.id];
      const room = home.channels.find(channel => channel.name === "Movie Night");
      onActivitySet({ server: home.id, channel: room.id, by: "m1", activity: room.activity });
    }, FILM);
    await settle(page, 300);
    assert.equal((await seen(page)).run, FILM.id, "hearing it a second time changes nothing");
    assert.deepEqual(page.uiErrors, []);
  });
});
