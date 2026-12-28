import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const SIDEBAR_WIDTHS = [180, 200, 213, 240, null, 320];
const THEMES = ["dark", "light"];
const NEAR = 1;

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

async function measureCallBar(page, sidebar, theme) {
  return page.evaluate(({ sidebar, theme }) => {
    document.documentElement.dataset.theme = theme;
    paintSidebarWidth(sidebar);
    const box = id => $(id).getBoundingClientRect();
    const middle = rect => ({ x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 });
    const actions = [...$("vp-actions").children].filter(key => key.getClientRects().length > 0);
    const rightKey = actions[actions.length - 1].getBoundingClientRect();
    const meta = box("vp-conn-meta");
    const status = $("vp-status-text");
    return {
      panel: box("voice-panel").width,
      leave: middle(box("vp-disconnect")),
      rightColumn: middle(rightKey).x,
      textMiddle: middle(meta).y,
      signal: middle(box("vp-signal")),
      signalWidth: box("vp-signal").width,
      statusLeft: status.getBoundingClientRect().left,
      metaLeft: meta.left,
      statusRoom: status.clientWidth,
    };
  }, { sidebar, theme });
}

test("the sidebar call bar keeps Leave on the key grid and gives narrow sidebars room for words", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    page.setDefaultTimeout(60000);
    await page.goto(`${ui.url}/index.html?studio&streams`, { waitUntil: "domcontentloaded" });
    await joinVoiceFromTheSidebar(page);
    for (const theme of THEMES) {
      for (const sidebar of SIDEBAR_WIDTHS) {
        const bar = await measureCallBar(page, sidebar, theme);
        const where = `${theme} sidebar ${sidebar || "default"} (panel ${bar.panel.toFixed(0)} px)`;
        assert.ok(Math.abs(bar.leave.x - bar.rightColumn) <= NEAR, `${where}: Leave centre ${bar.leave.x} sits on the right key column ${bar.rightColumn}`);
        assert.ok(Math.abs(bar.leave.y - bar.textMiddle) <= NEAR, `${where}: Leave centre ${bar.leave.y} sits level with the words ${bar.textMiddle}`);
        if (bar.signalWidth <= 14) {
          assert.ok(bar.signal.x < bar.statusLeft, `${where}: the signal glyph leads the status line`);
          assert.ok(bar.statusLeft - bar.metaLeft <= 22, `${where}: the status starts right after the signal glyph`);
        } else {
          assert.ok(Math.abs(bar.signal.y - bar.textMiddle) <= NEAR, `${where}: the signal chip ${bar.signal.y} is centred on the words ${bar.textMiddle}`);
        }
      }
      const narrowest = await measureCallBar(page, 180, theme);
      assert.ok(narrowest.statusRoom >= 70, `${theme}: the narrowest sidebar leaves ${narrowest.statusRoom} px for the status`);
    }
    await page.close();
  } finally {
    await browser.close();
    await ui.close();
  }
});
