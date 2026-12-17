import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const {
  WATCH_SKIP_SECS, WATCH_SHEET_PAGES, watchClock, watchTimeLine, watchShare, watchBufferedShare, watchSkipTarget, watchScrubShare, watchScrubTarget,
  watchKeyStep, watchToolsStay, watchPlayerDraws, watchScreenPlays, watchShowsPicture, watchStartsFull, watchRoomStep, watchPickedTrack, watchSheetRows, watchMoreRows,
  WATCH_TRACE_ROWS, watchTraceAdd, watchTraceLine, watchTraceText, watchEventNote,
  watchSoundIsLoud, watchSoundSent, watchSoundRefused, watchSoundCopyWords, watchStreamFormats,
  WATCH_INTERRUPT_WINDOW_MS, WATCH_INTERRUPT_MAX, watchSoundInterrupted, watchPlaysInCall, watchSoundRouteWord, watchRecentInterrupts, WATCH_HOLD_GRACE_MS, watchHoldSecondsLeft, watchRoomStatus,
  plexStreamProblem, plexPlayerProblem,
  WATCH_CHAT_ROWS, WATCH_SIDE_TABS, watchChatRows, watchHeardMessage, watchChatWithHeard, watchChatWords, watchNewWord, watchSideTabs, watchSideTab,
} = require("../scripts/watch-player.js");

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const page = read("../index.html");
const room = read("../scripts/watch-room.js");
const css = read("../styles/studio-watch.css");

test("the TV takes the picture only for what it can play, so YouTube and shared files stay on the phone", () => {
  assert.equal(watchScreenPlays("watch", "plex"), true);
  assert.equal(watchScreenPlays("watch", "link"), true);
  assert.equal(watchScreenPlays("listen", "link"), true);
  assert.equal(watchScreenPlays("watch", "youtube"), false);
  assert.equal(watchScreenPlays("watch", "file"), false);
  assert.equal(watchScreenPlays("tictactoe", "plex"), false);
});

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

test("only media the app plays itself gets the drawn controls", () => {
  assert.equal(watchPlayerDraws("watch", "plex"), true);
  assert.equal(watchPlayerDraws("watch", "link"), true);
  assert.equal(watchPlayerDraws("watch", "attachment"), true);
  assert.equal(watchPlayerDraws("watch", "youtube"), false);
  assert.equal(watchPlayerDraws("listen", "link"), true);
  assert.equal(watchPlayerDraws("listen", "attachment"), true);
  assert.equal(watchPlayerDraws("listen", "youtube"), false);
  assert.equal(watchPlayerDraws("trivia", "link"), false);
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
  assert.deepEqual(watchSheetRows({ plex: true, joined: true, pinned: true, canPip: true, phone: true, drawn: true, subtitles: 2, audioTracks: 2 }), { mine: ["quality", "captions", "audio", "duck", "start-full", "pip", "report"], shared: ["autoplay"] });
  assert.deepEqual(watchSheetRows({ plex: true, joined: true, pinned: false, phone: false, drawn: true, subtitles: 0, audioTracks: 1 }), { mine: ["quality", "volume", "duck", "report"], shared: [] });
  assert.deepEqual(watchSheetRows({ youtube: true, phone: false }), { mine: ["duck"], shared: [] });
  assert.deepEqual(watchSheetRows({ phone: true, drawn: true }), { mine: ["duck", "start-full", "report"], shared: [] });
  assert.deepEqual(watchSheetRows({ phone: true, drawn: true, pictured: false }), { mine: ["duck", "report"], shared: [] });
  assert.deepEqual(watchSheetRows({ phone: true, drawn: false, away: true }), { mine: ["duck", "report"], shared: [] });
  assert.deepEqual(watchPickedTrack([{ id: 1 }, { id: 2, picked: true }]), { id: 2, picked: true });
  assert.equal(watchPickedTrack([{ id: 1 }]), null);
  assert.equal(watchPickedTrack(null), null);
});

test("the playback report keeps the latest rows and reads as plain lines", () => {
  const row = (at, name, more = "") => ({ at, name, more, time: 3.634, ready: 2, paused: false, loaded: [[0, 3.65], [3.92, 11.94]] });
  let rows = [];
  for (let i = 0; i < WATCH_TRACE_ROWS + 5; i++) rows = watchTraceAdd(rows, row(1000 + i, "tick"));
  assert.equal(rows.length, WATCH_TRACE_ROWS);
  assert.equal(rows[0].at, 1005);
  assert.equal(watchTraceLine(row(5300, "stuck", "waiting"), 1000), "+4.3s stuck at 3.63 ready 2 playing loaded 0.0-3.6 3.9-11.9 (waiting)");
  assert.equal(watchTraceLine({ at: 1000, name: "pause", more: "", time: 0, ready: 0, paused: true, loaded: [] }, 1000), "+0.0s pause at 0.00 ready 0 paused loaded nothing");
  const text = watchTraceText([row(Date.UTC(2026, 11, 3, 5, 0, 0), "play"), row(Date.UTC(2026, 11, 3, 5, 0, 2), "hold")], ["source plex", "sound running"]);
  assert.deepEqual(text.split("\n"), [
    "source plex",
    "sound running",
    "from 2026-12-03T05:00:00.000Z",
    "+0.0s play at 3.63 ready 2 playing loaded 0.0-3.6 3.9-11.9",
    "+2.0s hold at 3.63 ready 2 playing loaded 0.0-3.6 3.9-11.9",
  ]);
  assert.equal(watchTraceText([], ["source none"]), "source none");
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
  assert.match(room, /\$\("watch-join"\)\.classList\.toggle\("hidden", joined\);\n  \$\("watch-add"\)\.classList\.toggle\("hidden", !joined \|\| kind === "spotify"\);/);
});

test("the chat card and side panel show the last lines of the open chat, without blocked people", () => {
  const said = (id, author, secs) => ({ id, author_id: author, author_name: author, content: `line ${id}`, created_at: new Date(secs * 1000).toISOString(), attachments: [] });
  const log = Array.from({ length: 40 }, (_, index) => said(index, index % 2 ? "wren" : "pest", 1000 + index));
  const rows = watchChatRows(log, author => author === "pest");
  assert.equal(WATCH_CHAT_ROWS, 30);
  assert.equal(rows.length, 20);
  assert.ok(rows.every(row => row.author_id === "wren"));
  assert.equal(watchChatRows(log, () => false).length, 30);
  assert.equal(watchChatRows(log, () => false).at(-1).id, 39);
  assert.deepEqual(watchChatRows(null, () => false), []);
});

test("a message that just arrived shows before the log catches up, and only once after", () => {
  const heard = watchHeardMessage({ channel: "c1", author: "m1", author_name: "wren", content: "ok that twist", at: 2000, has_attachments: false });
  assert.deepEqual(heard, { channel: "c1", at: 2000, author_id: "m1", author_name: "wren", content: "ok that twist", created_at: "1970-01-01T00:33:20.000Z", attachments: [] });
  assert.equal(watchHeardMessage({ channel: "c1", author: "m1", at: 2000, has_attachments: true }).attachments.length, 1);
  const older = [{ author_id: "m2", content: "before", created_at: new Date(1990 * 1000).toISOString() }];
  const caughtUp = [...older, { author_id: "m1", content: "ok that twist", created_at: new Date(2000 * 1000).toISOString() }];
  assert.deepEqual(watchChatWithHeard(older, heard, "c1").map(row => row.content), ["before", "ok that twist"]);
  assert.deepEqual(watchChatWithHeard(caughtUp, heard, "c1").map(row => row.content), ["before", "ok that twist"]);
  assert.deepEqual(watchChatWithHeard(older, heard, "c2").map(row => row.content), ["before"]);
  assert.deepEqual(watchChatWithHeard(older, null, "c1"), older);
});

test("the chat line is plain words on one line, or says a file was sent", () => {
  const plain = text => text.replace(/\*/g, "");
  assert.equal(watchChatWords({ content: "**big**\n  news" }, plain, "sent an attachment"), "big news");
  assert.equal(watchChatWords({ content: "", attachments: [{}] }, plain, "sent an attachment"), "sent an attachment");
  assert.equal(watchChatWords({ content: "" }, plain, "sent an attachment"), "");
  assert.equal(watchChatWords(null, plain, "sent an attachment"), "");
  globalThis.t = (key, vars) => `${key}:${vars.count}`;
  assert.equal(watchNewWord(0), "");
  assert.equal(watchNewWord(undefined), "");
  assert.equal(watchNewWord(3), "ui.watch.n-new:3");
  assert.equal(watchNewWord(250), "ui.watch.n-new:99+");
  delete globalThis.t;
});

test("the side panel offers Chat only when a chat is open behind the player", () => {
  assert.deepEqual(WATCH_SIDE_TABS, ["chat", "queue"]);
  assert.deepEqual(watchSideTabs(true), ["chat", "queue"]);
  assert.deepEqual(watchSideTabs(false), ["queue"]);
  assert.equal(watchSideTab("chat", ["chat", "queue"]), "chat");
  assert.equal(watchSideTab("queue", ["chat", "queue"]), "queue");
  assert.equal(watchSideTab("chat", ["queue"]), "queue");
  assert.match(room, /if \(state\.view !== "server" \|\| !holdsMessages\(channel\) \|\| isForumChannel\(channel\) \|\| isDriveChannel\(channel\) \|\| ageGated\(channel\)\) return null;/);
  assert.match(css, /\.activity-watch\.side-open \.activity-screen \{ width: auto; margin-right: var\(--watch-side\); \}/);
});

test("the video says who paused, who the room is waiting for and for how much longer", () => {
  const room = { joined: true, playing: false, held: false, by: "wren", me: "juniper", since: 1000, now: 1000, holdMs: 10000 };
  assert.deepEqual(watchRoomStatus(room), { kind: "paused", by: "wren" });
  assert.equal(watchRoomStatus({ ...room, by: "juniper" }), null, "my own pause needs no note");
  assert.equal(watchRoomStatus({ ...room, playing: true }), null);
  assert.equal(watchRoomStatus({ ...room, joined: false }), null);
  assert.equal(watchRoomStatus({ ...room, by: null }), null, "a pause nobody here saw happen has no name");
  assert.deepEqual(watchRoomStatus({ ...room, held: true }), { kind: "waiting", by: "wren", left: 10 });
  assert.deepEqual(watchRoomStatus({ ...room, held: true, now: 4200 }), { kind: "waiting", by: "wren", left: 7 });
  assert.deepEqual(watchRoomStatus({ ...room, held: true, now: 11500 }), { kind: "waiting", by: "wren", left: 1 }, "the count never shows zero while the wait is still on");
  assert.deepEqual(watchRoomStatus({ ...room, held: true, by: "juniper", now: 3000 }), { kind: "holding", by: "juniper", left: 8 });
  assert.deepEqual(watchRoomStatus({ ...room, held: true, now: 1000 + 10000 + WATCH_HOLD_GRACE_MS }), { kind: "paused", by: "wren" }, "a wait that never ended reads as a plain pause");
  assert.equal(watchHoldSecondsLeft(0, 9001, 10000), 1);
  assert.equal(watchHoldSecondsLeft(0, 0, 10000), 10);
});

test("the playback report says whether a pause or a play was asked for by the app", () => {
  assert.equal(watchEventNote("pause", true), "asked");
  assert.equal(watchEventNote("pause", false), "unasked", "the phone paused the video by itself");
  assert.equal(watchEventNote("play", false), "unasked");
  assert.equal(watchEventNote("waiting", false), "");
  assert.equal(watchEventNote("seeked", true), "");
  assert.match(read("../scripts/app.js"), /video\.addEventListener\(name, \(\) => noteWatch\(name, watchEventNote\(name, performance\.now\(\) < activityUi\.settling\)\)\)/);
});

test("the phone tells the call when a watch or listen plays, so a car can stay in media mode, and the report names the sound route", () => {
  assert.equal(watchPlaysInCall("room-1", true), true);
  assert.equal(watchPlaysInCall("room-1", false), false);
  assert.equal(watchPlaysInCall(null, true), false);
  assert.equal(watchSoundRouteWord({ now: "car", name: "CarPlay", choices: [] }), "car CarPlay");
  assert.equal(watchSoundRouteWord({ now: "speaker", name: "", choices: [] }), "speaker");
  assert.equal(watchSoundRouteWord(null), "none");
  const app = read("../scripts/app.js");
  assert.match(app, /function renderActivityUi\(\) \{\n  tellVoiceWatchPlays\(\);/);
  assert.match(app, /invoke\("watch_playing", \{ on: playing \}\)/);
  assert.match(app, /`sound route \$\{watchSoundRouteWord\(state\.soundRoute\)\}`/);
  assert.equal(app.includes("audioSession.type ="), false);
  assert.equal(app.includes("session.type = "), false);
  const glue = read("../scripts/studio-phone.js");
  assert.match(glue, /tellVoiceWatchPlays\(\);\n  if \(!\$\("pt-room"\) \|\| !vs \|\| !state\.voiceChannelId\) return;/);
});

test("a pause that comes from the phone's sound being interrupted is told apart and counted", () => {
  assert.equal(watchSoundInterrupted("interrupted", ""), true);
  assert.equal(watchSoundInterrupted("active", "interrupted"), true);
  assert.equal(watchSoundInterrupted("active", "running"), false);
  assert.equal(watchSoundInterrupted("", ""), false);
  assert.equal(watchSoundInterrupted("inactive", "suspended"), false);
  const first = watchRecentInterrupts([], 1000);
  assert.deepEqual(first, [1000]);
  const later = watchRecentInterrupts([1000, 5000], 1000 + WATCH_INTERRUPT_WINDOW_MS);
  assert.deepEqual(later, [5000, 1000 + WATCH_INTERRUPT_WINDOW_MS], "old interruptions stop counting");
  assert.equal(watchRecentInterrupts([1, 2, 3], 4).length > WATCH_INTERRUPT_MAX, true, "a fourth in a row is past the limit");
});

test("Listen together plays links and files without a picture, and a YouTube player stays in view", () => {
  assert.equal(watchShowsPicture("watch", "link"), true);
  assert.equal(watchShowsPicture("watch", "plex"), true);
  assert.equal(watchShowsPicture("listen", "link"), false);
  assert.equal(watchShowsPicture("listen", "attachment"), false);
  assert.equal(watchShowsPicture("listen", "youtube"), true);
  assert.match(room, /function watchPictured\(run = activityUi\.run\) \{\n  return Boolean\(run\) && watchShowsPicture\(run\.kind, watchSourceKind\(run\.activity\)\);\n\}/);
  assert.match(room, /\$\("activity-watch"\)\.classList\.toggle\("audio-only", !pictured\);/);
  assert.match(room, /if \(full && !watchUi\.wasFull && drawn && pictured && watchOnPhone\(\) && watchStartFull\(\)\) watchUi\.turned = true;/);
  assert.match(room, /if \(!video \|\| !watchPictured\(\) \|\| !activityVideoLoaded\(video\) \|\| !video\.videoWidth\) return false;/);
  assert.doesNotMatch(read("../scripts/app.js"), /classList\.toggle\("audio-only"/);
  const audio = 'html[data-look="studio"] .activity-watch.audio-only';
  assert.ok(css.includes(`${audio} .activity-screen > video { visibility: hidden; }`));
  assert.ok(css.includes(`${audio} .activity-screen.drawn .watch-tools { opacity: 1; visibility: visible; }`));
  assert.ok(css.includes(`${audio} :is(#watch-captions, #watch-pip, #activity-full, #watch-side-key, #watch-mic) { display: none; }`));
  assert.ok(css.includes('html[data-look="studio"] .activity-panel.mini .activity-watch.audio-only .activity-screen { flex: 0 0 3px; height: 3px; min-height: 0; }'));
  assert.doesNotMatch(css, /audio-only[^{]*#activity-youtube/);
});

test("the add box asks for a link in words that fit it, beside Up next or on its own row", () => {
  assert.match(page, /<input id="activity-queue-input" type="text" placeholder="Paste a YouTube link" data-i18n-placeholder="ui\.watch\.paste-a-youtube-link"/);
  assert.match(read("../scripts/app.js"), /const ask = run\.kind === "listen" \? t\("ui\.watch\.paste-a-youtube-or-song-link"\) : t\("ui\.watch\.paste-a-youtube-link"\);/);
  assert.ok(css.includes('html[data-look="studio"] .watch-adder { grid-column: 1 / -1; grid-row: 2; justify-self: end; display: flex; align-items: center; justify-content: flex-end; gap: 8px; width: min(100% - 132px, 560px); min-width: 0; }'));
  assert.ok(css.includes('html[data-look="studio"][data-fit="slim"] .watch-adder { display: none; flex-wrap: wrap; justify-content: flex-start; justify-self: stretch; width: auto; }'));
  assert.ok(css.includes('html[data-look="studio"]:not([data-fit="slim"]) .activity-panel:not(.mini) .activity-watch { container: watch / inline-size; }'));
});

test("a channel's activity tag never shows half a word in the desktop channel list", () => {
  const studio = read("../styles/studio.css");
  const pill = 'html[data-look="studio"]:not([data-fit="slim"]) .voice-channel';
  assert.ok(studio.includes(`${pill} .voice-activity-pill { flex: none; }`));
  assert.ok(studio.includes(`${pill}.activity-channel .voice-activity-pill { justify-content: center; width: 22px; padding: 0; }`));
  assert.ok(studio.includes(`${pill}.activity-channel .voice-activity-pill > span { display: none; }`));
  assert.doesNotMatch(studio, /voice-activity-pill \{[^}]*overflow: hidden/);
});

test("the report says what the copy of the video's sound carries and what became of it", () => {
  assert.equal(watchSoundIsLoud(new Float32Array(960)), false);
  assert.equal(watchSoundIsLoud(Float32Array.from([0, 0.0005, -0.2])), true);
  assert.deepEqual(watchSoundCopyWords(null, null), []);
  const sent = { ...watchSoundSent(), pieces: 500, loud: 0 };
  assert.deepEqual(watchSoundCopyWords(sent, null), ["copy sent 500 with sound 0 refused 0"]);
  const refused = watchSoundRefused(watchSoundRefused(sent, "expected the movie sound"), `${"x".repeat(80)}`);
  assert.equal(watchSoundCopyWords(refused, null)[0], `copy sent 500 with sound 0 refused 2 (${"x".repeat(60)})`);
  const arrived = { pieces: 498, sounding: 470, late: 3, placed: 1, readMs: 9960, aheadMs: 52, depthMs: 55, micDb: -31, sentDb: -62 };
  assert.deepEqual(watchSoundCopyWords({ ...sent, loud: 471 }, arrived), [
    "copy sent 500 with sound 471 refused 0",
    "copy arrived 498 with sound 470 late 3 placed 1",
    "copy 52 ms ahead of 55 read 10 s",
    "mic -31 dB sent -62 dB while the video sounds",
  ]);
});

test("the playback report names the sound format even when the player gives it no codec name", () => {
  assert.equal(watchStreamFormats({ audio: { codec: "mp4a.40.5", container: "audio/mp4" }, video: { codec: "avc1.64081f", container: "video/mp4" } }), "mp4a.40.5, avc1.64081f");
  assert.equal(watchStreamFormats({ audio: { codec: "", container: "audio/mpeg" }, video: { codec: "avc1.64081f", container: "video/mp4" } }), "audio/mpeg, avc1.64081f");
  assert.equal(watchStreamFormats({ video: { codec: "avc1.64081f" } }), "avc1.64081f");
  assert.equal(watchStreamFormats({ audio: null }), null);
  assert.equal(watchStreamFormats(undefined), null);
});

test("a Plex stream that fails says why: format, sign-in, access, server error, lost server", () => {
  globalThis.t = (key, vars) => (vars ? `${key}:${Object.values(vars).join(",")}` : key);
  try {
    assert.equal(plexStreamProblem("bufferAddCodecError", 0, "hvc1.2.4.L153"), "ui.plex-cant-play-format-named:hvc1.2.4.L153");
    assert.equal(plexStreamProblem("manifestIncompatibleCodecsError", 0, null), "ui.plex-cant-play-format");
    assert.equal(plexStreamProblem("manifestLoadError", 401), "ui.plex-sign-in-expired");
    assert.equal(plexStreamProblem("manifestLoadError", 403), "ui.plex-no-access");
    assert.equal(plexStreamProblem("levelLoadError", 404), "ui.plex-stream-ended");
    assert.equal(plexStreamProblem("fragLoadError", 503), "ui.plex-server-error:503");
    assert.equal(plexStreamProblem("manifestLoadError", 400), "ui.plex-server-turned-down-this-stream");
    assert.equal(plexStreamProblem("manifestLoadTimeOut", 0), "ui.plex-is-taking-too-long");
    assert.equal(plexStreamProblem("fragLoadError", 0), "ui.plex-lost-server");
    assert.equal(plexStreamProblem("internalException", 0), null, "unknown problems keep the general message");
    assert.equal(plexPlayerProblem({ code: 3 }, "4K HEVC"), "ui.plex-cant-play-format-named:4K HEVC");
    assert.equal(plexPlayerProblem({ code: 4 }, null), "ui.plex-cant-play-format", "a file the player can't open is its format");
    assert.equal(plexPlayerProblem({ code: 4 }, null, true), null, "a playlist the player can't open may be a refusal, not a format");
    assert.equal(plexPlayerProblem({ code: 2 }), "ui.plex-lost-server");
    assert.equal(plexPlayerProblem(null), null);
  } finally {
    delete globalThis.t;
  }
});
