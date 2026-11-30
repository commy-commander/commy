import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

import { everyKeyTitle, keySheet, type ManifestAction } from "./key-titles.ts";

const plugin = new URL("../chat.commy.soundboard.sdPlugin/", import.meta.url);
const actions: ManifestAction[] = JSON.parse(readFileSync(new URL("manifest.json", plugin), "utf8")).Actions;

test("every title a key can show is one line", () => {
  const cases = everyKeyTitle();
  assert.ok(cases.length > 40);
  for (const key of cases) assert.doesNotMatch(key.title, /\n/, `${key.action}: ${JSON.stringify(key.title)}`);
});

test("every key state a title lands on has its own picture", () => {
  for (const key of everyKeyTitle()) {
    const action = actions.find(item => item.UUID === key.action);
    assert.ok(action, key.action);
    const state = action.States[key.state];
    assert.ok(state, `${key.action} has no state ${key.state}`);
    assert.ok(existsSync(new URL(`${state.Image}.svg`, plugin)), `${state.Image}.svg`);
  }
});

test("the key sheet shows every key with its title", () => {
  const cases = everyKeyTitle();
  const html = keySheet(cases, actions, () => "<svg/>");
  assert.equal(html.match(/<figure>/g)?.length, cases.length);
  assert.match(html, /<span>💥 Airhorn<\/span>/);
  assert.match(html, /<span>Mic 200%<\/span>/);
});
