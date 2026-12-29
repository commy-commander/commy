import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const { menuStep, menuLetter, menuItemRole } = require("../scripts/menu-reach.js");

test("the arrows go round a menu, and Home and End jump", () => {
  assert.equal(menuStep("ArrowDown", 0, 3), 1);
  assert.equal(menuStep("ArrowDown", 2, 3), 0);
  assert.equal(menuStep("ArrowUp", 0, 3), 2);
  assert.equal(menuStep("Home", 2, 3), 0);
  assert.equal(menuStep("End", 0, 3), 2);
  assert.equal(menuStep("Enter", 0, 3), -1);
  assert.equal(menuStep("ArrowDown", 0, 0), -1);
});

test("an arrow enters a menu the mouse opened, from the top or the bottom", () => {
  assert.equal(menuStep("ArrowDown", -1, 3), 0);
  assert.equal(menuStep("ArrowUp", -1, 3), 2);
});

test("a letter goes to the next item that starts with it", () => {
  const words = ["Mute", "Move", " Kick", "Message"];
  assert.equal(menuLetter("m", words, 0), 1);
  assert.equal(menuLetter("m", words, 1), 3);
  assert.equal(menuLetter("M", words, 3), 0);
  assert.equal(menuLetter("k", words, 0), 2);
  assert.equal(menuLetter("z", words, 0), -1);
});

test("a menu item says whether it is a choice, a switch or an action", () => {
  assert.equal(menuItemRole(["ctx-check"]), "menuitemcheckbox");
  assert.equal(menuItemRole(["ctx-radio", "checked"]), "menuitemradio");
  assert.equal(menuItemRole([]), "menuitem");
  assert.equal(menuItemRole(["arow"], "menuitemcheckbox"), "menuitemcheckbox");
  assert.equal(menuItemRole(["arow"], "button"), "menuitem");
});
