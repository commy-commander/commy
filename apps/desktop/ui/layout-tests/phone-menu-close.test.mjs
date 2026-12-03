import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const PHONE = { width: 390, height: 844 };

async function openPhone(browser, url) {
  const context = await browser.newContext({ viewport: PHONE, hasTouch: true, isMobile: true });
  const page = await context.newPage();
  await page.goto(`${url}/index.html?mobile&ios`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return page;
}

async function shapesWhileClosing(page, id) {
  return page.evaluate(id => new Promise(resolve => {
    const menu = document.getElementById(id);
    const shapes = [];
    const started = performance.now();
    const look = () => {
      const box = menu.getBoundingClientRect();
      if (box.width > 0 && box.top < innerHeight) shapes.push({ left: Math.round(box.left), width: Math.round(box.width) });
      if (performance.now() - started < 400) requestAnimationFrame(look);
      else resolve(shapes);
    };
    closeFloating();
    look();
  }), id);
}

async function openedShape(page, id) {
  await page.waitForTimeout(400);
  return page.evaluate(id => {
    const box = document.getElementById(id).getBoundingClientRect();
    return { left: Math.round(box.left), width: Math.round(box.width) };
  }, id);
}

test("the phone server menu slides away as a sheet instead of turning into a small floating menu", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openPhone(browser, ui.url);
    await page.evaluate(() => openServerMenu(state.currentServer || state.servers[0], 0, 0));
    await page.waitForSelector("#sm-invite:not(.hidden)", { state: "attached" });
    const opened = await openedShape(page, "server-menu");
    assert.equal(opened.width, PHONE.width);
    const shapes = await shapesWhileClosing(page, "server-menu");
    assert.ok(shapes.length > 0);
    for (const shape of shapes) assert.deepEqual(shape, opened);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a phone member menu keeps its sheet shape while it slides away", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openPhone(browser, ui.url);
    await page.evaluate(() => {
      const server = state.currentServer || state.servers[0];
      openMemberMenu(server.members.find(member => member.id !== state.user.id), 0, 0);
    });
    const opened = await openedShape(page, "member-menu");
    assert.equal(opened.width, PHONE.width - 16);
    const shapes = await shapesWhileClosing(page, "member-menu");
    assert.ok(shapes.length > 0);
    for (const shape of shapes) assert.deepEqual(shape, opened);
  } finally {
    await browser.close();
    await ui.close();
  }
});
