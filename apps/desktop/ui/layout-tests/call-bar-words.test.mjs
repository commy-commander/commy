import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const SIDEBAR_WIDTHS = [180, 240, null, 320, 420];
const LANGUAGES = ["en", "es"];

async function joinVoiceFromTheSidebar(page) {
  await page.waitForFunction(() => typeof state !== "undefined" && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(async () => {
    const busy = Object.values(mock.servers).find(server => (server.channels || []).some(channel => (channel.voice_user_ids || []).length > 3));
    busy.needs_rules = false;
    await selectServer(busy.id);
    const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
    await selectChannel(voice);
    await toggleVoice(voice);
    await refreshCurrentServer();
    await selectChannel(state.currentServer.channels.find(channel => channel.kind === "text"));
  });
}

async function readCallBar(page, sidebar) {
  await page.evaluate(async sidebar => {
    paintSidebarWidth(sidebar);
    for (let frame = 0; frame < 3; frame++) await new Promise(requestAnimationFrame);
  }, sidebar);
  return page.evaluate(() => {
    const status = $("vp-status-text");
    const where = $("vp-where");
    const labels = [...$("vp-actions").querySelectorAll(".vp-activities > span")]
      .filter(word => word.getClientRects().length > 0)
      .map(word => ({ text: word.textContent, cut: word.scrollWidth > word.clientWidth + 0.5 }));
    return { status: status.textContent, statusTitle: status.title, where: where.textContent, whereTitle: where.title, labels, keys: [...$("vp-actions").children].filter(key => key.getClientRects().length > 0).map(key => key.title) };
  });
}

for (const language of LANGUAGES) {
  test(`in ${language} the sidebar call bar names everything in full on hover and never cuts a key label`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    try {
      const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
      page.setDefaultTimeout(60000);
      await page.addInitScript(code => localStorage.setItem("commy.accessibility", JSON.stringify({ language: code })), language);
      await page.goto(`${ui.url}/index.html?studio&streams`, { waitUntil: "domcontentloaded" });
      await joinVoiceFromTheSidebar(page);
      for (const sidebar of SIDEBAR_WIDTHS) {
        const bar = await readCallBar(page, sidebar);
        const where = `sidebar ${sidebar || "default"}`;
        assert.equal(bar.statusTitle, bar.status, `${where}: the status tooltip names it in full`);
        assert.equal(bar.whereTitle, bar.where, `${where}: the channel tooltip names it in full`);
        assert.ok(bar.where.length > 0, `${where}: the channel line is filled`);
        for (const label of bar.labels) assert.equal(label.cut, false, `${where}: key label "${label.text}" is cut`);
        for (const title of bar.keys) assert.ok(title.length > 0, `${where}: every key keeps a hover name`);
      }
      const short = await page.evaluate(() => {
        paintSidebarWidth(420);
        for (const word of $("vp-actions").querySelectorAll(".vp-activities > span")) word.textContent = "Go";
        fitCallBarKeyWords();
        return [...$("vp-actions").querySelectorAll(".vp-activities > span")].filter(word => word.getClientRects().length > 0).length;
      });
      assert.ok(short > 0, "short key labels that fit stay shown");
      await page.close();
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}
