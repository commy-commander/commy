import { markByName, shownNames, textOnScreen } from "./reach-find.mjs";
import { STARTS, fill, stepsFor } from "./features.mjs";
import { centerOf, realTap } from "./touch.mjs";
import { screenshotOf } from "./layouts.mjs";
import { controlsOverlap, keyboardCover, offScreen, textUnderControls } from "./screen-checks.mjs";

export function describe(step, names) {
  if (step.tap && step.file) return `tap "${fill(step.tap, names)}" and pick a picture`;
  if (step.tap) return `tap "${fill(step.tap, names)}"`;
  if (step.hold) return `press and hold "${fill(step.hold, names)}"`;
  if (step.type) return `type "${fill(step.type, names)}"`;
  if (step.see) return `see "${fill(step.see, names)}"`;
  if (step.answer) return "the friend answers";
  if (step.press) return `press ${step.press}`;
  if (step.wait) return `wait ${step.wait} ms`;
  if (step.choose) return `choose "${fill(step.choose, names)}"`;
  if (step.turn) return `turn the phone ${step.turn}`;
  return JSON.stringify(step);
}

async function answerInMock(page) {
  await page.evaluate(() => {
    if (state.call) onDmCall({ ...state.call, state: "active", seconds: 0, partner_camera: true });
  });
}

export async function mockNames(page, server) {
  return page.evaluate(server => ({
    current: state.currentServer ? shownServerName(state.currentServer) : "",
    server,
    friend: "sleepy",
  }), server);
}

export async function problemsOn(page, layout, what, typing = true) {
  const found = [...await controlsOverlap(page), ...await textUnderControls(page), ...await offScreen(page)];
  if (layout.keyboard && typing) found.push(...await keyboardCover(page));
  return [...new Map(found.map(item => [`${item.kind}|${item.what}`, { ...item, at: what }])).values()];
}

async function note(page, layout, what, problems, typing = true) {
  if (layout.keyboard && typing) await page.waitForTimeout(400);
  for (const item of await problemsOn(page, layout, what, typing)) {
    if (!problems.some(seen => seen.kind === item.kind && seen.what === item.what)) problems.push(item);
  }
}

export async function walk(page, layout, steps, names, { answer = answerInMock, shots = [], problems = [] } = {}) {
  for (const [index, step] of steps.entries()) {
    const what = describe(step, names);
    if (step.answer) {
      await answer(page);
      await page.waitForTimeout(700);
      continue;
    }
    if (step.wait) {
      await page.waitForTimeout(step.wait);
      continue;
    }
    if (step.choose) {
      const picked = await page.evaluate(want => {
        for (const box of document.querySelectorAll("select")) {
          if (!box.getClientRects().length || box.closest(".hidden")) continue;
          const option = [...box.options].find(item => item.textContent.trim() === want);
          if (!option) continue;
          box.value = option.value;
          box.dispatchEvent(new Event("input", { bubbles: true }));
          box.dispatchEvent(new Event("change", { bubbles: true }));
          return true;
        }
        return false;
      }, fill(step.choose, names));
      if (!picked) return { ok: false, index, step: what, kind: "nothing-to-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      await page.waitForTimeout(300);
      continue;
    }
    if (step.turn) {
      const size = page.viewportSize();
      const wide = step.turn === "sideways";
      if ((size.width > size.height) !== wide) await page.setViewportSize({ width: size.height, height: size.width });
      await page.waitForTimeout(900);
      continue;
    }
    if (step.press) {
      await page.keyboard.press(step.press);
      await page.waitForTimeout(500);
      continue;
    }
    if (step.type) {
      await page.keyboard.type(fill(step.type, names));
      await page.waitForTimeout(layout.keyboard ? 700 : 200);
      await note(page, layout, what, problems);
      continue;
    }
    const label = fill(step.tap || step.hold || step.see, names);
    let mark = await markByName(page, label);
    if (!mark.found) {
      await page.waitForTimeout(1200);
      mark = await markByName(page, label);
    }
    if (!mark.found && step.see && await textOnScreen(page, label)) mark = { found: true };
    if (!mark.found) {
      return { ok: false, index, step: what, kind: step.see ? "not-shown" : "nothing-to-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
    }
    shots.push(what);
    if (step.see) {
      await note(page, layout, what, problems, false);
      continue;
    }
    const field = await page.locator("[data-reach-target]").evaluate(node => node.matches("label, input, textarea, select") || Boolean(node.querySelector("input, textarea")));
    const chooser = step.file ? page.waitForEvent("filechooser", { timeout: 5000 }).catch(() => null) : null;
    const found = await realTap(page, layout, page.locator("[data-reach-target]"), label, step.hold ? "long" : "tap");
    if (step.file) {
      const picker = await chooser;
      if (!picker) return { ok: false, index, step: what, kind: "no-file-picker", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      const png = await page.evaluate(() => {
        const canvas = document.createElement("canvas");
        canvas.width = 900;
        canvas.height = 600;
        const pen = canvas.getContext("2d");
        const sky = pen.createLinearGradient(0, 0, 900, 600);
        sky.addColorStop(0, "#3355ff");
        sky.addColorStop(1, "#ff8a3d");
        pen.fillStyle = sky;
        pen.fillRect(0, 0, 900, 600);
        pen.fillStyle = "#fff";
        pen.beginPath();
        pen.arc(450, 300, 160, 0, Math.PI * 2);
        pen.fill();
        return canvas.toDataURL("image/png").split(",")[1];
      });
      await picker.setFiles({ name: "reach-picture.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
      await page.waitForTimeout(900);
      continue;
    }
    const dead = !field && found.find(item => item.kind === "dead-tap");
    if (dead) return { ok: false, index, step: what, kind: "dead-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
    await page.waitForTimeout(500);
    if (field && layout.keyboard) {
      await page.waitForTimeout(400);
      await note(page, layout, what, problems);
    }
  }
  return { ok: true, problems, shot: await screenshotOf(page) };
}

export async function reachFeature(page, layout, feature, names, options = {}) {
  options = { problems: [], ...options };
  const start = feature.start ? STARTS[feature.start] : null;
  if (start) {
    const begun = await walk(page, layout, stepsFor(start, layout), names, options);
    if (!begun.ok) return { ...begun, during: `getting to ${start.about}` };
  }
  const done = await walk(page, layout, stepsFor(feature, layout), names, options);
  return done.ok ? done : { ...done, problems: options.problems, during: feature.about };
}

export { centerOf };
