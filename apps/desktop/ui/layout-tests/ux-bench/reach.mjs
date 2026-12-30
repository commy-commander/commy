import { createHmac } from "node:crypto";
import { markByName, shownNames, textOnScreen } from "./reach-find.mjs";
import { STARTS, fill, stepsFor } from "./features.mjs";
import { centerOf, realTap, touchDrag } from "./touch.mjs";
import { screenshotOf } from "./layouts.mjs";
import { tabIconProblems } from "./icons.mjs";
import { plexAccount, signInOnPlexPage, videoPlaying } from "./plex.mjs";
import { messagesStill } from "./settle.mjs";
import { controlsOverlap, keyboardCover, offScreen, textUnderControls } from "./screen-checks.mjs";

export function describe(step, names) {
  if (step.on) {
    const { on, ...rest } = step;
    return `on ${on === "twin" ? "your other device" : "the friend's device"}, ${describe(rest, names)}`;
  }
  if (step.optional) {
    const { optional, ...rest } = step;
    return `${describe(rest, names)}, if it is there`;
  }
  if (step.reload) return "reload the page";
  if (step.back) return "go back";
  if (step.away) return `close the app for ${Math.round(step.away / 1000)} s, then open it again`;
  if (step.icons) return "the tab and Home Screen icons load and draw";
  if (step.gif) return `the picture in ${step.gif} is a moving GIF`;
  if (step.picture) return `a picture shows in ${step.picture}`;
  if (step.swipeDown) return "swipe the sheet down to close it";
  if (step.shut) return "close the dialog with its Close key, or tap outside it";
  if (step.tapAny) return `tap ${step.about || step.tapAny}`;
  if (step.plexSignIn) return "sign in on the Plex page that opened";
  if (step.plays) return "the video plays";
  if (step.listen) return "start listening for toasts, notifications and sounds";
  if (step.quiet) return `${step.of ? `no "${fill(step.of, names)}" toast, notification or sound` : "no toast, notification or sound"} for ${Math.round(step.quiet / 1000)} s`;
  if (step.noUnread) return `no unread mark on "${fill(step.noUnread, names)}"`;
  if (step.unread) return `"${fill(step.unread, names)}" shows as unread`;
  if (step.signIn) return "sign in with the bench account";
  if (step.scrollBack) return "scroll far back in the channel's history";
  if (step.offline) return "close the app";
  if (step.online) return "open the app again";
  if (step.gone) return `"${fill(step.gone, names)}" goes away`;
  if (step.drag) return `hold "${fill(step.drag, names)}" and drag it in front of "${fill(step.onto, names)}"`;
  if (step.order) return `${step.order.map(name => `"${fill(name, names)}"`).join(" comes before ")}`;
  if (step.tap && step.file) return `tap "${fill(step.tap, names)}" and pick ${step.file === "song" ? "a song" : step.file === "gif" ? "a moving GIF" : "a picture"}`;
  if (step.tap && step.accept) return `tap "${fill(step.tap, names)}" and say yes`;
  if (step.tap && step.or) return `tap "${fill(step.tap, names)}" or "${fill(step.or, names)}"`;
  if (step.tap) return `tap "${fill(step.tap, names)}"`;
  if (step.hold) return `press and hold "${fill(step.hold, names)}"`;
  if (step.type) return `type "${fill(step.type, names)}"`;
  if (Array.isArray(step.see)) return `see ${step.see.map(text => `"${fill(text, names)}"`).join(" or ")}`;
  if (step.see) return `see "${fill(step.see, names)}"`;
  if (step.answer) return "the friend answers";
  if (step.press) return `press ${step.press}`;
  if (step.wait) return `wait ${step.wait} ms`;
  if (step.choose) return `choose "${fill(step.choose, names)}"`;
  if (step.turn) return `turn the phone ${step.turn}`;
  return JSON.stringify(step);
}

export const TWO_FRAME_GIF = "R0lGODlhAgACAPABAP8AAAAA/yH/C05FVFNDQVBFMi4wAwEAAAAh+QQACgAAACwAAAAAAgACAAACAoRRACH5BAAKAAAALAAAAAACAAIAgAAA/wAAAAIChFEAOw==";

async function shutDialog(page, layout) {
  const spot = await page.evaluate(() => {
    const card = [...document.querySelectorAll("#modal-backdrop > .modal:not(.hidden)")].pop();
    if (!card || !card.getClientRects().length) return null;
    const close = card.querySelector(":scope > .modal-close");
    if (close && close.getClientRects().length && getComputedStyle(close).visibility !== "hidden") {
      const box = close.getBoundingClientRect();
      return { close: true, x: Math.round(box.left + box.width / 2), y: Math.round(box.top + box.height / 2) };
    }
    const box = card.getBoundingClientRect();
    if (box.top < 24) return null;
    return { close: false, x: Math.round(box.left + box.width / 2), y: Math.round(box.top / 2) };
  });
  if (!spot) return null;
  if (layout.touch) await page.touchscreen.tap(spot.x, spot.y);
  else await page.mouse.click(spot.x, spot.y);
  await page.waitForTimeout(700);
  return spot.close ? "close-key" : "outside";
}

async function swipeSheetDown(page) {
  const start = await page.evaluate(() => {
    const sheet = [...document.querySelectorAll("#modal-backdrop > .modal:not(.hidden)")].pop();
    if (!sheet || !sheet.getClientRects().length) return null;
    const box = sheet.getBoundingClientRect();
    return { x: Math.round(box.left + box.width / 2), y: Math.round(box.top + 20) };
  });
  if (!start) return false;
  const cdp = await page.context().newCDPSession(page);
  try {
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [start] });
    for (let i = 1; i <= 10; i++) {
      await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: start.x, y: start.y + i * 40 }] });
      await page.waitForTimeout(16);
    }
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  } finally {
    await cdp.detach().catch(() => {});
  }
  await page.waitForTimeout(900);
  return true;
}

async function markFirst(page, selector, within = 8000) {
  const until = Date.now() + within;
  for (;;) {
    const found = await page.evaluate(selector => {
      document.querySelectorAll("[data-reach-target]").forEach(node => node.removeAttribute("data-reach-target"));
      const node = [...document.querySelectorAll(selector)].find(item => item.getClientRects().length && !item.closest(".hidden, [aria-hidden=true], [inert]"));
      if (!node) return false;
      node.scrollIntoView({ block: "nearest", inline: "nearest" });
      node.setAttribute("data-reach-target", "1");
      return true;
    }, selector);
    if (found) return true;
    if (Date.now() > until) return false;
    await page.waitForTimeout(1000);
  }
}

async function gifShown(page, selector, within = 8000, anyPicture = false) {
  const until = Date.now() + within;
  for (;;) {
    const gif = await page.evaluate(async ({ selector, anyPicture }) => {
      for (const img of document.querySelectorAll(`:is(${selector}) img`)) {
        if (!img.getClientRects().length || img.closest(".hidden")) continue;
        if (anyPicture) {
          if (img.complete && img.naturalWidth > 0) return true;
          continue;
        }
        try {
          const bytes = new Uint8Array(await (await fetch(img.currentSrc || img.src)).arrayBuffer());
          if (String.fromCharCode(...bytes.slice(0, 4)) === "GIF8") return true;
        } catch {}
      }
      return false;
    }, { selector, anyPicture });
    if (gif) return true;
    if (Date.now() > until) return false;
    await page.waitForTimeout(1000);
  }
}

export const SONG_NAME = "reach-song.wav";

export function songWav(seconds = 3, rate = 8000) {
  const count = seconds * rate;
  const wav = Buffer.alloc(44 + count * 2);
  wav.write("RIFF", 0);
  wav.writeUInt32LE(36 + count * 2, 4);
  wav.write("WAVEfmt ", 8);
  wav.writeUInt32LE(16, 16);
  wav.writeUInt16LE(1, 20);
  wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(rate, 24);
  wav.writeUInt32LE(rate * 2, 28);
  wav.writeUInt16LE(2, 32);
  wav.writeUInt16LE(16, 34);
  wav.write("data", 36);
  wav.writeUInt32LE(count * 2, 40);
  for (let i = 0; i < count; i++) wav.writeInt16LE(Math.round(Math.sin(2 * Math.PI * 440 * i / rate) * 8000), 44 + i * 2);
  return wav;
}

export function signInAccount(env = process.env) {
  if (!env.BENCH_SIGNIN_EMAIL || !env.BENCH_SIGNIN_PASSWORD) return null;
  return { email: env.BENCH_SIGNIN_EMAIL, password: env.BENCH_SIGNIN_PASSWORD, totp: env.BENCH_SIGNIN_TOTP_SECRET || null };
}

export function totpCode(secret, now = Date.now()) {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  let bits = "";
  for (const letter of secret.replace(/[\s=-]/g, "").toUpperCase()) {
    const value = alphabet.indexOf(letter);
    if (value < 0) throw new Error("the two-step secret is not base32");
    bits += value.toString(2).padStart(5, "0");
  }
  const key = Buffer.from((bits.match(/.{8}/g) || []).map(byte => parseInt(byte, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(now / 30000)));
  const mac = createHmac("sha1", key).update(counter).digest();
  const at = mac[mac.length - 1] & 15;
  return String((mac.readUInt32BE(at) & 0x7fffffff) % 1000000).padStart(6, "0");
}

export async function watchAlerts(page) {
  const install = () => {
    if (window.__uxAlerts) return;
    window.__uxAlerts = [];
    const note = what => {
      if (window.__uxAlerts[window.__uxAlerts.length - 1] !== what) window.__uxAlerts.push(what);
    };
    const Real = window.Notification;
    if (Real) {
      const Fake = function (title, options) {
        note(`notification: ${title}`);
        return new Real(title, options);
      };
      Fake.prototype = Real.prototype;
      Object.defineProperty(Fake, "permission", { get: () => Real.permission });
      Fake.requestPermission = (...args) => Real.requestPermission(...args);
      window.Notification = Fake;
    }
    if (window.ServiceWorkerRegistration) {
      const show = ServiceWorkerRegistration.prototype.showNotification;
      ServiceWorkerRegistration.prototype.showNotification = function (title, options) {
        note(`notification: ${title}`);
        return show.call(this, title, options);
      };
    }
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
      note(`sound: ${String(this.currentSrc || this.src || "").split("/").pop().slice(0, 60)}`);
      return play.call(this);
    };
    const watch = () => {
      const node = document.getElementById("toast");
      if (!node) return setTimeout(watch, 500);
      new MutationObserver(() => {
        const text = node.textContent.replace(/\s+/g, " ").trim();
        if (!node.classList.contains("hidden") && text) note(`toast: ${text.slice(0, 120)}`);
      }).observe(node, { attributes: true, childList: true, subtree: true, characterData: true });
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watch);
    else watch();
  };
  await page.addInitScript(install);
  await page.evaluate(install).catch(() => {});
}

export function alertsMatching(alerts, of) {
  if (!of) return alerts;
  const want = of.toLowerCase();
  return alerts.filter(alert => alert.toLowerCase().includes(want));
}

async function unreadMarks(page, name) {
  return page.evaluate(want => {
    const shown = node => node.getClientRects().length && !node.closest(".hidden, [aria-hidden=true], [inert]");
    const marks = [...document.querySelectorAll(".unread, [class*=badge], [class*=unread]")].filter(node => shown(node) && (node.classList.contains("unread") || /\d/.test(node.textContent)));
    const hits = [];
    for (const mark of marks) {
      for (let at = mark, up = 0; at && up < 5; at = at.parentElement, up++) {
        const text = (at.textContent || "").replace(/\s+/g, " ").trim();
        if (text.length > 200) break;
        const label = `${at.getAttribute("aria-label") || ""} ${at.getAttribute("title") || ""} ${text}`;
        if (label.includes(want)) {
          hits.push(label.trim().slice(0, 100));
          break;
        }
      }
    }
    return [...new Set(hits)];
  }, name);
}

async function signInHere(page) {
  const who = signInAccount();
  if (!who) return "no-account";
  const email = page.locator("#signin-email");
  try {
    await email.waitFor({ state: "visible", timeout: 30000 });
  } catch {
    return "no-sign-in-form";
  }
  await email.fill(who.email);
  await page.locator("#signin-password").fill(who.password);
  await page.locator("#signin-submit").click();
  const signedIn = () => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && !document.querySelector("#modal-signin:not(.hidden)");
  const codeStep = page.locator("#signin-code-step");
  try {
    await page.waitForFunction(() => (typeof state !== "undefined" && state.user && Array.isArray(state.servers) && !document.querySelector("#modal-signin:not(.hidden)")) || document.querySelector("#signin-code-step:not(.hidden)"), null, { timeout: 180000 });
  } catch {
    return "not-signed-in";
  }
  if (await codeStep.isVisible().catch(() => false)) {
    if (!who.totp) return "needs-code";
    if (Date.now() % 30000 > 25000) await page.waitForTimeout(30000 - (Date.now() % 30000) + 500);
    await page.locator("#signin-code-input").fill(totpCode(who.totp));
    await page.locator("#signin-code-go").click();
    try {
      await page.waitForFunction(signedIn, null, { timeout: 180000 });
    } catch {
      return "code-refused";
    }
  }
  await page.waitForTimeout(1500);
  const notice = page.locator("#privacy-notice-done");
  if (await notice.isVisible().catch(() => false)) await notice.click().catch(() => {});
  return null;
}

async function answerInMock(page) {
  await page.evaluate(() => {
    if (state.call) onDmCall({ ...state.call, state: "active", seconds: 0, partner_camera: true });
  });
}

export async function mockNames(page, server) {
  const stamp = new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "");
  return page.evaluate(({ server, stamp }) => ({
    current: state.currentServer ? shownServerName(state.currentServer) : "",
    server,
    friend: "sleepy",
    me: state.user ? state.user.display_name || state.user.username : "",
    username: state.user ? state.user.username : "",
    stamp,
  }), { server, stamp });
}

const PAGE_RELOADED = /context was destroyed|because of a navigation/;

async function findWithin(page, label, step) {
  const until = Date.now() + (step.within || 1200);
  for (;;) {
    let mark = { found: false };
    try {
      for (const one of [label].flat()) {
        mark = step.inside ? { found: await shownInside(page, one, step.inside) } : await markByName(page, one);
        if (!mark.found && step.see && !step.inside && await textOnScreen(page, one)) mark = { found: true };
        if (mark.found) break;
      }
    } catch (error) {
      if (!step.within || !PAGE_RELOADED.test(error.message)) throw error;
      mark = { found: false };
    }
    if (mark.found || Date.now() > until) return mark;
    await page.waitForTimeout(step.within ? 2000 : 1200);
  }
}

export function titleNames(title, name) {
  return title === name || title.startsWith(`${name}: `);
}

async function tilesIn(page, selector) {
  return page.evaluate(selector => [...document.querySelectorAll(`${selector} [title]`)].filter(node => node.getClientRects().length && !node.closest(".hidden, [aria-hidden=true]")).map(node => {
    const box = node.getBoundingClientRect();
    return { title: node.title, x: box.left, y: box.top, width: box.width, height: box.height };
  }), selector);
}

export function inOrder(titles, wanted) {
  const at = wanted.map(name => titles.findIndex(title => titleNames(title, name)));
  return at.every(index => index >= 0) && at.every((index, n) => n === 0 || index > at[n - 1]);
}

async function shownInside(page, text, selector) {
  return page.evaluate(({ text, selector }) => [...document.querySelectorAll(selector)].some(node => node.getClientRects().length && !node.closest(".hidden, [aria-hidden=true], [inert]") && node.textContent.replace(/\s+/g, " ").includes(text)), { text, selector });
}

async function goneWithin(page, label, within) {
  const until = Date.now() + (within || 1200);
  for (;;) {
    const shown = (await markByName(page, label)).found || await textOnScreen(page, label);
    if (!shown) return true;
    if (Date.now() > until) return false;
    await page.waitForTimeout(2000);
  }
}

export async function problemsOn(page, layout, what, typing = true) {
  await messagesStill(page);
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

async function tapMarked(page, layout, label, step) {
  const target = page.locator("[data-reach-target]");
  const field = await target.evaluate(node => node.matches("label, input, textarea, select") || Boolean(node.querySelector("input, textarea")), null, { timeout: 3000 });
  const found = await realTap(page, layout, target, label, step.hold ? "long" : "tap");
  return { field, found };
}

export async function walk(page, layout, steps, names, { answer = answerInMock, shots = [], problems = [], partners = {} } = {}) {
  for (const [index, step] of steps.entries()) {
    if (step.device) continue;
    const what = describe(step, names);
    if (step.optional) {
      const { optional, ...rest } = step;
      await walk(page, layout, [rest], names, { answer, shots, problems, partners });
      continue;
    }
    if (step.on) {
      const partner = partners[step.on];
      if (!partner) return { ok: false, index, step: what, kind: "needs-partner", onScreen: [], shot: await screenshotOf(page) };
      if (step.offline) {
        if (partner.page) await partner.page.context().close().catch(() => {});
        partner.page = null;
        continue;
      }
      if (step.online || !partner.page) {
        if (!partner.open) return { ok: false, index, step: what, kind: "needs-partner", onScreen: [], shot: await screenshotOf(page) };
        partner.page = await partner.open();
        if (step.online) continue;
      }
      const { on, ...rest } = step;
      const done = await walk(partner.page, partner.layout, [rest], names, { answer, shots });
      if (!done.ok) return { ...done, index, step: what, partner: on, onScreen: done.onScreen || [] };
      continue;
    }
    if (step.away) {
      const here = page.url();
      await page.goto("about:blank");
      await page.waitForTimeout(step.away);
      await page.goto(here);
      await page.waitForTimeout(1500);
      continue;
    }
    if (step.reload || step.back) {
      if (step.reload) await page.reload();
      else await page.goBack();
      await page.waitForTimeout(1500);
      continue;
    }
    if (step.plexSignIn) {
      const trouble = await signInOnPlexPage(page.context(), plexAccount());
      if (trouble) return { ok: false, index, step: what, kind: "plex-sign-in", onScreen: [trouble], shot: await screenshotOf(page) };
      continue;
    }
    if (step.listen) {
      await page.evaluate(() => { window.__uxAlerts = []; });
      continue;
    }
    if (step.quiet) {
      await page.waitForTimeout(step.quiet);
      const heard = alertsMatching(await page.evaluate(() => window.__uxAlerts || []), step.of ? fill(step.of, names) : null);
      if (heard.length) return { ok: false, index, step: what, kind: "not-quiet", onScreen: heard.slice(0, 12), shot: await screenshotOf(page) };
      continue;
    }
    if (step.noUnread) {
      const marks = await unreadMarks(page, fill(step.noUnread, names));
      if (marks.length) return { ok: false, index, step: what, kind: "unread-shown", onScreen: marks, shot: await screenshotOf(page) };
      continue;
    }
    if (step.unread) {
      const until = Date.now() + (step.within || 1200);
      while (!(await unreadMarks(page, fill(step.unread, names))).length) {
        if (Date.now() > until) return { ok: false, index, step: what, kind: "not-unread", onScreen: await shownNames(page), shot: await screenshotOf(page) };
        await page.waitForTimeout(2000);
      }
      continue;
    }
    if (step.signIn) {
      const trouble = await signInHere(page);
      if (trouble) return { ok: false, index, step: what, kind: trouble, onScreen: await shownNames(page), shot: await screenshotOf(page) };
      continue;
    }
    if (step.scrollBack) {
      for (let n = 0; n < step.scrollBack; n++) {
        await page.evaluate(() => { const list = document.getElementById("messages"); if (list) list.scrollTop = 0; });
        await page.waitForTimeout(1200);
      }
      continue;
    }
    if (step.plays) {
      if (!await videoPlaying(page, step.within)) return { ok: false, index, step: what, kind: "not-playing", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      continue;
    }
    if (step.shut) {
      if (!await shutDialog(page, layout)) return { ok: false, index, step: what, kind: "nothing-to-close", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      continue;
    }
    if (step.swipeDown) {
      if (!await swipeSheetDown(page)) return { ok: false, index, step: what, kind: "nothing-to-swipe", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      continue;
    }
    if (step.picture) {
      if (!await gifShown(page, step.picture, step.within, true)) return { ok: false, index, step: what, kind: "no-picture", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      continue;
    }
    if (step.tapAny) {
      if (!await markFirst(page, step.tapAny, step.within)) return { ok: false, index, step: what, kind: "nothing-to-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      await tapMarked(page, layout, what, step);
      await page.waitForTimeout(700);
      continue;
    }
    if (step.gif) {
      if (!await gifShown(page, step.gif, step.within)) return { ok: false, index, step: what, kind: "not-a-gif", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      continue;
    }
    if (step.icons) {
      const broken = await tabIconProblems(page);
      if (broken.length) return { ok: false, index, step: what, kind: "icon-broken", onScreen: broken, shot: await screenshotOf(page) };
      continue;
    }
    if (step.drag) {
      const tiles = await tilesIn(page, step.inside || "#server-list");
      const from = tiles.find(tile => titleNames(tile.title, fill(step.drag, names)));
      const to = tiles.find(tile => titleNames(tile.title, fill(step.onto, names)));
      if (!from || !to) return { ok: false, index, step: what, kind: "nothing-to-drag", onScreen: tiles.map(tile => tile.title), shot: await screenshotOf(page) };
      await touchDrag(page, { x: from.x + from.width / 2, y: from.y + from.height / 2 }, { x: to.x + to.width * 0.1, y: to.y + to.height / 2 });
      await page.waitForTimeout(700);
      shots.push(what);
      continue;
    }
    if (step.order) {
      const wanted = step.order.map(name => fill(name, names));
      const until = Date.now() + (step.within || 1200);
      let titles = [];
      for (;;) {
        titles = (await tilesIn(page, step.inside || "#server-list")).map(tile => tile.title);
        if (inOrder(titles, wanted)) break;
        if (Date.now() > until) return { ok: false, index, step: what, kind: "wrong-order", onScreen: titles, shot: await screenshotOf(page) };
        await page.waitForTimeout(600);
      }
      continue;
    }
    if (step.gone) {
      if (!await goneWithin(page, fill(step.gone, names), step.within)) return { ok: false, index, step: what, kind: "still-shown", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      continue;
    }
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
    let label = Array.isArray(step.see) ? step.see.map(text => fill(text, names)) : fill(step.tap || step.hold || step.see, names);
    let mark = await findWithin(page, label, step);
    if (!mark.found && step.or) {
      label = fill(step.or, names);
      mark = await findWithin(page, label, step);
    }
    if (!mark.found) {
      return { ok: false, index, step: what, kind: step.see ? "not-shown" : "nothing-to-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
    }
    shots.push(what);
    if (step.see) {
      await note(page, layout, what, problems, false);
      continue;
    }
    if (step.accept) page.once("dialog", dialog => dialog.accept().catch(() => {}));
    const chooser = step.file ? page.waitForEvent("filechooser", { timeout: 5000 }).catch(() => null) : null;
    if (step.accept) page.once("dialog", dialog => dialog.accept().catch(() => {}));
    let field, found;
    try {
      ({ field, found } = await tapMarked(page, layout, label, step));
    } catch {
      const again = (await findWithin(page, label, step)).found && await tapMarked(page, layout, label, step).catch(() => null);
      if (!again) return { ok: false, index, step: what, kind: "nothing-to-tap", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      ({ field, found } = again);
    }
    if (step.file) {
      const picker = await chooser;
      if (!picker) return { ok: false, index, step: what, kind: "no-file-picker", onScreen: await shownNames(page), shot: await screenshotOf(page) };
      if (step.file === "song") {
        await picker.setFiles({ name: SONG_NAME, mimeType: "audio/wav", buffer: songWav() });
        await page.waitForTimeout(900);
        continue;
      }
      if (step.file === "gif") {
        await picker.setFiles({ name: "reach-moving.gif", mimeType: "image/gif", buffer: Buffer.from(TWO_FRAME_GIF, "base64") });
        await page.waitForTimeout(900);
        continue;
      }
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
