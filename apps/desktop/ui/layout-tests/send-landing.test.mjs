import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";

async function openBusiestChannel(browser, url) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await page.clock.install();
  await page.goto(`${url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 1 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(async () => {
    for (const server of Object.values(mock.servers)) server.needs_rules = false;
    for (const server of state.servers) rulesPrompted.add(server.id);
    hideModals();
    const busiest = state.servers
      .flatMap(server => (mock.servers[server.id] ? mock.servers[server.id].channels : []).map(channel => ({ server: server.id, channel: channel.id, count: (mock.messages[channel.id] || []).length })))
      .sort((a, b) => b.count - a.count)[0];
    await selectServer(busiest.server);
    await selectChannel(state.currentServer.channels.find(channel => channel.id === busiest.channel));
    window.sendWaitingMessage = async text => {
      const channel = state.currentChannel;
      const sent = await invoke("send_message", { serverId: state.currentServer.id, channelId: channel.id, content: text, replyTo: null, previewUrl: null });
      const stored = mock.messages[channel.id].find(message => message.id === sent.id);
      stored.pending = true;
      const messages = await fetchChannelMessages(channel);
      const box = document.getElementById("messages");
      box.scrollTop = box.scrollHeight;
      noteChatScroll();
      renderChannelLog(messages);
      return stored;
    };
  });
  await holdClock(page);
  return page;
}

async function holdClock(page) {
  const now = await page.evaluate(() => Date.now());
  await page.clock.pauseAt(now + 1000);
}

test("a sent message settling in place leaves the rest of the chat untouched", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const page = await openBusiestChannel(browser, ui.url);
    const result = await page.evaluate(async () => {
      const frozenNow = performance.now();
      performance.now = () => frozenNow;
      const stored = await sendWaitingMessage("On its way");
      const box = document.getElementById("messages");
      const kept = box.querySelector(":scope > .msg");
      kept.dataset.kept = "yes";
      const waitingMarks = box.querySelectorAll(".msg-pending").length;
      stored.pending = false;
      redrawChannelLogIfChanged(await fetchChannelMessages(state.currentChannel));
      const row = box.querySelector(`.msg[data-id="${stored.id}"]`);
      return {
        waitingMarks,
        keptRow: box.querySelector(":scope > .msg").dataset.kept || null,
        rowPending: row.classList.contains("pending"),
        marksLeft: row.querySelectorAll(".msg-pending").length,
        stillLanding: row.classList.contains("land"),
      };
    });
    assert.ok(result.waitingMarks > 0);
    assert.equal(result.keptRow, "yes");
    assert.equal(result.rowPending, false);
    assert.equal(result.marksLeft, 0);
    assert.equal(result.stillLanding, true);
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("a redraw while a message lands carries the slide on instead of starting it again", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const page = await openBusiestChannel(browser, ui.url);
    const result = await page.evaluate(async () => {
      await sendWaitingMessage("Landing now");
      const box = document.getElementById("messages");
      nudge.since -= 150;
      const before = box.scrollTop;
      renderMessages(state.renderedMessages);
      const slid = box.querySelector(":scope > .msg:not(.land)");
      const slide = slid.getAnimations().find(animation => animation.animationName === "studio-nudge");
      return { nudging: box.classList.contains("nudge"), slideProgress: slide ? slide.effect.getComputedTiming().progress : null, scrollMoved: box.scrollTop - before };
    });
    assert.equal(result.nudging, true);
    assert.ok(result.slideProgress >= 0.3, `slide restarted at ${result.slideProgress}`);
    assert.equal(result.scrollMoved, 0);
  } finally {
    await browser.close();
    await ui.close();
  }
});
