const LOOK_FX_KEY = "commy.fx";
const LOOK_ZOOM_KEY = "commy.zoom";
const LOOK_STACK_KEY = "commy.tallStack";
const LOOK_TALL_KEY = "commy.tallLayout";
const LOOK_SIZE_KEY = "commy.appSize";
const APP_SIZES = [1, 1.1, 1.25, 1.5, 1.75, 2];
const TALL_LAYOUTS = ["auto", "phone", "midsize"];
const LOOK_FIT = { slimWidth: 700, roomyWidth: 1180, roomyHeight: 760, phoneWidth: 550, midsizeWidth: 940, stackHeight: 1800, tallRatio: 2, zoomMax: 8, zoomMin: 0.7, tabletSide: 600, threePaneWidth: 1024 };
const LOOK_ROOT_DATA = ["look", "fit", "fx", "stack", "touch", "panes", "fold"];
const LOOK_FOLD_QUERIES = ["(horizontal-viewport-segments: 2)", "(vertical-viewport-segments: 2)"];
const LOOK_ZOOM_SETTLE = { everyMs: 50, steadyPolls: 3, maxPolls: 40, hops: 3 };

function tabletScreen(width, height) {
  return Math.min(width, height) >= LOOK_FIT.tabletSide;
}

function tabletFit(width, height) {
  if (width <= LOOK_FIT.slimWidth) return "slim";
  return width >= LOOK_FIT.roomyWidth && height >= LOOK_FIT.roomyHeight ? "roomy" : "compact";
}

function tabletPanes(width) {
  return width >= LOOK_FIT.threePaneWidth ? "3" : "2";
}

function foldPosture(segments) {
  if (!segments || segments.length !== 2) return null;
  const [a, b] = segments;
  if (a.y === b.y && a.height === b.height && a.x !== b.x) return "book";
  if (a.x === b.x && a.width === b.width && a.y !== b.y) return "tabletop";
  return null;
}

function tallLayoutChosen(stored) {
  return TALL_LAYOUTS.includes(stored) ? stored : "auto";
}

function portraitWindow(width, height) {
  return height > width;
}

function autoSlim(width, height, phoneApp) {
  return height >= width * LOOK_FIT.tallRatio || (phoneApp && portraitWindow(width, height));
}

function slimWindow(width, height, phoneApp, tall) {
  if (width <= LOOK_FIT.slimWidth) return true;
  if (!portraitWindow(width, height)) return false;
  if (tall === "phone") return true;
  if (tall === "midsize") return false;
  return autoSlim(width, height, phoneApp);
}

function windowFit(width, height, phoneApp = false, tablet = false, tall = "auto", watching = false) {
  if (phoneApp && tablet) return tabletFit(width, height);
  if (phoneApp && watching) return "slim";
  if (slimWindow(width, height, phoneApp, tall)) return "slim";
  if (width >= LOOK_FIT.roomyWidth && height >= LOOK_FIT.roomyHeight) return "roomy";
  return "compact";
}

function midsizeZoom(width) {
  if (width >= LOOK_FIT.midsizeWidth) return 1;
  return Math.max(LOOK_FIT.zoomMin, width / LOOK_FIT.midsizeWidth);
}

function windowZoom(width, height, tall = "auto") {
  if (tall === "midsize") return midsizeZoom(width);
  if (windowFit(width, height, false, false, tall) !== "slim" || !(width > LOOK_FIT.phoneWidth)) return 1;
  return Math.min(LOOK_FIT.zoomMax, width / LOOK_FIT.phoneWidth);
}

function appSizeChosen(stored) {
  const size = Number(stored);
  return APP_SIZES.includes(size) ? size : 1;
}

function appSizeStep(size, step) {
  const at = APP_SIZES.indexOf(appSizeChosen(size)) + step;
  return APP_SIZES[Math.min(APP_SIZES.length - 1, Math.max(0, at))];
}

function windowLayout({ width, height, zoom = 1, canZoom = false, tall = "auto", size = 1 }) {
  const real = { width: width * zoom, height: height * zoom };
  const want = canZoom ? windowZoom(real.width / size, real.height / size, tall) * size : 1;
  return { zoom: want, width: real.width / want, height: real.height / want };
}

function windowStack(width, height, tall = "auto") {
  return windowFit(width, height, false, false, tall) === "slim" && height / windowZoom(width, height, tall) >= LOOK_FIT.stackHeight;
}

function phoneLayoutHeldWide(fit, { width, phoneApp, canZoom }) {
  return fit === "slim" && !phoneApp && !canZoom && width > LOOK_FIT.slimWidth;
}

function stackChosen(stored) {
  return stored === "on";
}

function zoomHop(zoomNow, zoomWanted, hops) {
  if (Math.abs(zoomWanted - zoomNow) < 0.01) return "stay";
  return hops >= LOOK_ZOOM_SETTLE.hops ? "give-up" : "move";
}

function knownZoom(stored) {
  const zoom = Number(stored);
  return zoom >= LOOK_FIT.zoomMin && zoom <= LOOK_FIT.zoomMax * APP_SIZES.at(-1) ? zoom : 1;
}

function resolveFx(stored, { fit, phoneApp }) {
  if (stored === "glass" || stored === "lite") return stored;
  return fit === "slim" || phoneApp ? "lite" : "glass";
}

function lookAttributes({ storedFx, storedStack = null, storedTall = null, width, height, phoneApp, tablet = false, watching = false, zoom = 1, canZoom = true, segments = null, size = 1 }) {
  const scale = canZoom ? zoom / size : zoom;
  const real = { width: width * scale, height: height * scale };
  const tall = tallLayoutChosen(storedTall);
  const sized = tall === "midsize" && canZoom && !phoneApp ? { width, height } : real;
  const wanted = windowFit(sized.width, sized.height, phoneApp, tablet, tall, watching);
  const held = phoneLayoutHeldWide(wanted, { width, phoneApp, canZoom });
  const fit = held ? windowFit(real.width, real.height, phoneApp, tablet, "midsize", watching) : wanted;
  const stack = !phoneApp && !held && stackChosen(storedStack) && windowStack(real.width, real.height, tall);
  const attrs = {
    look: "studio",
    fit,
    fx: resolveFx(storedFx, { fit, phoneApp }) === "lite" ? "lite" : null,
    stack: stack ? "on" : null,
  };
  if (held) attrs.held = true;
  if (phoneApp && tablet && fit !== "slim") {
    const fold = foldPosture(segments);
    Object.assign(attrs, { touch: "tablet", panes: fold === "book" ? "2" : tabletPanes(real.width) });
    if (fold) attrs.fold = fold;
  }
  return attrs;
}

function tallLayoutNote(choice, attrs) {
  if (choice === "phone" && attrs.held) return "zoom-in";
  if (choice === "midsize" && attrs.fit === "slim") return "too-narrow";
  return null;
}

function studioLook() {
  return typeof document !== "undefined" && document.documentElement.dataset.look === "studio";
}

function storedLookValue(key) {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

const lookWindow = { zoom: 1, moving: false, broken: false, hops: 0, idle: 0, attrs: null };

function lookWebview() {
  const tauri = window.__TAURI__;
  if (lookWindow.broken || document.documentElement.classList.contains("mobile-app") || !tauri || !tauri.webview || !tauri.webview.getCurrentWebview) return null;
  return tauri.webview.getCurrentWebview();
}

function rememberZoom(zoom) {
  lookWindow.zoom = zoom;
  try {
    window.sessionStorage.setItem(LOOK_ZOOM_KEY, String(zoom));
  } catch {
    return;
  }
}

function zoomFailed(view) {
  if (view && view.setZoom) view.setZoom(1).catch(() => {});
  lookWindow.broken = true;
  lookWindow.moving = false;
  rememberZoom(1);
  applyLook();
}

function setWindowZoom(view, want) {
  lookWindow.moving = true;
  const widthBefore = window.innerWidth;
  const moved = Math.abs(want - lookWindow.zoom) >= 0.01;
  let last = widthBefore;
  let steady = 0;
  let polls = 0;
  const poll = () => {
    polls += 1;
    steady = window.innerWidth === last ? steady + 1 : 0;
    last = window.innerWidth;
    if (steady < LOOK_ZOOM_SETTLE.steadyPolls && polls < LOOK_ZOOM_SETTLE.maxPolls) {
      setTimeout(poll, LOOK_ZOOM_SETTLE.everyMs);
      return;
    }
    lookWindow.idle = moved && last === widthBefore ? lookWindow.idle + 1 : 0;
    if (lookWindow.idle >= 2) {
      zoomFailed(view);
      return;
    }
    rememberZoom(want);
    lookWindow.moving = false;
    applyLook();
  };
  view.setZoom(want).then(() => setTimeout(poll, LOOK_ZOOM_SETTLE.everyMs), () => zoomFailed(null));
}

function fitWindowZoom() {
  const view = lookWebview();
  if (!view || lookWindow.moving) return;
  const want = windowLayout({ width: window.innerWidth, height: window.innerHeight, zoom: lookWindow.zoom, canZoom: true, tall: lookTallChosen(), size: lookSizeChosen() }).zoom;
  const hop = zoomHop(lookWindow.zoom, want, lookWindow.hops);
  if (hop === "stay") {
    lookWindow.hops = 0;
    return;
  }
  if (hop === "give-up") {
    zoomFailed(view);
    return;
  }
  lookWindow.hops += 1;
  setWindowZoom(view, want);
}

function setRootData(root, name, value) {
  if (value && root.dataset[name] !== value) root.dataset[name] = value;
  else if (!value && name in root.dataset) delete root.dataset[name];
}

function applyLook() {
  const root = document.documentElement;
  fitWindowZoom();
  const attrs = lookAttributes({
    storedFx: storedLookValue(LOOK_FX_KEY),
    storedStack: storedLookValue(LOOK_STACK_KEY),
    storedTall: storedLookValue(LOOK_TALL_KEY),
    width: window.innerWidth,
    height: window.innerHeight,
    phoneApp: root.classList.contains("mobile-app"),
    tablet: Boolean(window.screen) && tabletScreen(window.screen.width, window.screen.height),
    watching: root.classList.contains("phone-watching"),
    zoom: lookWindow.zoom,
    canZoom: Boolean(lookWebview()),
    segments: window.viewport && window.viewport.segments,
    size: lookWebview() ? lookSizeChosen() : 1,
  });
  lookWindow.attrs = attrs;
  for (const name of LOOK_ROOT_DATA) setRootData(root, name, attrs[name]);
  const media = attrs.look ? "all" : "not all";
  for (const sheet of document.querySelectorAll('link[id^="studio-"]')) if (sheet.media !== media) sheet.media = media;
  return attrs;
}

function setLookFx(value) {
  const root = document.documentElement;
  try {
    window.localStorage.setItem(LOOK_FX_KEY, value);
    applyLook();
  } catch {
    if (value === "lite") root.dataset.fx = "lite";
    else delete root.dataset.fx;
  }
  return root.dataset.fx === "lite" ? "lite" : "glass";
}

function setLookStack(on) {
  try {
    window.localStorage.setItem(LOOK_STACK_KEY, on ? "on" : "off");
  } catch {
    return false;
  }
  applyLook();
  return stackChosen(storedLookValue(LOOK_STACK_KEY));
}

function lookStackChosen() {
  return stackChosen(storedLookValue(LOOK_STACK_KEY));
}

function setLookTall(choice) {
  try {
    window.localStorage.setItem(LOOK_TALL_KEY, tallLayoutChosen(choice));
  } catch {
    return { choice: "auto", attrs: applyLook() };
  }
  lookWindow.hops = 0;
  return { choice: lookTallChosen(), attrs: applyLook() };
}

function lookTallChosen() {
  return tallLayoutChosen(storedLookValue(LOOK_TALL_KEY));
}

function setLookSize(size) {
  try {
    window.localStorage.setItem(LOOK_SIZE_KEY, String(appSizeChosen(size)));
  } catch {
    return lookSizeChosen();
  }
  lookWindow.hops = 0;
  applyLook();
  return lookSizeChosen();
}

function lookSizeChosen() {
  return appSizeChosen(storedLookValue(LOOK_SIZE_KEY));
}

function lookTallNote() {
  return lookWindow.attrs ? tallLayoutNote(lookTallChosen(), lookWindow.attrs) : null;
}

if (typeof document !== "undefined") {
  try {
    lookWindow.zoom = knownZoom(window.sessionStorage.getItem(LOOK_ZOOM_KEY));
  } catch {
    lookWindow.zoom = 1;
  }
  if (lookWindow.zoom !== 1 && lookWebview()) setWindowZoom(lookWebview(), lookWindow.zoom);
  else lookWindow.zoom = 1;
  applyLook();
  window.addEventListener("resize", applyLook);
  if (typeof window.matchMedia === "function") for (const query of LOOK_FOLD_QUERIES) window.matchMedia(query).addEventListener("change", applyLook);
  const lookClasses = () => ["mobile-app", "phone-watching"].map(name => document.documentElement.classList.contains(name)).join();
  let lookSeen = lookClasses();
  new MutationObserver(() => {
    const now = lookClasses();
    if (now === lookSeen) return;
    lookSeen = now;
    applyLook();
  }).observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { APP_SIZES, appSizeChosen, appSizeStep, midsizeZoom, LOOK_FX_KEY, LOOK_ZOOM_KEY, LOOK_STACK_KEY, LOOK_TALL_KEY, TALL_LAYOUTS, LOOK_FIT, foldPosture, tallLayoutChosen, tallLayoutNote, phoneLayoutHeldWide, tabletScreen, tabletFit, tabletPanes, windowFit, windowZoom, windowLayout, windowStack, stackChosen, zoomHop, knownZoom, resolveFx, lookAttributes };
}
