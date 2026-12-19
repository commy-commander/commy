import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout } from "./sweep.mjs";

async function handToTheTv(browser, url, problem) {
  const page = await openLayout(browser, url, LAYOUTS.iphone, "moviechannel");
  await page.evaluate(async problem => {
    mock.plexSignedIn = true;
    mock.plexCheckProblem = problem;
    const home = Object.values(mock.servers).find(server => (server.channels || []).some(channel => channel.name === "Movie Night"));
    home.needs_rules = false;
    home.channels.find(channel => channel.name === "Movie Night").activity_channel = { kind: "watch", plex: null, autoplay_off: false };
    await selectServer(home.id);
    const room = state.currentServer.channels.find(channel => channel.name === "Movie Night");
    await selectChannel(room);
    await toggleVoice(room);
    mock.screenElsewhere = true;
    await refreshCurrentServer();
    await startActivity(makeActivity("watch", activityMe(), Date.now(), crypto.randomUUID(), watchPlexSource("mockplexserver", "101", "Test clip")));
  }, problem);
  await page.waitForFunction(() => !document.getElementById("watch-away").classList.contains("hidden"));
  return page;
}

test("when the TV plays a Plex film the phone can't reach, the phone says why under Playing on your TV", async () => {
  await withBrowser(async (browser, url) => {
    const page = await handToTheTv(browser, url, "Commy couldn't reach that Plex server. Check that it's on and online, then try again.");
    const line = page.locator("#watch-away-problem");
    await line.waitFor({ state: "visible", timeout: 10000 });
    assert.equal(await line.textContent(), "Commy couldn't reach that Plex server. Check that it's on and online, then try again.");
    await page.evaluate(() => { mock.plexCheckProblem = null; watchUi.tvCheck.at = 0; });
    await line.waitFor({ state: "hidden", timeout: 10000 });
  });
});

test("when Plex answers, the Playing on your TV view shows no problem line", async () => {
  await withBrowser(async (browser, url) => {
    const page = await handToTheTv(browser, url, null);
    await page.waitForFunction(() => watchUi.tvCheck && !watchUi.tvCheck.busy);
    assert.equal(await page.locator("#watch-away-problem").isVisible(), false);
  });
});

test("a long reason shows three lines and opens in place when tapped", async () => {
  await withBrowser(async (browser, url) => {
    const long = `Plex won't play this title right now. Plex says: "${"The server is busy with other people right now. ".repeat(5).trim()}"`;
    const page = await handToTheTv(browser, url, long);
    const line = page.locator("#watch-away-problem");
    await line.waitFor({ state: "visible", timeout: 10000 });
    assert.equal(await line.getAttribute("aria-expanded"), "false");
    const shut = await line.evaluate(node => node.clientHeight);
    await line.click();
    assert.equal(await line.getAttribute("aria-expanded"), "true");
    assert.ok(await line.evaluate(node => node.clientHeight) > shut);
    await line.click();
    assert.equal(await line.getAttribute("aria-expanded"), "false");
  });
});
