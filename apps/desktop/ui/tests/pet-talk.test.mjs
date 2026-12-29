import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const { petTalkerIn, petCanTalk, petMoney, petBudget, petModelChoices, petVoiceIn } = require("../scripts/pet-talk.js");

const root = join(import.meta.dirname, "..", "..", "..", "..");
const talker = { name: "Buddy", user: "u-1", key: "k-1" };

test("the card needs a pet, someone who manages the server and a pet service that can talk", () => {
  const found = petTalkerIn({ bots: [{ name: "Airlock", user: "a", key: "b" }, talker] });
  assert.deepEqual(found, { user: "u-1", key: "k-1" });
  assert.equal(petTalkerIn({ bots: [{ name: "Buddy", user: "u-1", key: null }] }), null);
  assert.equal(petTalkerIn(null), null);
  const server = { can_manage_server: true, pet: { name: "Cosmo" } };
  assert.equal(petCanTalk(server, found), true);
  assert.equal(petCanTalk({ ...server, pet: null }, found), false);
  assert.equal(petCanTalk({ ...server, can_manage_server: false }, found), false);
  assert.equal(petCanTalk(server, null), false);
});

test("the pet service has the name the app looks for", () => {
  const name = /TALKER: &str = "(\w+)"/.exec(readFileSync(join(root, "crates/commy-core/src/pet_talk.rs"), "utf8"))[1];
  assert.equal(name, talker.name);
});

test("spending is told in dollars and never past the end of the bar", () => {
  assert.equal(petMoney(0), "$0.00");
  assert.equal(petMoney(0.004), "<$0.01");
  assert.deepEqual(petBudget("Cosmo", { used: 1.25, limit: 5 }), { line: "$1.25 of $5.00 used. Cosmo stops talking at the limit.", part: 0.25 });
  assert.deepEqual(petBudget("Cosmo", { used: 6, limit: 5 }), { line: "$6.00 of $5.00 used. Cosmo is quiet until you raise the limit.", part: 1 });
  assert.equal(petBudget("Cosmo", { used: 0, limit: 0 }).part, 1);
  assert.deepEqual(petBudget("Cosmo", { used: 2, limit: null }), { line: "$2.00 used. There is no limit on OpenRouter.", part: null });
  assert.equal(petBudget("Cosmo", { used: null, limit: null }).part, null);
});

test("the model in use is always one of the choices", () => {
  const choices = [{ id: "a/b", name: "B" }];
  assert.deepEqual(petModelChoices({ model: "a/b", choices }), choices);
  assert.deepEqual(petModelChoices({ model: "c/d", choices }).map(c => c.id), ["a/b", "c/d"]);
  assert.deepEqual(petModelChoices(null), []);
});

test("only the bot that speaks for the pet wears its face", () => {
  const server = { pet: { voice: "u-1" } };
  assert.equal(petVoiceIn(server, "u-1"), true);
  assert.equal(petVoiceIn(server, "u-2"), false);
  assert.equal(petVoiceIn({ pet: { voice: null } }, null), false);
  assert.equal(petVoiceIn({ pet: null }, "u-1"), false);
});
