import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const { petTalkerIn, petCanTalk, petMoney, petBudget, petModelChoices, petModelGroups, petMannerFrom, petModelNote, PET_MANNER_STARTS, petVoiceIn } = require("../scripts/pet-talk.js");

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

test("models are listed by price with the cheap ones first", () => {
  const [low, high, mid, odd] = [{ id: "low", price: 0.08 }, { id: "high", price: 4.3 }, { id: "mid", price: 0.21 }, { id: "odd", price: null }];
  const ids = petModelGroups([high, mid, odd, low]).map(group => [group.title, group.choices.map(c => c.id)]);
  assert.deepEqual(ids, [["pet.models-cheap", ["low", "mid"]], ["pet.models-more", ["high"]], ["pet.models-unknown", ["odd"]]]);
  assert.deepEqual(petModelGroups([{ id: "a" }, { id: "b" }]), [{ title: null, choices: [{ id: "a" }, { id: "b" }] }]);
});

test("every model the pet service offers names its maker and every start has words", () => {
  const offered = [...readFileSync(join(root, "crates/commy-crew/src/talk_book.rs"), "utf8").matchAll(/Choice \{ id: "([^"]+)"/g)].map(m => m[1]);
  assert.equal(offered.length, 7);
  for (const id of offered) assert.match(petModelNote(id), /^By \w/, id);
  assert.equal(petModelNote("maker/other"), null);
  for (const start of PET_MANNER_STARTS) assert.ok(t(`pet.start-${start}-words`).length > 40);
});

test("the text box holds as much as the pet service takes", () => {
  const limit = /MAX_MANNER_CHARS: usize = ([\d_]+)/.exec(readFileSync(join(root, "crates/commy-core/src/pet_talk.rs"), "utf8"))[1].replace("_", "");
  assert.match(readFileSync(join(root, "apps/desktop/ui/index.html"), "utf8"), new RegExp(`id="pet-manner-words"[^>]*maxlength="${limit}"`));
});

test("picking a start never wipes what the owner wrote", () => {
  const starts = ["Be a pirate.", "Be calm."];
  assert.equal(petMannerFrom("  ", starts[0], starts), "Be a pirate.");
  assert.equal(petMannerFrom("Be a pirate.", starts[1], starts), "Be calm.");
  assert.equal(petMannerFrom("Love cats.", starts[1], starts), "Love cats.\nBe calm.");
  assert.equal(petMannerFrom("Love cats.\nBe calm.", starts[1], starts), "Love cats.\nBe calm.");
});

test("only the bot that speaks for the pet wears its face", () => {
  const server = { pet: { voice: "u-1" } };
  assert.equal(petVoiceIn(server, "u-1"), true);
  assert.equal(petVoiceIn(server, "u-2"), false);
  assert.equal(petVoiceIn({ pet: { voice: null } }, null), false);
  assert.equal(petVoiceIn({ pet: null }, "u-1"), false);
});
