import { IN_PAGE_HELPERS } from "./measure.mjs";

export function inspectScreen(options) {
  const CONTROLS = "button, a[href], input:not([type=hidden]), select, textarea, summary, [role=button], [role=tab], [role=switch], [role=menuitem], [role=menuitemradio], [role=menuitemcheckbox], [role=option], [role=checkbox], [role=radio], [contenteditable=true]";
  const TYPING = "input:not([type=checkbox], [type=radio], [type=range], [type=file], [type=button], [type=color], [type=submit], [readonly]), textarea, [contenteditable]:not([contenteditable=false])";
  const IGNORED = "#ux-keyboard, .ux-still, svg *, [data-style-check=skip]";
  const findings = [];
  const on = id => options.rules.includes(id);
  const add = (rule, node, what, extra = {}) => findings.push({ rule, what, node: node ? describe(node) : "page", ...extra });

  function describe(node) {
    const parts = [];
    for (let el = node; el && el !== document.body && parts.length < 3; el = el.parentElement) {
      const classes = typeof el.className === "string" ? el.className.trim().split(/\s+/).filter(c => c && !/^(is-|on$|open$|active$|hidden$|lit$|pressed$)/.test(c)).slice(0, 2) : [];
      parts.unshift(`${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""}${classes.map(c => `.${c}`).join("")}`);
      if (el.id) break;
    }
    const label = (node.getAttribute("aria-label") || node.getAttribute("title") || node.getAttribute("placeholder") || node.textContent || "").trim().replace(/\s+/g, " ").slice(0, 40);
    return label ? `${parts.join(" > ")} "${label}"` : parts.join(" > ");
  }

  function shown(node) {
    if (node.closest(IGNORED) || node.closest(".hidden, [hidden], [aria-hidden=true], [inert]")) return false;
    if (node.getClientRects().length === 0) return false;
    for (let el = node; el; el = el.parentElement) {
      const style = getComputedStyle(el);
      if (style.visibility === "hidden" || style.display === "none" || parseFloat(style.opacity) < 0.05) return false;
    }
    return true;
  }

  function hiddenByStyle(node) {
    for (let el = node; el && el !== document.body; el = el.parentElement) {
      const style = getComputedStyle(el);
      if (style.visibility === "hidden" || parseFloat(style.opacity) < 0.05) return el;
    }
    return null;
  }

  function visibleBox(node) {
    const r = node.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight ? r : null;
  }

  function fullyInView(node, r) {
    if (r.left < -1 || r.top < -1 || r.right > innerWidth + 1 || r.bottom > innerHeight + 1) return false;
    for (let box = node.parentElement; box && box !== document.body; box = box.parentElement) {
      const style = getComputedStyle(box);
      if (style.overflowX === "visible" && style.overflowY === "visible") continue;
      const edge = box.getBoundingClientRect();
      if (r.top < edge.top - 1 || r.bottom > edge.bottom + 1 || r.left < edge.left - 1 || r.right > edge.right + 1) return false;
    }
    return true;
  }

  function answersAt(node, x, y) {
    const hit = document.elementFromPoint(x, y);
    if (!hit) return false;
    if (node.contains(hit)) return true;
    const label = hit.closest("label");
    return Boolean(label && (label.control === node || label.contains(node)));
  }

  function hitSpan(node, cx, cy, dx, dy, limit) {
    let reach = 0;
    for (let step = 2; step <= limit; step += 2) {
      if (!answersAt(node, cx + dx * step, cy + dy * step)) break;
      reach = step;
    }
    return reach;
  }

  function partlyUnderFloat(node, r) {
    const steps = [0.02, 0.15, 0.3, 0.4, 0.6, 0.7, 0.85, 0.98];
    const edges = steps.flatMap(at => [0.1, 0.5, 0.9].map(down => [r.left + r.width * at, r.top + r.height * down]));
    return edges.some(([x, y]) => {
      const float = document.elementFromPoint(x, y)?.closest("[role=menu], [role=dialog], .pop-menu, .member-card");
      return Boolean(float && !float.contains(node));
    });
  }

  function onTop(node) {
    const r = node.getBoundingClientRect();
    const spots = [[0.5, 0.5], [0.25, 0.5], [0.75, 0.5]];
    return spots.some(([fx, fy]) => {
      const x = Math.min(Math.max(r.left + r.width * fx, 0), innerWidth - 1), y = Math.min(Math.max(r.top + r.height * fy, 0), innerHeight - 1);
      const hit = document.elementFromPoint(x, y);
      return Boolean(hit && (node.contains(hit) || hit.contains(node)));
    });
  }

  function inlineLink(node) {
    if (node.tagName !== "A") return false;
    const parent = node.parentElement;
    return Boolean(parent && [...parent.childNodes].some(child => child.nodeType === 3 && child.textContent.trim().length > 0));
  }

  function wordsBox(node) {
    const range = document.createRange();
    range.selectNodeContents(node);
    return range.getBoundingClientRect();
  }

  function runsPast(words, box, halfLine) {
    const r = box.getBoundingClientRect();
    if (r.width <= 2 || r.height <= 2) return false;
    return words.right > r.right + 1 || words.left < r.left - 1 || words.bottom > r.bottom + halfLine;
  }

  function cutBy(node) {
    const words = wordsBox(node);
    const halfLine = parseFloat(getComputedStyle(node).fontSize) / 2;
    for (let box = node; box && box !== document.body; box = box.parentElement) {
      const style = getComputedStyle(box);
      if (/(auto|scroll)/.test(`${style.overflowX} ${style.overflowY}`)) return null;
      const clips = style.overflowX !== "visible" || style.overflowY !== "visible";
      if ((clips || box.matches(CONTROLS)) && style.display !== "inline" && runsPast(words, box, halfLine)) return box;
      if (box.matches(CONTROLS)) return null;
    }
    return null;
  }

  function controls() {
    const all = [...document.querySelectorAll(CONTROLS)].filter(node => !node.disabled && node.getAttribute("aria-disabled") !== "true");
    return all.filter(node => !node.parentElement.closest(CONTROLS) && shown(node));
  }

  function textNodesOwners() {
    const out = [];
    for (const node of document.querySelectorAll("body *")) {
      if (node.closest(IGNORED) || ["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE"].includes(node.tagName)) continue;
      const own = [...node.childNodes].filter(child => child.nodeType === 3).map(child => child.textContent).join("").trim();
      if (own && shown(node) && visibleBox(node) && onTop(node)) out.push({ node, text: own });
    }
    return out;
  }

  if (on("tap-target") && options.touch) {
    const min = options.limits["tap-target"].min;
    for (const control of controls()) {
      if (inlineLink(control) || control.matches(".msg-author")) continue;
      const node = control.matches("[data-reach]") ? control.closest(".channel, .section-head, .voice-user, .member, .vr-card") || control : control;
      const r = visibleBox(node);
      if (!r || !fullyInView(node, r)) continue;
      const row = control.closest("label");
      if (row && !fullyInView(row, row.getBoundingClientRect())) continue;
      if (control.matches("[data-reach]") && partlyUnderFloat(node, r)) continue;
      const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
      if (!answersAt(node, cx, cy)) continue;
      const limit = Math.ceil(min * 0.75);
      const width = hitSpan(node, cx, cy, -1, 0, limit) + hitSpan(node, cx, cy, 1, 0, limit) + 1;
      const height = hitSpan(node, cx, cy, 0, -1, limit) + hitSpan(node, cx, cy, 0, 1, limit) + 1;
      if (Math.min(width, height) < min - 1) add("tap-target", node, `answers a finger over about ${Math.round(Math.min(width, r.width + 1))} x ${Math.round(Math.min(height, r.height + 1))} px, under ${min}`);
    }
  }

  if ((on("hover-only") && options.touch) || (on("hover-needs-focus") && !options.touch)) {
    const reveals = { hover: [], focus: [] };
    const walk = list => {
      for (const rule of list) {
        if (rule.cssRules && (rule.media || rule.conditionText !== undefined || rule.name !== undefined)) {
          const media = rule.media && rule.media.mediaText;
          const supports = rule.conditionText !== undefined && !rule.media ? CSS.supports(rule.conditionText) : true;
          if ((!media || matchMedia(media).matches) && supports) walk(rule.cssRules);
          continue;
        }
        if (!rule.selectorText || !revealsSomething(rule.style)) continue;
        for (const selector of rule.selectorText.split(/,(?![^()]*\))/)) {
          const hover = revealedBy(selector, ["hover"]);
          if (hover) reveals.hover.push(hover);
          const focus = revealedBy(selector, ["focus-within", "focus-visible", "focus"]);
          if (focus) reveals.focus.push(focus);
        }
      }
    };
    for (const sheet of document.styleSheets) {
      try { walk(sheet.cssRules); } catch {}
    }
    const matches = (node, list) => list.some(selector => { try { return node.matches(selector); } catch { return false; } });
    const candidates = [...document.querySelectorAll(CONTROLS)].filter(node => !node.parentElement.closest(CONTROLS) && !node.closest(IGNORED) && !node.closest(".hidden, [hidden], [inert]") && node.getClientRects().length > 0);
    const reported = new Set();
    for (const node of candidates) {
      const hider = hiddenByStyle(node);
      if (!hider) continue;
      const revealed = matches(hider, reveals.hover);
      if (!revealed || reported.has(hider)) continue;
      if (options.touch) {
        reported.add(hider);
        add("hover-only", node, "only shows on hover, so a finger never sees it");
      } else if (!matches(hider, reveals.focus)) {
        reported.add(hider);
        add("hover-needs-focus", node, "shows on hover but not when the keyboard reaches it");
      }
    }
  }

  if (on("phone-sheets") && options.phone) {
    const share = options.limits["phone-sheets"].widthShare;
    const floating = [...document.querySelectorAll("[role=menu], [role=dialog], [role=listbox], dialog[open], .pop-menu, .modal")].filter(node => shown(node) && !node.parentElement.closest("[role=menu], [role=dialog], dialog[open], .pop-menu, .modal"));
    for (const node of floating) {
      const r = visibleBox(node);
      if (!r || r.width < 80 || r.height < 40) continue;
      if (node.matches("[role=listbox]") && node.closest("form, .composer, .chat-bar")) continue;
      const sheet = r.width >= innerWidth * share && r.bottom >= innerHeight - 24;
      const page = r.width >= innerWidth * share && r.height >= innerHeight * 0.85;
      if (!sheet && !page) add("phone-sheets", node, `floats as a ${Math.round(r.width)} x ${Math.round(r.height)} box at ${Math.round(r.left)}, ${Math.round(r.top)} instead of a sheet from the bottom edge`);
    }
  }

  if (on("desktop-words") && options.touch) {
    const seen = new Set();
    for (const { node, text } of textNodesOwners()) {
      const word = desktopWordsIn(text);
      if (word && !node.closest(".msg-content:not(.spoiler), .md-para, .markdown, [data-user-text]") && !seen.has(text)) {
        seen.add(text);
        add("desktop-words", node, `says "${word}" on a touch screen: "${text.slice(0, 60)}"`);
      }
    }
    for (const node of document.querySelectorAll("kbd, [aria-keyshortcuts], [data-shortcut]")) {
      if (node.tagName === "KBD" ? shown(node) : false) add("desktop-words", node, "shows a keyboard shortcut on a touch screen");
    }
    for (const node of [...controls(), ...document.querySelectorAll("[title]")].filter(item => shown(item) && !item.closest(".eb-cells, .emoji-grid, .ep-grid, .reactions"))) {
      const label = `${node.getAttribute("aria-label") || ""} ${node.getAttribute("title") || ""} ${node.getAttribute("placeholder") || ""}`;
      const word = desktopWordsIn(label);
      if (word) add("desktop-words", node, `label says "${word}" on a touch screen`);
    }
  }

  if (on("network-words")) {
    const seen = new Set();
    const userText = ".msg-content, .md-para, .markdown, [data-user-text], .member-name, .sub-text, input, textarea";
    const relayPlaces = (options.limits["network-words"] || {}).relayAllowedIn || [];
    const allowedHere = (word, node) => isRelayWord(word) && relayPlaces.some(place => node.closest(place));
    for (const { node, text } of textNodesOwners()) {
      const word = networkWordsIn(text);
      if (word && !node.closest(userText) && !allowedHere(word, node) && !seen.has(text)) {
        seen.add(text);
        add("network-words", node, `says "${word}": "${text.slice(0, 60)}"`);
      }
    }
    for (const node of [...controls(), ...document.querySelectorAll("[title]")].filter(item => shown(item) && !item.closest(userText))) {
      const word = networkWordsIn(`${node.getAttribute("aria-label") || ""} ${node.getAttribute("title") || ""} ${node.getAttribute("placeholder") || ""}`);
      if (word && !allowedHere(word, node)) add("network-words", node, `label says "${word}"`);
    }
  }

  if (on("four-keys")) {
    const limits = options.limits["four-keys"];
    const parents = new Set(controls().map(node => node.parentElement));
    for (const parent of parents) {
      if (parent.closest("[role=grid], [role=listbox], [role=radiogroup], [role=menu], [role=tree], .emoji-grid, .ep-grid, .msg-content, .reactions, .msg-reactions")) continue;
      const style = getComputedStyle(parent);
      if (/(auto|scroll)/.test(style.overflowX)) continue;
      const keys = [...parent.children].filter(child => child.matches(CONTROLS) && shown(child)).map(child => ({ child, r: visibleBox(child) })).filter(item => item.r);
      if (keys.length <= limits.max) continue;
      const boxes = keys.map(({ child, r }) => ({ child, left: r.left, top: r.top, width: r.width, height: r.height }));
      const { rows, runs } = tightRows(boxes, limits.tightGap);
      if (rows > 1) continue;
      const tabBar = parent.matches("[role=tablist], nav") || keys.every(({ child }) => child.matches("[role=tab]"));
      const most = tabBar ? limits.tabBarMax : limits.max;
      for (const run of runs) {
        if (run.length <= most) continue;
        const names = run.map(box => (box.child.getAttribute("aria-label") || box.child.title || box.child.textContent || "").trim().replace(/\s+/g, " ").slice(0, 18)).join(" | ");
        add("four-keys", parent, `${run.length} keys in one tight row (${names}); at most ${most}`);
      }
    }
  }

  if (on("fits-screen")) {
    const doc = document.scrollingElement || document.documentElement;
    const screenWidth = options.width || document.documentElement.clientWidth;
    const spill = Math.max(doc.scrollWidth, innerWidth) - screenWidth;
    if (spill > 1) add("fits-screen", null, `the page is ${Math.round(spill)} px wider than the screen`);
    for (const node of controls()) {
      const r = node.getBoundingClientRect();
      if (r.width === 0 || (r.right <= screenWidth + 1 && r.left >= -1)) continue;
      let clipped = false;
      for (let box = node.parentElement; box && box !== document.documentElement; box = box.parentElement) {
        if (getComputedStyle(box).overflowX !== "visible") { clipped = true; break; }
      }
      if (!clipped) add("fits-screen", node, `sits ${r.right > screenWidth ? Math.round(r.right - screenWidth) : Math.round(-r.left)} px past the screen edge`);
    }
  }

  if (on("whole-words")) {
    const words = new Set(Object.values(locales[currentLanguageCode()]));
    const typedNames = ((options.limits["whole-words"] || {}).typedNames || []).join(", ");
    for (const { node, text } of textNodesOwners()) {
      if (!words.has(text) || (typedNames && node.closest(typedNames))) continue;
      const edge = cutBy(node);
      if (edge) add("whole-words", node, `the words are cut: "${text.slice(0, 60)}"`);
    }
  }

  const owners = (on("text-size") || on("emoji-face") || on("contrast")) ? textNodesOwners() : [];

  if (on("text-size")) {
    const min = options.limits["text-size"].min;
    for (const { node, text } of owners) {
      const size = parseFloat(getComputedStyle(node).fontSize);
      if (size >= 1 && size < min - 0.01 && /[\p{L}\p{N}]/u.test(text)) add("text-size", node, `text is ${Math.round(size * 10) / 10} px: "${text.slice(0, 30)}"`);
    }
  }

  if (on("emoji-face")) {
    const missing = new Map();
    for (const { node } of owners) {
      const family = getComputedStyle(node).fontFamily;
      if (!/^"?Commy Emoji"?/.test(family)) {
        const key = family.slice(0, 60);
        if (!missing.has(key)) missing.set(key, node);
      }
    }
    for (const node of [...document.querySelectorAll("input, textarea, select, button")].filter(shown)) {
      const family = getComputedStyle(node).fontFamily;
      if (!/^"?Commy Emoji"?/.test(family) && !missing.has(family.slice(0, 60))) missing.set(family.slice(0, 60), node);
    }
    for (const [family, node] of missing) add("emoji-face", node, `draws with "${family}" without the emoji font first`);
  }

  if (on("contrast")) {
    const limits = options.limits.contrast;
    const ground = parseColor(options.ground);
    const seen = new Set();
    for (const { node, text } of owners) {
      if (!/[\p{L}\p{N}]/u.test(text) || node.closest("[disabled], [aria-disabled=true], .msg-content .spoiler, .server-icon, .avatar, [style*=background]")) continue;
      const style = getComputedStyle(node);
      let ink = parseColor(style.color);
      if (!ink) continue;
      const layers = [];
      let unknown = false;
      let fade = 1;
      for (let el = node; el; el = el.parentElement) {
        const s = getComputedStyle(el);
        fade *= parseFloat(s.opacity);
        const image = s.backgroundImage;
        const r = el.getBoundingClientRect();
        const wholeScreen = r.width >= innerWidth * 0.9 && r.height >= innerHeight * 0.9;
        if (image && image !== "none" && !wholeScreen) {
          if (/url\(/.test(image)) { unknown = true; break; }
          const stops = coloursIn(image).map(parseColor).filter(Boolean);
          if (!stops.length) { unknown = true; break; }
          layers.unshift([middleOf(stops)]);
        }
        const fill = parseColor(s.backgroundColor);
        if (fill && fill.a > 0 && !wholeScreen) layers.unshift([fill]);
        if (el.tagName === "VIDEO" || el.tagName === "IMG" || el.tagName === "CANVAS") { unknown = true; break; }
      }
      if (unknown) continue;
      ink = { ...ink, a: ink.a * fade };
      const ratio = minimumContrast(ink, layers, ground);
      const size = parseFloat(style.fontSize), weight = parseFloat(style.fontWeight) || 400;
      const need = largeText(size, weight, limits) ? limits.large : limits.body;
      const key = `${describe(node)}|${style.color}`;
      if (ratio < need - 0.05 && !seen.has(key)) {
        seen.add(key);
        add("contrast", node, `text reaches ${Math.round(ratio * 100) / 100} to 1, needs ${need}: "${text.slice(0, 30)}"`);
      }
    }
  }

  if (on("no-yellow")) {
    const limits = options.limits["no-yellow"];
    const userColour = node => node.closest("[style*=color], [style*=background], .role-ink, [class*=st-], .server-icon, .avatar, .msg-content, .emoji, img, video, canvas, .eb-cells, .tx-yellow");
    const reported = new Set();
    for (const node of document.querySelectorAll("body *")) {
      if (node.closest(IGNORED) || reported.size > 40) continue;
      const style = getComputedStyle(node);
      for (const [name, value] of [["text", style.color], ["fill", style.backgroundColor], ["edge", parseFloat(style.borderTopWidth) > 0 ? style.borderTopColor : ""]]) {
        if (!value || !isAmber(parseColor(value), limits)) continue;
        if (!shown(node) || !visibleBox(node) || userColour(node) || (name === "text" && ![...node.childNodes].some(child => child.nodeType === 3 && child.textContent.trim()))) continue;
        const key = `${describe(node)}|${name}`;
        if (reported.has(key)) continue;
        reported.add(key);
        add("no-yellow", node, `${name} is amber (${value})`);
      }
    }
  }

  if (on("less-motion")) {
    for (const animation of document.getAnimations()) {
      const target = animation.effect && animation.effect.target;
      if (!target || animation.playState !== "running") continue;
      const timing = animation.effect.getComputedTiming();
      const node = target.nodeType === 1 ? target : target.element;
      if (timing.iterations === Infinity && node && shown(node)) add("less-motion", node, `keeps looping "${animation.animationName || animation.id || "animation"}" when less motion is asked for`);
    }
  }

  return findings;
}

export function inspectSource() {
  return `${IN_PAGE_HELPERS.map(fn => fn.toString()).join("\n")}\n${inspectScreen.toString()}`;
}

export async function keyboardCover(page) {
  return page.evaluate(async () => {
    const TYPING = "input:not([type=checkbox], [type=radio], [type=range], [type=file], [type=button], [type=color], [type=submit], [readonly]), textarea, [contenteditable]:not([contenteditable=false])";
    const shown = node => node.getClientRects().length > 0 && !node.closest(".hidden, [hidden], [aria-hidden=true], [inert]") && getComputedStyle(node).visibility !== "hidden";
    const fields = [...document.querySelectorAll(TYPING)].filter(node => shown(node) && !node.disabled);
    const field = fields.find(node => {
      const r = node.getBoundingClientRect();
      if (r.width <= 40 || r.height <= 12 || r.top < 0 || r.bottom > innerHeight) return false;
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return Boolean(hit && node.contains(hit));
    });
    if (!field || !window.__uxKeyboard) return [];
    field.focus();
    const visible = () => window.__uxKeyboard.resizes ? innerHeight : window.visualViewport.height;
    const covered = () => {
      const box = field.getBoundingClientRect();
      return box.bottom > visible() + 1 || box.top < -1;
    };
    await new Promise(done => setTimeout(done, 450));
    for (let waited = 0; covered() && waited < 5000; waited += 250) await new Promise(done => setTimeout(done, 250));
    const r = field.getBoundingClientRect();
    const visibleHeight = visible();
    const label = (field.getAttribute("aria-label") || field.getAttribute("placeholder") || field.id || field.tagName).trim().slice(0, 40);
    const found = [];
    if (r.bottom > visibleHeight + 1 || r.top < -1) found.push({ rule: "keyboard-cover", node: `${field.tagName.toLowerCase()}${field.id ? `#${field.id}` : ""} "${label}"`, what: `with the keyboard up the field reaches ${Math.round(r.bottom)} px but only ${Math.round(visibleHeight)} px stay visible` });
    else {
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + Math.min(r.height / 2, 12));
      if (hit && !field.contains(hit) && hit.id !== "ux-keyboard" && !hit.closest("label")) found.push({ rule: "keyboard-cover", node: `${field.tagName.toLowerCase()}${field.id ? `#${field.id}` : ""} "${label}"`, what: `with the keyboard up something sits on the field (${hit.tagName.toLowerCase()}${hit.className && typeof hit.className === "string" ? "." + hit.className.split(/\s+/)[0] : ""})` });
    }
    field.blur();
    await new Promise(done => setTimeout(done, 250));
    return found;
  });
}
