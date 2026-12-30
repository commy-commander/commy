import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, openLayout, settle, withBrowser } from "./sweep.mjs";

const SCREENS = { iphone: LAYOUTS.iphone, tablet: { query: "?mobile", viewport: { width: 800, height: 1280 } }, desktop: LAYOUTS.desktop };

const petWords = page => page.evaluate(() => ["pet-title", "pet-card", "pet-talk-title", "pet-talk-card"].filter(id => !document.getElementById(id).classList.contains("hidden")));

async function openCosmo(page) {
  await page.evaluate(async () => {
    await openBotStore();
    await openStoreBot("cosmo");
  });
  await page.waitForFunction(() => !document.getElementById("store-addon-server").disabled);
  await settle(page, 400);
}

for (const [name, layout] of Object.entries(SCREENS)) {
  test(`an owner adds Cosmo from the Store and says goodbye on ${name}`, { timeout: 60000 }, () => withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, layout);
    await page.evaluate(async () => {
      const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
      server.needs_rules = false;
      server.pet = null;
      await selectServer(server.id);
      openServerSettings("overview");
    });
    assert.deepEqual(await petWords(page), []);
    await page.evaluate(() => closeSettingsLayers());
    await openCosmo(page);
    await page.selectOption("#store-addon-server", { label: "Rust Hangout" });
    await page.locator("#store-pet .pet-look", { hasText: "Moon" }).click();
    await page.locator("#store-pet-name").fill("Luna");
    const fit = await page.evaluate(() => {
      const box = document.getElementById("store-pet");
      const small = [...box.querySelectorAll(".pet-look, .pet-suit")].filter(n => Math.min(n.offsetWidth, n.offsetHeight) < 44).length;
      return { wide: box.scrollWidth <= box.clientWidth, small };
    });
    assert.ok(fit.wide);
    if (layout.query) assert.equal(fit.small, 0);
    if (name === "iphone") {
      const covered = await page.evaluate(() => {
        const root = document.documentElement;
        document.getElementById("store-pet-name").focus();
        root.style.setProperty("--app-height", "464px");
        root.style.setProperty("--keyboard-height", "380px");
        root.classList.add("keyboard-up");
        revealTypingField();
        const bottom = document.getElementById("store-pet-name").getBoundingClientRect().bottom;
        document.activeElement.blur();
        root.classList.remove("keyboard-up");
        root.style.removeProperty("--app-height");
        root.style.removeProperty("--keyboard-height");
        return bottom > 464;
      });
      assert.equal(covered, false, "the keyboard covers the name");
    }
    await page.click("#store-addon-btn");
    await page.locator("#store-addon-result", { hasText: "Luna moved into Rust Hangout." }).waitFor();
    assert.deepEqual(await page.evaluate(() => [state.currentServer.pet.name, state.currentServer.pet.look]), ["Luna", "moon"]);
    assert.equal(await page.isVisible("#store-pet"), false);
    assert.equal(await page.textContent("#store-addon-btn"), "Say Goodbye");
    await page.click("#store-addon-try");
    await page.locator("#server-settings #pet-card").waitFor();
    await settle(page, 700);
    assert.ok(await page.isVisible("#pet-card"));
    assert.equal(await page.inputValue("#pet-name"), "Luna");
    await page.evaluate(() => closeSettingsLayers());
    await openCosmo(page);
    await page.selectOption("#store-addon-server", { label: "Rust Hangout (has Luna)" });
    await page.click("#store-addon-btn");
    await page.locator("#modal-moderate:not(.hidden)").waitFor();
    assert.equal(await page.textContent("#moderate-text"), "Luna leaves Rust Hangout for everyone, and its level is gone.");
    assert.equal(await page.locator("#moderate-who .pet-face svg").count(), 1);
    await settle(page, 700);
    await page.click("#moderate-go");
    await page.waitForFunction(() => !state.currentServer.pet);
    await settle(page, 300);
    assert.deepEqual(await petWords(page), []);
  }));
}
