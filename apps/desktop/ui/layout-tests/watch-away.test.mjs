import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

const CLIP_URL = "https://media.example/clip.webm";

async function openWithTheTvAsScreen(browser, url, layout) {
  const page = await openLayout(browser, url, layout, "moviechannel");
  const asked = [];
  await page.route("https://media.example/**", route => {
    asked.push(route.request().url());
    return route.fulfill({ status: 404, body: "" });
  });
  page.mediaAsked = asked;
  await page.evaluate(async link => {
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    home.channels.find(channel => channel.name === "Movie Night").activity_channel = { kind: "watch", plex: null, autoplay_off: false };
    await selectServer(home.id);
    const room = state.currentServer.channels.find(channel => channel.name === "Movie Night");
    await selectChannel(room);
    await toggleVoice(room);
    mock.screenElsewhere = true;
    await refreshCurrentServer();
    await startActivity(makeActivity("watch", activityMe(), Date.now(), crypto.randomUUID(), watchLinkSource(link)));
    document.getElementById("toast").classList.add("hidden");
  }, CLIP_URL);
  await page.waitForFunction(() => !document.getElementById("watch-away").classList.contains("hidden"));
  await settle(page, 400);
  return page;
}

const awayKeys = page => page.evaluate(() => {
  const screen = document.getElementById("activity-screen").getBoundingClientRect();
  return [...document.querySelectorAll("#watch-away button")].filter(key => key.getClientRects().length > 0).map(key => {
    const box = key.getBoundingClientRect();
    const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    return { id: key.id, height: Math.round(box.height), inScreen: box.left >= screen.left - 1 && box.right <= screen.right + 1 && box.top >= screen.top - 1 && box.bottom <= screen.bottom + 1, onTop: Boolean(top) && (top === key || key.contains(top)) };
  });
});

for (const name of ["desktop", "narrowDesktop", "iphone", "android"]) {
  test(`on ${name} the phone shows a remote instead of playing the movie while the TV is the screen`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openWithTheTvAsScreen(browser, url, LAYOUTS[name]);
      const now = await page.evaluate(() => ({
        loaded: activityVideoLoaded(document.getElementById("activity-video")),
        drawn: document.getElementById("activity-screen").classList.contains("drawn"),
        keeps: keepsQueue(activityUi.run),
        title: document.getElementById("watch-away-title").textContent,
        spill: document.documentElement.scrollWidth - window.innerWidth,
      }));
      assert.equal(now.loaded, false, "the phone must not play the movie too");
      assert.deepEqual(page.mediaAsked, []);
      assert.equal(now.drawn, false, "the player keys are for the device that plays");
      assert.equal(now.keeps, false, "the TV keeps Up next while it is the screen");
      assert.equal(now.title, "Playing on your Apple TV");
      assert.ok(now.spill <= 0, `the page spills ${now.spill}px sideways`);
      const keys = await awayKeys(page);
      assert.deepEqual(keys.map(key => key.id), ["watch-away-play", "watch-away-next", "watch-away-here"]);
      for (const key of keys) {
        assert.ok(key.height >= 44, `${key.id} is ${key.height}px tall`);
        assert.ok(key.inScreen, `${key.id} leaves the screen area`);
        assert.ok(key.onTop, `${key.id} is covered`);
      }
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("pause on the remote is for everyone, and Watch here brings the movie back to the phone", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWithTheTvAsScreen(browser, url, LAYOUTS.iphone);
    await page.evaluate(() => { mock.inputsSent = []; });
    await page.locator("#watch-away-play").tap();
    await settle(page, 300);
    const played = await page.evaluate(() => ({
      playing: activityUi.run.playback.playing,
      label: document.getElementById("watch-away-play").getAttribute("aria-label"),
      inputs: mock.inputsSent.map(args => Object.keys(args.input)[0]),
      seqAboveClock: mock.inputsSent.every(args => args.seq >= Date.now() - 60e3),
    }));
    assert.equal(played.playing, true);
    assert.equal(played.label, "Pause for everyone");
    assert.deepEqual(played.inputs, ["playback"]);
    assert.ok(played.seqAboveClock, "input numbers start from the clock so two devices of one account stay in order");

    await page.locator("#watch-away-here").tap();
    await page.evaluate(() => refreshCurrentServer());
    await page.waitForFunction(() => document.getElementById("watch-away").classList.contains("hidden"));
    const back = await page.evaluate(() => ({ keeps: keepsQueue(activityUi.run), src: document.getElementById("activity-video").getAttribute("src") }));
    assert.equal(back.keeps, true);
    assert.equal(back.src, "https://media.example/clip.webm");
    assert.deepEqual(page.uiErrors, []);
  });
});

test("the starter's phone answers its own TV's join with where the movie is, so the TV starts in the right place", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWithTheTvAsScreen(browser, url, LAYOUTS.desktop);
    const answers = await page.evaluate(async () => {
      const run = activityUi.run;
      run.playback = { playing: true, position: 600, at: Date.now() };
      mock.inputsSent = [];
      const theirs = Date.now() + 5000;
      onActivityInput({ server: state.voiceServer.id, channel: state.voiceChannelId, seq: theirs, by: activityMe(), input: "join" });
      await new Promise(done => setTimeout(done, 50));
      return { kinds: mock.inputsSent.map(args => (typeof args.input === "string" ? args.input : Object.keys(args.input)[0])), seqFollows: mock.inputsSent.every(args => args.seq > theirs) };
    });
    assert.deepEqual(answers.kinds, ["sync"]);
    assert.ok(answers.seqFollows, "the phone stays above the numbers its TV used");
    assert.deepEqual(page.uiErrors, []);
  });
});
