function unreachedInPage() {
  const FOCUSABLE = "button, a[href], input, select, textarea, summary, label, video[controls], audio[controls], [tabindex], [contenteditable=true]";
  const DISMISSES = "#lightbox, #modal-backdrop, #pt-scrim, [data-style-check=skip]";
  const found = [];
  for (const node of document.querySelectorAll("body *")) {
    if (typeof node.onclick !== "function" || node.closest(FOCUSABLE) || node.matches(DISMISSES)) continue;
    if (!node.getClientRects().length || getComputedStyle(node).visibility === "hidden" || node.closest(".hidden, [hidden], [aria-hidden=true], [inert]")) continue;
    if (node.querySelector("[data-reach]")) continue;
    found.push(PATH.call(node));
  }
  return [...new Set(found)];
}

async function ringlessInPage() {
  const FOCUSABLE = "button, a[href], input:not([type=hidden]), select, textarea, summary, [tabindex]";
  const still = document.createElement("style");
  still.textContent = "*, *::before, *::after { transition: none !important; animation: none !important; }";
  document.head.append(still);
  const look = node => {
    const seen = [];
    for (let el = node, up = 0; el && up < 4; el = el.parentElement, up += 1) {
      for (const part of [null, "::before", "::after"]) {
        const style = getComputedStyle(el, part);
        if (part && style.content === "none") continue;
        const outline = style.outlineStyle === "none" ? "" : style.outline;
        seen.push([outline, style.boxShadow, style.borderColor, part ? style.opacity : style.backgroundColor].join("|"));
      }
    }
    return seen.join("/");
  };
  const found = [];
  for (const node of document.querySelectorAll(FOCUSABLE)) {
    if (node.tabIndex < 0 || node.disabled || !node.getClientRects().length || getComputedStyle(node).visibility === "hidden" || node.closest("[inert], [aria-hidden=true]")) continue;
    document.activeElement?.blur();
    const before = look(node);
    node.focus({ focusVisible: true, preventScroll: true });
    if (document.activeElement === node && look(node) === before) found.push(PATH.call(node));
  }
  document.activeElement?.blur();
  still.remove();
  return [...new Set(found)];
}

export function pathInPage() {
  const parts = [];
  for (let el = this; el && el !== document.body && parts.length < 3; el = el.parentElement) {
    const classes = typeof el.className === "string" ? el.className.trim().split(/\s+/).filter(name => name && !/^(is-|on$|open$|active$|hidden$|lit$|pressed$)/.test(name)).slice(0, 2) : [];
    parts.unshift(`${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""}${classes.map(name => `.${name}`).join("")}`);
    if (el.id) break;
  }
  return parts.join(" > ");
}

const inPage = check => `(() => { const PATH = ${pathInPage.toString()}; return (${check.toString()})(); })()`;

export async function unreached(page) {
  const paths = await page.evaluate(inPage(unreachedInPage));
  return paths.map(node => ({ rule: "keyboard-reach", node, what: "answers a click but the keyboard never lands on it" }));
}

export async function ringless(page) {
  const paths = await page.evaluate(inPage(ringlessInPage));
  return paths.map(node => ({ rule: "focus-ring", node, what: "looks the same with and without the keyboard on it" }));
}

const FOCUS_MOVES_MS = 250;

function openersInPage() {
  const shown = node => node.getClientRects().length && !node.disabled && node.tabIndex >= 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest("[inert], [aria-hidden=true]");
  window.menuOpeners = [...document.querySelectorAll("[aria-haspopup]")].filter(shown);
  return window.menuOpeners.map(node => PATH.call(node));
}

export async function stuckMenus(page, pressed = new Set()) {
  const found = [];
  const paths = await page.evaluate(inPage(openersInPage));
  for (const [index, node] of paths.entries()) {
    if (pressed.has(node)) continue;
    const ready = await page.evaluate(at => {
      window.menuOpeners[at].focus({ focusVisible: true });
      return document.activeElement === window.menuOpeners[at];
    }, index);
    if (!ready) continue;
    pressed.add(node);
    await page.keyboard.press("Enter");
    await page.waitForTimeout(FOCUS_MOVES_MS);
    const entered = await page.evaluate(at => document.activeElement !== document.body && document.activeElement !== window.menuOpeners[at], index);
    await page.keyboard.press("Escape");
    await page.waitForTimeout(FOCUS_MOVES_MS);
    const back = await page.evaluate(at => document.activeElement === window.menuOpeners[at] || !window.menuOpeners[at].getClientRects().length, index);
    if (!entered) found.push({ rule: "menu-keys", node, what: "opens with Enter but the keyboard stays outside" });
    else if (!back) found.push({ rule: "menu-keys", node, what: "Escape does not bring the keyboard back to it" });
  }
  return found;
}
