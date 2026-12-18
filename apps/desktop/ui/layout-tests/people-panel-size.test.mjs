import test from "node:test";
import assert from "node:assert/strict";
import { withBrowser, openLayout, openRustHangout, settle } from "./sweep.mjs";

const WIDE = { query: "", viewport: { width: 1440, height: 900 } };
const NARROW = { query: "", viewport: { width: 1100, height: 760 } };

async function openPeople(browser, url, layout, saved = null) {
  const page = await openLayout(browser, url, layout);
  await page.evaluate(saved => {
    localStorage.setItem("commy.members.collapsed", "0");
    if (saved == null) localStorage.removeItem("commy.people.width");
    else localStorage.setItem("commy.people.width", String(saved));
    applyMembersLayout();
  }, saved);
  await openRustHangout(page);
  await page.evaluate(() => window.dispatchEvent(new Event("resize")));
  await settle(page, 300);
  return page;
}

function widths(page) {
  return page.evaluate(() => ({
    people: Math.round(document.getElementById("member-list").getBoundingClientRect().width),
    chat: Math.round(document.querySelector("#app > .main").getBoundingClientRect().width),
    now: Number(document.getElementById("people-grip").getAttribute("aria-valuenow")),
    saved: localStorage.getItem("commy.people.width"),
  }));
}

test("dragging the people list's left edge widens it, keeps the width and never goes past 360 px", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPeople(browser, url, WIDE);
    const before = await widths(page);
    const grip = await page.locator("#people-grip").boundingBox();
    const x = grip.x + grip.width / 2;
    const y = grip.y + grip.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x - 50, y, { steps: 5 });
    await settle(page, 900);
    assert.equal(await page.evaluate(() => Boolean(document.querySelector(".studio-label.is-on"))), false);
    await page.mouse.up();
    await settle(page);
    const wider = await widths(page);
    assert.ok(Math.abs(wider.people - (before.people + 50)) <= 2, `${before.people} -> ${wider.people}`);
    assert.equal(wider.now, wider.people);
    assert.equal(Number(wider.saved), wider.people);
    await page.mouse.move(x - 50, y);
    await page.mouse.down();
    await page.mouse.move(x - 400, y, { steps: 5 });
    await page.mouse.up();
    await settle(page);
    assert.equal((await widths(page)).people, 360);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("the people list edge moves with the keyboard, and a double-click puts the width back", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPeople(browser, url, WIDE);
    const start = await widths(page);
    await page.locator("#people-grip").focus();
    await page.keyboard.press("ArrowLeft");
    await settle(page);
    assert.equal((await widths(page)).people, start.people + 16);
    await page.keyboard.press("Home");
    await settle(page);
    assert.equal((await widths(page)).people, 200);
    await page.keyboard.press("End");
    await settle(page);
    assert.equal((await widths(page)).people, 360);
    await page.locator("#people-grip").dblclick();
    await settle(page);
    const reset = await widths(page);
    assert.equal(reset.people, start.people);
    assert.equal(reset.saved, null);
    const aria = await page.locator("#people-grip").evaluate(g => [g.getAttribute("role"), g.getAttribute("aria-valuemin"), g.getAttribute("aria-valuemax"), g.tabIndex]);
    assert.deepEqual(aria, ["separator", "200", "360", 0]);
  });
});

test("in a smaller window the people list gives way first so the chat keeps 480 px", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPeople(browser, url, NARROW, 360);
    const shown = await widths(page);
    assert.ok(shown.people < 360 && shown.people >= 200, String(shown.people));
    assert.ok(shown.chat >= 479, String(shown.chat));
    assert.equal(shown.saved, "360");
  });
});

test("offline names keep their role hue but stay readable, and only the avatar is dimmed", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openPeople(browser, url, WIDE);
    const rows = await page.evaluate(() => {
      state.currentServer.members = [...state.currentServer.members, { id: "dark-role", name: "Dusk", presence: "offline", color: "1f1a40" }];
      renderMembers();
      const row = [...document.querySelectorAll("#member-list .member.offline")].find(r => r.textContent.includes("Dusk"));
      return { row: getComputedStyle(row).opacity, avatar: getComputedStyle(row.querySelector(".avatar")).opacity, name: getComputedStyle(row.querySelector(".member-name-text")).color };
    });
    assert.equal(rows.row, "1");
    assert.equal(rows.avatar, "0.5");
    assert.notEqual(rows.name, "rgb(31, 26, 64)");
  });
});
