import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";

const LAYOUTS = [
  { name: "desktop", viewport: { width: 1440, height: 900 } },
  { name: "phone", viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true },
];

async function openApp(browser, ui, layout) {
  const context = await browser.newContext({ viewport: layout.viewport, isMobile: layout.isMobile, hasTouch: layout.hasTouch });
  const page = await context.newPage();
  page.setDefaultTimeout(60000);
  await page.addInitScript(() => {
    try { localStorage.setItem("commy.privacyNoticeSeen", "store-bots-contact-form-2026"); } catch {}
  });
  await page.goto(`${ui.url}/index.html?studio`, { waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => typeof state !== "undefined" && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  return { context, page };
}

async function openSoundboardInVoice(page) {
  await page.evaluate(async () => {
    hideModals();
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.needs_rules = false;
    await selectServer(server.id);
    const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
    await selectChannel(voice);
    await toggleVoice(voice);
    await refreshCurrentServer();
    hideModals();
    if (!studioSlim()) await toggleSoundboardPop();
  });
  if (await page.evaluate(() => studioSlim())) {
    await page.evaluate(() => openSheet("pt-voice-open"));
    await page.waitForFunction(() => roomOpen());
    await page.evaluate(() => document.getElementById("vp-soundboard").click());
  }
  await page.waitForFunction(() => !document.getElementById("soundboard-pop").classList.contains("hidden"));
}

function shown(page, selector) {
  return page.evaluate(sel => {
    const node = document.querySelector(sel);
    if (!node) return false;
    const box = node.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && getComputedStyle(node).visibility !== "hidden";
  }, selector);
}

test("the soundboard shows your join sound, hear clips and when someone joins above the clips", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    for (const layout of LAYOUTS) {
      const { context, page } = await openApp(browser, ui, layout);
      await openSoundboardInVoice(page);
      for (const part of ["#sb-join-change", "#sb-hear-clips", "#sb-join-cue > button[data-cue='none']"]) {
        assert.ok(await shown(page, part), `${layout.name}: ${part} shows in the soundboard`);
      }
      const order = await page.evaluate(() => {
        const prefs = document.getElementById("sb-prefs").getBoundingClientRect();
        const pad = document.querySelector("#sb-grid .sb-sound").getBoundingClientRect();
        return { prefsBottom: prefs.bottom, padTop: pad.top };
      });
      assert.ok(order.prefsBottom <= order.padTop, `${layout.name}: the controls sit above the clips`);
      const sub = await page.textContent("#sb-join-sub");
      assert.match(sub, /Rust Hangout/, `${layout.name}: your join sound names the server`);
      await context.close();
    }
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("hear clips off says you can still play, and the same switch in Settings follows it", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const { context, page } = await openApp(browser, ui, LAYOUTS[0]);
    await openSoundboardInVoice(page);
    assert.equal(await shown(page, "#sb-muted"), false, "no clips-off line while clips are on");
    await page.click("#sb-hear-clips");
    assert.equal(await page.isChecked("#sb-hear-clips"), false);
    assert.ok(await shown(page, "#sb-muted"), "clips off shows its one line");
    assert.match(await page.textContent("#sb-muted"), /You can still play clips for them/);
    assert.equal(await page.evaluate(() => soundboardPrefs().enabled), false);
    await page.evaluate(() => openUserSettings("sounds"));
    assert.equal(await page.isChecked("#soundboard-toggle"), false, "Settings shows clips off too");
    await page.click("#soundboard-toggle", { force: true });
    assert.equal(await page.evaluate(() => soundboardPrefs().enabled), true);
    assert.equal(await page.isChecked("#sb-hear-clips"), true, "the soundboard switch follows Settings");
    await context.close();
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("no sound silences a join, and picking a sound again brings the chime back from an old no-sound alert", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const { context, page } = await openApp(browser, ui, LAYOUTS[0]);
    await page.evaluate(() => saveSoundPrefs({ ...soundPrefs(), events: { join: NO_SOUND } }));
    await page.evaluate(() => openUserSettings("sounds"));
    const picked = () => page.evaluate(() => [...document.querySelectorAll("#settings-join-cue > button")].filter(b => b.getAttribute("aria-checked") === "true").map(b => b.dataset.cue));
    assert.deepEqual(await picked(), ["none"], "an old no-sound join alert reads as No sound");
    const listed = await page.evaluate(() => [...document.querySelectorAll("#sound-rows .sound-label")].map(n => n.textContent));
    assert.ok(!listed.includes("Someone joins your voice channel"), "the join row left the alert list");
    await page.click("#settings-join-cue > button[data-cue='chime']");
    assert.deepEqual(await picked(), ["chime"]);
    assert.equal(await page.evaluate(() => soundPrefs().events.join), undefined, "the old no-sound alert is cleared");
    const played = await page.evaluate(() => {
      const heard = [];
      const playSoundBefore = window.playSound;
      window.playSound = id => heard.push(id);
      const server = { join_sounds: { u1: "default:airhorn" }, join_sounds_allowed: true };
      setJoinCue("none");
      playJoinCue(server, ["u1"]);
      setJoinCue("chime");
      playJoinCue(server, ["u1"]);
      window.playSound = playSoundBefore;
      return heard;
    });
    assert.deepEqual(played, ["join"], "no sound plays nothing, the usual chime plays the chime");
    await context.close();
  } finally {
    await browser.close();
    await ui.close();
  }
});

test("settings search finds the join sound and soundboard controls", async () => {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    const { context, page } = await openApp(browser, ui, LAYOUTS[0]);
    await page.evaluate(() => openUserSettings("sounds"));
    for (const word of ["join", "join sound", "soundboard", "clips", "mute"]) {
      const titles = await page.evaluate(query => {
        const input = document.getElementById("settings-search");
        input.value = query;
        input.dispatchEvent(new Event("input"));
        return [...document.querySelectorAll("#settings-search-results .ssr-title")].map(n => n.textContent);
      }, word);
      assert.ok(titles.some(title => ["Join sounds and soundboard", "Your join sound", "Hear clips", "When someone joins"].includes(title)), `"${word}" finds the join sounds and soundboard group (got ${titles.join(", ")})`);
    }
    await context.close();
  } finally {
    await browser.close();
    await ui.close();
  }
});
