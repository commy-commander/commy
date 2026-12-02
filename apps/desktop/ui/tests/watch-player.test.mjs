import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const {
  WATCH_SKIP_SECS, WATCH_SHEET_PAGES, watchClock, watchTimeLine, watchShare, watchBufferedShare, watchSkipTarget, watchScrubShare, watchScrubTarget,
  watchKeyStep, watchToolsStay, watchPlayerDraws, watchStartsFull, watchRoomStep, watchPickedTrack, watchSheetRows, watchMoreRows,
} = require("../scripts/watch-player.js");

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const page = read("../index.html");
const room = read("../scripts/watch-room.js");
const css = read("../styles/studio-watch.css");

test("the clock reads like a video player's", () => {
  assert.equal(watchClock(0), "0:00");
  assert.equal(watchClock(65.9), "1:05");
  assert.equal(watchClock(3725), "1:02:05");
  assert.equal(watchClock(NaN), "0:00");
  assert.equal(watchClock(-4), "0:00");
  assert.equal(watchTimeLine(18, 180), "0:18 / 3:00");
  assert.equal(watchTimeLine(200, 180), "3:00 / 3:00");
  assert.equal(watchTimeLine(18, Infinity), "0:18");
  assert.equal(watchTimeLine(18, NaN), "0:18");
});

test("the bar shows how far along the video is and how much is loaded", () => {
  assert.equal(watchShare(45, 180), 0.25);
  assert.equal(watchShare(500, 180), 1);
  assert.equal(watchShare(-3, 180), 0);
  assert.equal(watchShare(45, 0), 0);
  assert.equal(watchBufferedShare([[0, 90]], 45, 180), 0.5);
  assert.equal(watchBufferedShare([[0, 20], [40, 90]], 45, 180), 0.5);
  assert.equal(watchBufferedShare([[0, 20]], 45, 180), 0.25);
  assert.equal(watchBufferedShare(null, 45, 180), 0.25);
  assert.equal(watchBufferedShare([[0, 90]], 45, NaN), 0);
});

test("skipping and scrubbing stay inside the video", () => {
  assert.equal(WATCH_SKIP_SECS, 10);
  assert.equal(watchSkipTarget(30, 10, 180), 40);
  assert.equal(watchSkipTarget(4, -10, 180), 0);
  assert.equal(watchSkipTarget(175, 10, 180), 179.75);
  assert.equal(watchSkipTarget(175, 10, NaN), 185);
  assert.equal(watchSkipTarget(NaN, 10, 180), 10);
  assert.equal(watchScrubTarget(0.5, 180), 90);
  assert.equal(watchScrubTarget(1, 180), 179.75);
  assert.equal(watchScrubTarget(0.5, 0), 0);
  assert.equal(watchKeyStep("ArrowLeft"), -10);
  assert.equal(watchKeyStep("ArrowRight"), 10);
  assert.equal(watchKeyStep("Enter"), 0);
});

test("a finger on the bar reads along its length, also when the player is turned", () => {
  const box = { left: 20, top: 100, width: 300, height: 4 };
  assert.equal(watchScrubShare({ x: 170, y: 102 }, box, false), 0.5);
  assert.equal(watchScrubShare({ x: 0, y: 102 }, box, false), 0);
  assert.equal(watchScrubShare({ x: 900, y: 102 }, box, false), 1);
  const turned = { left: 16, top: 20, width: 4, height: 800 };
  assert.equal(watchScrubShare({ x: 18, y: 220 }, turned, true), 0.25);
  assert.equal(watchScrubShare({ x: 18, y: 2000 }, turned, true), 1);
});

test("the controls stay up while paused, scrubbing or picking a setting", () => {
  assert.equal(watchToolsStay({ playing: false }), true);
  assert.equal(watchToolsStay({ playing: true, scrubbing: true }), true);
  assert.equal(watchToolsStay({ playing: true, sheet: "main" }), true);
  assert.equal(watchToolsStay({ playing: true }), false);
});

test("only videos the app plays itself get the drawn controls", () => {
  assert.equal(watchPlayerDraws("watch", "plex"), true);
  assert.equal(watchPlayerDraws("watch", "link"), true);
  assert.equal(watchPlayerDraws("watch", "attachment"), true);
  assert.equal(watchPlayerDraws("watch", "youtube"), false);
  assert.equal(watchPlayerDraws("listen", "link"), false);
  assert.equal(watchPlayerDraws("watch", ""), false);
  assert.match(room, /video\.controls = !drawn && joined;/);
  assert.doesNotMatch(page, /<video id="activity-video"[^>]*\scontrols/);
});

test("the player keys get their icons as the script loads, before anything repaints a key", () => {
  assert.match(room, /^StudioIcons\.paint\(document\.getElementById\("activity-watch"\)\);$/m);
  assert.doesNotMatch(room, /function wireWatchRoom\(\) \{\n  StudioIcons\.paint/);
  const scripts = [...page.matchAll(/<script src="([^"]+)"/g)].map(found => found[1]);
  assert.ok(scripts.indexOf("scripts/studio-icons.js") < scripts.indexOf("scripts/watch-room.js"));
  assert.ok(page.indexOf('id="activity-watch"') < page.indexOf('<script src="scripts/watch-room.js"'));
});

test("starting in full screen is off until someone turns it on", () => {
  assert.equal(watchStartsFull(null), false);
  assert.equal(watchStartsFull("off"), false);
  assert.equal(watchStartsFull("on"), true);
});

test("the player and the room sheet under it open and close together", () => {
  const closed = { full: false, mini: false, sheet: false };
  const full = { full: true, mini: false, sheet: false };
  const docked = { full: true, mini: false, sheet: true };
  const mini = { full: false, mini: true, sheet: false };
  const miniOverRoom = { full: false, mini: true, sheet: true };
  assert.equal(watchRoomStep(closed, full), "open-room");
  assert.equal(watchRoomStep(mini, full), "open-room");
  assert.equal(watchRoomStep(full, docked), "stay");
  assert.equal(watchRoomStep(docked, miniOverRoom), "close-room");
  assert.equal(watchRoomStep(docked, full), "shrink");
  assert.equal(watchRoomStep(mini, miniOverRoom), "expand");
  assert.equal(watchRoomStep(docked, docked), "stay");
  assert.equal(watchRoomStep(mini, mini), "stay");
  assert.equal(watchRoomStep(docked, closed), "stay");
});

test("playback settings list what this video and this screen can do", () => {
  assert.deepEqual(WATCH_SHEET_PAGES, ["main", "quality", "audio", "captions"]);
  assert.deepEqual(watchSheetRows({ plex: true, joined: true, pinned: true, canPip: true, phone: true, drawn: true, subtitles: 2, audioTracks: 2 }), { mine: ["quality", "captions", "audio", "duck", "start-full", "pip"], shared: ["autoplay"] });
  assert.deepEqual(watchSheetRows({ plex: true, joined: true, pinned: false, phone: false, drawn: true, subtitles: 0, audioTracks: 1 }), { mine: ["quality", "volume", "duck"], shared: [] });
  assert.deepEqual(watchSheetRows({ youtube: true, phone: false }), { mine: ["duck"], shared: [] });
  assert.deepEqual(watchSheetRows({ phone: true, drawn: true }), { mine: ["duck", "start-full"], shared: [] });
  assert.deepEqual(watchPickedTrack([{ id: 1 }, { id: 2, picked: true }]), { id: 2, picked: true });
  assert.equal(watchPickedTrack([{ id: 1 }]), null);
  assert.equal(watchPickedTrack(null), null);
});

test("the More key holds what does not fit the row and never a lone divider", () => {
  assert.deepEqual(watchMoreRows({ drawn: true, canPip: true, headShown: true }), ["pip"]);
  assert.deepEqual(watchMoreRows({ drawn: true, canPip: true, joined: true, mayEnd: true }), ["pip", "sep", "leave", "end"]);
  assert.deepEqual(watchMoreRows({ drawn: true, joined: true, starter: true, mayEnd: true }), ["end"]);
  assert.deepEqual(watchMoreRows({ drawn: true, joined: true, pinned: true }), []);
  assert.deepEqual(watchMoreRows({ youtube: true, canFull: true, headShown: true }), ["settings", "full", "open-youtube"]);
  assert.deepEqual(watchMoreRows({ youtube: true, joined: true }), ["settings", "open-youtube", "sep", "leave"]);
});

test("every key on the video is big enough for a thumb and the action row keeps to four", () => {
  assert.match(css, /html\[data-look="studio"\] \.wt-key \{[^}]*width: 44px;\s*height: 44px;/);
  assert.match(css, /\.wt-key\.mid \{ width: 56px; height: 56px; \}/);
  assert.match(css, /\.wt-key\.big \{ width: 76px; height: 76px;/);
  assert.match(css, /html\[data-look="studio"\] \.wr-pill \{[^}]*height: 44px;/);
  const actions = /<div class="watch-actions">([\s\S]*?)<\/div>/.exec(page)[1];
  const keys = [...actions.matchAll(/<button [^>]*id="([^"]+)"/g)].map(found => found[1]);
  assert.deepEqual(keys, ["watch-join", "watch-add", "activity-queue-skip", "activity-autoplay", "watch-more"]);
  assert.match(room, /\$\("watch-join"\)\.classList\.toggle\("hidden", joined\);\n  \$\("watch-add"\)\.classList\.toggle\("hidden", !joined\);/);
});
