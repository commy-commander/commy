import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { membersCollapsed, clampSidebarWidth, pickConnLink, PEOPLE_MIN_PX, PEOPLE_MAX_PX, clampPeopleWidth, peopleWidthShown, peopleWidthKeyStep } = require("../scripts/layout.js");

test("the people panel starts collapsed on narrow windows and open on wide ones", () => {
  assert.equal(membersCollapsed(null, 1000), true);
  assert.equal(membersCollapsed(null, 1600), false);
});

test("a choice made with the toggle wins over the window width", () => {
  assert.equal(membersCollapsed("0", 1000), false);
  assert.equal(membersCollapsed("1", 2000), true);
});

test("the people panel can start open from a narrower width when the caller asks", () => {
  assert.equal(membersCollapsed(null, 1180, 1180), false);
  assert.equal(membersCollapsed(null, 1179, 1180), true);
  assert.equal(membersCollapsed(null, 1180), true);
  assert.equal(membersCollapsed("1", 1400, 1180), true);
});

test("members always give way to the chat on small windows", () => {
  assert.equal(membersCollapsed("0", 800), true);
  assert.equal(membersCollapsed("0", 1000), false);
});

test("sidebar width stays within sensible limits", () => {
  assert.equal(clampSidebarWidth(100, 1400), 180);
  assert.equal(clampSidebarWidth(300, 1400), 300);
  assert.equal(clampSidebarWidth(900, 1400), 420);
  assert.equal(clampSidebarWidth(400, 800), 360);
});

test("connection panel keeps the chosen person and falls back to the first", () => {
  const links = [{ user: "a" }, { user: "b" }];
  assert.equal(pickConnLink(links, "b").user, "b");
  assert.equal(pickConnLink(links, "gone").user, "a");
  assert.equal(pickConnLink(links, null).user, "a");
  assert.equal(pickConnLink([], "a"), null);
});

test("voice rings fold everyone past the fourth into one more-people ring", () => {
  const { voiceRingSplit } = require("../scripts/layout.js");
  assert.deepEqual(voiceRingSplit(3), { shown: 3, more: 0 });
  assert.deepEqual(voiceRingSplit(4), { shown: 4, more: 0 });
  assert.deepEqual(voiceRingSplit(5), { shown: 3, more: 2 });
  assert.deepEqual(voiceRingSplit(9), { shown: 3, more: 6 });
});

test("the people list stays between its narrowest and widest and always leaves the chat 480 px", () => {
  assert.equal(PEOPLE_MIN_PX, 200);
  assert.equal(PEOPLE_MAX_PX, 360);
  assert.equal(clampPeopleWidth(120, 1200), 200);
  assert.equal(clampPeopleWidth(500, 1200), 360);
  assert.equal(clampPeopleWidth(300, 1200), 300);
  assert.equal(clampPeopleWidth(340, 780), 300);
  assert.equal(clampPeopleWidth(340, 600), 200);
});

test("the people list keeps its own width until the window gets too small, then gives way first", () => {
  assert.equal(peopleWidthShown(null, 280, 1200), null);
  assert.equal(peopleWidthShown(null, 280, 700), 220);
  assert.equal(peopleWidthShown(320, 280, 1200), 320);
  assert.equal(peopleWidthShown(320, 280, 760), 280);
});

test("arrow keys move the people list edge 16 px and Home and End jump to the ends", () => {
  assert.equal(peopleWidthKeyStep("ArrowLeft", 260, 1200), 276);
  assert.equal(peopleWidthKeyStep("ArrowRight", 260, 1200), 244);
  assert.equal(peopleWidthKeyStep("Home", 260, 1200), 200);
  assert.equal(peopleWidthKeyStep("End", 260, 1200), 360);
  assert.equal(peopleWidthKeyStep("End", 260, 800), 320);
  assert.equal(peopleWidthKeyStep("ArrowRight", 204, 1200), 200);
  assert.equal(peopleWidthKeyStep("Enter", 260, 1200), null);
});
