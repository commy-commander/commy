import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

const CLIP_SECS = 4;
const PIECE = 960;
const LEAD_MS = 80;

async function openWatchWithSound(browser, url) {
  const page = await openLayout(browser, url, LAYOUTS.iphone, "moviechannel");
  await page.evaluate(async seconds => {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 180;
    const paint = canvas.getContext("2d");
    const sound = new AudioContext();
    const tone = sound.createOscillator();
    const line = sound.createMediaStreamDestination();
    tone.connect(line);
    tone.start();
    const tracks = [...canvas.captureStream(30).getVideoTracks(), ...line.stream.getAudioTracks()];
    const recorder = new MediaRecorder(new MediaStream(tracks), { mimeType: 'video/webm; codecs="vp8,opus"' });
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
  }, CLIP_SECS);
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
