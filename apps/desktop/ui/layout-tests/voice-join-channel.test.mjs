import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

async function openApp(browser, url) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.setDefaultTimeout(60000);
  await page.goto(`${url}/index.html?studio`, { waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => typeof state !== "undefined" && Array.isArray(state.servers) && state.servers.length > 0);
  return page;
}

async function joinVoiceFromSecondTextChannel(page, { eventsDuringJoin }) {
  return page.evaluate(async eventsDuringJoin => {
    const sleep = ms => new Promise(done => setTimeout(done, ms));
    const summary = state.servers.find(s => {
      const server = mock.servers[s.id];
      if (!server || server.group) return false;
      const texts = server.channels.filter(c => c.kind === "text" && c.can_view !== false);
      return texts.length > 1 && server.channels.some(c => c.kind === "voice" && c.can_view !== false);
    });
    const server = mock.servers[summary.id];
    server.needs_rules = false;
    await selectServer(summary.id);
    const second = state.currentServer.channels.filter(c => c.kind === "text" && c.can_view !== false)[1];
    const voice = state.currentServer.channels.find(c => c.kind === "voice" && c.can_view !== false);
    await selectChannel(second);
    if (eventsDuringJoin) server.loadDelay = 200;
    const joining = toggleVoice(voice);
    if (eventsDuringJoin) for (const wait of [0, 50, 150, 250, 350]) setTimeout(() => onServerEvent(summary.id), wait);
    await joining;
    await sleep(1500);
    server.loadDelay = 0;
    return {
      opened: second.name,
      current: state.currentChannel && state.currentChannel.name,
      title: document.getElementById("channel-name").textContent,
      hint: document.getElementById("message-input").placeholder,
      inVoice: state.voiceChannelId === voice.id,
    };
  }, eventsDuringJoin);
}

for (const eventsDuringJoin of [false, true]) {
  const when = eventsDuringJoin ? "while server updates arrive" : "on a quiet server";
  test(`joining voice ${when} keeps the open text channel, its title and its hint`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    try {
      const page = await openApp(browser, ui.url);
      const seen = await joinVoiceFromSecondTextChannel(page, { eventsDuringJoin });
      assert.equal(seen.inVoice, true);
      assert.equal(seen.current, seen.opened);
      assert.equal(seen.title, seen.opened);
      assert.match(seen.hint, new RegExp(`#${seen.opened}\\b`));
    } finally {
      await browser.close();
      await ui.close();
    }
  });
}

test("a server refresh that finishes after you pick another channel keeps your new pick", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openApp(browser, ui.url);
    const seen = await page.evaluate(async () => {
      const summary = state.servers.find(s => {
        const server = mock.servers[s.id];
        return server && !server.group && server.channels.filter(c => c.kind === "text" && c.can_view !== false).length > 1;
      });
      const server = mock.servers[summary.id];
      server.needs_rules = false;
      await selectServer(summary.id);
      const [first, second] = state.currentServer.channels.filter(c => c.kind === "text" && c.can_view !== false);
      await selectChannel(first);
      server.loadDelay = 300;
      const refreshing = refreshCurrentServer();
      await new Promise(done => setTimeout(done, 50));
      server.loadDelay = 0;
      await selectChannel(state.currentServer.channels.find(c => c.id === second.id));
      await refreshing;
      return { picked: second.name, current: state.currentChannel.name, title: document.getElementById("channel-name").textContent };
    });
    assert.equal(seen.current, seen.picked);
    assert.equal(seen.title, seen.picked);
  } finally {
    await browser.close();
    await ui.close();
  }
});
