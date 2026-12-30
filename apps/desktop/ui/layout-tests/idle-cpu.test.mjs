import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, settle } from "./sweep.mjs";

const COMES_TO_REST_WITHIN_MS = 20_000;
const WATCH_MS = 5000;
const IDLE_CPU_PERCENT = 10;
const CHOSEN_BY_PEOPLE = ["st-shine", "st-pulse", "tx-wave", "tx-shimmer", "tx-shake", "astro-float", "astro-blink", "astro-orbit"];

async function loops(page) {
  return page.evaluate(() => document.getAnimations()
    .filter(animation => animation.playState === "running" && animation.effect.getComputedTiming().iterations === Infinity)
    .map(animation => ({
      name: animation.animationName,
      on: `${animation.effect.target.closest("[id]")?.id} ${animation.effect.target.getAttribute("class") || animation.effect.target.localName}`,
      seen: getComputedStyle(animation.effect.target).visibility === "visible",
    })));
}

async function comeToRest(page) {
  await page.waitForFunction(() => document.getAnimations().every(animation => animation.playState !== "running" || animation.effect.getComputedTiming().iterations === Infinity), null, { timeout: COMES_TO_REST_WITHIN_MS });
}

async function browserCpuSeconds(cdp) {
  const { processInfo } = await cdp.send("SystemInfo.getProcessInfo");
  return processInfo.reduce((sum, { cpuTime }) => sum + cpuTime, 0);
}

test("a quiet channel comes to rest and leaves the CPU alone on every layout", async () => {
  await withBrowser(async (browser, url) => {
    const cdp = await browser.newBrowserCDPSession();
    const pages = await Promise.all(Object.values(LAYOUTS).map(layout => openLayout(browser, url, layout)));
    await Promise.all(pages.map(comeToRest));
    for (const [index, name] of Object.keys(LAYOUTS).entries()) {
      assert.deepEqual((await loops(pages[index])).map(loop => `${loop.name} on ${loop.on}`), [], `${name} never stops moving`);
    }
    const before = await browserCpuSeconds(cdp);
    const started = performance.now();
    await settle(pages[0], WATCH_MS);
    const share = (await browserCpuSeconds(cdp) - before) / ((performance.now() - started) / 1000) * 100;
    assert.ok(share < IDLE_CPU_PERCENT, `the idle app used ${share.toFixed(1)}% of a core, more than ${IDLE_CPU_PERCENT}%`);
    assert.deepEqual(pages.flatMap(page => page.uiErrors), []);
  });
});

test("in a busy channel only the looks people picked keep moving, and only where they show", async () => {
  await withBrowser(async (browser, url) => {
    await Promise.all(Object.entries(LAYOUTS).map(async ([name, layout]) => {
      const page = await openLayout(browser, url, layout);
      await openRustHangout(page);
      await comeToRest(page);
      const unwanted = (await loops(page)).filter(loop => !loop.seen || !CHOSEN_BY_PEOPLE.includes(loop.name));
      assert.deepEqual(unwanted.map(loop => `${loop.name} on ${loop.on}`), [], name);
    }));
  });
});

test("the typing dots still move while someone is typing", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openRustHangout(page);
    const typingLoops = async () => (await loops(page)).filter(loop => loop.name === "typing-dot").length;
    await page.evaluate(() => onTyping({ server: state.currentServer.id, channel: state.currentChannel.id, user: state.currentServer.members.find(member => member.id !== state.user.id).id }));
    assert.equal(await typingLoops(), 3);
    await page.evaluate(() => document.getElementById("typing-strip").classList.remove("on"));
    assert.equal(await typingLoops(), 0);
  });
});
