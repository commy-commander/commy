import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, openLayout, settle, withBrowser } from "./sweep.mjs";

export const ROLES = [
  { id: "role-short", name: "Mods!", color: "e5487f", mentionable: true },
  { id: "role-mid", name: "Rosemary & Thyme 2", color: "", mentionable: true },
  { id: "role-long", name: "Weekend Raid Leaders & Strategy Planners", color: "3fbf7f", mentionable: true },
  { id: "role-long-plain", name: "Night Shift Moderators And Helpers Crews", color: "", mentionable: true },
];
const SCREENS = [LAYOUTS.narrowDesktop, { ...LAYOUTS.desktop, viewport: { width: 1440, height: 900 } }, LAYOUTS.iphone];
const THEMES = ["dark", "light"];

export async function openRoleMentions(page, theme, phone) {
  await page.evaluate(async ({ roles, theme }) => {
    document.documentElement.dataset.theme = theme;
    closeSuggestPop();
    $("message-input").value = "";
    if (state.currentServer && !state.currentServer.roles.some(role => role.id === roles[0].id)) state.currentServer.roles = [...roles, ...(state.currentServer.roles || [])];
  }, { roles: ROLES, theme });
  if (phone && !(await page.isVisible("#message-input"))) {
    await page.tap(".channel.active");
    await page.waitForSelector("#message-input", { state: "visible" });
  }
  await page.$eval("#message-input", node => node.focus());
  await page.keyboard.type("@");
  await page.waitForSelector("#mention-pop:not(.hidden) .role-row");
  await settle(page);
}

async function readRoleRows(page) {
  return page.evaluate(() => {
    const pop = $("mention-pop");
    const rows = [...pop.querySelectorAll(".mention-row")];
    const plain = rows.find(row => !row.classList.contains("role-row") && row.querySelector(".mention-hint"));
    return {
      shown: !pop.classList.contains("hidden") && pop.getClientRects().length > 0,
      plainHeight: plain ? plain.getBoundingClientRect().height : 0,
      roles: rows.filter(row => row.classList.contains("role-row")).map(row => {
        const pill = row.querySelector(".mention.role");
        const hint = row.querySelector(".mention-hint");
        const box = pill.getBoundingClientRect();
        return {
          text: pill.textContent,
          title: pill.title,
          pillLines: Math.round(box.height / parseFloat(getComputedStyle(pill).lineHeight)),
          pillHeight: box.height,
          rowHeight: row.getBoundingClientRect().height,
          rowRight: row.getBoundingClientRect().right,
          hintRight: hint.getBoundingClientRect().right,
          pillRight: box.right,
          hintLeft: hint.getBoundingClientRect().left,
          hint: hint.textContent,
        };
      }),
    };
  });
}

for (const screen of SCREENS) {
  test(`at ${screen.viewport.width} px every role in the @ list stays one line with its full name on hover`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, screen, "studio");
      for (const theme of THEMES) {
        await openRoleMentions(page, theme, Boolean(screen.phone));
        const list = await readRoleRows(page);
        assert.ok(list.shown, `${theme}: the @ list opens`);
        assert.ok(list.roles.length >= 4, `${theme}: the test roles are listed`);
        for (const role of list.roles) {
          const where = `${theme} ${role.text}`;
          assert.equal(role.pillLines, 1, `${where}: the pill wraps to ${role.pillLines} lines`);
          assert.equal(role.title, role.text, `${where}: the pill names the role in full on hover`);
          assert.ok(role.pillRight <= role.hintLeft + 0.5, `${where}: the pill runs under the hint`);
          assert.ok(role.hintRight <= role.rowRight + 0.5, `${where}: the hint leaves the row`);
          if (list.plainHeight) assert.ok(Math.abs(role.rowHeight - list.plainHeight) <= 1, `${where}: row is ${role.rowHeight} px, @everyone row is ${list.plainHeight} px`);
          assert.ok(!role.hint.includes(role.text.slice(1)), `${where}: the hint repeats the role name`);
        }
      }
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
