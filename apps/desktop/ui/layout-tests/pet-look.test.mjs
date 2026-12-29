import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, openLayout, settle, withBrowser } from "./sweep.mjs";

const SCREENS = { iphone: LAYOUTS.iphone, tablet: { query: "?mobile", viewport: { width: 800, height: 1280 } }, desktop: LAYOUTS.desktop };

async function openPetCard(browser, url, layout) {
  const page = await openLayout(browser, url, layout);
  await page.evaluate(async () => {
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.needs_rules = false;
    server.pet = { ...server.pet, name: "Cosmo", suit: "orange", look: "astronaut" };
    await selectServer(server.id);
    const pane = document.getElementById("pet-card").closest(".settings-page");
    openServerSettings(pane.dataset.page || pane.id.replace(/^.*-/, ""));
    document.getElementById("pet-card").scrollIntoView();
  });
  await settle(page, 300);
  return page;
}

for (const [name, layout] of Object.entries(SCREENS)) {
  test(`the owner picks the moon as the server pet on ${name}`, { timeout: 60000 }, () => withBrowser(async (browser, url) => {
    const page = await openPetCard(browser, url, layout);
    await page.locator(".pet-look", { hasText: "Moon" }).click();
    assert.equal(await page.locator(".pet-look[aria-checked='true']").textContent(), "Moon");
    assert.equal(await page.locator("#pet-tint").textContent(), "Colour");
    await page.locator("#pet-save").click();
    await settle(page, 300);
    assert.deepEqual(await page.evaluate(() => [state.currentServer.pet.look, state.currentServer.pet.name]), ["moon", "Cosmo"]);
    assert.ok(await page.evaluate(() => petWidget(state.currentServer).innerHTML.includes("astro-orbit")));
    const small = await page.evaluate(() => [...document.querySelectorAll(".pet-look, .pet-suit")].map(n => n.getBoundingClientRect()).filter(r => r.width < 44 || r.height < 44).length);
    if (layout.query) assert.equal(small, 0);
    assert.ok(await page.evaluate(() => { const card = document.getElementById("pet-card"); return card.scrollWidth <= card.clientWidth; }));
    await page.evaluate(async () => { await invoke("set_pet", { serverId: state.currentServer.id, name: null }); await refreshCurrentServer(); renderPetEditor(state.currentServer); });
    await page.locator(".pet-look", { hasText: "Astronaut" }).click();
    await page.locator("#pet-name").fill("Nova");
    await page.locator("#pet-save").click();
    await settle(page, 300);
    assert.equal(await page.evaluate(() => state.currentServer.pet.look), "astronaut");
  }));
}
