const MENU_ITEMS = "button, [role=menuitem], [role=menuitemradio], [role=menuitemcheckbox], input";
const FLOAT_STOPS = "button, a[href], input, select, textarea, [tabindex]:not([tabindex=\"-1\"])";

const MENU_FIELDS = "input:not([type=range]), select, textarea";

const floatsEntered = [];
let menuAsked = false;

function menuStep(key, index, count) {
  if (!count) return -1;
  if (key === "ArrowDown") return (index + 1) % count;
  if (key === "ArrowUp") return index <= 0 ? count - 1 : index - 1;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return -1;
}

function menuLetter(letter, words, index) {
  const wanted = letter.toLowerCase();
  for (let step = 1; step <= words.length; step += 1) {
    const at = (index + step + words.length) % words.length;
    if (words[at].trim().toLowerCase().startsWith(wanted)) return at;
  }
  return -1;
}

function menuItemRole(classes, own = null) {
  if (classes.includes("ctx-check")) return "menuitemcheckbox";
  if (classes.includes("ctx-radio")) return "menuitemradio";
  return own && own.startsWith("menuitem") ? own : "menuitem";
}

function isMenu(node) {
  return node.getAttribute("role") === "menu";
}

function floatShown(node) {
  return !node.classList.contains("hidden") && node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest(".pt-sheets-out");
}

function floatStops(node) {
  return [...node.querySelectorAll(isMenu(node) ? MENU_ITEMS : FLOAT_STOPS)]
    .filter(stop => !stop.disabled && !stop.closest("[inert]") && stop.getClientRects().length > 0 && getComputedStyle(stop).visibility !== "hidden" && (isMenu(node) || stop.tabIndex >= 0));
}

function dressMenu(menu) {
  for (const line of menu.querySelectorAll(".ctx-sep")) sayAttribute(line, "role", "separator");
  for (const item of menu.querySelectorAll("button")) {
    sayAttribute(item, "role", menuItemRole([...item.classList], item.getAttribute("role")));
    if (item.matches(".ctx-check, .ctx-radio")) sayAttribute(item, "aria-checked", String(item.classList.contains("checked")));
    sayAttribute(item, "tabindex", "-1");
  }
}

function floatOpener(node) {
  const row = node.closest(REACH_ROWS);
  const list = row && row.closest("[data-reach-list]");
  return { node, list, key: list ? reachKey(row) : "" };
}

function openerNow({ node, list, key }) {
  const seen = found => (found && found.isConnected && found.getClientRects().length ? found : null);
  if (seen(node)) return node;
  if (!list) return node.id ? seen(document.getElementById(node.id)) : null;
  const row = [...list.querySelectorAll(REACH_ROWS)].find(found => reachKey(found) === key);
  return row ? seen(row.matches("[data-reach]") ? row : row.querySelector("[data-reach]")) : null;
}

function floatEntered() {
  return floatsEntered[floatsEntered.length - 1] || null;
}

function noteFloat(node, from) {
  const at = floatsEntered.findIndex(entry => entry.node === node);
  if (from === document.body) return at >= 0;
  if (at >= 0) floatsEntered.length = at;
  floatsEntered.push({ node, opener: floatOpener(from) });
  return true;
}

function enterFloat(node) {
  if (isMenu(node)) dressMenu(node);
  if (!keyboardLast || !floatShown(node)) return;
  const active = document.activeElement;
  if (node.contains(active) || !noteFloat(node, active)) return;
  const stops = floatStops(node);
  if (!stops.length) {
    if (!node.hasAttribute("tabindex")) node.tabIndex = -1;
    node.focus({ preventScroll: true });
    return;
  }
  const picked = isMenu(node) && stops[0].getAttribute("role") === "menuitemradio" ? stops.find(stop => stop.getAttribute("aria-checked") === "true") : null;
  (picked || stops[0]).focus({ preventScroll: true, focusVisible: true });
}

function leaveFloat(closing = null) {
  const active = document.activeElement;
  let lost = active === document.body;
  let target = null;
  while (floatsEntered.length && (floatEntered().node === closing || !floatShown(floatEntered().node))) {
    const { node, opener } = floatsEntered.pop();
    lost = lost || node.contains(active);
    target = openerNow(opener) || target;
  }
  if (lost && target) target.focus({ preventScroll: true, focusVisible: true });
}

function shownMenu() {
  return [...document.querySelectorAll("[role=menu]:not(.hidden)")].find(floatShown) || null;
}

function onMenuKey(e, menu) {
  const stops = floatStops(menu);
  const index = stops.indexOf(document.activeElement);
  if (index >= 0 && stops[index].matches(MENU_FIELDS)) return false;
  const sliding = index >= 0 && stops[index].matches("input[type=range]") && (e.key === "Home" || e.key === "End");
  let next = sliding ? -1 : menuStep(e.key, index, stops.length);
  if (next < 0 && index >= 0 && e.key.length === 1 && e.key !== " " && !e.ctrlKey && !e.metaKey && !e.altKey) {
    next = menuLetter(e.key, stops.map(stop => stop.textContent), index);
  }
  if (next < 0) return false;
  if (index < 0) noteFloat(menu, document.activeElement);
  stops[next].focus({ focusVisible: true });
  return true;
}

function onFloatTab(e) {
  const entered = floatEntered();
  if (!entered || !floatShown(entered.node) || !entered.node.contains(document.activeElement)) return false;
  if (isMenu(entered.node) && !entered.node.querySelector(MENU_FIELDS)) {
    closeFloating();
    return true;
  }
  const target = modalTabTarget(floatStops(entered.node), document.activeElement, e.shiftKey);
  if (target) target.focus({ focusVisible: true });
  return true;
}

function typesHere(node) {
  return node.matches("input:not([type=range]):not([type=checkbox]):not([type=radio]), textarea, select, [contenteditable=true]");
}

function openContextFromKeys() {
  const from = document.activeElement;
  if (!from || from === document.body || typesHere(from)) return false;
  const box = from.getBoundingClientRect();
  const asked = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, view: window, clientX: Math.round(box.left + Math.min(box.width / 2, 40)), clientY: Math.round(box.bottom) });
  from.dispatchEvent(asked);
  menuAsked = asked.defaultPrevented;
  return menuAsked;
}

function onFloatKeys(e) {
  if (e.isComposing) return;
  menuAsked = false;
  let done = false;
  if (e.key === "Tab") done = onFloatTab(e);
  else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
    keyboardLast = true;
    done = openContextFromKeys();
  } else if (e.repeat && (e.key === "Enter" || e.key === " ")) {
    const entered = floatEntered();
    done = Boolean(entered && isMenu(entered.node) && entered.node.contains(document.activeElement));
  } else {
    const menu = shownMenu();
    const inside = menu && menu.contains(document.activeElement);
    if (inside || (menu && !typesHere(document.activeElement) && (e.key === "ArrowDown" || e.key === "ArrowUp"))) done = onMenuKey(e, menu);
  }
  if (!done) return;
  e.preventDefault();
  e.stopImmediatePropagation();
}

function onNativeMenu(e) {
  if (!menuAsked || !e.isTrusted) return;
  menuAsked = false;
  e.preventDefault();
  e.stopImmediatePropagation();
}

function onFloatClick(e) {
  const menu = e.target.closest ? e.target.closest("[role=menu]") : null;
  queueMicrotask(() => {
    if (menu) dressMenu(menu);
    leaveFloat();
  });
}

if (typeof document !== "undefined") {
  document.addEventListener("keydown", onFloatKeys, true);
  document.addEventListener("contextmenu", onNativeMenu, true);
  document.addEventListener("pointerdown", () => { menuAsked = false; }, true);
  document.addEventListener("click", onFloatClick);
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { menuStep, menuLetter, menuItemRole };
}
