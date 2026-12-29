const REACH_ROWS = ".channel, .section-head, .voice-user, .member, .vr-card, .msg[data-id]";
const REACH_MESSAGE = ".msg[data-id]";
const REACH_NAMES = ".section-title, .channel-label, .sidebar-invite-word, .dm-name, .voice-user-name, .member-name-text, .vr-who";
const REACH_WORDS = `${REACH_NAMES}, .channel-age, .sidebar-link-badge, .dm-preview, .dm-time, .sub-text, .live-badge, .vr-word`;
const REACH_MARKS = ".channel-lock[title], .channel-bell[title], .vs-icon[title], .hand-slot[title]";
const REACH_NESTED = "button, [data-reach-inner]";
const REACH_INNER = `${REACH_NESTED}, a[href], input, video[controls]`;

const reachHeld = new WeakMap();
let reachPointed = null;

function reachMove(key, index, count, grid = false) {
  if (!count) return -1;
  if (key === "ArrowDown" || (grid && key === "ArrowRight")) return Math.min(count - 1, index + 1);
  if (key === "ArrowUp" || (grid && key === "ArrowLeft")) return Math.max(0, index - 1);
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return -1;
}

function reachStop({ held, active, count, newest = false }) {
  if (!count) return -1;
  if (held >= 0) return held;
  if (active >= 0) return active;
  return newest ? count - 1 : 0;
}

function reachSentence(name, words) {
  const said = [];
  for (const word of [name, ...words]) {
    const clean = (word || "").replace(/\s+/g, " ").trim();
    if (clean && !said.includes(clean)) said.push(clean);
  }
  return said.join(", ");
}

function reachKey(row) {
  const { channel, room, user, dm, person, id } = row.dataset;
  const ids = [channel, room, user, dm, person, id].filter(Boolean);
  if (ids.length) return ids.join(":");
  const name = row.querySelector(REACH_NAMES);
  return name ? name.dataset.ptTyped || name.textContent : "";
}

function reachWords(row) {
  const name = row.querySelector(REACH_NAMES);
  const words = [];
  if (row.classList.contains("unread")) words.push(t("ui.reach.unread"));
  if (row.classList.contains("voice-channel")) words.push(t("ui.reach.voice"));
  if (row.classList.contains("connected")) words.push(t("ui.connected"));
  if (row.dataset.spoken) words.push(row.dataset.spoken);
  for (const node of row.querySelectorAll(REACH_WORDS)) if (node !== name && !node.closest(".hidden")) words.push(node.textContent);
  for (const node of row.querySelectorAll(REACH_MARKS)) words.push(node.title);
  return reachSentence(name ? name.textContent : row.title, words);
}

function reachText(node) {
  if (node.nodeType === Node.TEXT_NODE) return node.data;
  if (node.nodeType !== Node.ELEMENT_NODE || node.matches(".msg-head, .hidden, [aria-hidden=true], svg")) return "";
  if (node.matches(".spoiler:not(.revealed), img")) return node.getAttribute("aria-label") || node.alt || "";
  return [...node.childNodes].map(reachText).join(node.matches("span, strong, em, a, code") ? "" : " ");
}

function messageWords(row) {
  const body = row.querySelector(":scope > .msg-body");
  return reachSentence(row.dataset.said || "", [body ? reachText(body) : ""]);
}

function reachTarget(row) {
  if (row.matches(REACH_MESSAGE)) return row;
  if (!row.onclick) return null;
  return row.querySelector(REACH_NESTED) ? row.querySelector(REACH_NAMES) || row : row;
}

function reachRow(node) {
  return node.closest(REACH_ROWS);
}

function sayAttribute(node, name, value) {
  if (value === null) node.removeAttribute(name);
  else if (node.getAttribute(name) !== value) node.setAttribute(name, value);
}

function dressReach(row, target) {
  if (row.matches(REACH_MESSAGE)) {
    sayAttribute(row, "data-reach", "");
    sayAttribute(row, "role", "article");
    return;
  }
  if (target !== row) sayAttribute(row, "role", null);
  sayAttribute(target, "data-reach", "");
  sayAttribute(target, "role", "button");
  sayAttribute(target, "aria-label", reachWords(row));
  sayAttribute(target, "aria-disabled", row.classList.contains("away") ? "true" : null);
  sayAttribute(target, "aria-expanded", row.matches(".section-head") ? String(!row.classList.contains("collapsed")) : null);
  sayAttribute(target, "aria-current", row.matches(".active:not(.connected)") ? "true" : null);
}

function setReachStop(targets, stop) {
  for (const target of targets) {
    const index = target === stop ? 0 : -1;
    sayAttribute(target, "tabindex", String(index));
    const row = reachRow(target);
    if (index === 0 && row.matches(REACH_MESSAGE)) sayAttribute(row, "aria-label", messageWords(row));
    if (row !== target || row.matches(REACH_MESSAGE)) for (const inner of row.querySelectorAll(REACH_INNER)) sayAttribute(inner, "tabindex", String(index));
  }
}

function reachTargets(list) {
  return [...list.querySelectorAll("[data-reach]")].filter(target => target.getClientRects().length);
}

function holdReach(list) {
  const focused = document.activeElement;
  const row = focused && list.contains(focused) && focused.matches(":focus-visible") ? reachRow(focused) : null;
  if (row) reachHeld.set(list, reachKey(row));
  else if (focused !== document.body) reachHeld.delete(list);
}

function syncReach(list) {
  const rows = [];
  for (const row of list.querySelectorAll(REACH_ROWS)) {
    const target = reachTarget(row);
    if (!target) continue;
    dressReach(row, target);
    rows.push({ row, target });
  }
  const key = reachHeld.get(list);
  reachHeld.delete(list);
  const at = reachStop({
    held: key ? rows.findIndex(({ row }) => reachKey(row) === key) : -1,
    active: rows.findIndex(({ row }) => row.classList.contains("active")),
    count: rows.length,
    newest: list.dataset.reachList === "newest",
  });
  if (at < 0) return;
  setReachStop(rows.map(({ target }) => target), rows[at].target);
  if (key && document.activeElement === document.body) rows[at].target.focus({ preventScroll: true });
}

function pressReach(node) {
  if (node.matches(REACH_MESSAGE)) {
    openMessageActions(node);
    return;
  }
  const box = node.getBoundingClientRect();
  node.dispatchEvent(new MouseEvent("click", {
    bubbles: true,
    cancelable: true,
    view: window,
    clientX: Math.round(box.left + Math.min(box.width / 2, 40)),
    clientY: Math.round(box.bottom),
  }));
}

function onReachKey(e) {
  if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
  const node = e.target;
  if (!node.matches || !node.matches("[data-reach], [data-reach-inner]")) return;
  if (e.key === "Enter" || e.key === " ") {
    if (node === reachPointed) return;
    e.preventDefault();
    if (!e.repeat) pressReach(node);
    return;
  }
  const list = node.closest("[data-reach-list]");
  if (!list || !node.matches("[data-reach]")) return;
  const targets = reachTargets(list);
  const next = targets[reachMove(e.key, targets.indexOf(node), targets.length, list.dataset.reachList === "grid")];
  if (!next) return;
  e.preventDefault();
  setReachStop([...list.querySelectorAll("[data-reach]")], next);
  next.focus();
}

function onReachPoint(e) {
  reachPointed = e.target.closest ? e.target.closest("[data-reach], [data-reach-inner]") : null;
}

function onReachBlur(e) {
  if (e.target === reachPointed) reachPointed = null;
  const message = e.target.closest ? e.target.closest("[data-reach-open]") : null;
  if (message && !message.contains(e.relatedTarget)) message.removeAttribute("data-reach-open");
}

function onReachFocus(e) {
  const target = e.target;
  if (!target.matches) return;
  const message = target.closest(REACH_MESSAGE);
  if (message && target.matches(":focus-visible")) sayAttribute(message, "data-reach-open", "");
  if (!target.matches("[data-reach]")) return;
  const list = target.closest("[data-reach-list]");
  if (list && target.tabIndex !== 0) setReachStop([...list.querySelectorAll("[data-reach]")], target);
}

if (typeof document !== "undefined") {
  document.addEventListener("keydown", onReachKey);
  document.addEventListener("focusin", onReachFocus);
  document.addEventListener("focusout", onReachBlur);
  document.addEventListener("pointerdown", onReachPoint, true);
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { reachMove, reachStop, reachSentence };
}
