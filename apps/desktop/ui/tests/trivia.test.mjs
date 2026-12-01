import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const trivia = require("../scripts/trivia.js");
Object.assign(globalThis, trivia);
const packs = require("../scripts/trivia-packs.js");
Object.assign(globalThis, packs);
const activities = require("../scripts/activities.js");
Object.assign(globalThis, activities);
const queue = require("../scripts/activity-queue.js");

const {
  TRIVIA_BASE_POINTS, TRIVIA_SPEED_POINTS, triviaText, triviaSetup, triviaQuestion, packQuestion, parseTriviaQuestions, shuffledCopy, shuffleChoices, triviaDeck,
  scoresFromWire, scoresToWire, answerPoints, scoreTriviaRound, everyoneAnswered, triviaAskInput, triviaRevealInput, triviaStandings, triviaSecondsLeft, triviaShare,
} = trivia;
const { TRIVIA_PACKS, TRIVIA_MIXED_PACK, TRIVIA_OWN_PACK, triviaPackChoices, triviaPackQuestions, triviaPackName, triviaHostPlays, triviaAnswerers } = packs;
const { makeActivity, newActivityRun, applyActivityInput, activityKindKey, activityName, watchLinkSource, watchYouTubeSource, watchTitle, isAudioLink, isListenLink, channelSongAttachments, runPlaysMedia } = activities;

const NOW = Date.parse("2026-12-01T18:00:00Z");
const seq = (() => {
  let n = 0;
  return () => ++n;
})();

function quizRun(pack = "general", rounds = 3, seconds = 20) {
  return newActivityRun(makeActivity("trivia", "host", NOW, "quiz-1", triviaSetup(pack, rounds, seconds)));
}

const item = { question: "Which planet is closest to the Sun?", choices: ["Venus", "Mercury", "Mars"], correct: 1 };

test("a trivia run starts ready with its setup and reads as Trivia night", () => {
  const run = quizRun("science", 5, 30);
  assert.equal(activityKindKey(run.activity), "trivia");
  assert.equal(activityName(run.activity), "Trivia night");
  assert.deepEqual(run.activity.kind, { watch: { source: { link: { url: "" } } } });
  assert.deepEqual(run.activity.more, { trivia: { pack: "science", rounds: 5, seconds: 30 } });
  assert.equal(watchSource(run.activity), null);
  assert.equal(run.trivia.phase, "ready");
  assert.equal(run.trivia.rounds, 5);
  assert.equal(runPlaysMedia(run), false);
});

test("setup keeps rounds and seconds in range and falls back to the defaults", () => {
  assert.deepEqual(triviaSetup("general", 99, 1), { pack: "general", rounds: 30, seconds: 5 });
  assert.deepEqual(triviaSetup("general", "x", "y"), { pack: "general", rounds: 10, seconds: 20 });
  assert.equal(triviaText(" a\n b\u0000c ", 10), "a b c");
});

test("a question needs 2 to 4 different answers and one right one", () => {
  assert.ok(triviaQuestion("Q?", ["a", "b"], 0));
  assert.equal(triviaQuestion("Q?", ["a"], 0), null);
  assert.equal(triviaQuestion("Q?", ["a", "b", "c", "d", "e"], 0), null);
  assert.equal(triviaQuestion("Q?", ["a", "A"], 0), null, "answers must differ");
  assert.equal(triviaQuestion("Q?", ["a", "b"], 2), null);
  assert.equal(triviaQuestion("", ["a", "b"], 0), null);
});

test("written questions put the right answer first with a star and skip broken ones", () => {
  const text = "Which planet is closest to the Sun?\n* Mercury\nVenus\nMars\n\nNo right answer here?\nOne\nTwo\n\r\nTwo stars?\n*A\n*B\n\nHow many legs does a spider have?\nSix\n*Eight\n";
  const { questions, skipped } = parseTriviaQuestions(text);
  assert.equal(skipped, 2);
  assert.deepEqual(questions[0], { question: "Which planet is closest to the Sun?", choices: ["Mercury", "Venus", "Mars"], correct: 0 });
  assert.deepEqual(questions[1], { question: "How many legs does a spider have?", choices: ["Six", "Eight"], correct: 1 });
});

test("every built-in pack has 20 good questions and the picker lists mixed, the packs, then your own", () => {
  for (const pack of TRIVIA_PACKS) {
    const questions = triviaPackQuestions(pack.key);
    assert.equal(questions.length, 20, pack.key);
    assert.equal(pack.questions.map(packQuestion).filter(Boolean).length, 20, pack.key);
  }
  assert.equal(triviaPackQuestions(TRIVIA_MIXED_PACK).length, TRIVIA_PACKS.length * 20);
  const keys = triviaPackChoices().map(choice => choice.key);
  assert.equal(keys[0], TRIVIA_MIXED_PACK);
  assert.equal(keys[keys.length - 1], TRIVIA_OWN_PACK);
  assert.equal(triviaPackName("music"), "Music");
  assert.equal(triviaPackName("made-up"), "made-up");
  const texts = TRIVIA_PACKS.flatMap(pack => pack.questions.map(q => q.q));
  assert.equal(new Set(texts).size, texts.length, "no question repeats across packs");
});

test("a deck takes as many questions as asked and shuffles answers without losing the right one", () => {
  const questions = triviaPackQuestions("general");
  let n = 0;
  const random = () => ((n = (n * 9301 + 49297) % 233280) / 233280);
  const deck = triviaDeck(questions, 5, random);
  assert.equal(deck.length, 5);
  for (const card of deck) {
    const source = questions.find(q => q.question === card.question);
    assert.equal(card.choices[card.correct], source.choices[source.correct]);
    assert.deepEqual([...card.choices].sort(), [...source.choices].sort());
  }
  assert.equal(triviaDeck(questions, 0).length, 0);
  assert.deepEqual(shuffledCopy([1, 2, 3], () => 0.999), [1, 2, 3]);
  assert.equal(shuffleChoices(item, () => 0).choices.length, 3);
});

test("only the host asks and reveals, and each player answers once while the question is open", () => {
  const run = quizRun();
  const ask = triviaAskInput(item, 1, NOW + 20_000, {});
  assert.equal(applyActivityInput(run, ask, "player", seq()).ok, false);
  assert.equal(applyActivityInput(run, ask, "host", seq()).ok, true);
  assert.equal(run.trivia.phase, "asking");
  assert.deepEqual(run.trivia.choices, item.choices);
  assert.equal(applyActivityInput(run, { answer: { round: 2, choice: 0 } }, "player", seq()).ok, false, "wrong round");
  assert.equal(applyActivityInput(run, { answer: { round: 1, choice: 3 } }, "player", seq()).ok, false, "no such answer");
  assert.equal(applyActivityInput(run, { answer: { round: 1, choice: 1 } }, "player", seq()).ok, true);
  assert.equal(applyActivityInput(run, { answer: { round: 1, choice: 0 } }, "player", seq()).ok, false, "already answered");
  assert.equal(applyActivityInput(run, triviaRevealInput(1, 1, { player: 150 }), "player", seq()).ok, false);
  assert.equal(applyActivityInput(run, triviaRevealInput(1, 1, { player: 150 }), "host", seq()).ok, true);
  assert.equal(run.trivia.phase, "revealed");
  assert.deepEqual(run.trivia.gained, { player: 150 });
  assert.equal(applyActivityInput(run, { answer: { round: 1, choice: 1 } }, "late", seq()).ok, false, "too late");
});

test("a re-sent question keeps answers and a re-sent reveal keeps what each player gained", () => {
  const run = quizRun();
  applyActivityInput(run, triviaAskInput(item, 1, NOW + 20_000, {}), "host", seq());
  applyActivityInput(run, { answer: { round: 1, choice: 1 } }, "player", seq());
  applyActivityInput(run, triviaAskInput(item, 1, NOW + 20_000, {}), "host", seq());
  assert.equal(run.trivia.answers.player, 1);
  applyActivityInput(run, triviaRevealInput(1, 1, { player: 180 }), "host", seq());
  applyActivityInput(run, triviaRevealInput(1, 1, { player: 180 }), "host", seq());
  assert.deepEqual(run.trivia.gained, { player: 180 });
  applyActivityInput(run, triviaAskInput(item, 2, NOW + 40_000, { player: 180 }), "host", seq());
  assert.deepEqual(run.trivia.answers, {}, "a new question starts clean");
  assert.deepEqual(run.trivia.scores, { player: 180 });
});

test("someone who joins between questions catches up from the reveal without fake gains", () => {
  const late = quizRun();
  assert.equal(applyActivityInput(late, triviaRevealInput(2, 0, { player: 300, host: 120 }), "host", seq()).ok, true);
  assert.equal(late.trivia.round, 2);
  assert.equal(late.trivia.phase, "revealed");
  assert.deepEqual(late.trivia.gained, {});
  assert.deepEqual(late.trivia.scores, { player: 300, host: 120 });
  assert.equal(applyActivityInput(late, triviaRevealInput(1, 0, {}), "host", seq()).ok, false, "never goes back");
});

test("the last reveal ends the game and asking round one again starts a fresh one", () => {
  const run = quizRun("general", 1);
  applyActivityInput(run, triviaAskInput(item, 1, NOW + 20_000, {}), "host", seq());
  applyActivityInput(run, triviaRevealInput(1, 1, { player: 200 }), "host", seq());
  assert.equal(run.trivia.phase, "over");
  applyActivityInput(run, triviaAskInput(item, 1, NOW + 20_000, {}), "host", seq());
  assert.equal(run.trivia.phase, "asking");
  assert.deepEqual(run.trivia.scores, {});
});

test("right answers score 100 plus up to 100 more for speed, and wrong ones score nothing", () => {
  assert.equal(answerPoints(NOW, NOW + 20_000, 20), TRIVIA_BASE_POINTS + TRIVIA_SPEED_POINTS);
  assert.equal(answerPoints(NOW + 10_000, NOW + 20_000, 20), 150);
  assert.equal(answerPoints(NOW + 25_000, NOW + 20_000, 20), TRIVIA_BASE_POINTS);
  const quiz = { scores: { fast: 100 }, answers: { fast: 1, slow: 1, wrong: 0 }, answeredAt: { fast: NOW, slow: NOW + 15_000, wrong: NOW }, endsAt: NOW + 20_000, seconds: 20 };
  assert.deepEqual(scoreTriviaRound(quiz, 1), { fast: 300, slow: 125, wrong: 0 });
});

test("the round closes early once everyone here has answered", () => {
  const quiz = { answers: { a: 0, b: 2 } };
  assert.equal(everyoneAnswered(quiz, ["a", "b"]), true);
  assert.equal(everyoneAnswered(quiz, ["a", "b", "c"]), false);
  assert.equal(everyoneAnswered(quiz, []), false);
  const run = quizRun();
  run.participants = ["host", "a", "b", "gone"];
  assert.deepEqual(triviaAnswerers(run, ["host", "a", "b"]), ["host", "a", "b"]);
  const own = quizRun(TRIVIA_OWN_PACK);
  own.participants = ["host", "a"];
  assert.equal(triviaHostPlays(own.trivia), false);
  assert.deepEqual(triviaAnswerers(own, ["host", "a"]), ["a"], "the host of written questions knows the answers");
});

test("scores travel highest first and ties share a place", () => {
  assert.deepEqual(scoresToWire({ b: 100, a: 100, c: 300 }), [{ user: "c", points: 300 }, { user: "a", points: 100 }, { user: "b", points: 100 }]);
  assert.deepEqual(scoresFromWire([{ user: "a", points: 10.4 }, { user: "", points: 5 }, { user: "b", points: -1 }, null]), { a: 10 });
  assert.deepEqual(triviaStandings({ scores: { b: 100, a: 100, c: 300 } }).map(e => e.place), [1, 2, 2]);
});

test("the clock counts down from the host's deadline", () => {
  const quiz = { phase: "asking", endsAt: NOW + 10_000, seconds: 20 };
  assert.equal(triviaSecondsLeft(quiz, NOW + 500), 10);
  assert.equal(triviaSecondsLeft(quiz, NOW + 11_000), 0);
  assert.equal(triviaShare(quiz, NOW), 0.5);
  assert.equal(triviaShare({ ...quiz, phase: "revealed" }, NOW), 0);
});

test("listening takes songs as well as videos, and a watch still takes only videos", () => {
  assert.equal(isAudioLink("https://cdn.example/song.MP3"), true);
  assert.equal(isAudioLink("https://cdn.example/clip.mp4"), false);
  assert.equal(isListenLink("https://cdn.example/clip.mp4"), true);
  assert.equal(isListenLink("http://cdn.example/song.mp3"), false);
  assert.deepEqual(queue.queueSourceFrom("https://cdn.example/song.flac", true, true), watchLinkSource("https://cdn.example/song.flac"));
  assert.equal(queue.queueSourceFrom("https://cdn.example/song.flac", true, false), null);
  const att = { attachment: { attachment: { blob: "b1", filename: "a.mp3", mime_type: "audio/mpeg", size_bytes: 10 } } };
  assert.equal(queue.sourceIsValid(att, true), true);
  assert.equal(queue.sourceIsValid(att, false), false);
  const listen = makeActivity("listen", "me", NOW, "song-1", watchYouTubeSource("dQw4w9WgXcQ"));
  assert.equal(activityKindKey(listen), "listen");
  assert.deepEqual(listen.kind, { watch: { source: watchYouTubeSource("dQw4w9WgXcQ") } });
  assert.equal(listen.more, "listen");
  assert.equal(makeActivity("watch", "me", NOW, "film-1", watchYouTubeSource("dQw4w9WgXcQ")).more, undefined);
  assert.equal(activityKindKey({ ...listen, more: { karaoke: {} } }), null);
  assert.deepEqual(watchSource(listen), watchYouTubeSource("dQw4w9WgXcQ"));
  assert.equal(runPlaysMedia(newActivityRun(listen)), true);
  assert.equal(watchTitle(makeActivity("listen", "me", NOW, "song-2", {})), "Song");
});

test("the song chips list attached songs and videos, newest first", () => {
  const messages = [
    { attachments: [{ blob: "v", filename: "clip.mp4", mime: "video/mp4" }] },
    { attachments: [{ blob: "s", filename: "song.mp3", mime: "audio/mpeg" }, { blob: "i", filename: "pic.png", mime: "image/png" }] },
  ];
  assert.deepEqual(channelSongAttachments(messages).map(att => att.blob), ["s", "v"]);
});

test("a listening queue adds songs and the next song stays a listen", () => {
  const run = newActivityRun(makeActivity("listen", "me", NOW, "song-1", watchYouTubeSource("dQw4w9WgXcQ")));
  const line = queue.freshQueue();
  const add = queue.queueAddChange(watchLinkSource("https://cdn.example/b.mp3"), "B side");
  assert.equal(queue.applyQueueChange(run, line, add.queue, "me", true).ok, true);
  const next = queue.nextQueuedActivity(line, run, NOW + 1, "song-2");
  assert.equal(activityKindKey(next), "listen");
  assert.equal(queue.continuesQueue(run, line, next), true);
  const film = newActivityRun(makeActivity("watch", "me", NOW, "film-1", watchYouTubeSource("dQw4w9WgXcQ")));
  assert.equal(queue.applyQueueChange(film, queue.freshQueue(), add.queue, "me", true).ok, false, "a watch queue still needs videos");
  assert.equal(queue.continuesQueue(film, line, next), false);
});
