import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, settle } from "./sweep.mjs";
import { textOnEdges } from "./ux-bench/screen-checks.mjs";

async function waitingWith(page, bar) {
  await page.evaluate(async bar => {
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.awaited = 2;
    server.needs_rules = bar === "rules";
    await selectServer(server.id);
    hideModals();
    await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
    hideModals();
    if (bar === "reply") {
      const message = (mock.messages[state.currentChannel.id] || []).find(item => item.content);
      startReply(message);
    }
  }, bar);
  await settle(page, 400);
  const shown = await page.evaluate(() => !document.getElementById("awaited-bar").classList.contains("hidden"));
  assert.ok(shown, "the waiting messages notice did not show");
  return (await textOnEdges(page)).filter(found => /waiting for you/.test(found.what));
}

for (const name of ["desktop", "narrowDesktop"]) {
  for (const bar of ["rules", "reply"]) {
    test(`on ${name} the waiting messages notice stays off the ${bar} bar below it`, async () => {
      await withBrowser(async (browser, url) => {
        const page = await openLayout(browser, url, LAYOUTS[name]);
        assert.deepEqual(await waitingWith(page, bar), []);
      });
    });
  }
}
