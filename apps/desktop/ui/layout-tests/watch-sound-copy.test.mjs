import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";
import { CLICKS_OPUS_TEXT, CLICK_SECS } from "../tests/watch-sound-clips.mjs";

const CLIP_SECS = 4;
const PIECE = 960;
const LEAD_MS = 80;
const STREAM_LEAD_MS = 160;
const STREAM_EARLY_SECS = 0.08;
const RATE = 48000;
const LINE_UP_SLACK_SECS = 0.02;

async function openWatchWithSound(browser, url, silent = false) {
  const page = await openLayout(browser, url, LAYOUTS.iphone, "moviechannel");
  await page.evaluate(async ({ seconds, silent }) => {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 180;
    const paint = canvas.getContext("2d");
    const sound = new AudioContext();
    const tone = sound.createOscillator();
    const line = sound.createMediaStreamDestination();
    tone.connect(line);
    tone.start();
    const tracks = [...canvas.captureStream(30).getVideoTracks(), ...(silent ? [] : line.stream.getAudioTracks())];
    const recorder = new MediaRecorder(new MediaStream(tracks), { mimeType: silent ? 'video/webm; codecs="vp8"' : 'video/webm; codecs="vp8,opus"' });
    const parts = [];
    recorder.ondataavailable = e => parts.push(e.data);
    recorder.start();
    for (let frame = 0; frame < seconds * 30; frame++) {
      paint.fillStyle = `hsl(${frame * 7}, 80%, 50%)`;
      paint.fillRect(0, 0, 320, 180);
      await new Promise(resolve => setTimeout(resolve, 33));
    }
    recorder.stop();
    await new Promise(resolve => (recorder.onstop = resolve));
    await sound.close();
    mock.soundCopies = [];
    mock.plexSignedIn = true;
    mock.plexStream = { path: URL.createObjectURL(new Blob(parts, { type: "video/webm" })), hls: false, session: "sound-test", audio: [], subtitles: [], video: "test clip" };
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
  }, { seconds: CLIP_SECS, silent });
  await page.waitForFunction(() => document.getElementById("activity-video").readyState >= 2);
  return page;
}

test("each piece of a Plex video's sound is copied with its place on the sound clock and how far ahead of the speaker it is", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatchWithSound(browser, url);
    await page.waitForFunction(() => Boolean(activityUi.sound), null, { timeout: 8000 });
    await page.evaluate(() => toggleWatchPlay());
    await page.waitForFunction(() => mock.soundCopies.length >= 40, null, { timeout: 15000 });
    const copies = await page.evaluate(() => mock.soundCopies.slice(0, 40));
    const places = copies.map(copy => Number(copy["x-commy-at"]));
    assert.ok(places.every(Number.isInteger), `every piece says where it starts: ${places.slice(0, 5)}`);
    const steps = places.slice(1).map((place, index) => place - places[index]);
    assert.ok(steps.every(step => step >= PIECE), `pieces move forward on the clock: ${steps}`);
    assert.ok(steps.filter(step => step === PIECE).length >= 30, `and follow each other without gaps while it plays: ${steps}`);
    assert.ok(copies.every(copy => copy["x-commy-lead"] === String(LEAD_MS)), "each says how far ahead of the speaker it is");
    assert.ok(copies.every(copy => copy.bytes === PIECE * 4 && copy["x-commy-rate"] === "48000"));
    const graph = await page.evaluate(() => ({ state: activityUi.sound.context.state, playing: !document.getElementById("activity-video").paused }));
    assert.deepEqual(graph, { state: "running", playing: true });
    const report = await page.evaluate(() => watchReport().split("\n"));
    const [, sent, loud] = report.find(line => line.startsWith("copy sent ")).match(/^copy sent (\d+) with sound (\d+) refused 0$/);
    assert.ok(Number(sent) >= 40 && Number(loud) >= 30, `the report counts the pieces that carry the video's sound: ${sent} ${loud}`);
    assert.ok(report.some(line => /^copy arrived \d+ with sound \d+ late 0 placed 1$/.test(line)), "and what reached the echo remover");
    await settle(page, 200);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("when the player hands over silence, the copy is made from the stream's own sound and lines up with a video clock that keeps step with the sound clock", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatchWithSound(browser, url, true);
    await page.waitForFunction(() => Boolean(activityUi.sound), null, { timeout: 8000 });
    await page.evaluate(text => {
      const copy = watchStreamCopy();
      watchStreamAppend(copy, "audio", Uint8Array.from(atob(text), letter => letter.charCodeAt(0)), 0);
      activityUi.plex.soundCopy = copy;
    }, CLICKS_OPUS_TEXT);
    const offset = await page.evaluate(() => {
      const video = document.getElementById("activity-video");
      const soundClock = activityUi.sound.context;
      const startedAt = soundClock.currentTime;
      const place = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime");
      Object.defineProperty(video, "currentTime", { configurable: true, get: () => soundClock.currentTime - startedAt, set: to => place.set.call(video, to) });
      toggleWatchPlay();
      return -startedAt;
    });
    await page.waitForFunction(() => document.getElementById("activity-video").currentTime > 2.6, null, { timeout: 15000 });
    const copies = await page.evaluate(() => mock.soundCopies.slice());
    assert.ok(copies.every(copy => copy["x-commy-lead"] === String(STREAM_LEAD_MS)), "pieces from the stream say their own lead");
    const clicks = copies.filter(copy => copy.loudest.level > 0.2).map(copy => (Number(copy["x-commy-at"]) + copy.loudest.at) / RATE + STREAM_LEAD_MS / 1000 + STREAM_EARLY_SECS + offset);
    for (const second of CLICK_SECS) {
      assert.ok(clicks.some(heard => Math.abs(heard - second) < LINE_UP_SLACK_SECS), `the click at ${second} s is in the piece for that moment: ${clicks.map(heard => heard.toFixed(3))}`);
    }
    assert.ok(clicks.every(heard => CLICK_SECS.some(second => Math.abs(heard - second) < LINE_UP_SLACK_SECS)), `and nowhere else: ${clicks.map(heard => heard.toFixed(3))}`);
    const report = await page.evaluate(() => watchReport().split("\n"));
    const stream = report.find(line => line.startsWith("stream copy "));
    assert.match(stream, /^stream copy used opus 48000 frames 151 decoded \d+ line-up -?\d+ ms$/);
    assert.ok(Math.abs(Number(stream.match(/line-up (-?\d+) ms$/)[1]) / 1000 - offset) < LINE_UP_SLACK_SECS, `the line-up in the report is the one between the two clocks: ${stream} ${offset}`);
    assert.ok(report.some(line => /^copy sent \d+ with sound [1-9]\d* refused 0$/.test(line)), report.join(" | "));
    await settle(page, 200);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("in the Android app the copy comes from the stream even while the player hands over its sound, once the stream copy has sound", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWatchWithSound(browser, url);
    await page.waitForFunction(() => Boolean(activityUi.sound), null, { timeout: 8000 });
    await page.evaluate(text => {
      const copy = watchStreamCopy(globalThis, true);
      watchStreamAppend(copy, "audio", Uint8Array.from(atob(text), letter => letter.charCodeAt(0)), 0);
      activityUi.plex.soundCopy = copy;
    }, CLICKS_OPUS_TEXT);
    const offset = await page.evaluate(() => {
      const video = document.getElementById("activity-video");
      const soundClock = activityUi.sound.context;
      const startedAt = soundClock.currentTime;
      const place = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime");
      Object.defineProperty(video, "currentTime", { configurable: true, get: () => soundClock.currentTime - startedAt, set: to => place.set.call(video, to) });
      toggleWatchPlay();
      return -startedAt;
    });
    await page.waitForFunction(() => document.getElementById("activity-video").currentTime > 2.6, null, { timeout: 15000 });
    const copies = await page.evaluate(() => mock.soundCopies.slice());
    const fromPlayer = copies.filter(copy => copy["x-commy-lead"] === String(LEAD_MS));
    const fromStream = copies.filter(copy => copy["x-commy-lead"] === String(STREAM_LEAD_MS));
    assert.equal(fromPlayer.length + fromStream.length, copies.length, "every piece comes from the player or from the stream");
    assert.ok(fromStream.length >= 100, `the stream copy takes over: ${fromPlayer.length} from the player, ${fromStream.length} from the stream`);
    assert.ok(fromPlayer.length < 25, `the player's copy only fills in while the stream copy warms up: ${fromPlayer.length}`);
    const firstFromStream = copies.indexOf(fromStream[0]);
    const back = copies.slice(firstFromStream).filter(copy => copy["x-commy-lead"] !== String(STREAM_LEAD_MS)).map(copy => copy["x-commy-at"]);
    assert.deepEqual(back, [], `and it does not switch back after piece ${firstFromStream} of ${copies.length}`);
    const clicks = fromStream.filter(copy => copy.loudest.level > 0.2).map(copy => (Number(copy["x-commy-at"]) + copy.loudest.at) / RATE + STREAM_LEAD_MS / 1000 + STREAM_EARLY_SECS + offset);
    for (const second of CLICK_SECS) {
      assert.ok(clicks.some(heard => Math.abs(heard - second) < LINE_UP_SLACK_SECS), `the click at ${second} s is in the piece for that moment: ${clicks.map(heard => heard.toFixed(3))}`);
    }
    const report = await page.evaluate(() => watchReport().split("\n"));
    assert.ok(report.some(line => /^stream copy used opus 48000 frames 151 decoded [1-9]\d* line-up -?\d+ ms$/.test(line)), report.join(" | "));
    await settle(page, 200);
    assert.deepEqual(page.uiErrors, []);
  });
});
