import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const {
  ACTIVITY_KINDS, PICKER_KINDS, BOARD_CELLS, MARK_X, MARK_O, MARK_NONE, WATCH_SYNC_TOLERANCE_SECS, ACTIVITY_MAX_AVATARS,
  activityKindKey, activityName, activityPillLabel, isVideoLink, isStreamLink, isVideoAttachment, channelVideoAttachments,
  channelSharedVideos, rememberRecentVideo, MAX_RECENT_VIDEOS,
  makeActivity, watchLinkSource, watchAttachmentSource, watchLinkUrl, watchAttachment, watchTitle,
  newActivityRun, handRunTo, ticTacToeWinner, boardFull, gameOver, turnMark, markOf, isParticipant, isPlayer, applyActivityInput, syncInput,
  watchNow, setWatchClockOffset, watchTargetPosition, watchNeedsSeek, watchCatchUp, WATCH_CATCH_UP_REST_MS, WATCH_JUMP_SECS,
  WATCH_STALL_HOLD_MS, WATCH_HOLD_MAX_MS, WATCH_STUCK_JUMP_MS, WATCH_SILENT_STALL_MS, WATCH_HOLE_WAIT_MS, WATCH_HOLE_SECS, WATCH_NUDGE_WAIT_MS, WATCH_NUDGE_TRIES, watchStallStep, watchUnstick, watchSilentStall, watchHoldStands, watchHoldInput, watchHeld, WATCH_HOLD_REST_MS, watchHoldRests, watchPickerStep, activityWelcome, activityParticipants, avatarRow, gameStatus, canMoveAt, canEndActivity,
  YOUTUBE_ORIGIN, YOUTUBE_STATE, youtubeVideoId, watchYouTubeSource, watchYouTubeId, watchSourceKind, youtubeEmbedUrl, youtubeWatchUrl, YOUTUBE_RELAY_PATH, youtubeRelayOrigin, youtubePlayer,
  youtubeCommand, youtubeListening, readYouTubeMessage, youtubePlaying, youtubeExpectedTime, youtubeUserSeeked, youtubeNeedsSeek, youtubeErrorText,
  PLEX_PROVIDER, MEDIA_TITLE_MAX_CHARS, watchPlexSource, mediaActivity, watchPlex, mediaWatchOf,
} = require("../scripts/activities.js");

const NOW = Date.parse("2026-10-20T12:00:00Z");
const names = { me: "you", m1: "ferris", m2: "nova", m3: "sleepy" };
const nameOf = id => names[id] || "Someone";

const game = (starter = "m1") => makeActivity("tictactoe", starter, NOW, "run-1");
const film = (starter = "m1", url = "https://example.org/clips/final.mp4") => makeActivity("watch", starter, NOW, "run-2", watchLinkSource(url));

function seatedGame(starter = "m1", other = "me") {
  const run = newActivityRun(game(starter));
  assert.equal(applyActivityInput(run, "join", other, 1).ok, true);
  return run;
}

test("the picker offers watch, listen and trivia, and tic-tac-toe only still renders", () => {
  assert.deepEqual(PICKER_KINDS.map(k => k.key), ["watch", "listen", "trivia"]);
  assert.deepEqual(PICKER_KINDS.map(k => k.name), ["Watch together", "Listen together", "Trivia night"]);
  assert.deepEqual(ACTIVITY_KINDS.map(k => k.key), ["watch", "listen", "trivia", "tictactoe"]);
  assert.equal(activityName(game()), "Tic-tac-toe");
  assert.ok(ACTIVITY_KINDS.every(k => k.icon && k.blurb && k.pill));
});

test("the wire shape of an activity names its kind the way the backend spells it", () => {
  assert.deepEqual(game(), { id: "run-1", kind: "tic_tac_toe", starter: "m1", started_at: NOW });
  const watch = film();
  assert.deepEqual(watch.kind, { watch: { source: { link: { url: "https://example.org/clips/final.mp4" } } } });
  assert.equal(activityKindKey(game()), "tictactoe");
  assert.equal(activityKindKey(watch), "watch");
  assert.equal(activityKindKey({ kind: "chess" }), null);
  assert.equal(activityName(game()), "Tic-tac-toe");
  assert.equal(activityName(watch), "Watch together");
  assert.equal(activityName(null), "Activity");
  assert.equal(activityPillLabel(game()), "Game");
  assert.equal(activityPillLabel(watch), "Watch");
  assert.equal(activityPillLabel(null), null);
});

test("only direct https video links are accepted", () => {
  assert.ok(isVideoLink("https://example.org/clips/final.mp4"));
  assert.ok(isVideoLink("https://example.org/a/b.WEBM?token=1#t=10"));
  assert.ok(isVideoLink("https://example.org/talk.ogg"));
  assert.ok(isVideoLink("https://example.org/live/stream.m3u8?token=1"));
  assert.ok(isStreamLink("https://example.org/live/stream.M3U8"));
  assert.ok(!isStreamLink("https://example.org/clips/final.mp4"));
  assert.ok(!isVideoLink("http://example.org/final.mp4"));
  assert.ok(!isVideoLink("https://example.org/watch?v=abc"));
  assert.ok(!isVideoLink("https://example.org/final.mkv"));
  assert.ok(!isVideoLink("https://example.org/.mp4"));
  assert.ok(!isVideoLink("https://example.org"));
  assert.ok(!isVideoLink("https:///final.mp4"));
  assert.ok(!isVideoLink("https://example.org/a b.mp4"));
  assert.ok(!isVideoLink(""));
  assert.ok(!isVideoLink(null));
});

test("videos shared in the open channel are offered newest first, once each, with the newest title known", () => {
  const video = (blob, filename = "clip.mp4") => ({ blob, filename, size_bytes: 10, mime: "video/mp4", provider: null });
  const messages = [
    { author_name: "nova", created_at: "2026-12-01T10:00:00Z", content: "look https://youtu.be/aqz-KE-bpKQ.", previews: [{ url: "https://youtu.be/aqz-KE-bpKQ", title: "Night trains" }], attachments: [] },
    { author_name: "ferris", created_at: "2026-12-01T11:00:00Z", content: "a file https://example.com/a/trailer.mp4 and a page https://example.com/page", attachments: [video("b", "raid.webm"), { blob: "pic", mime: "image/png" }] },
    { author_name: "sleepy", created_at: "2026-12-01T12:00:00Z", content: "again https://www.youtube.com/watch?v=aqz-KE-bpKQ", attachments: [] },
  ];
  const shared = channelSharedVideos(messages);
  assert.deepEqual(shared.map(v => v.key), ["yt:aqz-KE-bpKQ", "link:https://example.com/a/trailer.mp4", "file:b"]);
  assert.equal(shared[0].title, "Night trains");
  assert.equal(shared[0].by, "sleepy");
  assert.equal(shared[2].att.filename, "raid.webm");
  assert.deepEqual(channelSharedVideos(messages, 1).map(v => v.key), ["yt:aqz-KE-bpKQ"]);
  assert.deepEqual(channelSharedVideos(null), []);
});

test("recently watched videos keep the newest first, without repeats, up to the limit", () => {
  let list = [];
  for (let i = 0; i < MAX_RECENT_VIDEOS + 3; i++) list = rememberRecentVideo(list, { video: `video${String(i).padStart(6, "0")}`, title: `Video ${i}`, at: i });
  assert.equal(list.length, MAX_RECENT_VIDEOS);
  assert.equal(list[0].title, `Video ${MAX_RECENT_VIDEOS + 2}`);
  list = rememberRecentVideo(list, { video: list[5].video, title: "Again", at: 99 });
  assert.equal(list[0].title, "Again");
  assert.equal(list.filter(v => v.video === list[0].video).length, 1);
  assert.deepEqual(rememberRecentVideo(list, { video: "bad id", title: "x" }), list);
});

test("attached videos in the open channel are offered newest first without repeats", () => {
  const video = (blob, filename = "clip.mp4") => ({ blob, filename, size_bytes: 10, mime: "video/mp4", provider: null });
  const image = { blob: "pic", filename: "pic.png", size_bytes: 1, mime: "image/png" };
  const messages = [
    { attachments: [video("a")] },
    { attachments: [image, video("b", "raid.webm")] },
    { attachments: [] },
    { attachments: [video("a")] },
  ];
  assert.deepEqual(channelVideoAttachments(messages).map(a => a.blob), ["a", "b"]);
  assert.deepEqual(channelVideoAttachments(messages, 1).map(a => a.blob), ["a"]);
  assert.deepEqual(channelVideoAttachments(null), []);
  assert.ok(isVideoAttachment(video("x")) && !isVideoAttachment(image) && !isVideoAttachment(null));
});

test("a watch source carries either the link or the attachment and knows its title", () => {
  const link = film();
  assert.equal(watchLinkUrl(link), "https://example.org/clips/final.mp4");
  assert.equal(watchAttachment(link), null);
  assert.equal(watchTitle(link), "final.mp4");
  const att = { blob: "clip@mock", filename: "clutch-round.mp4", size_bytes: 18400000, mime: "video/mp4", provider: null };
  const attached = makeActivity("watch", "m1", NOW, "run-3", watchAttachmentSource(att));
  assert.deepEqual(attached.kind.watch.source.attachment.attachment, {
    blob: "clip@mock", filename: "clutch-round.mp4", size_bytes: 18400000, mime_type: "video/mp4", provider: null,
  });
  assert.equal(watchLinkUrl(attached), null);
  assert.deepEqual(watchAttachment(attached), att);
  assert.equal(watchTitle(attached), "clutch-round.mp4");
  assert.equal(watchTitle(game()), "Video");
});

test("a new run seats the starter as X and nobody else yet", () => {
  const run = newActivityRun(game("m1"));
  assert.deepEqual(run.participants, ["m1"]);
  assert.deepEqual(run.players, ["m1"]);
  assert.equal(run.board.length, BOARD_CELLS);
  assert.ok(run.board.every(c => c === MARK_NONE));
  assert.equal(markOf(run, "m1"), MARK_X);
  assert.equal(markOf(run, "me"), MARK_NONE);
  const watch = newActivityRun(film("m1"));
  assert.deepEqual(watch.players, []);
  assert.deepEqual(watch.playback, { playing: false, position: 0, at: null });
});

test("the first to join plays O and later joiners spectate", () => {
  const run = newActivityRun(game("m1"));
  assert.deepEqual(applyActivityInput(run, "join", "me", 1), { ok: true, reason: null, seated: true });
  assert.equal(markOf(run, "me"), MARK_O);
  assert.deepEqual(applyActivityInput(run, "join", "m2", 1), { ok: true, reason: null, seated: false });
  assert.deepEqual(run.players, ["m1", "me"]);
  assert.deepEqual(run.participants, ["m1", "me", "m2"]);
  assert.equal(applyActivityInput(run, "join", "m2", 2).ok, false, "joining twice changes nothing");
  assert.ok(isParticipant(run, "m2") && !isPlayer(run, "m2") && isPlayer(run, "me"));
  assert.deepEqual(activityParticipants(run), ["m1", "me", "m2"]);
});

test("a seat frees when its player leaves and the next joiner takes it", () => {
  const run = seatedGame("m1", "me");
  applyActivityInput(run, "join", "m2", 1);
  assert.equal(applyActivityInput(run, "leave", "me", 2).ok, true);
  assert.deepEqual(run.players, ["m1"]);
  assert.deepEqual(run.participants, ["m1", "m2"]);
  assert.equal(applyActivityInput(run, "join", "m3", 1).seated, true);
  assert.deepEqual(run.players, ["m1", "m3"]);
  assert.equal(applyActivityInput(run, "leave", "m1", 1).ok, false, "the starter ends the activity instead of leaving it");
});

test("moves alternate, respect turns, and stop when the round is over", () => {
  const run = seatedGame("m1", "me");
  assert.equal(turnMark(run.board), MARK_X);
  assert.equal(applyActivityInput(run, { move: { cell: 4 } }, "me", 2).reason, "not your turn");
  assert.equal(applyActivityInput(run, { move: { cell: 9 } }, "m1", 1).reason, "no such cell");
  assert.equal(applyActivityInput(run, { move: { cell: 4 } }, "m1", 2).ok, true);
  assert.equal(run.board[4], MARK_X);
  assert.equal(turnMark(run.board), MARK_O);
  assert.equal(applyActivityInput(run, { move: { cell: 4 } }, "me", 3).reason, "taken");
  assert.equal(applyActivityInput(run, { move: { cell: 0 } }, "m2", 1).reason, "not your turn", "spectators never move");
  assert.equal(applyActivityInput(run, { move: { cell: 0 } }, "me", 4).ok, true);
  for (const [cell, by, seq] of [[1, "m1", 3], [8, "me", 5], [7, "m1", 4]]) assert.equal(applyActivityInput(run, { move: { cell } }, by, seq).ok, true);
  assert.deepEqual(ticTacToeWinner(run.board), { mark: MARK_X, line: [1, 4, 7] });
  assert.ok(gameOver(run.board) && !boardFull(run.board));
  assert.equal(applyActivityInput(run, { move: { cell: 2 } }, "me", 6).reason, "the round is over");
  assert.ok(!canMoveAt(run, "me", 2));
});

test("a move needs two players and a game, not a film", () => {
  const solo = newActivityRun(game("m1"));
  assert.equal(applyActivityInput(solo, { move: { cell: 0 } }, "m1", 1).reason, "waiting for a second player");
  const watch = newActivityRun(film("m1"));
  applyActivityInput(watch, "join", "me", 1);
  assert.equal(applyActivityInput(watch, { move: { cell: 0 } }, "m1", 1).reason, "not a game");
  assert.equal(applyActivityInput(watch, "rematch", "m1", 2).ok, false);
});

test("a full board without three in a row is a draw", () => {
  const run = seatedGame("m1", "me");
  const moves = [[0, "m1"], [1, "me"], [2, "m1"], [4, "me"], [3, "m1"], [5, "me"], [7, "m1"], [6, "me"], [8, "m1"]];
  let seqs = { m1: 10, me: 10 };
  for (const [cell, by] of moves) assert.equal(applyActivityInput(run, { move: { cell } }, by, ++seqs[by]).ok, true, `cell ${cell}`);
  assert.equal(ticTacToeWinner(run.board), null);
  assert.ok(boardFull(run.board) && gameOver(run.board));
  assert.deepEqual(gameStatus(run, "me", nameOf), { text: "Draw", over: true, canRematch: true });
  assert.deepEqual(gameStatus(run, "m2", nameOf), { text: "Draw", over: true, canRematch: false });
});

test("a rematch clears the board and hands X to the other player", () => {
  const run = seatedGame("m1", "me");
  assert.equal(applyActivityInput(run, "rematch", "me", 2).reason, "the round is still going");
  for (const [cell, by, seq] of [[0, "m1", 1], [3, "me", 3], [1, "m1", 2], [4, "me", 4], [2, "m1", 3]]) applyActivityInput(run, { move: { cell } }, by, seq);
  assert.equal(ticTacToeWinner(run.board).mark, MARK_X);
  assert.equal(applyActivityInput(run, "rematch", "m2", 1).reason, "only a player asks for a rematch");
  assert.equal(applyActivityInput(run, "rematch", "me", 5).ok, true);
  assert.ok(run.board.every(c => c === MARK_NONE));
  assert.deepEqual(run.players, ["me", "m1"]);
  assert.equal(markOf(run, "me"), MARK_X);
  assert.ok(canMoveAt(run, "me", 4) && !canMoveAt(run, "m1", 4));
});

test("the status line speaks to the viewer", () => {
  const solo = newActivityRun(game("m1"));
  assert.equal(gameStatus(solo, "me", nameOf).text, "Press Join to play");
  assert.equal(gameStatus(solo, "m1", nameOf).text, "Waiting for someone to join");
  const run = seatedGame("m1", "me");
  assert.deepEqual(gameStatus(run, "me", nameOf), { text: "ferris's turn (X)", over: false, canRematch: false, turn: "m1" });
  assert.equal(gameStatus(run, "m1", nameOf).text, "Your turn (X)");
  assert.equal(gameStatus(run, "m2", nameOf).text, "ferris's turn (X)");
  applyActivityInput(run, { move: { cell: 0 } }, "m1", 1);
  assert.equal(gameStatus(run, "me", nameOf).text, "Your turn (O)");
  for (const [cell, by, seq] of [[3, "me", 2], [1, "m1", 2], [4, "me", 3], [2, "m1", 3]]) applyActivityInput(run, { move: { cell } }, by, seq);
  assert.deepEqual(gameStatus(run, "me", nameOf), { text: "ferris wins", over: true, canRematch: true, line: [0, 1, 2] });
  assert.equal(gameStatus(run, "m1", nameOf).text, "You win");
  assert.deepEqual(gameStatus(newActivityRun(film()), "me", nameOf), { text: "", over: false, canRematch: false });
});

test("repeated or reordered inputs from one sender apply once", () => {
  const run = seatedGame("m1", "me");
  assert.equal(applyActivityInput(run, { move: { cell: 0 } }, "m1", 5).ok, true);
  assert.deepEqual(applyActivityInput(run, { move: { cell: 1 } }, "m1", 5), { ok: false, reason: "stale" });
  assert.deepEqual(applyActivityInput(run, { move: { cell: 1 } }, "m1", 4), { ok: false, reason: "stale" });
  assert.equal(run.board.filter(c => c !== MARK_NONE).length, 1);
  assert.equal(applyActivityInput(run, { move: { cell: 1 } }, "me", 5).ok, true, "another sender has its own counter");
  assert.equal(applyActivityInput(null, "join", "me", 1).ok, false);
  assert.equal(applyActivityInput(run, { teleport: {} }, "me", 6).reason, "unknown input");
});

test("playback inputs move every viewer to the same spot", () => {
  const run = newActivityRun(film("m1"));
  assert.equal(applyActivityInput(run, "join", "me", 2).ok, true);
  assert.equal(applyActivityInput(run, { playback: { playing: true, position: -1, at: NOW } }, "me", 3).reason, "bad position");
  assert.equal(applyActivityInput(run, { playback: { playing: true, position: 10, at: NOW } }, "me", 4).missedJoin, false);
  assert.deepEqual(run.playback, { playing: true, position: 10, at: NOW });
  assert.equal(watchTargetPosition(run.playback, NOW + 2500), 12.5);
  assert.equal(applyActivityInput(run, { playback: { playing: false, position: 30, at: NOW + 3000 } }, "m1", 1).ok, true);
  assert.equal(watchTargetPosition(run.playback, NOW + 60000), 30, "a paused film stays put");
  assert.equal(watchTargetPosition(null, NOW), 0);
  assert.equal(watchTargetPosition({ playing: true, position: 4, at: null }, NOW), 4);
  assert.ok(watchNeedsSeek(10, 11.2) && !watchNeedsSeek(10, 10.9) && !watchNeedsSeek(10, 9.5));
  assert.equal(WATCH_SYNC_TOLERANCE_SECS, 1);
});

test("a device whose clock runs fast plays in step once both read the sync service's clock", () => {
  const tvFastBy = 1400;
  const resumed = { playing: true, position: 600, at: NOW };
  const tvOwnClock = watchTargetPosition(resumed, NOW + 5000 + tvFastBy);
  assert.ok(watchNeedsSeek(watchTargetPosition(resumed, NOW + 5000), tvOwnClock), "by its own clock the TV jumps 1.4 s ahead");
  assert.equal(setWatchClockOffset(-tvFastBy), -tvFastBy);
  assert.equal(watchTargetPosition(resumed, watchNow(NOW + 5000 + tvFastBy)), watchTargetPosition(resumed, NOW + 5000));
  setWatchClockOffset(0);
});

test("a missing or absurd service clock leaves the device's own clock in charge", () => {
  assert.equal(setWatchClockOffset(-900), -900);
  assert.equal(watchNow(NOW), NOW - 900);
  for (const offset of [null, undefined, NaN, 11 * 60 * 1000, -11 * 60 * 1000]) assert.equal(setWatchClockOffset(offset), 0);
  assert.equal(watchNow(NOW), NOW);
});

test("playback from someone whose join was missed counts them in", () => {
  const run = newActivityRun(film("m1"));
  const heard = applyActivityInput(run, { playback: { playing: false, position: 42, at: NOW } }, "late", 1);
  assert.equal(heard.ok, true);
  assert.equal(heard.missedJoin, true);
  assert.ok(run.participants.includes("late"));
  assert.deepEqual(run.playback, { playing: false, position: 42, at: NOW });
  assert.equal(applyActivityInput(run, { playback: { playing: true, position: 42, at: NOW } }, "late", 2).missedJoin, false);
  assert.equal(applyActivityInput(newActivityRun(game("m1")), { playback: { playing: true, position: 1, at: NOW } }, "late", 1).reason, "not watching");
});

test("the starter's sync replaces what a late joiner knows", () => {
  const run = newActivityRun(game("m1"));
  const board = [MARK_X, MARK_O, MARK_NONE, MARK_NONE, MARK_X, MARK_NONE, MARK_NONE, MARK_NONE, MARK_NONE];
  const sync = { sync: { participants: ["m2", "m3"], players: ["m1", "m2"], board, playing: false, position: 0, at: 0 } };
  assert.equal(applyActivityInput(run, sync, "m2", 1).reason, "only the starter syncs");
  assert.equal(applyActivityInput(run, sync, "m1", 1).ok, true);
  assert.deepEqual(run.participants, ["m1", "m2", "m3"]);
  assert.deepEqual(run.players, ["m1", "m2"]);
  assert.deepEqual(run.board, board);
  assert.equal(turnMark(run.board), MARK_O);
  const again = applyActivityInput(run, { sync: { ...sync.sync, participants: ["m1", "m3"], board: [1, 2, 3] } }, "m1", 2);
  assert.equal(again.ok, true);
  assert.deepEqual(run.participants, ["m1", "m3"], "the starter is listed once");
  assert.ok(run.board.every(c => c === MARK_NONE), "a malformed board resets");
});

test("the starter's own sync carries the whole run", () => {
  const run = seatedGame("m1", "me");
  applyActivityInput(run, "join", "m2", 1);
  applyActivityInput(run, { move: { cell: 4 } }, "m1", 1);
  const out = syncInput(run, NOW);
  assert.deepEqual(out, {
    sync: { participants: ["me", "m2"], players: ["m1", "me"], board: run.board, playing: false, position: 0, at: NOW },
  });
  const watch = newActivityRun(film("m1"));
  applyActivityInput(watch, "join", "me", 1);
  applyActivityInput(watch, { playback: { playing: true, position: 42, at: NOW - 1000 } }, "me", 2);
  assert.deepEqual(syncInput(watch, NOW).sync, { participants: ["me"], players: [], board: watch.board, playing: true, position: 42, at: NOW - 1000 });
  const fresh = newActivityRun(game("m1"));
  assert.equal(applyActivityInput(fresh, out, "m1", 1).ok, true);
  assert.deepEqual(fresh.players, ["m1", "me"]);
  assert.deepEqual(fresh.board, run.board);
});

test("avatars show players first and fold the rest into a count", () => {
  const run = newActivityRun(game("m1"));
  for (let i = 0; i < 10; i++) applyActivityInput(run, "join", `u${i}`, 1);
  const order = activityParticipants(run);
  assert.deepEqual(order.slice(0, 2), ["m1", "u0"]);
  assert.equal(order.length, 11);
  const row = avatarRow(order);
  assert.equal(row.shown.length, ACTIVITY_MAX_AVATARS);
  assert.equal(row.more, 3);
  assert.deepEqual(avatarRow(["a", "b"]), { shown: ["a", "b"], more: 0 });
  assert.deepEqual(activityParticipants(null), []);
});

test("the starter or a voice moderator ends an activity", () => {
  const run = newActivityRun(game("m1"));
  assert.ok(canEndActivity(run, "m1", {}));
  assert.ok(!canEndActivity(run, "me", { can_move: false, can_mute: false }));
  assert.ok(canEndActivity(run, "me", { can_move: true }));
  assert.ok(canEndActivity(run, "me", { can_mute: true }));
  assert.ok(!canEndActivity(null, "m1", { can_move: true }));
});

test("anyone in the room can end a watch so a stuck one never locks the room", () => {
  const watch = newActivityRun(film("m1"));
  assert.ok(canEndActivity(watch, "me", { can_move: false, can_mute: false }));
  assert.ok(!canEndActivity(newActivityRun(game("m1")), "me", {}));
});

test("the board constants match the backend's cell marks", () => {
  assert.equal(BOARD_CELLS, 9);
  assert.deepEqual([MARK_NONE, MARK_X, MARK_O], [0, 1, 2]);
});

test("YouTube links of every common shape give the video id and nothing else does", () => {
  const id = "dQw4w9WgXcQ";
  for (const url of [
    `https://www.youtube.com/watch?v=${id}`,
    `https://youtube.com/watch?v=${id}&t=42s`,
    `https://m.youtube.com/watch?feature=share&v=${id}`,
    `https://music.youtube.com/watch?v=${id}`,
    `https://youtu.be/${id}?si=abc`,
    `https://www.youtube.com/shorts/${id}`,
    `https://www.youtube.com/live/${id}`,
    `https://www.youtube.com/embed/${id}`,
    `https://www.youtube-nocookie.com/embed/${id}`,
    `youtube.com/watch?v=${id}`,
    ` https://youtu.be/${id} `,
  ]) {
    assert.equal(youtubeVideoId(url), id, url);
  }
  for (const url of [
    "",
    "https://example.org/clips/final.mp4",
    "https://www.youtube.com/watch?v=short",
    "https://www.youtube.com/channel/UCabcdefghijk",
    `https://www.youtube.com.evil.example/watch?v=${id}`,
    `https://evil.example/youtu.be/${id}`,
    `javascript:alert(1)//youtu.be/${id}`,
    `https://youtu.be/${id}x`,
    `https://www.youtube.com/watch?v=${id} extra`,
  ]) {
    assert.equal(youtubeVideoId(url), null, url);
  }
});

test("YouTube sources carry only the video id, matching the backend", () => {
  const tube = makeActivity("watch", "m1", NOW, "run-3", watchYouTubeSource("dQw4w9WgXcQ"));
  assert.deepEqual(tube.kind, { watch: { source: { youtube: { video: "dQw4w9WgXcQ" } } } });
  assert.equal(watchSourceKind(tube), "youtube");
  assert.equal(watchYouTubeId(tube), "dQw4w9WgXcQ");
  assert.equal(watchTitle(tube), "YouTube video");
  assert.equal(watchLinkUrl(tube), null);
  assert.equal(watchAttachment(tube), null);
  assert.equal(watchSourceKind(film()), "link");
  assert.equal(activityKindKey(tube), "watch");
});
test("the YouTube player loads from the privacy-enhanced site and only hears from there", () => {
  assert.equal(YOUTUBE_ORIGIN, "https://www.youtube-nocookie.com");
  const url = new URL(youtubeEmbedUrl("dQw4w9WgXcQ", "http://tauri.localhost"));
  assert.equal(url.origin, YOUTUBE_ORIGIN);
  assert.equal(url.pathname, "/embed/dQw4w9WgXcQ");
  assert.equal(url.searchParams.get("enablejsapi"), "1");
  assert.equal(url.searchParams.get("origin"), "http://tauri.localhost");
  const custom = new URL(youtubeEmbedUrl("dQw4w9WgXcQ", "tauri://localhost"));
  assert.equal(custom.searchParams.get("origin"), null);
  assert.equal(youtubeWatchUrl("dQw4w9WgXcQ"), "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
  assert.deepEqual(JSON.parse(youtubeCommand("seekTo", [12, true])), { event: "command", func: "seekTo", args: [12, true], id: 1, channel: "widget" });
  assert.deepEqual(JSON.parse(youtubeListening()), { event: "listening", id: 1, channel: "widget" });
});

test("an app page that is not on https loads YouTube through the Commy site, so YouTube sees a real web page", () => {
  const web = youtubePlayer("dQw4w9WgXcQ", "https://commy.chat", "commy.chat");
  assert.equal(web.origin, YOUTUBE_ORIGIN);
  assert.equal(new URL(web.url).searchParams.get("origin"), "https://commy.chat");
  for (const origin of ["tauri://localhost", "http://tauri.localhost", "null", ""]) {
    const app = youtubePlayer("dQw4w9WgXcQ", origin, "dev.commy.chat");
    assert.equal(app.origin, "https://dev.commy.chat");
    const url = new URL(app.url);
    assert.equal(url.pathname, YOUTUBE_RELAY_PATH);
    assert.equal(url.searchParams.get("v"), "dQw4w9WgXcQ");
  }
  assert.equal(youtubeRelayOrigin("Staging.Commy.Chat"), "https://staging.commy.chat");
  assert.equal(youtubeRelayOrigin("chat.example.org"), "https://commy.chat");
  assert.equal(youtubeRelayOrigin(""), "https://commy.chat");
  assert.equal(youtubePlayer("dQw4w9WgXcQ", "tauri://localhost", "evil.commy.chat.example").origin, "https://commy.chat");
});

test("player messages turn into ready, errors, states, times, titles and volume", () => {
  assert.deepEqual(readYouTubeMessage('{"event":"onReady"}'), { kind: "ready" });
  assert.deepEqual(readYouTubeMessage('{"event":"onError","info":150}'), { kind: "error", code: 150 });
  assert.deepEqual(readYouTubeMessage('{"event":"onStateChange","info":1}'), { kind: "info", state: YOUTUBE_STATE.PLAYING });
  assert.deepEqual(
    readYouTubeMessage(JSON.stringify({ event: "infoDelivery", info: { currentTime: 31.5, playerState: 2, videoData: { title: " Big Film " } } })),
    { kind: "info", state: YOUTUBE_STATE.PAUSED, time: 31.5, title: "Big Film" },
  );
  assert.deepEqual(readYouTubeMessage({ event: "infoDelivery", info: { currentTime: 4 } }), { kind: "info", time: 4 });
  assert.deepEqual(readYouTubeMessage({ event: "infoDelivery", info: { volume: 50 } }), { kind: "info", volume: 50 });
  assert.equal(readYouTubeMessage({ event: "infoDelivery", info: { volume: 140 } }), null);
  assert.equal(readYouTubeMessage({ event: "infoDelivery", info: { currentTime: -1 } }), null);
  assert.equal(readYouTubeMessage("not json"), null);
  assert.equal(readYouTubeMessage({ event: "somethingNew" }), null);
  assert.equal(readYouTubeMessage(null), null);
});

test("a jump in the player's time counts as a seek, steady playback does not", () => {
  const seen = { state: YOUTUBE_STATE.PLAYING, time: 10, at: NOW };
  assert.equal(youtubeExpectedTime(seen, NOW + 5000), 15);
  assert.equal(youtubeExpectedTime({ ...seen, state: YOUTUBE_STATE.PAUSED }, NOW + 5000), 10);
  assert.equal(youtubeExpectedTime(null, NOW), null);
  assert.ok(!youtubeUserSeeked(seen, 15.4, NOW + 5000));
  assert.ok(youtubeUserSeeked(seen, 60, NOW + 5000));
  assert.ok(youtubeUserSeeked({ ...seen, state: YOUTUBE_STATE.PAUSED }, 4, NOW + 5000));
  assert.ok(!youtubeUserSeeked(null, 60, NOW));
  assert.ok(youtubePlaying(YOUTUBE_STATE.PLAYING) && youtubePlaying(YOUTUBE_STATE.BUFFERING));
  assert.ok(!youtubePlaying(YOUTUBE_STATE.PAUSED) && !youtubePlaying(YOUTUBE_STATE.CUED) && !youtubePlaying(YOUTUBE_STATE.ENDED));
  assert.ok(!youtubeNeedsSeek(10, 11.5) && youtubeNeedsSeek(10, 12.5));
});

test("YouTube errors read as plain reasons", () => {
  assert.match(youtubeErrorText(100), /removed or made private/);
  for (const code of [101, 150, 153, 5]) assert.match(youtubeErrorText(code), /won't play this video here/);
});


const plexWatch = (starter = "m1") => ({ id: "run-9", media: { provider: "plex", library: "5f2c9e1a7b", item: "4512", title: "Night Train (2019)" }, starter, started_at: NOW });

test("a Plex media watch reads as a watch activity with a plex source", () => {
  const activity = mediaActivity(plexWatch());
  assert.equal(activityKindKey(activity), "watch");
  assert.equal(watchSourceKind(activity), "plex");
  assert.equal(watchTitle(activity), "Night Train (2019)");
  assert.deepEqual(watchPlex(activity), { library: "5f2c9e1a7b", item: "4512", title: "Night Train (2019)" });
  assert.equal(activity.starter, "m1");
  assert.equal(activity.id, "run-9");
});

test("a Plex activity goes back on the wire as the same media watch", () => {
  assert.deepEqual(mediaWatchOf(mediaActivity(plexWatch())), plexWatch());
  assert.equal(mediaWatchOf(film()), null);
  assert.equal(mediaActivity({ ...plexWatch(), media: { ...plexWatch().media, provider: "other" } }), null);
  assert.equal(mediaActivity(null), null);
});

test("Plex sources keep titles plain and short and refuse odd keys", () => {
  assert.equal(PLEX_PROVIDER, "plex");
  const long = watchPlexSource("a", "1", "x".repeat(MEDIA_TITLE_MAX_CHARS + 30));
  assert.equal(long.plex.title.length, MEDIA_TITLE_MAX_CHARS);
  assert.equal(watchPlexSource("a", "1", " Line\nbreak ").plex.title, "Line break");
  const odd = makeActivity("watch", "m1", NOW, "run-3", watchPlexSource("../a", "1", "T"));
  assert.equal(watchPlex(odd), null);
  assert.equal(mediaWatchOf(odd), null);
});

test("a Plex listen goes out as a media watch marked listen and comes back as listening", () => {
  const song = mediaActivity({ ...plexWatch(), listen: true });
  assert.equal(activityKindKey(song), "listen");
  assert.deepEqual(mediaWatchOf(song), { ...plexWatch(), listen: true });
  assert.equal(activityKindKey(mediaActivity({ ...plexWatch(), listen: false })), "watch");
});

test("a video that falls behind while buffering waits instead of chasing the clock", () => {
  const view = { playing: true, buffering: false, buffered: [[0, 40]], lastJumpAt: 0, now: 100_000 };
  assert.equal(watchCatchUp(30, 30.5, view), "none");
  assert.equal(watchCatchUp(30, 35, view), "seek");
  assert.equal(watchCatchUp(30, 39.8, view), "jump");
  assert.equal(watchCatchUp(30, 50, { ...view, buffering: true }), "wait");
  assert.equal(watchCatchUp(30, 33, { ...view, buffered: [[0, 32]] }), "wait");
  assert.equal(watchCatchUp(30, 30 + WATCH_JUMP_SECS, { ...view, buffered: [[0, 32]] }), "jump");
  assert.equal(watchCatchUp(30, 50, view), "jump");
  assert.equal(watchCatchUp(30, 50, { ...view, lastJumpAt: view.now - WATCH_CATCH_UP_REST_MS + 1000 }), "wait");
  assert.equal(watchCatchUp(30, 50, { ...view, lastJumpAt: view.now - WATCH_CATCH_UP_REST_MS - 1 }), "jump");
});

test("a video stuck buffering for a long time jumps to where everyone is", () => {
  const view = { playing: true, buffering: true, buffered: [[0, 32]], lastJumpAt: 0, now: 100_000 };
  assert.equal(watchCatchUp(30, 50, { ...view, stuckMs: WATCH_STUCK_JUMP_MS - 1 }), "wait");
  assert.equal(watchCatchUp(30, 50, { ...view, stuckMs: WATCH_STUCK_JUMP_MS }), "jump");
  assert.equal(watchCatchUp(30, 33, { ...view, stuckMs: WATCH_STUCK_JUMP_MS }), "wait");
  assert.equal(watchCatchUp(30, 50, { ...view, stuckMs: WATCH_STUCK_JUMP_MS, lastJumpAt: view.now - 1000 }), "wait");
});

test("a waiting video only holds everyone once it has really stopped moving", () => {
  const stall = { at: 10_000, from: 3.6 };
  const stopped = { time: 3.6, paused: false, seeking: false };
  const room = { playing: true, now: 10_000 + WATCH_STALL_HOLD_MS };
  assert.equal(watchStallStep(null, stopped, room), "none");
  assert.equal(watchStallStep(stall, stopped, { ...room, now: room.now - 1 }), "none");
  assert.equal(watchStallStep(stall, stopped, room), "hold");
  assert.equal(watchStallStep(stall, { ...stopped, time: 5.2 }, room), "clear");
  assert.equal(watchStallStep(stall, { ...stopped, time: 3.7 }, room), "hold");
  assert.equal(watchStallStep(stall, { ...stopped, time: 9, seeking: true }, room), "hold");
  assert.equal(watchStallStep(stall, { ...stopped, paused: true }, room), "none");
  assert.equal(watchStallStep(stall, stopped, { ...room, playing: false }), "none");
});

test("a hold ends when the video moves again, and gives up after a while so the others carry on", () => {
  const held = { at: 10_000, from: 3.6, heldAt: 11_500, heldFrom: 3.6 };
  const stopped = { time: 3.6, paused: false, seeking: false };
  assert.equal(watchStallStep(held, stopped, { playing: false, now: 12_000 }), "none");
  assert.equal(watchStallStep(held, { ...stopped, time: 3.95 }, { playing: false, now: 12_000 }), "resume");
  assert.equal(watchStallStep(held, stopped, { playing: false, now: 11_500 + WATCH_HOLD_MAX_MS }), "release");
  const released = { at: 10_000, from: 3.6, released: true };
  assert.equal(watchStallStep(released, stopped, { playing: true, now: 60_000 }), "none");
  assert.equal(watchStallStep(released, { ...stopped, time: 4.4 }, { playing: true, now: 60_000 }), "clear");
});

test("a video stuck just before loaded video hops over the hole", () => {
  const stall = { at: 10_000, from: 3.63 };
  const video = { time: 3.63, paused: false, seeking: false };
  const view = { now: 10_000 + WATCH_HOLE_WAIT_MS, buffered: [[0, 3.65], [3.92, 11.9]] };
  const hop = watchUnstick(stall, video, view);
  assert.equal(hop.how, "hop");
  assert.ok(Math.abs(hop.to - 3.97) < 1e-9);
  assert.equal(watchUnstick(stall, video, { ...view, now: view.now - 1 }), null);
  assert.equal(watchUnstick(stall, { ...video, paused: true }, view), null);
  assert.equal(watchUnstick(stall, { ...video, seeking: true }, view), null);
  assert.equal(watchUnstick(null, video, view), null);
  assert.equal(watchUnstick(stall, video, { ...view, buffered: [[0, 3.65]] }), null);
  assert.equal(watchUnstick(stall, video, { ...view, buffered: [[0, 3.65], [3.65 + WATCH_HOLE_SECS + 0.1, 20]] }), null);
  assert.equal(watchUnstick({ ...stall, hopped: hop.to }, video, view), null);
  assert.ok(Math.abs(watchUnstick(stall, { ...video, time: 0 }, { ...view, buffered: [[0.3, 8]] }).to - 0.35) < 1e-9);
});

test("a video stuck with loaded video ahead gets a few small nudges, spaced out", () => {
  const stall = { at: 10_000, from: 2 };
  const video = { time: 2, paused: false, seeking: false };
  const view = { now: 10_000 + WATCH_NUDGE_WAIT_MS, buffered: [[0, 30]] };
  assert.equal(watchUnstick(stall, video, { ...view, now: view.now - 1 }), null);
  assert.deepEqual(watchUnstick(stall, video, view), { how: "nudge", to: 2.1 });
  assert.equal(watchUnstick({ ...stall, nudges: 1 }, video, view), null);
  assert.deepEqual(watchUnstick({ ...stall, nudges: 1 }, video, { ...view, now: 10_000 + WATCH_NUDGE_WAIT_MS * 2 }), { how: "nudge", to: 2.2 });
  assert.equal(watchUnstick({ ...stall, nudges: WATCH_NUDGE_TRIES }, video, { ...view, now: 10_000 + WATCH_NUDGE_WAIT_MS * 9 }), null);
  assert.equal(watchUnstick(stall, { ...video, paused: true }, view), null);
});

test("a video that stops without saying so is noticed", () => {
  const seen = { time: 12, at: 50_000 };
  const video = { time: 12, paused: false, seeking: false, ended: false };
  const room = { playing: true, now: 50_000 + WATCH_SILENT_STALL_MS };
  assert.equal(watchSilentStall(seen, video, room), true);
  assert.equal(watchSilentStall(seen, video, { ...room, now: room.now - 1 }), false);
  assert.equal(watchSilentStall(seen, { ...video, time: 12.4 }, room), false);
  assert.equal(watchSilentStall(seen, { ...video, paused: true }, room), false);
  assert.equal(watchSilentStall(seen, { ...video, ended: true }, room), false);
  assert.equal(watchSilentStall(seen, video, { ...room, playing: false }), false);
  assert.equal(watchSilentStall(null, video, room), false);
});

test("a hold stands until someone else plays or moves the video", () => {
  const held = { at: 10_000, from: 3.6, heldAt: 11_500, heldFrom: 3.6 };
  assert.equal(watchHoldStands(held, { playing: false, position: 3.6, at: 11_500 }), true);
  assert.equal(watchHoldStands(held, { playing: false, position: 4.1, at: 11_500 }), true);
  assert.equal(watchHoldStands(held, { playing: true, position: 3.6, at: 12_000 }), false);
  assert.equal(watchHoldStands(held, { playing: false, position: 90, at: 12_000 }), false);
  assert.equal(watchHoldStands({ at: 10_000, from: 3.6 }, { playing: false, position: 3.6 }), false);
  assert.equal(watchHoldStands(null, { playing: false, position: 3.6 }), false);
});

test("going back, following someone while paused, or following someone who moved the video always seeks", () => {
  const view = { playing: true, buffering: true, buffered: [], lastJumpAt: 99_000, now: 100_000 };
  assert.equal(watchCatchUp(50, 20, view), "seek");
  assert.equal(watchCatchUp(20, 50, { ...view, playing: false }), "seek");
  assert.equal(watchCatchUp(20, 23, { ...view, follow: true }), "seek");
});

test("a pause sent while waiting for a slow viewer is marked on the message older apps already read", () => {
  const hold = watchHoldInput(42.5, 5000);
  assert.deepEqual(hold, { playing: false, position: 42.5, at: -5000 });
  assert.equal(watchHeld(hold), true);
  assert.equal(watchHeld({ playing: false, position: 42.5, at: 5000 }), false);
  assert.equal(watchHeld({ playing: true, position: 42.5, at: 5000 }), false);
  assert.equal(watchHeld({ playing: false, position: 0, at: null }), false);
  assert.equal(watchHeld(null), false);
  assert.equal(watchTargetPosition(hold, 9000), 42.5);
  const run = newActivityRun(film("m1"));
  assert.equal(applyActivityInput(run, { playback: hold }, "m1", 1).ok, true);
  assert.equal(watchHeld(run.playback), true);
  assert.equal(syncInput(run, 7000).sync.at, -5000);
});

test("a wait for a quality or subtitle change ends by itself, and a viewer who was let go does not stop the room again right away", () => {
  const hold = { at: 1000 };
  const waiting = watchHoldInput(12, 1000);
  assert.equal(watchPickerStep(null, waiting, 5000), "none");
  assert.equal(watchPickerStep(hold, waiting, 1000 + WATCH_HOLD_MAX_MS - 1), "none");
  assert.equal(watchPickerStep(hold, waiting, 1000 + WATCH_HOLD_MAX_MS), "release");
  assert.equal(watchPickerStep(hold, { playing: true, position: 12, at: 2000 }, 3000), "over", "someone pressed play");
  assert.equal(watchPickerStep(hold, { playing: false, position: 12, at: 2000 }, 3000), "over", "someone paused on purpose");
  assert.equal(watchHoldRests(0, 5000), false);
  assert.equal(watchHoldRests(5000, 5000 + WATCH_HOLD_REST_MS - 1), true);
  assert.equal(watchHoldRests(5000, 5000 + WATCH_HOLD_REST_MS), false);
  const stall = { at: 50000, from: 3 };
  const stopped = { time: 3, paused: false, seeking: false };
  const room = { playing: true, now: 50000 + WATCH_STALL_HOLD_MS };
  assert.equal(watchStallStep(stall, stopped, room), "hold");
  assert.equal(watchStallStep(stall, stopped, { ...room, letGoAt: room.now - 1000 }), "none", "the room was let go a second ago");
  assert.equal(watchStallStep(stall, stopped, { ...room, letGoAt: room.now - WATCH_HOLD_REST_MS }), "hold");
});

test("someone who walks into a room where something is running sees it with a way to join", () => {
  assert.deepEqual(activityWelcome({ mine: false, joined: false, pinned: false, arriving: true }), { open: true, step: "none" });
  assert.deepEqual(activityWelcome({ mine: false, joined: false, pinned: false, arriving: false }), { open: false, step: "invite" });
  assert.deepEqual(activityWelcome({ mine: false, joined: false, pinned: true, arriving: true }), { open: true, step: "join" });
  assert.deepEqual(activityWelcome({ mine: false, joined: false, pinned: true, arriving: false }), { open: true, step: "join" });
  assert.deepEqual(activityWelcome({ mine: true, joined: true, pinned: false, arriving: false }), { open: true, step: "none" });
  assert.deepEqual(activityWelcome({ mine: false, joined: true, pinned: false, arriving: false }), { open: false, step: "none" });
});

const spotifyHelpers = require("../scripts/activities.js");
const SPOTIFY_ALBUM = "4hT2abcdefghijklmnopqR";

test("Spotify song, album and playlist links are read and other links are not", () => {
  const { spotifyShareOf, spotifyShareLink } = spotifyHelpers;
  assert.deepEqual(spotifyShareOf(`https://open.spotify.com/album/${SPOTIFY_ALBUM}?si=abc`), { kind: "album", id: SPOTIFY_ALBUM });
  assert.deepEqual(spotifyShareOf(`https://open.spotify.com/intl-es/track/${SPOTIFY_ALBUM}`), { kind: "track", id: SPOTIFY_ALBUM });
  assert.equal(spotifyShareOf(`http://open.spotify.com/album/${SPOTIFY_ALBUM}`), null);
  assert.equal(spotifyShareOf(`https://open.spotify.com.evil.example/album/${SPOTIFY_ALBUM}`), null);
  assert.equal(spotifyShareOf(`https://open.spotify.com/artist/${SPOTIFY_ALBUM}`), null);
  assert.equal(spotifyShareOf("https://open.spotify.com/album/short"), null);
  assert.equal(spotifyShareLink("playlist", SPOTIFY_ALBUM), `https://open.spotify.com/playlist/${SPOTIFY_ALBUM}`);
  assert.equal(spotifyShareLink("artist", SPOTIFY_ALBUM), null);
});

test("only Spotify short links and social sessions count as Jam links", () => {
  const { isSpotifyJamLink } = spotifyHelpers;
  assert.equal(isSpotifyJamLink("https://spotify.link/jT8kQ4aB"), true);
  assert.equal(isSpotifyJamLink("https://open.spotify.com/socialsession/3f0a-91bc_Z"), true);
  assert.equal(isSpotifyJamLink("https://spotify.link/a/b"), false);
  assert.equal(isSpotifyJamLink("https://spotify.link.evil.example/abc"), false);
  assert.equal(isSpotifyJamLink(`https://open.spotify.com/album/${SPOTIFY_ALBUM}`), false);
  assert.equal(isSpotifyJamLink(null), false);
});

test("a Spotify share goes out as a media watch with its note and comes back the same", () => {
  const { watchSpotifySource, watchSpotify, mediaWatchOf, mediaActivity, watchSourceKind, SPOTIFY_PROVIDER } = spotifyHelpers;
  const share = makeActivity("listen", "me", NOW, "run-7", watchSpotifySource("album", SPOTIFY_ALBUM, "Night Swim", "Paper Comets", "https://spotify.link/jT8kQ4aB"));
  assert.equal(watchSourceKind(share), "spotify");
  assert.equal(watchTitle(share), "Night Swim");
  const watch = mediaWatchOf(share);
  assert.deepEqual(watch, {
    id: "run-7",
    media: { provider: SPOTIFY_PROVIDER, library: "album", item: SPOTIFY_ALBUM, title: "Night Swim" },
    starter: "me",
    started_at: NOW,
    listen: true,
    note: { subtitle: "Paper Comets", join: "https://spotify.link/jT8kQ4aB" },
  });
  assert.deepEqual(watchSpotify(mediaActivity(watch)), watchSpotify(share));
  const odd = watchSpotifySource("album", SPOTIFY_ALBUM, "Night Swim", "a\nb", "https://evil.example/jam");
  assert.equal(odd.spotify.join, null, "a link that isn't a Jam is dropped");
  assert.equal(odd.spotify.subtitle, "a b");
  assert.equal(mediaActivity({ ...watch, note: null }).kind.watch.source.spotify.join, null);
});

test("a run handed to an heir keeps its place and watchers but drops the one who left", () => {
  const run = newActivityRun(film("m1"));
  applyActivityInput(run, "join", "m2", 1);
  applyActivityInput(run, "join", "me", 1);
  applyActivityInput(run, { playback: { playing: true, position: 310, at: NOW } }, "m2", 2);
  assert.equal(handRunTo(run, film("m1")), null, "same starter, nothing to hand on");
  assert.equal(handRunTo(run, { ...film("me"), id: "run-9" }), null, "another run is not a hand-over");
  assert.equal(handRunTo(run, film("me")), "m1");
  assert.equal(run.starter, "me");
  assert.deepEqual(run.participants, ["me", "m2"]);
  assert.deepEqual(run.playback, { playing: true, position: 310, at: NOW });
  assert.equal(applyActivityInput(run, { sync: { participants: [], playing: false, position: 0, at: NOW } }, "m1", 3).ok, false, "the one who left no longer syncs");
  assert.equal(syncInput(run, NOW).sync.position, 310);
  assert.equal(handRunTo(null, film("me")), null);
});
