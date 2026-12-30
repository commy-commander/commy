import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, joinVoiceRoom, openLayout, settle, withBrowser } from "./sweep.mjs";

const SCREENS = { iphone: LAYOUTS.iphone, tablet: { query: "?mobile", viewport: { width: 800, height: 1280 } }, desktop: LAYOUTS.desktop };

async function openRoom(browser, url, layout) {
  const page = await openLayout(browser, url, layout);
  await page.evaluate(async () => {
    mock.petComesMs = 600;
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.needs_rules = false;
    server.members.push({ id: "bot-buddy", name: "Cosmo", presence: "online", custom_status: "", bot: true, roles: [] });
    server.pet = { ...server.pet, name: "Cosmo", suit: "orange", look: "astronaut", voice: "bot-buddy", out_loud: true };
    mock.petTalk = { [server.id]: { connected: true, talking: true, account: "ok", model: MOCK_PET_MODELS[0].id, manner: "", voice: MOCK_PET_VOICES[0].id, by: "me", used: 0.4, limit: 5 } };
    await selectServer(server.id);
  });
  await joinVoiceRoom(page);
  if (layout === SCREENS.iphone) await page.locator("#pt-room-chip").click();
  await settle(page, 500);
  return page;
}

const keyFits = (page, touch) => page.evaluate(touch => {
  const key = [...document.querySelectorAll(".pet-voice-key, .vr-pet-key")].find(node => node.getClientRects().length);
  const box = key.getBoundingClientRect();
  const spot = key.closest(".vr-card, .pt-room-pet, .pt-pet-stage").getBoundingClientRect();
  return box.height >= (touch ? 44 : 32) && box.left >= spot.left && box.right <= spot.right && box.top >= spot.top && box.bottom <= spot.bottom + 1;
}, touch);

for (const [name, layout] of Object.entries(SCREENS)) {
  test(`someone talks to the pet out loud on ${name}`, { timeout: 60000 }, () => withBrowser(async (browser, url) => {
    const page = await openRoom(browser, url, layout);
    const touch = Boolean(layout.query);
    const talk = page.locator(".pet-voice-key, .vr-pet-key").and(page.getByRole("button", { name: "Talk to Cosmo", exact: true }));
    const stop = page.getByRole("button", { name: "Stop Talking to Cosmo" });
    const sheet = page.locator("#modal-pet-voice");
    assert.ok(await keyFits(page, touch));
    await talk.click();
    await sheet.getByRole("heading", { name: "Talk to Cosmo Out Loud?" }).waitFor();
    await sheet.getByRole("button", { name: "Not Now" }).click();
    await talk.click();
    await sheet.getByRole("button", { name: "Talk to Cosmo" }).click();
    await page.getByText("Cosmo is on its way").first().waitFor();
    await page.locator("#pet-voice-status").getByText("Cosmo is listening to you").waitFor({ state: "attached" });
    assert.ok(await keyFits(page, touch));
    await page.evaluate(() => invoke("set_muted", { muted: true }).then(voice => {
      state.voice = voice;
      paintPetVoice();
    }));
    await page.getByText("Your mic is off", { exact: true }).filter({ visible: true }).first().waitFor();
    assert.equal(await page.evaluate(() => myVoice().muted), true, "talking never turns the microphone on");
    await stop.click();
    await talk.waitFor();
    assert.equal(await page.locator("#pet-voice-status").textContent(), "Cosmo stopped listening");
    await talk.click();
    await stop.waitFor();
    assert.equal(await sheet.isVisible(), false, "it asks only once");
    await page.evaluate(() => onPetLine({ pet: "bot-buddy", step: "off", with: "m2", over: "busy" }));
    await page.getByText("Talking to nova").filter({ visible: true }).first().waitFor();
    assert.equal(await talk.count(), 0);
    await page.evaluate(() => {
      onPetLine({ pet: "bot-buddy", step: "off", with: null, over: null });
      closeSheets();
      return enterDmMode();
    });
    await settle(page, 500);
    await page.evaluate(() => onPetLine({ pet: "bot-buddy", step: "off", with: null, over: "time_up" }));
    assert.equal(await page.locator("#toast").textContent(), "That's all the talking for now. Try again later.");
  }));
}
