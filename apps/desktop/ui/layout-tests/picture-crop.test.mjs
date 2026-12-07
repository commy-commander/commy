import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout, openRustHangout, settle } from "./sweep.mjs";

const CROP_PARTS = ["#avatar-crop-title", "#avatar-crop-hint", "#avatar-crop-stage", ".avatar-crop-zoom", "#avatar-crop-cancel", "#avatar-crop-save"];

async function offerPicture(page, width, height) {
  await page.evaluate(([w, h]) => {
    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d");
    const fill = ctx.createLinearGradient(0, 0, w, h);
    fill.addColorStop(0, "#3355ff");
    fill.addColorStop(1, "#ff6fa8");
    ctx.fillStyle = fill;
    ctx.fillRect(0, 0, w, h);
    const src = canvas.toDataURL("image/png");
    window.chooseImage = async () => src;
  }, [width, height]);
}

async function openServerOverview(page) {
  await openRustHangout(page);
  await page.evaluate(() => openServerSettings());
  await settle(page, 300);
}

async function shownCropDialog(page) {
  await page.waitForSelector("#modal-avatar-crop:not(.hidden)");
  await settle(page, 400);
  return page.evaluate(parts => {
    const box = node => {
      const r = node.getBoundingClientRect();
      return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height };
    };
    const modal = document.getElementById("modal-avatar-crop");
    const stage = document.getElementById("avatar-crop-stage");
    const rows = parts.map(selector => {
      const node = modal.querySelector(selector);
      const r = box(node);
      const x = (r.left + r.right) / 2;
      const y = (r.top + r.bottom) / 2;
      const top = document.elementFromPoint(x, y);
      return { selector, box: r, reachable: Boolean(top && (top === node || node.contains(top))), covering: top && top !== node && !node.contains(top) ? `${top.tagName.toLowerCase()}#${top.id}.${[...top.classList].join(".")}` : null };
    });
    return {
      title: document.getElementById("avatar-crop-title").textContent.trim(),
      stageClasses: [...stage.classList],
      modal: box(modal),
      viewport: { width: innerWidth, height: innerHeight },
      rows,
    };
  }, CROP_PARTS);
}

function overlaps(a, b) {
  return Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1;
}

function assertCropDialogFits(dialog, where) {
  const { viewport, modal, rows } = dialog;
  assert.ok(modal.left >= 0 && modal.top >= 0 && modal.right <= viewport.width + 0.5 && modal.bottom <= viewport.height + 0.5, `${where}: crop dialog runs off screen ${JSON.stringify(modal)}`);
  for (const { selector, box, reachable, covering } of rows) {
    assert.ok(box.width > 0 && box.height > 0, `${where}: ${selector} is not shown`);
    assert.ok(box.left >= modal.left - 0.5 && box.right <= modal.right + 0.5 && box.top >= modal.top - 0.5 && box.bottom <= modal.bottom + 0.5, `${where}: ${selector} spills out of the crop dialog`);
    assert.ok(reachable, `${where}: ${selector} is covered by ${covering}`);
  }
  const stacked = rows.filter(row => !["#avatar-crop-cancel", "#avatar-crop-save"].includes(row.selector));
  for (let i = 0; i < stacked.length; i++) {
    for (let j = i + 1; j < stacked.length; j++) {
      assert.ok(!overlaps(stacked[i].box, stacked[j].box), `${where}: ${stacked[i].selector} overlaps ${stacked[j].selector}`);
    }
  }
  const [cancel, save] = rows.filter(row => ["#avatar-crop-cancel", "#avatar-crop-save"].includes(row.selector));
  assert.ok(!overlaps(cancel.box, save.box), `${where}: Cancel overlaps Save`);
  const zoom = rows.find(row => row.selector === ".avatar-crop-zoom").box;
  assert.ok(cancel.box.top >= zoom.bottom - 0.5 && save.box.top >= zoom.bottom - 0.5, `${where}: the buttons sit on the zoom slider`);
}

function stageBox(dialog) {
  return dialog.rows.find(row => row.selector === "#avatar-crop-stage").box;
}

async function savedPictureSize(page, which) {
  await page.waitForFunction(key => {
    const ref = state.currentServer && state.currentServer[key];
    return Boolean(ref && mock.serverImages && mock.serverImages[ref]);
  }, which);
  return page.evaluate(async key => {
    const img = new Image();
    img.src = mock.serverImages[state.currentServer[key]];
    await img.decode();
    return { width: img.naturalWidth, height: img.naturalHeight };
  }, which);
}

for (const [layoutName, layout] of Object.entries(LAYOUTS)) {
  test(`a new server avatar can be moved and zoomed before it is saved on ${layoutName}`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, layout);
      await openServerOverview(page);
      await offerPicture(page, 1600, 900);
      await page.evaluate(() => { document.getElementById("overview-icon").click(); document.getElementById("server-avatar-upload").click(); });
      const dialog = await shownCropDialog(page);
      assert.equal(dialog.title, "Adjust your server avatar");
      assert.ok(dialog.stageClasses.includes("tile"), "the server avatar frame is the rounded tile");
      assert.ok(!dialog.stageClasses.includes("wide"), "the server avatar frame is square");
      const stage = stageBox(dialog);
      assert.ok(Math.abs(stage.width - stage.height) <= 1, `the server avatar frame is not square: ${stage.width}x${stage.height}`);
      assertCropDialogFits(dialog, `server avatar on ${layoutName}`);
      await page.click("#avatar-crop-save");
      assert.deepEqual(await savedPictureSize(page, "icon"), { width: 256, height: 256 });
      assert.deepEqual(page.uiErrors, []);
    });
  });

  test(`an uploaded invite background can be framed before it is saved on ${layoutName}`, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openLayout(browser, url, layout);
      await openServerOverview(page);
      await offerPicture(page, 900, 1400);
      await page.evaluate(() => {
        document.getElementById("invite-bg-upload").click();
        document.getElementById("banner-own").click();
      });
      const dialog = await shownCropDialog(page);
      assert.equal(dialog.title, "Adjust the invite background");
      assert.ok(dialog.stageClasses.includes("wide"));
      const stage = stageBox(dialog);
      assert.ok(Math.abs(stage.width / stage.height - 16 / 9) < 0.05, `the invite frame is not 16:9: ${stage.width}x${stage.height}`);
      assertCropDialogFits(dialog, `invite background on ${layoutName}`);
      await page.click("#avatar-crop-save");
      assert.deepEqual(await savedPictureSize(page, "invite_background"), { width: 1280, height: 720 });
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("cancelling the server avatar crop leaves the avatar as it was", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openServerOverview(page);
    const before = await page.evaluate(() => state.currentServer.icon || null);
    await offerPicture(page, 800, 800);
    await page.evaluate(() => { document.getElementById("overview-icon").click(); document.getElementById("server-avatar-upload").click(); });
    await shownCropDialog(page);
    await page.click("#avatar-crop-cancel");
    await settle(page, 300);
    assert.equal(await page.evaluate(() => state.currentServer.icon || null), before);
    assert.deepEqual(page.uiErrors, []);
  });
});

const TWO_FRAME_GIF = "R0lGODlhAgACAPABAP8AAAAA/yH/C05FVFNDQVBFMi4wAwEAAAAh+QQACgAAACwAAAAAAgACAAACAoRRACH5BAAKAAAALAAAAAACAAIAgAAA/wAAAAIChFEAOw==";

test("a GIF server avatar skips the crop step and is saved as it is so it keeps moving", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop);
    await openServerOverview(page);
    await page.evaluate(gif => { window.chooseImage = async () => `data:image/gif;base64,${gif}`; }, TWO_FRAME_GIF);
    await page.evaluate(() => { document.getElementById("overview-icon").click(); document.getElementById("server-avatar-upload").click(); });
    await page.waitForFunction(() => Boolean(state.currentServer.icon && mock.serverImages && mock.serverImages[state.currentServer.icon]));
    const saved = await page.evaluate(() => ({
      cropShown: !document.getElementById("modal-avatar-crop").classList.contains("hidden"),
      data: mock.serverImages[state.currentServer.icon],
    }));
    assert.equal(saved.cropShown, false);
    assert.equal(saved.data, `data:image/gif;base64,${TWO_FRAME_GIF}`);
    await page.waitForSelector("#overview-icon.has-image img");
    assert.equal(await page.evaluate(() => document.querySelector("#overview-icon img").src.startsWith("data:image/gif;")), true);
    assert.deepEqual(page.uiErrors, []);
  });
});

test("each Save in server settings has its own name for screen readers and test drivers", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.iphone);
    await openServerOverview(page);
    assert.equal(await page.getByRole("textbox", { name: "Server Name", exact: true }).count(), 1);
    assert.equal(await page.getByRole("button", { name: "Save server name", exact: true }).count(), 1);
    await offerPicture(page, 512, 512);
    await page.evaluate(() => { document.getElementById("overview-icon").click(); document.getElementById("server-avatar-upload").click(); });
    await shownCropDialog(page);
    const save = page.getByRole("button", { name: "Save picture", exact: true });
    assert.equal(await save.count(), 1);
    assert.equal(await save.isVisible(), true);
    assert.deepEqual(page.uiErrors, []);
  });
});
