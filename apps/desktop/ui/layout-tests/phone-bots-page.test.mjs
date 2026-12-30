import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";
import { settle } from "./sweep.mjs";
import { LAYOUTS, openOn } from "./ux-bench/layouts.mjs";
import { tapTargets } from "./ux-bench/screen-checks.mjs";

const SMALL_PHONE = { ...LAYOUTS.iphone, viewport: { width: 320, height: 568 } };
const NARROW_SCREENS = {
  "a 390 px iPhone": LAYOUTS.iphone,
  "a 412 px Android phone": LAYOUTS.android,
  "a 320 px phone": SMALL_PHONE,
  "an upright iPad": LAYOUTS.ipad,
  "an upright Android tablet": LAYOUTS.androidTablet,
};
const LONGEST_STORE_NAME = "Mission Control";
const VERY_LONG_NAME = "Mission Control for the weekend tournament crew";

async function onBotsPage(layout, run) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    const page = await openOn(browser, ui.url, layout);
    await page.evaluate(async names => {
      const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
      server.needs_rules = false;
      server.members.filter(member => member.bot).forEach((member, i) => { member.name = names[i]; });
      await selectServer(server.id);
      hideModals();
      openServerSettings("bots");
    }, [LONGEST_STORE_NAME, VERY_LONG_NAME]);
    await page.waitForSelector(".bot-card");
    await settle(page, 500);
    await run(page);
  } finally {
    await browser.close();
    await ui.close();
  }
}

const boxes = page => page.evaluate(() => {
  const box = node => {
    const { left, right, top, bottom, width } = node.getBoundingClientRect();
    return { left, right, top, bottom, width };
  };
  return {
    links: [...document.querySelectorAll(".bots-actions > button")].map(node => ({ text: node.textContent.trim(), clipped: node.scrollWidth > node.clientWidth + 1, ...box(node) })),
    linksCard: box(document.querySelector(".bots-actions")),
    cards: [...document.querySelectorAll(".bot-card")].map(card => {
      const label = card.querySelector(".bot-card-label");
      const name = card.querySelector(".bot-card-name");
      const words = document.createRange();
      words.selectNodeContents(label);
      const lastLine = [...words.getClientRects()].at(-1);
      const tag = box(card.querySelector(".bot-tag"));
      return {
        ...box(card),
        name: { text: label.textContent, shown: name.clientWidth, needed: name.scrollWidth, ...box(label) },
        tagGap: tag.top < lastLine.bottom ? tag.left - lastLine.right : tag.left - name.getBoundingClientRect().left,
        keys: [...card.querySelectorAll(".bot-card-actions button")].map(node => ({ text: node.textContent.trim(), ...box(node) })),
      };
    }),
  };
});

for (const [screen, layout] of Object.entries(NARROW_SCREENS)) {
  test(`on ${screen} the Bots page shows each bot's name and keeps Remove, Ban and the Bot guide inside their cards`, async () => {
    await onBotsPage(layout, async page => {
      const { links, linksCard, cards } = await boxes(page);
      assert.equal(cards.length, 2);
      for (const card of cards) {
        assert.equal(card.name.shown, card.name.needed, `${card.name.text} is shown whole`);
        assert.ok(card.name.right <= card.right, `${card.name.text} is inside its card`);
        assert.ok(card.tagGap >= 0 && card.tagGap <= 12, `the BOT tag follows the last word of ${card.name.text}, ${card.tagGap} px away`);
        assert.deepEqual(card.keys.map(key => key.text), ["Remove", "Ban"]);
        for (const key of card.keys) assert.ok(key.left >= card.left && key.right <= card.right && key.bottom <= card.bottom, `${key.text} is inside its card`);
      }
      for (const link of links) {
        assert.ok(link.left >= linksCard.left && link.right <= linksCard.right, `${link.text} is inside its card`);
        assert.ok(!link.clipped, `${link.text} is not cut`);
      }
      const small = (await tapTargets(page, layout.minTarget)).filter(item => /Remove|Ban|Bot guide|Browse the Store|Add a Bot/.test(item.what));
      assert.deepEqual(small, []);
    });
  });
}
