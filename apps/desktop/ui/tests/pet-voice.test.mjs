import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { petOutLoud, petMicOff, petVoiceStep, petVoiceWords, petCardSnug, petShortWord } = require("../scripts/pet-voice.js");
const { petSpeechChoices } = require("../scripts/pet-talk.js");

const on = step => ({ step, with: null, over: null });
const words = (line, more = {}) => petVoiceWords({ line, trouble: "", name: "Cosmo", mic: {}, ...more });

test("only a pet with a voice of its own can be talked to", () => {
  assert.equal(petOutLoud(null), false);
  assert.equal(petOutLoud({ pet: { voice: "b" } }), false);
  assert.equal(petOutLoud({ pet: { voice: null, out_loud: true } }), false);
  assert.equal(petOutLoud({ pet: { voice: "b", out_loud: true } }), true);
});

test("the pet says whether it listens, to whom, and why it stopped", () => {
  assert.deepEqual([null, on("off"), on("asking"), on("listening"), { step: "off", with: "nova", over: "busy" }, { step: "off", with: null, over: "quiet" }, { step: "off", with: null, over: "time_up" }].map(line => petVoiceStep(line, "")), ["off", "off", "coming", "listening", "taken", "off", "trouble"]);
  assert.equal(words(null).title, "Cosmo");
  assert.equal(words(null).note, "Hears you only while you talk to it");
  assert.equal(words(on("listening")).title, "Cosmo is listening to you");
  assert.equal(words({ step: "off", with: "nova", over: "busy" }, { talker: "nova" }).note, "Talking to nova");
  assert.equal(words({ step: "off", with: null, over: "out_of_credit" }).note, "The OpenRouter account Cosmo uses has run out of credit.");
  assert.equal(words({ step: "off", with: null, over: "not_known_here" }).note, "Cosmo can't talk right now. Try again in a minute.");
  assert.deepEqual(["out_of_credit", "key_refused", "time_up", "not_known_here"].map(over => words({ step: "off", with: null, over }).rests), [true, true, false, false]);
  assert.equal(words(on("off"), { trouble: "pet.voice-away" }).step, "trouble");
});

test("a closed microphone is said out loud, and only while the pet listens", () => {
  assert.equal(petMicOff({}), "");
  for (const mic of [{ muted: true }, { afk: true }, { hand: { raised: false } }]) assert.equal(words(on("listening"), { mic }).note, "Your mic is off");
  assert.equal(words(on("listening"), { mic: { talk: true, talking: false } }).note, "Your mic is off until you hold to talk");
  assert.equal(words(on("listening"), { mic: { talk: true, talking: true } }).note, "Everyone here hears the answers.");
  assert.equal(words(null, { mic: { muted: true } }).note, "Hears you only while you talk to it");
});

test("a small tile keeps its key and drops the words", () => {
  assert.deepEqual([{ form: "tile", w: 480, h: 270 }, { form: "tile", w: 190, h: 107 }, { form: "compact", w: 384, h: 132 }, { form: "seat", w: 240, h: 130 }].map(petCardSnug), [false, true, false, true]);
  assert.deepEqual([words(null), words(on("listening")), words(on("listening"), { mic: { muted: true } }), words({ step: "off", with: "nova", over: "busy" }, { talker: "nova" })].map(view => petShortWord({ ...view, name: "Cosmo" })), ["Cosmo", "Cosmo", "Your mic is off", "Talking to nova"]);
});

test("the owner sees off first, then voices from the lowest price up", () => {
  const voices = [{ id: "b", name: "B", price: 0.09 }, { id: "c", name: "C", price: null }, { id: "a", name: "A", price: 0.03 }];
  assert.deepEqual(petSpeechChoices({ voices }).map(voice => voice.id), ["", "a", "b", "c"]);
  assert.equal(petSpeechChoices({}).length, 1);
});
