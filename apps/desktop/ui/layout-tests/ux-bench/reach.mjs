import { markByName, shownNames } from "./reach-find.mjs";
import { STARTS, fill, stepsFor } from "./features.mjs";
import { centerOf, realTap } from "./touch.mjs";
import { screenshotOf } from "./layouts.mjs";

export function describe(step, names) {
  if (step.tap) return `tap "${fill(step.tap, names)}"`;
  if (step.hold) return `press and hold "${fill(step.hold, names)}"`;
  if (step.type) return `type "${fill(step.type, names)}"`;
  if (step.see) return `see "${fill(step.see, names)}"`;
  if (step.answer) return "the friend answers";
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

export async function walk(page, layout, steps, names, { answer = answerInMock, shots = [] } = {}) {
  for (const [index, step] of steps.entries()) {
    const what = describe(step, names);
    if (step.answer) {
      await answer(page);
      await page.waitForTimeout(700);
      continue;
    }
    if (step.type) {
      await page.keyboard.type(fill(step.type, names));
      await page.waitForTimeout(200);
      continue;
    }
    const label = fill(step.tap || step.hold || step.see, names);
    let mark = await markByName(page, label);
    if (!mark.found) {
      await page.waitForTimeout(1200);
      mark = await markByName(page, label);
    }
    if (!mark.found) {
      return { ok: false, index, step: what, kind: step.see ? "not-shown" : "nothing-to-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
    }
    shots.push(what);
    if (step.see) continue;
    const field = await page.locator("[data-reach-target]").evaluate(node => node.matches("label, input, textarea, select") || Boolean(node.querySelector("input, textarea")));
    const found = await realTap(page, layout, page.locator("[data-reach-target]"), label, step.hold ? "long" : "tap");
    const dead = !field && found.find(item => item.kind === "dead-tap");
    if (dead) return { ok: false, index, step: what, kind: "dead-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
    await page.waitForTimeout(500);
  }
  return { ok: true };
}

export async function reachFeature(page, layout, feature, names, options = {}) {
  const start = feature.start ? STARTS[feature.start] : null;
  if (start) {
    const begun = await walk(page, layout, stepsFor(start, layout), names, options);
    if (!begun.ok) return { ...begun, during: `getting to ${start.about}` };
  }
  const done = await walk(page, layout, stepsFor(feature, layout), names, options);
  return done.ok ? done : { ...done, during: feature.about };
}

export { centerOf };
