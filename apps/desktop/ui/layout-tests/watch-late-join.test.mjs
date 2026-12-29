import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

const RUNNING = { id: "late-join-run", media: { provider: "plex", library: "mockplexserver", item: "101", title: "Test clip" }, starter: "m1" };

async function openRoom(browser, url, layout, running) {
  const page = await openLayout(browser, url, layout, "moviechannel");
  await page.evaluate(async watch => {
    mock.plexSignedIn = true;
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    const room = home.channels.find(channel => channel.name === "Movie Night");
    delete room.activity_channel;
    room.voice_user_ids = ["m1"];
    room.voice_users = ["Ferris"];
    if (watch) room.media_watch = { ...watch, started_at: Date.now() - 60000 };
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
    return Boolean(node) && node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden";
  };
  return {
    run: activityUi.run ? activityUi.run.id : null,
    joined: Boolean(activityUi.run) && isParticipant(activityUi.run, activityMe()),
    player: shown("activity-panel") && !document.getElementById("activity-panel").classList.contains("mini"),
    title: document.getElementById("watch-title") ? document.getElementById("watch-title").textContent : "",
    joinKey: shown("watch-join") || shown("activity-join"),
    roomCard: shown("pt-room-run"),
    roomCardWords: shown("pt-room-run") ? document.getElementById("pt-room-run").textContent : "",
    toast: document.getElementById("toast").classList.contains("hidden") ? "" : document.getElementById("toast").textContent,
  };
});

for (const name of ["iphone", "android", "desktop"]) {
  test(`on ${name} someone who enters a room where a video is already running sees it with a Join key`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openRoom(browser, url, LAYOUTS[name], RUNNING);
      const arrived = await seen(page);
      assert.equal(arrived.run, RUNNING.id);
      assert.equal(arrived.player, true, "the player is open without waiting for a pop-up");
      assert.equal(arrived.joinKey, true, "with a Join key");
      assert.equal(arrived.joined, false, "and nothing plays until they join");
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

const upNext = page => page.evaluate(() => [...document.querySelectorAll("#activity-queue-list .activity-queue-thumb")].map(thumb => {
  const picture = thumb.querySelector("img");
  return picture ? picture.getAttribute("src") : "";
}));

const starterQueues = (page, titles, seq = 50) => page.evaluate(([titles, seq]) => {
  const items = titles.map(([item, title], at) => ({ slot: at + 1, source: watchPlexSource("mockplexserver", item, title), title, by: "m1" }));
  onActivityInput({ server: activityServerId(), channel: state.voiceChannelId, by: "m1", seq, input: { queue: queueChangeToWire(queueLineupChange({ items }).queue) } });
}, [titles, seq]);

for (const name of ["iphone", "desktop"]) {
  test(`on ${name} someone who joins a video already running sees the real picture of each Plex title in Up next`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openRoom(browser, url, LAYOUTS[name], RUNNING);
      await starterQueues(page, [["4512", "Night Train"], ["4514", "The Long Field"]]);
      await settle(page, 400);
      assert.deepEqual(await upNext(page), ["", ""], "nothing is fetched from Plex before they join");
      await page.evaluate(() => sendActivityInput("join"));
      await settle(page, 800);
      const pictures = await upNext(page);
      assert.equal(pictures.length, 2);
      assert.ok(pictures.every(src => src.startsWith("data:image/")), `each queued title shows its own picture: ${JSON.stringify(pictures.map(src => src.slice(0, 24)))}`);
      assert.notEqual(pictures[0], pictures[1]);
      const wide = await page.evaluate(() => mockPlexBrowse({ at: "item", key: "4512" }).items[0].banner);
      assert.equal(pictures[0], wide, "a film uses its wide picture in the wide slot, not its upright poster");
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

const arrival = page => page.evaluate(() => {
  const picture = document.querySelector("#activity-queue-list .activity-queue-thumb img");
  if (!picture) return null;
  const box = picture.getBoundingClientRect();
  const slot = picture.parentElement.getBoundingClientRect();
  return { arriving: picture.classList.contains("arriving"), motion: getComputedStyle(picture).animationName, fills: Math.abs(box.width - slot.width) < 1 && Math.abs(box.height - slot.height) < 1 };
});

test("a picture that arrives after the row was drawn fades in over the film picture, and cuts in when motion is reduced", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openRoom(browser, url, LAYOUTS.iphone, RUNNING);
    await page.evaluate(() => sendActivityInput("join"));
    await settle(page, 400);
    await starterQueues(page, [["4512", "Night Train"]]);
    await settle(page, 300);
    const moving = await arrival(page);
    assert.deepEqual(moving, { arriving: true, motion: "queue-picture-in", fills: true });
    await page.evaluate(() => {
      queuedPlexPictures.clear();
      document.documentElement.setAttribute("data-reduced-motion", "");
    });
    await starterQueues(page, [["4514", "The Long Field"]], 51);
    await settle(page, 300);
    const still = await arrival(page);
    assert.deepEqual(still, { arriving: true, motion: "none", fills: true });
    assert.deepEqual(page.uiErrors, []);
  });
});

test("someone who joins without Plex connected keeps the plain picture in Up next", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openRoom(browser, url, LAYOUTS.desktop, RUNNING);
    await page.evaluate(() => { mock.plexSignedIn = false; });
    await starterQueues(page, [["4512", "Night Train"]]);
    await page.evaluate(() => sendActivityInput("join"));
    await settle(page, 800);
    assert.deepEqual(await upNext(page), [""]);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("on a phone the room keeps a card for the running video after the player is put away, and it opens the player again", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openRoom(browser, url, LAYOUTS.iphone, RUNNING);
    await page.evaluate(() => document.getElementById("watch-shrink").click());
    await settle(page, 600);
    const away = await seen(page);
    assert.equal(away.player, false);
    assert.equal(away.roomCard, true, "the room shows what is running");
    assert.match(away.roomCardWords, /Test clip/);
    assert.match(away.roomCardWords, /Join/);
    await page.evaluate(() => {
      const box = document.getElementById("pt-room-run").getBoundingClientRect();
      window.lateJoinCard = { width: box.width, height: box.height, right: box.right };
    });
    const card = await page.evaluate(() => window.lateJoinCard);
    assert.ok(card.height >= 44 && card.right <= LAYOUTS.iphone.viewport.width, `the card is thumb sized and on screen: ${JSON.stringify(card)}`);
    await page.tap("#pt-room-run");
    await settle(page, 600);
    const back = await seen(page);
    assert.equal(back.player, true, "tapping the card opens the player");
    assert.equal(back.joined, true, "and joins");
    assert.equal(back.roomCard, false);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a video that starts while you are already in the room still asks before it opens", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openRoom(browser, url, LAYOUTS.iphone, null);
    await page.evaluate(() => backToRoom());
    await settle(page, 400);
    const before = await seen(page);
    assert.equal(before.run, null);
    assert.equal(before.roomCard, false);
    await page.evaluate(async watch => {
      const home = mock.servers[state.voiceServer.id];
      home.channels.find(channel => channel.name === "Movie Night").media_watch = { ...watch, started_at: Date.now() };
      await refreshCurrentServer();
    }, RUNNING);
    await settle(page, 400);
    const asked = await seen(page);
    assert.equal(asked.run, RUNNING.id);
    assert.equal(asked.player, false, "the player does not open over what they were doing");
    assert.match(asked.toast, /Tap to join/);
    assert.equal(asked.roomCard, true, "and the room keeps the way in after the pop-up is gone");
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a game that is already running in the room still asks, and the room keeps a card for it", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.iphone);
    await page.evaluate(async () => {
      const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.activity && channel.activity.kind === "tic_tac_toe"));
      home.needs_rules = false;
      await selectServer(home.id);
      const room = state.currentServer.channels.find(channel => channel.activity);
      await selectChannel(room);
      await toggleVoice(room);
      await refreshCurrentServer();
    });
    await settle(page, 600);
    const arrived = await seen(page);
    assert.equal(arrived.run, "mock-tic-tac-toe");
    assert.equal(arrived.player, false, "a game does not open over the room");
    assert.match(arrived.toast, /Tap to join/);
    await page.evaluate(() => backToRoom());
    await settle(page, 400);
    assert.match((await seen(page)).roomCardWords, /Join/);
    assert.deepEqual(page.uiErrors, []);
  });
});
