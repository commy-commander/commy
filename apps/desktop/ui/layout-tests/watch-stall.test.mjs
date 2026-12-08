import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

const CLIP_SECS = 2;
const HOLE_SECS = 1.2;
const MISSING_SECS = 4;
const CLIP_TYPE = 'video/webm; codecs="vp8"';

async function recordClip(page, seconds) {
  return page.evaluate(async ({ seconds, type }) => {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 180;
    const paint = canvas.getContext("2d");
    const recorder = new MediaRecorder(canvas.captureStream(30), { mimeType: type });
    const parts = [];
    recorder.ondataavailable = e => parts.push(e.data);
    recorder.start();
    const frames = Math.round(seconds * 30);
    for (let frame = 0; frame < frames; frame++) {
      paint.fillStyle = `hsl(${frame * 7}, 80%, 50%)`;
      paint.fillRect(0, 0, 320, 180);
      await new Promise(resolve => setTimeout(resolve, 33));
    }
    recorder.stop();
    await new Promise(resolve => (recorder.onstop = resolve));
    window.watchStallClip = new Uint8Array(await new Blob(parts).arrayBuffer());
  }, { seconds, type: CLIP_TYPE });
}

async function openWatch(browser, url, { gap, pieces }) {
  const page = await openLayout(browser, url, LAYOUTS.iphone, "moviechannel");
  await recordClip(page, CLIP_SECS);
  await page.evaluate(async ({ gap, pieces, type }) => {
    window.watchStallStream = ({ gap, pieces }) => {
      const source = new MediaSource();
      const ready = new Promise(resolve => source.addEventListener("sourceopen", async () => {
        const buffer = source.addSourceBuffer(type);
        window.watchStallAdd = async offset => {
          buffer.timestampOffset = offset;
          buffer.appendBuffer(window.watchStallClip);
          await new Promise(done => buffer.addEventListener("updateend", done, { once: true }));
          return buffer.buffered.end(buffer.buffered.length - 1);
        };
        window.watchStallGapAt = await window.watchStallAdd(0);
        let end = window.watchStallGapAt + gap;
        for (let piece = 1; piece < pieces; piece++) end = await window.watchStallAdd(end);
        resolve();
      }, { once: true }));
      return { ready, stream: { path: URL.createObjectURL(source), hls: false, session: "stall-test", audio: [], subtitles: [], video: "test clip" } };
    };
    const first = window.watchStallStream({ gap, pieces });
    window.watchStallReady = first.ready;
    mock.plexSignedIn = true;
    mock.plexStream = first.stream;
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    home.channels.find(channel => channel.name === "Movie Night").activity_channel = { kind: "watch", plex: null, autoplay_off: false };
    await selectServer(home.id);
    const room = state.currentServer.channels.find(channel => channel.name === "Movie Night");
    await selectChannel(room);
    await toggleVoice(room);
    await refreshCurrentServer();
    await startActivity(makeActivity("watch", activityMe(), Date.now(), crypto.randomUUID(), watchPlexSource("mockplexserver", "101", "Test clip")));
    document.getElementById("toast").classList.add("hidden");
    await window.watchStallReady;
  }, { gap, pieces, type: CLIP_TYPE });
  await page.waitForFunction(() => document.getElementById("activity-video").readyState >= 2);
  return page;
}

const player = page => page.evaluate(() => {
  const video = document.getElementById("activity-video");
  return { time: video.currentTime, paused: video.paused, playing: Boolean(activityUi.run && activityUi.run.playback.playing), loading: !document.getElementById("activity-video-wait").classList.contains("hidden") };
});

test("a video that says it is waiting but keeps playing is not paused for everyone", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatch(browser, url, { gap: 0, pieces: 4 });
    await page.evaluate(() => toggleWatchPlay());
    await page.waitForFunction(() => document.getElementById("activity-video").currentTime > 0.3);
    await page.evaluate(() => document.getElementById("activity-video").dispatchEvent(new Event("waiting")));
    await settle(page, 2600);
    const now = await player(page);
    assert.equal(now.playing, true, "the room still plays");
    assert.equal(now.paused, false, "the video still plays");
    assert.ok(now.time > 2.5, `the video kept moving, at ${now.time}`);
    assert.equal(now.loading, false, "the loading note is gone");
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a short gap in the loaded video is hopped over without pausing the room", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatch(browser, url, { gap: HOLE_SECS, pieces: 3 });
    const gapAt = await page.evaluate(() => window.watchStallGapAt);
    await page.evaluate(() => toggleWatchPlay());
    await page.waitForFunction(past => document.getElementById("activity-video").currentTime > past, gapAt + HOLE_SECS + 0.5, { timeout: 15000 });
    const now = await player(page);
    assert.equal(now.playing, true, "the room still plays");
    assert.equal(now.paused, false, "the video still plays");
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a video stuck on missing data holds the room, keeps trying, and plays on when the data arrives", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatch(browser, url, { gap: MISSING_SECS, pieces: 2 });
    await page.evaluate(() => toggleWatchPlay());
    await page.waitForFunction(() => activityUi.run && !activityUi.run.playback.playing && document.getElementById("activity-video").currentTime > 1, null, { timeout: 15000 });
    const gapAt = await page.evaluate(() => window.watchStallGapAt);
    const held = await player(page);
    assert.equal(held.paused, false, "the stuck video keeps trying to play");
    assert.ok(Math.abs(held.time - gapAt) < 0.2, `it waits at the gap at ${gapAt}, at ${held.time}`);
    await settle(page, 900);
    assert.equal((await player(page)).loading, true, "the viewer sees it is loading");
    const note = await page.evaluate(() => ({ marked: watchHeld(activityUi.run.playback), sub: document.getElementById("activity-video-wait-sub").textContent }));
    assert.equal(note.marked, true, "the pause says it is a wait for a slow viewer");
    assert.match(note.sub, /^The others are waiting for your video\nCarries on by itself in \d+ seconds?$/);
    await page.evaluate(async () => {
      const end = await window.watchStallAdd(window.watchStallGapAt - 0.1);
      await window.watchStallAdd(end - 0.1);
      await window.watchStallAdd(end + 1.5);
    });
    await page.waitForFunction(() => activityUi.run.playback.playing, null, { timeout: 8000 });
    await settle(page, 1200);
    const after = await player(page);
    assert.equal(after.paused, false);
    assert.ok(after.time > gapAt + 0.5, `it played past the gap at ${gapAt}, at ${after.time}`);
    assert.deepEqual(page.uiErrors, []);
  });
});

const fromFerris = (page, playback) => page.evaluate(playback => {
  window.watchStallSeq = (window.watchStallSeq || 1) + 1;
  onActivityInput({ server: state.voiceServer.id, channel: state.voiceChannelId, by: "m1", seq: window.watchStallSeq, input: playback ? { playback } : "join" });
}, playback);

const roomNote = page => page.evaluate(() => {
  const box = element => {
    const { left, top, right, bottom } = element.getBoundingClientRect();
    return { left, top, right, bottom };
  };
  const status = document.getElementById("watch-status");
  const pill = status.querySelector(".watch-status-pill");
  return {
    shown: !status.classList.contains("hidden"),
    waiting: status.classList.contains("waiting"),
    words: document.getElementById("watch-status-text").textContent,
    sub: document.getElementById("watch-status-sub").textContent,
    face: status.querySelectorAll(".watch-status-avatar").length,
    label: document.getElementById("activity-sync").textContent,
    playKey: getComputedStyle(document.getElementById("watch-play")).visibility,
    pill: box(pill),
    screen: box(document.getElementById("activity-screen")),
    keys: ["watch-shrink", "watch-settings", "watch-play", "watch-time", "activity-full"].map(id => ({ id, ...box(document.getElementById(id)) })),
  };
});

async function untilRoomNote(page, ready, timeout = 5000) {
  const until = Date.now() + timeout;
  for (;;) {
    const note = await roomNote(page);
    if (ready(note) || Date.now() > until) return note;
    await settle(page, 50);
  }
}

const covers = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;

test("the video names who paused, and who the room is waiting for with the seconds left", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatch(browser, url, { gap: 0, pieces: 4 });
    await fromFerris(page, null);
    await page.evaluate(() => toggleWatchPlay());
    await page.waitForFunction(() => document.getElementById("activity-video").currentTime > 0.3);
    assert.equal((await roomNote(page)).shown, false, "nothing to say while it plays");

    await fromFerris(page, { playing: false, position: 0.5, at: Date.now() });
    const paused = await untilRoomNote(page, note => note.shown && note.label === "Paused by ferris" && note.playKey === "visible");
    assert.equal(paused.shown, true);
    assert.equal(paused.waiting, false);
    assert.equal(paused.words, "Paused by ferris");
    assert.equal(paused.sub, "");
    assert.equal(paused.face, 1);
    assert.equal(paused.label, "Paused by ferris");
    assert.equal(paused.playKey, "visible", "the play key stays so anyone can carry on");
    assert.ok(paused.pill.left >= paused.screen.left && paused.pill.right <= paused.screen.right && paused.pill.top >= paused.screen.top && paused.pill.bottom <= paused.screen.bottom, "the note sits on the video");
    for (const key of paused.keys) assert.equal(covers(paused.pill, key), false, `the note leaves ${key.id} uncovered`);

    await fromFerris(page, { playing: true, position: 0.5, at: Date.now() });
    assert.equal((await untilRoomNote(page, note => !note.shown)).shown, false);

    const holdStarted = Date.now();
    await fromFerris(page, { playing: false, position: 1, at: -holdStarted });
    const waiting = await untilRoomNote(page, note => note.waiting && note.label === "Waiting for ferris to catch up" && note.playKey === "hidden");
    assert.equal(waiting.shown, true);
    assert.equal(waiting.waiting, true);
    assert.equal(waiting.words, "Waiting for ferris to catch up");
    assert.match(waiting.sub, /^Carries on by itself in (10|9) seconds$/);
    assert.equal(waiting.label, "Waiting for ferris to catch up");
    assert.equal(waiting.playKey, "hidden", "the wait takes the middle of the video");
    for (const key of waiting.keys.filter(key => key.id !== "watch-play")) assert.equal(covers(waiting.pill, key), false, `the note leaves ${key.id} uncovered`);
    const counted = await untilRoomNote(page, note => /in [87] seconds$/.test(note.sub), 6000);
    assert.match(counted.sub, /^Carries on by itself in [87] seconds$/, "the seconds count down");
    assert.ok(Date.now() - holdStarted >= 2000, "each second on the note is a second on the clock");

    await fromFerris(page, { playing: true, position: 1, at: Date.now() });
    const after = await untilRoomNote(page, note => !note.shown && note.playKey === "visible");
    assert.equal(after.shown, false);
    assert.equal(after.playKey, "visible");
    assert.deepEqual(page.uiErrors, []);
  });
});

const pauseByItself = page => page.evaluate(() => {
  activityUi.settling = 0;
  document.getElementById("activity-video").pause();
});

test("a phone whose sound is interrupted pauses only its own video, and a pause without that still pauses the room", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatch(browser, url, { gap: 0, pieces: 6 });
    await page.evaluate(() => {
      window.watchStallSession = { type: "auto", state: "interrupted", addEventListener() {} };
      Object.defineProperty(navigator, "audioSession", { configurable: true, get: () => window.watchStallSession });
      toggleWatchPlay();
    });
    await page.waitForFunction(() => document.getElementById("activity-video").currentTime > 0.3);
    await settle(page, 500);
    await pauseByItself(page);
    assert.equal(await page.evaluate(() => document.getElementById("activity-video").paused), true);
    await page.waitForFunction(() => activityUi.trace.some(row => row.name === "interrupted"), null, { timeout: 5000 });
    assert.equal((await player(page)).playing, true, "the room keeps playing");
    await page.waitForFunction(() => !document.getElementById("activity-video").paused, null, { timeout: 5000 });
    assert.equal((await player(page)).playing, true, "the video joins back in by itself");

    await page.evaluate(() => { window.watchStallSession.state = "active"; });
    await settle(page, 500);
    await pauseByItself(page);
    await page.waitForFunction(() => !activityUi.run.playback.playing, null, { timeout: 5000 });
    await settle(page, 700);
    const paused = await player(page);
    assert.equal(paused.playing, false, "an ordinary pause is still for everyone");
    assert.equal(paused.paused, true);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("changing quality waits for the new stream, tells the viewer, and carries on by itself if it never loads", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatch(browser, url, { gap: 0, pieces: 8 });
    await page.evaluate(() => toggleWatchPlay());
    await page.waitForFunction(() => document.getElementById("activity-video").currentTime > 1.6);

    const during = await page.evaluate(() => {
      mock.plexStream = window.watchStallStream({ gap: 0, pieces: 8 }).stream;
      pickWatchStream({}, null);
      return { playing: activityUi.run.playback.playing, marked: watchHeld(activityUi.run.playback), at: activityUi.run.playback.position };
    });
    assert.equal(during.playing, false, "the room waits while the stream changes");
    assert.equal(during.marked, true, "the pause says it is a wait");
    await page.waitForFunction(() => activityUi.run.playback.playing, null, { timeout: 8000 });
    await settle(page, 1000);
    const after = await player(page);
    assert.equal(after.paused, false, "the new stream plays");
    assert.ok(after.time >= during.at - 0.2, `it picks up where the room waited, at ${after.time} from ${during.at}`);

    await page.evaluate(() => {
      mock.plexStream = { path: URL.createObjectURL(new MediaSource()), hls: false, session: "stall-test", audio: [], subtitles: [], video: "test clip" };
      pickWatchStream({}, null);
    });
    await settle(page, 1500);
    const stuck = await page.evaluate(() => ({ playing: activityUi.run.playback.playing, sub: document.getElementById("activity-video-wait-sub").textContent, loading: !document.getElementById("activity-video-wait").classList.contains("hidden") }));
    assert.equal(stuck.playing, false);
    assert.equal(stuck.loading, true, "the viewer sees it is loading");
    assert.match(stuck.sub, /^The others are waiting for your video\nCarries on by itself in \d+ seconds?$/);
    await page.waitForFunction(() => activityUi.run.playback.playing, null, { timeout: 12000 });
    assert.equal(await page.evaluate(() => document.getElementById("activity-video-wait-text").textContent), "Still loading here, so everyone else carried on");
    assert.deepEqual(page.uiErrors, []);
  });
});
