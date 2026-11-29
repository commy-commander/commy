export const LAYOUTS = {
  iphone: { query: "mobile&ios", viewport: { width: 390, height: 844 }, touch: true, phone: true, minTarget: 44 },
  android: { query: "mobile", viewport: { width: 412, height: 915 }, touch: true, phone: true, minTarget: 48 },
  duo: { query: "mobile&ios", viewport: { width: 1108, height: 720 }, touch: true, hinge: { orientation: "vertical", offset: 540, maskLength: 28 }, minTarget: 44 },
  ipad: { query: "mobile&ios", viewport: { width: 834, height: 1194 }, touch: true, minTarget: 44 },
  androidTablet: { query: "mobile", viewport: { width: 800, height: 1280 }, touch: true, minTarget: 48 },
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
  await page.goto(`${url}/index.html${layout.query ? `?${layout.query}` : ""}`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => hideModals());
  return page;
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
