export const LAYOUTS = {
  iphone: { query: "mobile&ios", viewport: { width: 390, height: 844 }, touch: true, phone: true, minTarget: 44, keyboard: 380 },
  android: { query: "mobile", viewport: { width: 412, height: 915 }, touch: true, phone: true, minTarget: 48, keyboard: 330, keyboardResizes: true },
  duo: { query: "mobile&ios", viewport: { width: 1108, height: 720 }, touch: true, hinge: { orientation: "vertical", offset: 540, maskLength: 28 }, minTarget: 44, keyboard: 300 },
  ipad: { query: "mobile&ios", viewport: { width: 834, height: 1194 }, touch: true, minTarget: 44, keyboard: 410 },
  androidTablet: { query: "mobile", viewport: { width: 800, height: 1280 }, touch: true, minTarget: 48, keyboard: 380, keyboardResizes: true },
  desktop: { query: "", viewport: { width: 1440, height: 900 } },
  desktopNarrow: { query: "", viewport: { width: 940, height: 700 } },
  web: { query: "", viewport: { width: 1280, height: 800 }, web: true },
};

export const FIXED_TIME = new Date("2026-11-20T18:30:00Z");

export function pickLayouts(names) {
  if (!names) return Object.entries(LAYOUTS);
  const wanted = names.split(",").map(name => name.trim());
  for (const name of wanted) if (!LAYOUTS[name]) throw new Error(`unknown layout ${name}; known: ${Object.keys(LAYOUTS).join(", ")}`);
  return wanted.map(name => [name, LAYOUTS[name]]);
}

export async function openOn(browser, url, layout, engine = "chromium") {
  const touch = layout.touch ? { hasTouch: true, ...(engine === "firefox" ? {} : { isMobile: true }) } : {};
  const chromiumOnly = engine === "chromium" ? { permissions: ["clipboard-read", "clipboard-write"] } : {};
  const context = await browser.newContext({ viewport: layout.viewport, deviceScaleFactor: 1, ...touch, locale: "en-US", timezoneId: "America/Los_Angeles", ...chromiumOnly });
  const page = await context.newPage();
  page.uxEngine = engine;
  page.uxErrors = [];
  page.on("pageerror", error => page.uxErrors.push(error.message));
  page.uxCdp = null;
  if (layout.hinge && engine === "chromium") {
    page.uxCdp = await context.newCDPSession(page);
    await page.uxCdp.send("Emulation.setDeviceMetricsOverride", { width: layout.viewport.width, height: layout.viewport.height, deviceScaleFactor: 1, mobile: true, displayFeature: layout.hinge });
  }
  await page.clock.install({ time: FIXED_TIME });
  await page.addInitScript(web => {
    if (web) {
      const mark = () => document.documentElement && document.documentElement.classList.add("web-app");
      if (document.documentElement) mark();
      else new MutationObserver((_, watch) => { if (document.documentElement) { mark(); watch.disconnect(); } }).observe(document, { childList: true });
    }
    window.__uxActivity = [];
    const note = kind => window.__uxActivity.push(kind);
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () { note("sound"); return play.call(this).catch(() => {}); };
    const open = window.open;
    window.open = (...args) => { note("window"); return open ? null : null; };
    if (navigator.clipboard) {
      const write = navigator.clipboard.writeText.bind(navigator.clipboard);
      navigator.clipboard.writeText = text => { note("clipboard"); return write(text).catch(() => {}); };
    }
    navigator.share = async () => { note("share"); };
  }, Boolean(layout.web));
  if (layout.language) await page.addInitScript(rememberLanguage, layout.language);
  if (layout.keyboard && layout.keyboardResizes) {
    await page.exposeBinding("__uxKeyboardResize", async (source, up) => {
      await source.page.setViewportSize({ width: layout.viewport.width, height: layout.viewport.height - (up ? layout.keyboard : 0) });
      if (up) await source.page.evaluate(() => new Promise(done => requestAnimationFrame(() => {
        const field = document.activeElement;
        if (field && field.scrollIntoViewIfNeeded) field.scrollIntoViewIfNeeded(true);
        done();
      }))).catch(() => {});
    });
    await page.addInitScript(resizeForKeyboardOnFocus, layout.keyboard);
  } else if (layout.keyboard) await page.addInitScript(raiseKeyboardOnFocus, layout.keyboard);
  await page.goto(`${url}/index.html${layout.query ? `?${layout.query}` : ""}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return page;
}

export function rememberLanguage(language) {
  if (!localStorage.getItem("commy.accessibility")) localStorage.setItem("commy.accessibility", JSON.stringify({ language }));
}

export function resizeForKeyboardOnFocus(height) {
  const TYPING = "input:not([type=checkbox], [type=radio], [type=range], [type=file], [type=button], [type=color], [type=submit], [readonly]), textarea, [contenteditable]:not([contenteditable=false])";
  const keys = { up: false };
  window.__uxKeyboard = { height, isUp: () => keys.up, resizes: true };
  const set = up => {
    if (keys.up === up) return;
    keys.up = up;
    if (window.__uxKeyboardResize) window.__uxKeyboardResize(up);
  };
  const typing = () => Boolean(document.activeElement && document.activeElement.matches && document.activeElement.matches(TYPING));
  document.addEventListener("focusin", event => {
    if (event.target.matches && event.target.matches(TYPING)) setTimeout(() => set(typing()), 120);
  }, true);
  document.addEventListener("focusout", () => setTimeout(() => set(typing()), 60), true);
}

export function raiseKeyboardOnFocus(height) {
  const TYPING = "input:not([type=checkbox], [type=radio], [type=range], [type=file], [type=button], [type=color], [type=submit], [readonly]), textarea, [contenteditable]:not([contenteditable=false])";
  const real = window.visualViewport;
  const view = new EventTarget();
  const keys = { up: false };
  const visible = () => window.innerHeight - (keys.up ? height : 0);
  Object.defineProperties(view, {
    width: { get: () => real ? real.width : window.innerWidth },
    height: { get: () => visible() },
    offsetTop: { get: () => 0 },
    offsetLeft: { get: () => 0 },
    pageTop: { get: () => window.scrollY },
    pageLeft: { get: () => window.scrollX },
    scale: { get: () => 1 },
  });
  if (real && "segments" in real) Object.defineProperty(view, "segments", { get: () => real.segments });
  if (real) real.addEventListener("resize", () => view.dispatchEvent(new Event("resize")));
  Object.defineProperty(window, "visualViewport", { configurable: true, get: () => view });
  window.__uxKeyboard = { height, isUp: () => keys.up };
  const paint = () => {
    let pad = document.getElementById("ux-keyboard");
    if (!keys.up) {
      if (pad) pad.remove();
      return;
    }
    if (!pad) {
      pad = document.createElement("div");
      pad.id = "ux-keyboard";
      pad.setAttribute("aria-hidden", "true");
      pad.style.cssText = `position:fixed;left:0;right:0;bottom:0;height:${height}px;z-index:2147483647;background:#3a3b42;border-top:1px solid #55565e;pointer-events:auto`;
      pad.addEventListener("pointerdown", event => event.preventDefault());
      pad.addEventListener("mousedown", event => event.preventDefault());
      document.documentElement.appendChild(pad);
    }
  };
  const set = up => {
    if (keys.up === up) return;
    keys.up = up;
    paint();
    view.dispatchEvent(new Event("resize"));
  };
  document.addEventListener("focusin", event => {
    if (event.target.matches && event.target.matches(TYPING)) setTimeout(() => set(Boolean(document.activeElement && document.activeElement.matches && document.activeElement.matches(TYPING))), 120);
  }, true);
  document.addEventListener("focusout", () => {
    setTimeout(() => set(Boolean(document.activeElement && document.activeElement.matches && document.activeElement.matches(TYPING))), 60);
  }, true);
}

export async function screenshotOf(page) {
  if (!page.uxCdp) return page.screenshot({ animations: "disabled", caret: "hide" });
  await page.evaluate(() => {
    const still = document.createElement("style");
    still.id = "ux-still";
    still.textContent = "*, *::before, *::after { animation-play-state: paused !important; transition: none !important; caret-color: transparent !important; }";
    document.head.appendChild(still);
  });
  await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
  const { data } = await page.uxCdp.send("Page.captureScreenshot", { format: "png" });
  await page.evaluate(() => document.getElementById("ux-still")?.remove());
  return Buffer.from(data, "base64");
}
