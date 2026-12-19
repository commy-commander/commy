import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, openLayout, settle, withBrowser } from "./sweep.mjs";
import { ROLE_COLOURS, measureRoleInk } from "./role-ink-contrast.mjs";

const THEMES = ["dark", "light"];
const READABLE = 4.5;

async function showEveryRoleColour(page, theme) {
  await page.evaluate(async ({ colours, theme }) => {
    document.documentElement.dataset.theme = theme;
    closeSuggestPop();
    $("message-input").value = "";
    document.querySelectorAll("[data-test-colour]").forEach(node => delete node.dataset.testColour);
    document.querySelectorAll(".test-ink").forEach(node => node.remove());
    const server = state.currentServer;
    server.members = server.members.filter(m => !String(m.id).startsWith("ink-")).concat(colours.map(c => ({ id: `ink-${c}`, name: `Ink ${c}`, presence: "online", color: c })));
    server.roles = server.roles.filter(r => !String(r.id).startsWith("ink-")).concat(colours.map(c => ({ id: `ink-${c}`, name: `Hue ${c}`, color: c, mentionable: true })));
    renderMembers();
    for (const c of colours) {
      const row = [...document.querySelectorAll("#member-list .member")].find(member => member.textContent.includes(`Ink ${c}`));
      const ink = row && row.querySelector(".role-ink");
      if (ink) Object.assign(ink.dataset, { testColour: c, testWhere: "member list" });
    }
    const host = document.querySelector("#messages .msg") || $("messages");
    for (const c of colours) {
      const pill = roleMentionPill({ name: `Hue ${c}`, color: c }, false);
      pill.classList.add("test-ink");
      Object.assign(pill.dataset, { testColour: c, testWhere: "chat mention" });
      host.appendChild(pill);
    }
  }, { colours: ROLE_COLOURS, theme });
  await page.$eval("#message-input", node => node.focus());
  await page.keyboard.type("@Hue");
  await page.waitForSelector("#mention-pop:not(.hidden) .role-row");
  await settle(page);
  await page.evaluate(() => {
    for (const pill of document.querySelectorAll("#mention-pop .role-row .mention.role")) Object.assign(pill.dataset, { testColour: pill.textContent.replace("@Hue ", ""), testWhere: "@ list" });
  });
}

async function measureMemberCards(page) {
  const ratios = [];
  for (const colour of ["ffe066", "1f1a40", "5865f2"]) {
    await page.evaluate(c => {
      const member = state.currentServer.members.find(m => m.id === `ink-${c}`);
      openMemberCard(member, document.querySelector("#member-list .member"));
      Object.assign($("mc-name").dataset, { testColour: c, testWhere: "member card" });
    }, colour);
    await settle(page);
    ratios.push(...(await measureRoleInk(page)).filter(r => r.where === "member card"));
    await page.evaluate(() => { delete $("mc-name").dataset.testColour; $("member-card").classList.add("hidden"); });
  }
  return ratios;
}

test("role colours read at 4.5:1 or better in the member list, the @ list, chat mentions and member cards, Night and Day", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, { ...LAYOUTS.desktop, viewport: { width: 1440, height: 900 } }, "studio");
    for (const theme of THEMES) {
      await showEveryRoleColour(page, theme);
      const ratios = await measureRoleInk(page);
      for (const where of ["member list", "@ list", "chat mention"]) assert.ok(ratios.some(r => r.where === where), `${theme}: measured the ${where}`);
      await page.evaluate(() => closeSuggestPop());
      ratios.push(...(await measureMemberCards(page)));
      for (const r of ratios) assert.ok(r.ratio >= READABLE, `${theme} ${r.where} #${r.colour}: ${r.ratio}:1`);
    }
    const darkPill = await page.evaluate(() => {
      document.documentElement.dataset.theme = "dark";
      const pill = roleMentionPill({ name: "Deep", color: "1f1a40" }, false);
      pill.classList.add("test-ink");
      $("messages").appendChild(pill);
      const tint = getComputedStyle(pill).backgroundColor;
      const page = getComputedStyle(document.body).backgroundColor;
      return { tint, page };
    });
    assert.notEqual(darkPill.tint, darkPill.page, "a very dark role's pill still shows its shape at Night");
    assert.deepEqual(page.uiErrors, []);
  });
});
