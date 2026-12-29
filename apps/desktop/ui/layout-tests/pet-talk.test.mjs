import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, openLayout, settle, withBrowser } from "./sweep.mjs";

const SCREENS = { iphone: LAYOUTS.iphone, tablet: { query: "?mobile", viewport: { width: 800, height: 1280 } }, desktop: LAYOUTS.desktop };

async function openTalkCard(browser, url, layout) {
  const page = await openLayout(browser, url, layout);
  await page.evaluate(async phone => {
    mock.petSignInMs = 500;
    window.open = () => null;
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.needs_rules = false;
    server.pet = { ...server.pet, name: "Cosmo", suit: "orange", look: "astronaut" };
    await selectServer(server.id);
    openServerSettings("overview");
    if (!phone) return;
    settingsPhoneView(document.getElementById("server-settings"), "menu");
    document.querySelector('#server-settings .settings-tab[data-tab="overview"]').click();
  }, layout === SCREENS.iphone);
  await page.locator("#pet-talk-card").waitFor();
  await page.evaluate(() => document.getElementById("pet-talk-title").scrollIntoView());
  await settle(page, 200);
  return page;
}

const fits = page => page.evaluate(() => {
  const card = document.getElementById("pet-talk-card");
  return card.scrollWidth <= card.clientWidth;
});

async function sheetFits(page, id, layout) {
  await settle(page, 500);
  return page.evaluate(([id, touch]) => {
    const sheet = document.getElementById(id);
    const low = [...sheet.querySelectorAll("button")].filter(n => n.getBoundingClientRect().height && n.getBoundingClientRect().height < (touch ? 44 : 32));
    const box = sheet.getBoundingClientRect();
    return !low.length && sheet.scrollWidth <= sheet.clientWidth && box.top >= 0 && box.bottom <= innerHeight + 1;
  }, [id, Boolean(layout.query)]);
}

const smallKeys = page => page.evaluate(() => [...document.querySelectorAll("#pet-talk-card :is(button, select, label)")].map(n => n.getBoundingClientRect()).filter(r => r.height < 44).length);

for (const [name, layout] of Object.entries(SCREENS)) {
  test(`an owner connects OpenRouter and the pet talks on ${name}`, { timeout: 60000 }, () => withBrowser(async (browser, url) => {
    const page = await openTalkCard(browser, url, layout);
    const card = page.locator("#pet-talk-card");
    assert.equal(await page.locator("#pet-talk-title").textContent(), "Let Cosmo Talk");
    assert.ok(await fits(page));
    if (layout.query) assert.equal(await smallKeys(page), 0);
    await card.getByRole("button", { name: "Connect OpenRouter" }).click();
    await card.getByRole("button", { name: "Open OpenRouter" }).waitFor();
    assert.ok(await fits(page));
    await card.getByText("$0.42 of $5.00 used").waitFor({ timeout: 10000 });
    assert.ok(await fits(page));
    if (layout.query) assert.equal(await smallKeys(page), 0);
    const seen = await page.evaluate(() => {
      const bot = state.currentServer.members.find(m => m.id === state.currentServer.pet.voice);
      const row = document.createElement("div");
      const name = row.appendChild(document.createElement("span"));
      decorateAuthor(name, bot.id);
      return { name: bot.name, tags: [...row.querySelectorAll(".bot-tag")].map(n => n.textContent), face: Boolean(makeAvatar(bot.id, bot.name).querySelector(".pet-face svg")) };
    });
    assert.deepEqual(seen, { name: "Cosmo", tags: ["BOT", "AI"], face: true });
    await card.getByRole("checkbox").click();
    await card.getByText("Cosmo is resting and answers nobody.").waitFor();
    await card.getByRole("button", { name: "Change: Model" }).click();
    const models = page.locator("#modal-pet-model");
    assert.equal(await models.locator(".notify-level-name").first().textContent(), "GLM 5.3 Flash");
    assert.ok(await sheetFits(page, "modal-pet-model", layout));
    await models.getByRole("radio", { name: /Claude Sonnet/ }).click();
    await models.getByRole("radio", { name: /Claude Sonnet/, checked: true }).waitFor();
    await models.getByRole("button", { name: "Done" }).click();
    await card.getByText("Claude Sonnet 5.6, about $4.30 for 1,000 short answers").waitFor();
    await card.getByRole("button", { name: "Change: How Cosmo Acts" }).click();
    const manner = page.locator("#modal-pet-manner");
    assert.ok(await sheetFits(page, "modal-pet-manner", layout));
    await manner.getByRole("button", { name: "Space pirate" }).click();
    await manner.getByRole("button", { name: "Save" }).click();
    await card.getByText("You are a retired space pirate").waitFor();
    assert.ok(await fits(page));
    await card.getByRole("button", { name: "Disconnect" }).click();
    await page.locator("#moderate-go").click();
    await card.getByRole("button", { name: "Connect OpenRouter" }).waitFor();
    assert.deepEqual(await page.evaluate(() => [state.currentServer.pet.voice, state.currentServer.members.some(m => m.id === "bot-buddy")]), [null, false]);
  }));
}
