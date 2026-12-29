import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";

const CLIP_SECS = 6;
const LONG_CLIP_SECS = 12;
const CLIP_END_MARGIN_SECS = 0.1;
const FEWEST_LEADS = 5;
const AHEAD_SECS = 1;
const AHEAD_TOLERANCE_SECS = 0.4;
const LEAST_AHEAD_SECS = 0.25;
const KEEP_UP_MS = 15000;
const LEAD_SAMPLES = 15;
const LEAD_SAMPLE_GAP_MS = 200;

function sampleLeads(page) {
  return page.evaluate(async ({ count, gap, endMargin }) => {
    const leads = [];
    for (let i = 0; i < count; i++) {
      const copy = document.getElementById("watch-echo-copy");
      if (copy.ended || copy.currentTime >= copy.duration - endMargin) break;
      leads.push(copy.currentTime - watchTargetPosition(activityUi.run.playback, Date.now()));
      await new Promise(next => setTimeout(next, gap));
    }
    return leads;
  }, { count: LEAD_SAMPLES, gap: LEAD_SAMPLE_GAP_MS, endMargin: CLIP_END_MARGIN_SECS });
}

async function openPlexWithTheTvAsScreen(browser, url, layout = LAYOUTS.desktop, { soundWaitsForTap = false, clipSecs = CLIP_SECS, tvStreamListed = false } = {}) {
  const page = await openLayout(browser, url, layout, "moviechannel");
  await page.evaluate(async ({ seconds, soundWaitsForTap, tvStreamListed }) => {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 180;
    const paint = canvas.getContext("2d");
    const sound = new AudioContext();
    const tone = sound.createOscillator();
    const line = sound.createMediaStreamDestination();
    tone.connect(line);
    tone.start();
    const recorder = new MediaRecorder(new MediaStream([...canvas.captureStream(30).getVideoTracks(), ...line.stream.getAudioTracks()]), { mimeType: 'video/webm; codecs="vp8,opus"' });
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
    if (soundWaitsForTap) {
      const RealContext = AudioContext;
      window.AudioContext = class extends RealContext {
        constructor(options) {
          super(options);
          if (!navigator.userActivation.isActive) super.suspend();
        }
        resume() {
          return navigator.userActivation.isActive ? super.resume() : Promise.resolve();
        }
      };
    }
    mock.soundCopies = [];
    mock.plexSignedIn = true;
    mock.plexStream = { path: URL.createObjectURL(new Blob(parts, { type: "video/webm" })), hls: false, session: "echo-test", audio: [], subtitles: [], video: "test clip" };
    mock.plexScreenStream = tvStreamListed ? { ...mock.plexStream, session: null } : null;
    mock.plexPlays = 0;
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    home.channels.find(channel => channel.name === "Movie Night").activity_channel = { kind: "watch", plex: null, autoplay_off: false };
    await selectServer(home.id);
    const room = state.currentServer.channels.find(channel => channel.name === "Movie Night");
    await selectChannel(room);
    await toggleVoice(room);
    mock.screenElsewhere = true;
    await refreshCurrentServer();
    await startActivity(makeActivity("watch", activityMe(), Date.now(), crypto.randomUUID(), watchPlexSource("mockplexserver", "101", "Test clip")));
    document.getElementById("toast").classList.add("hidden");
  }, { seconds: clipSecs, soundWaitsForTap, tvStreamListed });
  await page.waitForFunction(() => !document.getElementById("watch-away").classList.contains("hidden"));
  return page;
}

test("while the TV is the screen, the computer plays the Plex sound silently a second ahead so the TV's sound can be taken out of the mic", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPlexWithTheTvAsScreen(browser, url, LAYOUTS.desktop, { clipSecs: LONG_CLIP_SECS });
    await page.waitForFunction(() => Boolean(watchEcho.context) && watchEcho.context.state === "running", null, { timeout: 20000 });
    assert.equal(await page.locator("#watch-away-hush").isVisible(), false, "the copy starts by itself, so nobody is asked to tap");
    await page.evaluate(() => { mock.inputsSent = []; mock.soundCopies = []; });
    await page.locator("#watch-away-play").click();
    await page.waitForFunction(() => mock.soundCopies.length >= 30, null, { timeout: 15000 });
    const ahead = await page.waitForFunction(({ least, most }) => {
      const copy = document.getElementById("watch-echo-copy");
      if (!copy || copy.paused || copy.seeking) return false;
      const lead = copy.currentTime - watchTargetPosition(activityUi.run.playback, Date.now());
      return lead >= least && lead <= most ? { lead } : false;
    }, { least: LEAST_AHEAD_SECS, most: AHEAD_SECS + AHEAD_TOLERANCE_SECS }, { timeout: KEEP_UP_MS }).then(found => found.jsonValue());
    const now = await page.evaluate(() => {
      const copy = document.getElementById("watch-echo-copy");
      return {
        shown: activityVideoLoaded(document.getElementById("activity-video")),
        copyShown: copy.getClientRects().length > 0,
        muted: copy.muted,
        playing: !copy.paused,
        inputs: mock.inputsSent.map(args => Object.keys(args.input)[0]),
        rooms: [...new Set(mock.soundCopies.map(piece => piece["x-commy-room"]))],
        report: watchReport(),
      };
    });
    assert.equal(now.shown, false, "the movie is not on this screen");
    assert.equal(now.copyShown, false, "the silent copy is never drawn");
    assert.equal(now.muted, false, "the copy's sound goes to the echo remover, not the speakers, so the player must not be muted");
    assert.equal(now.playing, true);
    assert.ok(ahead.lead >= LEAST_AHEAD_SECS && ahead.lead <= AHEAD_SECS + AHEAD_TOLERANCE_SECS, `the copy runs ahead of the TV, never more than about a second: ${ahead.lead.toFixed(2)} s`);
    const leads = await sampleLeads(page);
    assert.ok(leads.length >= FEWEST_LEADS, `the test clip ran out before the copy could be followed: ${leads.length} samples`);
    assert.ok(leads.every(lead => lead >= LEAST_AHEAD_SECS && lead <= AHEAD_SECS + AHEAD_TOLERANCE_SECS), `the copy stays ahead of the TV, never more than about a second: ${leads.map(lead => lead.toFixed(2)).join(", ")} s`);
    assert.deepEqual(now.inputs, ["playback"], "only the press of Play went to everyone; the copy sends nothing");
    assert.deepEqual(now.rooms, ["1000"], "every piece says the speaker is in the room, a second behind this copy");
    assert.match(now.report, /^tv echo tries \d+ sent \d+ with sound \d+ from player/m);

    await page.locator("#watch-away-here").click();
    await page.evaluate(() => refreshCurrentServer());
    await page.waitForFunction(() => document.getElementById("watch-away").classList.contains("hidden"));
    await settle(page, 300);
    const back = await page.evaluate(() => ({ copy: Boolean(document.getElementById("watch-echo-copy")), key: watchEcho.key }));
    assert.deepEqual(back, { copy: false, key: null }, "Watch here ends the silent copy");
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a link video gets no silent copy, and the copy aims a second past where the TV is", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop, "moviechannel");
    const wanted = await page.evaluate(() => {
      const plex = { id: "r1", kind: "watch", activity: watchPlexSource("mockplexserver", "101", "Clip"), participants: [activityMe()], starter: activityMe(), playback: { playing: false, position: 0, at: Date.now() } };
      const link = { ...plex, activity: watchLinkSource("https://media.example/clip.webm") };
      return { link: watchEchoWanted(link), target: watchEchoTarget({ playing: true, position: 10, at: Date.now() - 2000 }) };
    });
    assert.equal(wanted.link, false);
    assert.ok(Math.abs(wanted.target - 13) < 0.1, `the copy aims a second past where the TV is: ${wanted.target}`);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("the TV echo copy reads the TV's own Plex stream when Plex lists one, so Plex is never asked for a second conversion", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPlexWithTheTvAsScreen(browser, url, LAYOUTS.desktop, { tvStreamListed: true });
    await page.waitForFunction(() => Boolean(watchEcho.context) && watchEcho.context.state === "running", null, { timeout: 20000 });
    await page.evaluate(() => { mock.soundCopies = []; });
    await page.locator("#watch-away-play").click();
    await page.waitForFunction(() => mock.soundCopies.length >= 10, null, { timeout: 15000 });
    const seen = await page.evaluate(() => ({ asks: mock.screenStreamAsks, plays: mock.plexPlays, report: watchReport(), shared: watchEcho.shared }));
    assert.ok(seen.asks >= 1, "the copy asks for the TV's stream first");
    assert.equal(seen.plays, 0, "no second Plex conversion is started");
    assert.equal(seen.shared, true);
    assert.match(seen.report, /echo-stream .*\(the tv's\)$/m);
    await page.evaluate(() => dropWatchEcho("test over"));
    assert.deepEqual(await page.evaluate(() => mock.plexStops || []), [], "leaving the copy never stops the TV's stream");
    assert.deepEqual(page.uiErrors, []);
  });
});

test("with no TV stream listed on Plex the copy asks for its own small one", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPlexWithTheTvAsScreen(browser, url);
    await page.waitForFunction(() => Boolean(watchEcho.context) && watchEcho.context.state === "running", null, { timeout: 20000 });
    const seen = await page.evaluate(() => ({ asks: mock.screenStreamAsks, plays: mock.plexPlays, report: watchReport() }));
    assert.ok(seen.asks >= 1 && seen.plays >= 1);
    assert.match(seen.report, /echo-stream .*\(own\)$/m);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("a TV echo copy that will not play says why in the playback report and stops asking Plex after three tries", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPlexWithTheTvAsScreen(browser, url);
    await page.evaluate(() => {
      mock.plexStream = { ...mock.plexStream, path: URL.createObjectURL(new Blob(["not a movie"], { type: "video/webm" })) };
    });
    const drops = () => page.evaluate(() => (watchReport().match(/^\+[\d.]+s echo-drop .*\(video error \d\)$/gm) || []).length);
    await page.waitForFunction(() => (watchReport().match(/echo-drop .*\(video error \d\)$/gm) || []).length >= 3, null, { timeout: 45000, polling: 500 });
    await new Promise(next => setTimeout(next, 12000));
    assert.equal(await drops(), 3, "three tries, each with its reason, then no more");
    assert.match(await page.evaluate(() => watchReport()), /^tv echo tries 3 sent 0/m);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("when the phone holds sound back until a tap, the copy waits for one and the remote asks for it only then", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPlexWithTheTvAsScreen(browser, url, LAYOUTS.desktop, { soundWaitsForTap: true });
    await page.waitForFunction(() => !document.getElementById("watch-away-hush").classList.contains("hidden"), null, { timeout: 20000 });
    assert.match(await page.evaluate(() => watchReport()), /^tv echo waiting for a tap/m, "no Plex stream is asked for before the phone may play sound");
    await page.locator("#watch-away-sub").click();
    await page.waitForFunction(() => Boolean(watchEcho.context) && watchEcho.context.state === "running", null, { timeout: 20000 });
    assert.equal(await page.locator("#watch-away-hush").isVisible(), false, "a tap anywhere starts the copy");
    assert.deepEqual(page.uiErrors, []);
  });
});

for (const name of ["iphone", "android"]) {
  test(`on ${name} the hush key sits in the remote's key row where a tap reaches it`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openPlexWithTheTvAsScreen(browser, url, LAYOUTS[name], { soundWaitsForTap: true });
      await page.waitForFunction(() => !document.getElementById("watch-away-hush").classList.contains("hidden"), null, { timeout: 20000 });
      await settle(page, 400);
      const key = await page.evaluate(() => {
        const button = document.getElementById("watch-away-hush");
        const screen = document.getElementById("activity-screen").getBoundingClientRect();
        const box = button.getBoundingClientRect();
        const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
        return {
          row: button.parentElement.classList.contains("watch-away-keys"),
          height: Math.round(box.height),
          inScreen: box.left >= screen.left - 1 && box.right <= screen.right + 1 && box.top >= screen.top - 1 && box.bottom <= screen.bottom + 1,
          onTop: Boolean(top) && (top === button || button.contains(top)),
        };
      });
      assert.equal(key.row, true);
      assert.ok(key.height >= 44, `the hush key is ${key.height}px tall`);
      assert.ok(key.inScreen, "the hush key leaves the screen area");
      assert.ok(key.onTop, "the hush key is covered");
      await page.locator("#watch-away-hush").tap();
      await page.waitForFunction(() => document.getElementById("watch-away-hush").classList.contains("hidden"), null, { timeout: 20000 });
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("on a phone whose TV is the screen, the playback report can still be copied and tells how much of the TV's sound left the mic", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPlexWithTheTvAsScreen(browser, url, LAYOUTS.iphone);
    await page.waitForFunction(() => Boolean(watchEcho.context) && watchEcho.context.state === "running", null, { timeout: 20000 });
    await page.locator("#watch-away-play").tap();
    await page.waitForFunction(() => watchEcho.arrived !== null, null, { timeout: 15000 });
    await page.evaluate(() => {
      window.copiedReports = [];
      navigator.clipboard.writeText = text => {
        window.copiedReports.push(text);
        return Promise.resolve();
      };
    });
    await page.locator("#watch-more").tap();
    await page.getByRole("menuitem", { name: "Playback settings", exact: true }).and(page.getByText("Playback settings")).tap();
    await page.getByRole("button", { name: "Copy playback report" }).tap();
    await page.waitForFunction(() => window.copiedReports.length === 1);
    const report = await page.evaluate(() => window.copiedReports[0]);
    assert.match(report, /^tv echo tries \d+ sent \d+ with sound \d+ from /m);
    assert.match(report, /^tv copy arrived \d+ with sound \d+ late \d+ ahead \d+ ms of \d+$/m);
    assert.match(report, /^tv mic -?\d+ dB sent -?\d+ dB while the movie sounds$/m);
    assert.match(report, /^tv dialogue \d+ dropped \d+$/m);
    assert.deepEqual(page.uiErrors, []);
  });
});
