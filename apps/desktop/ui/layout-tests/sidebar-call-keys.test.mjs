import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

const WIDTHS = [960, 1440];
const THEMES = ["dark", "light"];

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

async function sidebarKeys(page, { theme, sharing }) {
  return page.evaluate(({ theme, sharing }) => {
    document.documentElement.dataset.theme = theme;
    state.sharing = sharing;
    renderShareButton();
    const look = id => {
      const style = getComputedStyle($(id));
      return { background: `${style.backgroundColor} ${style.backgroundImage}`, shadow: style.boxShadow };
    };
    const glyph = part => {
      const node = $("share-btn").querySelector(`svg.ai .${part}`);
      return node ? getComputedStyle(node).display : "missing";
    };
    return { roomOpen: $("app").classList.contains("vr-open"), mute: look("mute-btn"), camera: look("vp-camera"), cameraOn: $("vp-camera").classList.contains("active"), rest: glyph("i-rest"), on: glyph("i-on") };
  }, { theme, sharing });
}

test("the sidebar call bar shows camera off as a key like mic and headset, and share screen as ready until sharing", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    for (const width of WIDTHS) {
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      page.setDefaultTimeout(60000);
      await page.goto(`${ui.url}/index.html?studio&streams`, { waitUntil: "domcontentloaded" });
      await joinVoiceFromTheSidebar(page);
      for (const theme of THEMES) {
        const idle = await sidebarKeys(page, { theme, sharing: false });
        const where = `${width}px ${theme}`;
        assert.equal(idle.roomOpen, false, `${where}: the voice room stays closed`);
        assert.equal(idle.cameraOn, false, `${where}: camera starts off`);
        assert.deepEqual(idle.camera, idle.mute, `${where}: camera off wears the same key as mic`);
        assert.equal(idle.rest, "inline", `${where}: share screen shows its outline glyph`);
        assert.equal(idle.on, "none", `${where}: share screen hides its filled glyph`);
        const live = await sidebarKeys(page, { theme, sharing: true });
        assert.equal(live.rest, "none", `${where}: sharing hides the outline glyph`);
        assert.equal(live.on, "inline", `${where}: sharing shows the filled glyph`);
      }
      await page.close();
    }
  } finally {
    await browser.close();
    await ui.close();
  }
});
