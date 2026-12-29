import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { SCREENS } from "./style-check/screens.mjs";

const CHAT = `(${SCREENS.find(screen => screen.name === "chat").open})()`;
export const CHANNELS = "#channel-list";
export const PEOPLE = "#member-list";
export const CHAT_LOG = "#messages";

export async function openReach() {
  const ui = await serveUi();
  const browser = await launchBrowser();
  const onLayout = async (name, run) => {
    const page = await openOn(browser, ui.url, LAYOUTS[name]);
    try {
      await page.evaluate(CHAT);
      await page.waitForSelector(`${CHANNELS} [data-reach][tabindex="0"]`, { state: "attached" });
      await run(page);
    } finally {
      await page.context().close();
    }
  };
  const close = async () => {
    await browser.close();
    await ui.close();
  };
  return { onLayout, close };
}

export const focused = page => page.evaluate(() => document.activeElement.getAttribute("aria-label") || document.activeElement.id);
export const stops = (page, list) => page.evaluate(at => [...document.querySelectorAll(`${at} [data-reach][tabindex="0"]`)].map(node => node.getAttribute("aria-label")), list);
export const focusStop = (page, list) => page.evaluate(at => document.querySelector(`${at} [data-reach][tabindex="0"]`).focus(), list);
