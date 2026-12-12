import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

async function openApp(browser, url) {
  const context = await browser.newContext({ ...devices["iPhone 14"] });
  await context.addInitScript(() => {
    try { localStorage.setItem("commy.privacyNoticeSeen", "store-bots-contact-form-2026"); } catch {}
  });
  const page = await context.newPage();
  await page.goto(`${url}/index.html?mobile&ios&fileBackupTour`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden") && fileBackupTour.ready);
  await page.evaluate(() => {
    for (const server of Object.values(mock.servers)) server.needs_rules = false;
    for (const server of state.servers) rulesPrompted.add(server.id);
  });
  return { context, page };
}

function tourShowing(page) {
  return page.evaluate(() => !document.getElementById("modal-file-backup-tour").classList.contains("hidden") && !document.getElementById("modal-backdrop").classList.contains("hidden"));
}

async function loadAgainAndOpen(page, serverId) {
  await page.evaluate(async id => {
    fileBackupTour.open = false;
    fileBackupTour.offered.clear();
    document.getElementById("modal-backdrop").classList.add("hidden");
    await selectServer(id);
  }, serverId);
}

async function smallServerTourShown(page) {
  const club = await page.evaluate(() => state.servers.find(s => s.name === "Pixel Club").id);
  if (!(await tourShowing(page))) {
    await page.evaluate(async id => {
      hideModals();
      fileBackupTour.offered.clear();
      await selectServer(id);
    }, club);
  }
  assert.equal(await tourShowing(page), true);
  return club;
}

test("the File Backup explainer shows once, even when the app is closed while it is still open", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const { context, page } = await openApp(browser, ui.url);
    const club = await smallServerTourShown(page);
    await loadAgainAndOpen(page, club);
    assert.equal(await tourShowing(page), false);
    await context.close();
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a server made a few minutes ago does not get the explainer on the next load", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const { context, page } = await openApp(browser, ui.url);
    await page.evaluate(() => { hideModals(); showModal("modal-create-server"); });
    await page.fill("#create-name-input", "Tiny Test");
    await page.evaluate(() => document.getElementById("create-server-save").click());
    await page.waitForFunction(() => state.currentServer && state.currentServer.name === "Tiny Test");
    const made = await page.evaluate(() => state.currentServer.id);
    assert.equal(await tourShowing(page), false);
    await loadAgainAndOpen(page, made);
    assert.equal(await tourShowing(page), false);
    await context.close();
  } finally {
    await browser.close();
    await ui.close();
  }
});
