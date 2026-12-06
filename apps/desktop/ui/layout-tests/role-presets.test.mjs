import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, settle } from "./sweep.mjs";

async function openNewRole(page) {
  await openRustHangout(page);
  await page.evaluate(() => openServerSettings("roles"));
  await settle(page, 400);
  await page.locator("#new-role-open").scrollIntoViewIfNeeded();
  await page.click("#new-role-open");
  await settle(page, 300);
  await page.fill("#new-role-card input[type=text]", "Artists");
}

async function press(page, layout, selector) {
  const node = page.locator(selector);
  await node.scrollIntoViewIfNeeded();
  if (layout.phone) await node.tap();
  else await node.click();
  await settle(page, 450);
}

function editorState(page) {
  return page.evaluate(() => {
    const card = document.getElementById("new-role-card");
    const box = node => node.getBoundingClientRect();
    const reachable = node => {
      const r = box(node);
      const top = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2);
      return Boolean(top && (top === node || node.contains(top)));
    };
    const banner = card.querySelector(".rf-preview .role-banner-btn:not(.icon)");
    return {
      banner: banner ? { shown: box(banner).width > 0, reachable: reachable(banner) } : null,
      presets: [...card.querySelectorAll(".rf-preset")].map(key => ({
        name: key.querySelector(".rf-preset-name").textContent,
        pressed: key.getAttribute("aria-pressed"),
        height: box(key).height,
      })),
      categories: [...card.querySelectorAll(".rf-cat")].map(cat => ({
        name: cat.querySelector(".rf-cat-name").textContent,
        count: cat.querySelector(".rf-cat-count").textContent,
        open: cat.classList.contains("open"),
        expanded: cat.querySelector(".rf-cat-head").getAttribute("aria-expanded"),
        headHeight: box(cat.querySelector(".rf-cat-head")).height,
        bodyHeight: box(cat.querySelector(".rf-cat-body")).height,
        bodyInert: cat.querySelector(".rf-cat-body").inert,
        transition: getComputedStyle(cat.querySelector(".rf-cat-body")).transitionDuration,
        all: { checked: cat.querySelector(".rf-cat-switch").checked, mixed: cat.querySelector(".rf-cat-switch").indeterminate },
        rowHeights: [...cat.querySelectorAll(".perm-grid label")].map(row => box(row).height),
      })),
      match: card.querySelector(".rf-match").textContent,
    };
  });
}

for (const [name, layout] of Object.entries({ desktop: LAYOUTS.desktop, iphone: LAYOUTS.iphone })) {
  test(`${name}: a new role offers a banner, stacking presets and categories that open with an animation`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, layout);
      await openNewRole(page);
      let state = await editorState(page);
      assert.ok(state.banner && state.banner.shown && state.banner.reachable, "the banner key is there while the role is set up");
      assert.deepEqual(state.presets.map(p => p.name), ["Member", "Moderator", "Admin", "Custom Assets"]);
      assert.deepEqual(state.categories.map(c => c.name), ["Server", "Moderation", "Custom Assets", "Chat", "Voice and Extras"]);
      for (const cat of state.categories) {
        assert.equal(cat.open, false);
        assert.equal(cat.bodyHeight, 0, `${cat.name} starts closed`);
        assert.equal(cat.bodyInert, true, `${cat.name} keeps its closed switches out of reach`);
        assert.notEqual(cat.transition, "0s", `${cat.name} animates open and closed`);
        assert.doesNotMatch(cat.count, /on/, "the count is just numbers");
      }

      await press(page, layout, ".rf-preset:nth-child(4)");
      state = await editorState(page);
      const assets = state.categories.find(c => c.name === "Custom Assets");
      assert.equal(assets.count, "5 of 5");
      assert.equal(assets.all.checked, true);
      assert.equal(state.presets[3].pressed, "true");
      assert.match(state.match, /Custom Assets/);

      await press(page, layout, ".rf-preset:nth-child(2)");
      await press(page, layout, ".rf-cat:nth-child(2) .rf-cat-head");
      state = await editorState(page);
      const moderation = state.categories.find(c => c.name === "Moderation");
      assert.equal(moderation.open, true);
      assert.equal(moderation.expanded, "true");
      assert.ok(moderation.bodyHeight > 100, "the opened category shows its switches");
      assert.equal(moderation.count, "9 of 9");

      await press(page, layout, ".rf-cat:nth-child(2) .perm-grid label:first-child");
      state = await editorState(page);
      assert.equal(state.categories[1].all.mixed, true, "one switch off makes the category switch show mixed");
      assert.equal(state.presets[1].pressed, "mixed");

      if (layout.phone) {
        for (const p of state.presets) assert.ok(p.height >= 64, `${p.name} preset is a big target`);
        for (const cat of state.categories) assert.ok(cat.headHeight >= 56, `${cat.name} header is a big target`);
        for (const h of state.categories[1].rowHeights) assert.ok(h >= 52, "each switch row is a big target");
      }

      await page.click("#new-role-card .btn-primary");
      await settle(page, 400);
      const saved = await page.evaluate(() => {
        const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
        return server.roles.find(r => r.name === "Artists").permissions;
      });
      for (const perm of ["add_emojis", "add_stickers", "add_emoticons", "use_external_emojis", "manage_expressions", "pin_messages", "kick_members"]) {
        assert.ok(saved.includes(perm), `${perm} is saved`);
      }
      assert.ok(!saved.includes("manage_messages"), "the switch turned off stays off");
      assert.deepEqual(page.uiErrors, []);
    });
  });
}
