const TRIVIA_MAX_ROUNDS = 30;
const TRIVIA_MIN_SECONDS = 5;
const TRIVIA_MAX_SECONDS = 60;
const TRIVIA_DEFAULT_ROUNDS = 10;
const TRIVIA_DEFAULT_SECONDS = 20;
const TRIVIA_QUESTION_MAX = 300;
const TRIVIA_CHOICE_MAX = 120;
const TRIVIA_PACK_NAME_MAX = 120;
const TRIVIA_MIN_CHOICES = 2;
const TRIVIA_MAX_CHOICES = 4;
const TRIVIA_BASE_POINTS = 100;
const TRIVIA_SPEED_POINTS = 100;
const TRIVIA_FIRST_ASK_MS = 5000;
const TRIVIA_REVEAL_MS = 6000;
const TRIVIA_LETTERS = ["A", "B", "C", "D"];
const TRIVIA_RIGHT_MARK = "*";

function triviaText(text, max) {
  return Array.from(String(text || "").replace(/[\u0000-\u001f\u007f-\u009f]/g, " ").replace(/\s+/g, " ").trim()).slice(0, max).join("");
}

function triviaSetup(pack, rounds, seconds) {
  const name = triviaText(pack, TRIVIA_PACK_NAME_MAX);
  const count = Math.max(1, Math.min(TRIVIA_MAX_ROUNDS, Math.round(Number(rounds)) || TRIVIA_DEFAULT_ROUNDS));
  const time = Math.max(TRIVIA_MIN_SECONDS, Math.min(TRIVIA_MAX_SECONDS, Math.round(Number(seconds)) || TRIVIA_DEFAULT_SECONDS));
  return { pack: name, rounds: count, seconds: time };
}

function triviaQuestion(question, choices, correct) {
  const text = triviaText(question, TRIVIA_QUESTION_MAX);
  const options = (choices || []).map(choice => triviaText(choice, TRIVIA_CHOICE_MAX)).filter(Boolean);
  if (!text || options.length < TRIVIA_MIN_CHOICES || options.length > TRIVIA_MAX_CHOICES) return null;
  if (!Number.isInteger(correct) || correct < 0 || correct >= options.length) return null;
  if (new Set(options.map(option => option.toLowerCase())).size !== options.length) return null;
  return { question: text, choices: options, correct };
}

function packQuestion(item) {
  return item ? triviaQuestion(item.q, [item.a, ...(item.wrong || [])], 0) : null;
}

function parseTriviaQuestions(text) {
  const blocks = String(text || "").replace(/\r\n?/g, "\n").split(/\n\s*\n/).map(block => block.split("\n").map(line => line.trim()).filter(Boolean)).filter(lines => lines.length);
  const questions = [];
  let skipped = 0;
  for (const [question, ...lines] of blocks) {
    const right = lines.filter(line => line.startsWith(TRIVIA_RIGHT_MARK));
    const choices = lines.map(line => (line.startsWith(TRIVIA_RIGHT_MARK) ? line.slice(TRIVIA_RIGHT_MARK.length) : line));
    const parsed = right.length === 1 ? triviaQuestion(question, choices, lines.indexOf(right[0])) : null;
    if (parsed) questions.push(parsed);
    else skipped += 1;
  }
  return { questions, skipped };
}

function shuffledCopy(list, random = Math.random) {
  const out = [...list];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

function shuffleChoices(question, random = Math.random) {
  const order = shuffledCopy(question.choices.map((_, i) => i), random);
  return { question: question.question, choices: order.map(i => question.choices[i]), correct: order.indexOf(question.correct) };
}

function triviaDeck(questions, rounds, random = Math.random) {
  return shuffledCopy(questions.filter(Boolean), random).slice(0, Math.max(0, rounds)).map(question => shuffleChoices(question, random));
}

function freshTrivia(setup) {
  const kind = setup || {};
  return {
    pack: String(kind.pack || ""),
    rounds: Number(kind.rounds) || 0,
    seconds: Number(kind.seconds) || TRIVIA_DEFAULT_SECONDS,
    phase: "ready",
    round: 0,
    question: "",
    choices: [],
    endsAt: 0,
    correct: null,
    answers: {},
    answeredAt: {},
    scores: {},
    gained: {},
  };
}

function scoresFromWire(list) {
  const scores = {};
  for (const entry of Array.isArray(list) ? list : []) {
    if (entry && typeof entry.user === "string" && entry.user && Number.isFinite(entry.points) && entry.points >= 0) scores[entry.user] = Math.round(entry.points);
  }
  return scores;
}

function scoresToWire(scores) {
  return Object.entries(scores || {}).map(([user, points]) => ({ user, points })).sort((a, b) => b.points - a.points || a.user.localeCompare(b.user));
}

function applyTriviaInput(run, kind, body, by, now = Date.now()) {
  const quiz = run && run.trivia;
  if (!quiz) return { ok: false, reason: "not a quiz" };
  const round = Number(body && body.round);
  switch (kind) {
    case "ask": {
      if (by !== run.starter) return { ok: false, reason: "only the host asks" };
      if (!Number.isInteger(round) || round < 1 || round > quiz.rounds) return { ok: false, reason: "no such question" };
      const question = triviaText(body.question, TRIVIA_QUESTION_MAX);
      const choices = (Array.isArray(body.choices) ? body.choices : []).map(choice => triviaText(choice, TRIVIA_CHOICE_MAX));
      if (!question || choices.length < TRIVIA_MIN_CHOICES || choices.length > TRIVIA_MAX_CHOICES || choices.some(choice => !choice)) return { ok: false, reason: "bad question" };
      const fresh = round !== quiz.round || quiz.phase !== "asking";
      quiz.phase = "asking";
      quiz.round = round;
      quiz.question = question;
      quiz.choices = choices;
      quiz.endsAt = Number(body.ends_at) || 0;
      quiz.correct = null;
      quiz.gained = {};
      if (fresh) {
        quiz.answers = {};
        quiz.answeredAt = {};
      }
      quiz.scores = scoresFromWire(body.scores);
      return { ok: true, reason: null };
    }
    case "answer": {
      const choice = Number(body && body.choice);
      if (quiz.phase !== "asking" || round !== quiz.round) return { ok: false, reason: "too late" };
      if (!Number.isInteger(choice) || choice < 0 || choice >= quiz.choices.length) return { ok: false, reason: "no such answer" };
      if (Object.hasOwn(quiz.answers, by)) return { ok: false, reason: "already answered" };
      quiz.answers[by] = choice;
      quiz.answeredAt[by] = now;
      return { ok: true, reason: null };
    }
    case "reveal": {
      if (by !== run.starter) return { ok: false, reason: "only the host reveals" };
      const correct = Number(body.correct);
      if (!Number.isInteger(round) || round < 1 || round > quiz.rounds || round < quiz.round) return { ok: false, reason: "no such question" };
      if (!Number.isInteger(correct) || correct < 0 || correct >= TRIVIA_MAX_CHOICES) return { ok: false, reason: "no such answer" };
      const live = round === quiz.round && quiz.phase === "asking";
      const jumped = round !== quiz.round || quiz.phase === "ready";
      if (round !== quiz.round) {
        quiz.round = round;
        quiz.question = "";
        quiz.choices = [];
        quiz.answers = {};
        quiz.answeredAt = {};
      }
      const before = { ...quiz.scores };
      quiz.correct = correct;
      quiz.scores = scoresFromWire(body.scores);
      if (live) quiz.gained = Object.fromEntries(Object.entries(quiz.scores).map(([user, points]) => [user, points - (before[user] || 0)]).filter(([, gain]) => gain > 0));
      else if (jumped) quiz.gained = {};
      quiz.phase = round >= quiz.rounds ? "over" : "revealed";
      return { ok: true, reason: null };
    }
    default:
      return { ok: false, reason: "unknown input" };
  }
}

function answerPoints(answeredAt, endsAt, seconds) {
  const window = Math.max(1, Number(seconds) * 1000);
  const left = Math.max(0, Math.min(window, Number(endsAt) - Number(answeredAt)));
  return TRIVIA_BASE_POINTS + Math.round((TRIVIA_SPEED_POINTS * left) / window);
}

function scoreTriviaRound(quiz, correct) {
  const scores = { ...quiz.scores };
  for (const [user, choice] of Object.entries(quiz.answers)) {
    if (!(user in scores)) scores[user] = 0;
    if (choice === correct) scores[user] += answerPoints(quiz.answeredAt[user] ?? quiz.endsAt, quiz.endsAt, quiz.seconds);
  }
  return scores;
}

function everyoneAnswered(quiz, present) {
  const here = (present || []).filter(Boolean);
  return here.length > 0 && here.every(id => Object.hasOwn(quiz.answers, id));
}

function triviaAskInput(item, round, endsAt, scores) {
  return { ask: { round, question: item.question, choices: item.choices, ends_at: endsAt, scores: scoresToWire(scores) } };
}

function triviaRevealInput(round, correct, scores) {
  return { reveal: { round, correct, scores: scoresToWire(scores) } };
}

function triviaStandings(quiz) {
  return scoresToWire(quiz && quiz.scores).map((entry, i, list) => ({ ...entry, place: list.findIndex(other => other.points === entry.points) + 1 }));
}

function triviaSecondsLeft(quiz, now) {
  if (!quiz || quiz.phase !== "asking") return 0;
  return Math.max(0, Math.ceil((quiz.endsAt - now) / 1000));
}

function triviaShare(quiz, now) {
  if (!quiz || quiz.phase !== "asking") return 0;
  return Math.max(0, Math.min(1, (quiz.endsAt - now) / Math.max(1, quiz.seconds * 1000)));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    TRIVIA_MAX_ROUNDS, TRIVIA_MIN_SECONDS, TRIVIA_MAX_SECONDS, TRIVIA_DEFAULT_ROUNDS, TRIVIA_DEFAULT_SECONDS, TRIVIA_QUESTION_MAX, TRIVIA_CHOICE_MAX,
    TRIVIA_BASE_POINTS, TRIVIA_SPEED_POINTS, TRIVIA_FIRST_ASK_MS, TRIVIA_REVEAL_MS, TRIVIA_LETTERS,
    triviaText, triviaSetup, triviaQuestion, packQuestion, parseTriviaQuestions, shuffledCopy, shuffleChoices, triviaDeck, freshTrivia,
    scoresFromWire, scoresToWire, applyTriviaInput, answerPoints, scoreTriviaRound, everyoneAnswered, triviaAskInput, triviaRevealInput,
    triviaStandings, triviaSecondsLeft, triviaShare,
  };
}
