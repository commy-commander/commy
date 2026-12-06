import test from "node:test";
import assert from "node:assert/strict";
import { devices } from "playwright";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";

async function withPhone(run) {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const context = await browser.newContext({ ...devices["iPhone 14"] });
    const page = await context.newPage();
    await page.goto(`${ui.url}/index.html?mobile&ios`);
    await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && document.getElementById("startup").classList.contains("hidden"));
    await page.evaluate(() => {
      for (const server of Object.values(mock.servers)) server.needs_rules = false;
      for (const server of state.servers) rulesPrompted.add(server.id);
      hideModals();
    });
    await run(page);
  } finally {
    await browser.close();
    await ui.close();
  }
}

function paintedBanner() {
  const canvas = document.createElement("canvas");
  canvas.width = 120;
  canvas.height = 40;
  const pen = canvas.getContext("2d");
  const fill = pen.createLinearGradient(0, 0, 120, 0);
  fill.addColorStop(0, "#ff7ab6");
  fill.addColorStop(1, "#3355ff");
  pen.fillStyle = fill;
  pen.fillRect(0, 0, 120, 40);
  return canvas.toDataURL("image/png").split(",")[1];
}

async function openYou(page) {
  await page.evaluate(() => setPhoneTab("you"));
  await page.waitForFunction(() => document.getElementById("pt-me-name").getClientRects().length > 0);
}

function youCard(page) {
  return page.evaluate(() => {
    const card = document.querySelector("#pt-you .acct").getBoundingClientRect();
    const ban = document.getElementById("pt-me-ban");
    const box = ban.getBoundingClientRect();
    const name = document.getElementById("pt-me-name").getBoundingClientRect();
    const hit = document.elementFromPoint(name.left + 4, (name.top + name.bottom) / 2);
    return {
      shown: ban.getClientRects().length > 0,
      picture: getComputedStyle(ban).backgroundImage,
      fillsCard: Math.abs(box.left - card.left) < 1 && Math.abs(box.right - card.right) < 1 && Math.abs(box.top - card.top) < 1 && Math.abs(box.bottom - card.bottom) < 1,
      nameOnTop: Boolean(hit && hit.closest("#pt-me-name")),
    };
  });
}

test("the phone You card shows the account's own banner behind the name", () => withPhone(async page => {
  await page.evaluate(async data => { await saveAccountBanner(data); }, await page.evaluate(paintedBanner));
  await openYou(page);
  await page.waitForFunction(() => getComputedStyle(document.getElementById("pt-me-ban")).backgroundImage.startsWith("url("));
  const card = await youCard(page);
  assert.ok(card.shown, "the banner layer is hidden");
  assert.match(card.picture, /^url\("data:image\/jpeg;base64,/);
  assert.ok(card.fillsCard, "the banner does not fill the card");
  assert.ok(card.nameOnTop, "the banner covers the name");
}));

test("the phone You card drops the banner as soon as it is removed in the profile editor", () => withPhone(async page => {
  await page.evaluate(async data => { await saveAccountBanner(data); }, await page.evaluate(paintedBanner));
  await openYou(page);
  await page.waitForFunction(() => document.getElementById("pt-me-ban").getClientRects().length > 0);
  await page.evaluate(() => document.getElementById("pt-prof-ban-rm").click());
  await page.waitForFunction(() => !state.user.banner);
  assert.equal((await youCard(page)).shown, false);
}));

test("the phone You card has no banner layer when the account has no banner", () => withPhone(async page => {
  await page.evaluate(async () => { await saveAccountBanner(null); });
  await openYou(page);
  assert.equal((await youCard(page)).shown, false);
}));
