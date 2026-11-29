import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, pickStates, lookAlikePicks, settle } from "./sweep.mjs";

const SERVER_SETTINGS_TABS = ["members", "roles", "channels", "onboarding", "soundboard", "automod"];

async function serverSettingsPicks(page) {
  const states = [];
  await page.evaluate(() => openServerSettings());
  await settle(page, 300);
  for (const tab of SERVER_SETTINGS_TABS) {
    const opened = await page.evaluate(id => {
      const button = document.getElementById(`tab-${id}`);
      if (!button || button.classList.contains("hidden")) return false;
      button.click();
      return true;
    }, tab);
    if (!opened) continue;
    await settle(page, 300);
    states.push(...(await pickStates(page)).map(found => ({ ...found, where: `server settings ${tab}` })));
  }
  return states;
}

for (const layoutName of ["desktop", "iphone"]) {
  test(`picked and not picked look different on ${layoutName}`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, LAYOUTS[layoutName]);
      await openRustHangout(page);
      const states = [...(await pickStates(page)).map(found => ({ ...found, where: "server view" })), ...await serverSettingsPicks(page)];
      assert.ok(states.some(found => found.group.includes("role-chip")), "the Members role chips were not checked");
      const lookAlikes = lookAlikePicks(states).map(({ where, group, on, off }) => `${where}: ${group} "${on.label}" and "${off.label}" share the fill ${on.fill}`);
      assert.deepEqual(lookAlikes, []);
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
