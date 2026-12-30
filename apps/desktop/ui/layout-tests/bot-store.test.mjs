import test from "node:test";
import assert from "node:assert/strict";
import { chromium, devices } from "playwright";
import { serveUi } from "./serve.mjs";

async function openApp(browser, url, options, query = "") {
  const context = await browser.newContext(options);
  const page = await context.newPage();
  await page.goto(`${url}/index.html${query}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return { context, page };
}

test("the bot store opens from the rail, lists the crew and adds a bot to a server you manage", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  try {
    await page.click("#store-btn");
    await page.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
    await page.waitForFunction(() => document.querySelectorAll(".store-card").length === 14);
    assert.equal(await page.locator(".store-card.soon").count(), 0);
    await page.locator(".store-card", { hasText: "Airlock" }).click();
    await page.waitForFunction(() => !document.getElementById("store-server").disabled);
    assert.equal(await page.isChecked("#store-run-commy"), true);
    await page.click("#store-add-btn");
    await page.waitForSelector("#store-join:not(.hidden)");
    assert.match(await page.textContent("#store-join-title"), /^Airlock is joining /);
    await page.check("#store-run-self");
    await page.click("#store-add-btn");
    await page.waitForSelector("#store-self-commands:not(.hidden) .bot-code");
    assert.match(await page.locator("#store-self-commands .bot-code").first().textContent(), /^commy-crew --data \.\/airlock init Airlock$/);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("a missed channel pick keeps the Add key and its note leaves once a channel is picked", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  try {
    await page.click("#store-btn");
    await page.locator(".store-card", { hasText: "Orbit FM" }).click();
    await page.waitForFunction(() => !document.getElementById("store-server").disabled);
    await page.selectOption("#store-server", { label: "Rust Hangout" });
    await page.check("#store-where-some");
    await page.waitForSelector('#store-channels input[data-kind="voice"]');
    await page.click("#store-add-btn");
    await page.waitForFunction(() => /Pick at least one channel/.test(document.getElementById("store-result").textContent));
    assert.equal((await page.textContent("#store-add-btn")).trim(), "Add to Server");
    await page.locator('#store-channels input[data-kind="text"]').first().check();
    await page.waitForFunction(() => document.getElementById("store-result").textContent.trim() === "");
    await page.click("#store-add-btn");
    await page.waitForFunction(() => /voice channel/.test(document.getElementById("store-result").textContent));
    assert.equal((await page.textContent("#store-add-btn")).trim(), "Add to Server");
    assert.equal(await page.isVisible("#store-join"), false);
    await page.locator('#store-channels input[data-kind="voice"]:not(:disabled)').first().check();
    assert.equal((await page.textContent("#store-result")).trim(), "");
    await page.click("#store-add-btn");
    await page.waitForSelector("#store-join:not(.hidden)");
    assert.match(await page.textContent("#store-join-title"), /^Orbit FM is joining /);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("the Add to server picker opens on the server you have open, even one made a moment ago", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  try {
    const made = await page.evaluate(async () => {
      const server = await invoke("create_server", { name: "Zz Made Just Now" });
      await refreshServers();
      await selectServer(server.id);
      return server.id;
    });
    await page.click("#store-btn");
    await page.locator(".store-card", { hasText: "Orbit FM" }).click();
    await page.waitForFunction(() => !document.getElementById("store-server").disabled);
    assert.equal(await page.inputValue("#store-server"), made);
    assert.equal(await page.evaluate(() => document.getElementById("store-server").selectedOptions[0].textContent), "Zz Made Just Now");
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("the Store is a page like Discover: its rail key lights, search and chips filter the cards, and View opens the bot page over it", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  try {
    await page.click("#store-btn");
    await page.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
    assert.equal(await page.isVisible("#modal-backdrop"), false);
    assert.equal(await page.textContent("#discover-heading"), "Store");
    assert.equal(await page.getAttribute("#discover-search", "placeholder"), "Search bots and add-ons");
    assert.equal(await page.getAttribute("#discover", "aria-label"), "Store");
    assert.equal(await page.getAttribute("#store-btn", "aria-pressed"), "true");
    assert.equal(await page.getAttribute("#discover-btn", "aria-pressed"), "false");
    assert.deepEqual(await page.locator("#discover-chips .discover-chip").allTextContents(), ["All", "Moderation", "Welcome and roles", "Fun and games", "Music", "Utilities", "Add-ons"]);
    const airlock = page.locator(".store-card", { hasText: "Airlock" });
    assert.match(await airlock.locator(".discover-card-meta").textContent(), /^By Commy\s*Moderation$/);
    assert.equal(await airlock.locator(".discover-card-meta .acct-seal").count(), 1);
    assert.equal(await airlock.locator(".discover-card-members").textContent(), "10 commands");
    assert.equal(await airlock.locator(".discover-card-foot > button").textContent(), "View");
    assert.equal(await page.locator(".store-card", { hasText: "Stellar" }).locator(".acct-seal").count(), 0);
    await page.fill("#discover-search", "music");
    assert.deepEqual(await page.locator(".store-card .discover-card-name").allTextContents(), ["Orbit FM", "Spotify"]);
    assert.equal(await page.textContent("#discover-count"), "2 results for “music”");
    assert.equal(await page.isVisible("#discover-search-clear"), true);
    await page.fill("#discover-search", "zzzz");
    assert.equal(await page.locator(".store-card").count(), 0);
    assert.equal(await page.textContent("#discover-empty-title"), "No bots or add-ons found");
    assert.equal(await page.isVisible("#discover-count"), false);
    await page.click("#discover-search-clear");
    assert.equal(await page.locator(".store-card").count(), 14);
    assert.equal(await page.isVisible("#discover-empty"), false);
    await page.locator("#discover-chips .discover-chip", { hasText: "Add-ons" }).click();
    assert.deepEqual(await page.locator(".store-card .discover-card-name").allTextContents(), ["Cosmo", "Spotify"]);
    await page.locator(".store-card", { hasText: "Spotify" }).locator(".discover-card-foot > button").click();
    await page.waitForSelector("#modal-backdrop:not(.hidden) #modal-bot-store:not(.hidden)");
    assert.equal(await page.textContent("#store-detail-name"), "Spotify");
    await page.click("#store-back");
    assert.equal(await page.isVisible("#modal-backdrop"), false);
    assert.equal(await page.isVisible("#discover[data-page='store']"), true);
    await page.fill("#discover-search", "music");
    await page.click("#discover-btn");
    await page.waitForSelector("#discover[data-page='discover'] .discover-card:not(.store-card)");
    assert.equal(await page.locator("#discover-grid .store-card").count(), 0);
    assert.equal(await page.textContent("#discover-heading"), "Discover");
    assert.equal(await page.inputValue("#discover-search"), "");
    assert.equal(await page.getAttribute("#discover-search", "placeholder"), "Search servers");
    assert.equal(await page.isVisible("#store-own"), false);
    assert.equal(await page.isVisible("#discover-count"), false);
    assert.equal(await page.getAttribute("#store-btn", "aria-pressed"), "false");
    assert.equal(await page.getAttribute("#discover-btn", "aria-pressed"), "true");
    await page.click("#store-btn");
    await page.waitForSelector("#discover[data-page='store'] .store-card");
    assert.equal(await page.inputValue("#discover-search"), "music");
    assert.equal(await page.locator("#discover-chips .discover-chip[aria-pressed='true']").textContent(), "Add-ons");
    assert.deepEqual(await page.locator(".store-card .discover-card-name").allTextContents(), ["Spotify"]);
    assert.equal(await page.isVisible("#store-own"), true);
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("Browse the Store in Server settings leaves settings for the Store page, and on a phone Back leaves the bot page, then the Store", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const wide = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  const phone = await openApp(browser, ui.url, { ...devices["iPhone 14"] }, "?mobile&ios");
  try {
    await wide.page.evaluate(() => openServerSettings("bots"));
    await wide.page.click("#bots-store");
    await wide.page.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
    assert.equal(await wide.page.locator(".settings-layer:not(.hidden)").count(), 0);
    assert.equal(await wide.page.locator(".store-card").first().isVisible(), true);
    await phone.page.evaluate(() => openBotStore());
    await phone.page.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
    assert.equal(await phone.page.isVisible("#discover-back"), true);
    await phone.page.locator(".store-card", { hasText: "Hatch" }).locator(".discover-card-foot > button").tap();
    await phone.page.waitForSelector("#modal-backdrop:not(.hidden) #modal-bot-store:not(.hidden)");
    await phone.page.goBack();
    await phone.page.waitForSelector("#modal-backdrop", { state: "hidden" });
    assert.equal(await phone.page.isVisible("#discover[data-page='store']"), true);
    await phone.page.tap("#discover-back");
    await phone.page.waitForSelector("#discover", { state: "hidden" });
  } finally {
    await wide.context.close();
    await phone.context.close();
    await browser.close();
    await ui.close();
  }
});

test("a developer's bot shows its maker's links, joins through the store and can be reported", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  try {
    await page.click("#store-btn");
    await page.waitForSelector(".store-card:has-text('Stellar')");
    assert.match(await page.textContent("#discover-sub"), /other developers/);
    assert.equal(await page.isVisible("#store-list-bot"), true);
    assert.match(await page.locator(".store-card", { hasText: "Stellar" }).textContent(), /By Night Sky Club/);
    await page.locator(".store-card", { hasText: "Stellar" }).click();
    await page.waitForFunction(() => !document.getElementById("store-server").disabled);
    assert.equal(await page.isVisible("#store-runs"), false);
    assert.equal(await page.isVisible("#store-listed-runs"), true);
    assert.deepEqual(await page.locator("#store-maker-links .store-link").allTextContents(), ["help@example.org", "Privacy page"]);
    await page.click("#store-add-btn");
    await page.waitForSelector("#store-join:not(.hidden)");
    assert.match(await page.textContent("#store-join-title"), /^Stellar is joining /);
    await page.click("#store-report-open");
    await page.click("#store-report-send");
    assert.match(await page.textContent("#store-report-result"), /Say what is wrong/);
    await page.fill("#store-report-reason", "It posts every minute.");
    await page.click("#store-report-send");
    await page.waitForFunction(() => /reviewer/.test(document.getElementById("store-report-result").textContent));
    assert.equal(await page.isVisible("#store-report-form"), false);
    await page.click("#store-back");
    await page.locator(".store-card", { hasText: "Airlock" }).click();
    await page.waitForSelector("#modal-backdrop:not(.hidden) #modal-bot-store:not(.hidden)");
    assert.equal(await page.isVisible("#store-runs"), true);
    assert.equal(await page.isVisible("#store-report"), false);
    assert.equal(await page.isVisible("#store-maker-box"), false);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("the bot store fits a phone without sideways scrolling", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { ...devices["iPhone 14"] }, "?mobile&ios");
  try {
    await page.evaluate(() => openBotStore());
    await page.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
    await page.locator(".store-card", { hasText: "Hatch" }).click();
    await page.waitForSelector("#modal-backdrop:not(.hidden) #modal-bot-store:not(.hidden)");
    const wide = await page.evaluate(() => {
      const modal = document.getElementById("modal-bot-store");
      return modal.scrollWidth - modal.clientWidth;
    });
    assert.ok(wide <= 1, `the store scrolls sideways by ${wide}px`);
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});
test("the Spotify add-on says how to use it and opens its Listen together tab once it is on", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  try {
    await page.click("#store-btn");
    await page.waitForSelector("#discover[data-page='store']:not(.hidden) .store-card");
    await page.locator(".store-card", { hasText: "Spotify" }).click();
    await page.waitForFunction(() => !document.getElementById("store-addon-server").disabled);
    assert.equal(await page.locator("#store-detail-how li").count(), 4);
    assert.equal(await page.isVisible("#store-addon-try"), false);
    const server = await page.evaluate(() => document.getElementById("store-addon-server").selectedOptions[0].textContent);
    await page.click("#store-addon-btn");
    await page.waitForSelector("#store-addon-result:not(.hidden)");
    assert.equal(await page.textContent("#store-addon-try-hint"), `To try it now, join a voice channel in ${server}.`);
    assert.equal(await page.isVisible("#store-addon-try"), false);
    await page.evaluate(async () => {
      hideModals();
      const home = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
      home.needs_rules = false;
      await selectServer(home.id);
      await toggleVoice(state.currentServer.channels.find(channel => channel.name === "Lounge"));
      await refreshCurrentServer();
    });
    await page.click("#store-btn");
    await page.locator(".store-card", { hasText: "Spotify" }).click();
    await page.waitForFunction(() => !document.getElementById("store-addon-server").disabled);
    await page.selectOption("#store-addon-server", { label: "Rust Hangout" });
    await page.click("#store-addon-btn");
    await page.waitForSelector("#store-addon-try:not(.hidden)");
    assert.equal(await page.textContent("#store-addon-try"), "Open Listen together");
    assert.equal(await page.isVisible("#store-addon-try-hint"), false);
    await page.click("#store-addon-try");
    await page.waitForSelector("#modal-activities:not(.hidden) #activity-spotify-setup:not(.hidden)");
    assert.equal(await page.getAttribute("#activity-listen-tab-spotify", "aria-selected"), "true");
    assert.equal(await page.isVisible("#modal-bot-store"), false);
    await page.evaluate(async () => {
      hideModals();
      botStore.roster = { available: false, bots: [] };
      await openBotStore();
      botStore.roster = { available: false, bots: [] };
      await openStoreBot("airlock");
    });
    assert.equal(await page.isDisabled("#store-run-commy"), true);
    assert.match(await page.textContent("#store-run-commy-sub"), /^Not switched on yet on your account server\./);
    assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById("store-run-commy-sub")).opacity), "1");
    assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById("store-run-commy-box")).opacity), "1");
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

test("a character's message shows its name and picture and who wrote it, and groups by character", async () => {
  const ui = await serveUi();
  const browser = await chromium.launch();
  const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
  try {
    const shown = await page.evaluate(() => {
      const line = (id, name, by_name, content) => ({
        id, channel: "c", author_id: "m10", author_name: "Holo", content, created_at: new Date().toISOString(), edited: false, attachments: [],
        persona: { name, picture: null, by: "m2", by_name },
      });
      const row = buildMessageRow(line("h9", "Captain Vega", "nova", "Hold the line"), false);
      return {
        author: row.querySelector(".msg-author").textContent,
        via: row.querySelector(".msg-persona").textContent,
        face: row.querySelector(".persona-avatar").textContent,
        same: speakerOf(line("a", "Vega", "nova", "x")) === speakerOf(line("b", "Vega", "nova", "y")),
        other: speakerOf(line("a", "Vega", "nova", "x")) === speakerOf(line("b", "Rook", "nova", "y")),
      };
    });
    assert.deepEqual(shown, { author: "Captain Vega", via: "via Holo, written by nova", face: "CV", same: true, other: false });
  } finally {
    await context.close();
    await browser.close();
    await ui.close();
  }
});

for (const key of ["Enter", " "]) {
  test(`${key === " " ? "Space" : key} on a Store card's View key opens that bot once`, async () => {
    const ui = await serveUi();
    const browser = await chromium.launch();
    const { context, page } = await openApp(browser, ui.url, { viewport: { width: 1280, height: 820 } });
    try {
      await page.click("#store-btn");
      await page.waitForSelector(".store-card");
      await page.evaluate(() => {
        const open = openStoreBot;
        window.opened = [];
        openStoreBot = slug => {
          opened.push(slug);
          return open(slug);
        };
      });
      await page.locator(".store-card", { hasText: "Cosmo" }).locator("button").focus();
      await page.keyboard.press(key);
      await page.waitForSelector("#modal-bot-store:not(.hidden)");
      assert.deepEqual(await page.evaluate(() => opened), ["cosmo"]);
    } finally {
      await context.close();
      await browser.close();
      await ui.close();
    }
  });
}
