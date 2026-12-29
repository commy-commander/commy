import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

export const LAYOUTS = {
  desktop: { query: "", viewport: { width: 1280, height: 800 } },
  narrowDesktop: { query: "", viewport: { width: 940, height: 700 } },
  iphone: { query: "?mobile&ios", viewport: { width: 390, height: 844 }, phone: true },
  android: { query: "?mobile", viewport: { width: 412, height: 915 }, phone: true },
};

export const PAGE_LOAD = { timeout: 60_000 };

export async function withBrowser(run) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    await run(browser, ui.url);
  } finally {
    await browser.close();
    await ui.close();
  }
}

export async function openLayout(browser, url, layout, extraQuery = "") {
  const touch = layout.phone ? { hasTouch: true, isMobile: true } : {};
  const context = await browser.newContext({ viewport: layout.viewport, ...touch });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  const query = [layout.query.replace(/^\?/, ""), extraQuery].filter(Boolean).join("&");
  await page.goto(`${url}/index.html${query ? `?${query}` : ""}`, PAGE_LOAD);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && Array.isArray(state.servers) && state.servers.length > 0 && document.getElementById("startup").classList.contains("hidden"), null, PAGE_LOAD);
  await page.evaluate(() => hideModals());
  page.uiErrors = errors;
  return page;
}

export async function settle(page, ms = 250) {
  await page.evaluate(wait => new Promise(done => setTimeout(() => requestAnimationFrame(() => done()), wait)), ms);
}

const FILLER_WORDS = new Set(["settings", "setting", "options", "option", "manage", "open", "edit", "preferences", "menu", "more"]);

export function sameEntryKey(label) {
  const words = label.toLowerCase().replace(/[^\p{L}\p{N}@ ]+/gu, " ").split(/\s+/).filter(Boolean);
  const kept = words.filter(word => !FILLER_WORDS.has(word)).map(word => word.length > 3 ? word.replace(/s$/, "") : word);
  return kept.join(" ");
}

export function repeatedEntries(labels) {
  const seen = new Map();
  const repeats = [];
  for (const label of labels) {
    const key = sameEntryKey(label);
    if (!key) continue;
    if (seen.has(key)) repeats.push([seen.get(key), label]);
    else seen.set(key, label);
  }
  return repeats;
}

export async function openRustHangout(page) {
  await page.evaluate(async () => {
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.needs_rules = false;
    await selectServer(server.id);
    await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
  });
  await settle(page);
}

export async function menuEntries(page, menuId, open) {
  await page.evaluate(open);
  await settle(page, 300);
  return page.evaluate(id => {
    const menu = document.getElementById(id);
    if (!menu || menu.getClientRects().length === 0) return null;
    const shown = node => node.getClientRects().length > 0 && !node.closest(".hidden");
    return [...menu.querySelectorAll("button, [role=menuitem]")].filter(shown).map(node => (node.getAttribute("aria-label") || node.textContent).trim().replace(/\s+/g, " ")).filter(Boolean);
  }, menuId);
}

export async function joinVoiceRoom(page) {
  await page.evaluate(async () => {
    const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
    await selectChannel(voice);
    await toggleVoice(voice);
    await refreshCurrentServer();
    await showCallGrid();
    placeVoiceRoom();
  });
  await settle(page, 400);
}

export async function shownClocks(page) {
  return page.evaluate(() => {
    const CLOCK = /^\d{1,2}:\d{2}(:\d{2})?$/;
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest(".hidden");
    const leaves = [...document.querySelectorAll("body *")].filter(node => node.children.length === 0 && CLOCK.test(node.textContent.trim()) && shown(node));
    return leaves.map((node, index) => {
      node.dataset.clockProbe = String(index);
      return { probe: index, text: node.textContent.trim(), where: `${node.tagName.toLowerCase()}.${[...node.classList].join(".")}` };
    });
  });
}

export async function clockTexts(page) {
  return page.evaluate(() => Object.fromEntries([...document.querySelectorAll("[data-clock-probe]")].map(node => [node.dataset.clockProbe, node.isConnected ? node.textContent.trim() : null])));
}

export async function pickStates(page) {
  return page.evaluate(() => {
    const still = document.createElement("style");
    still.textContent = "*, *::before, *::after { transition: none !important; animation: none !important; }";
    document.head.appendChild(still);
    document.body.getBoundingClientRect();
    try {
      return pickStatesNow();
    } finally {
      still.remove();
    }
    function pickStatesNow() {
    const PICK_CLASSES = ["picked", "held", "checked"];
    const PICK_ATTRS = ["aria-pressed", "aria-checked"];
    const NAV_CLASSES = ["selected", "active", "on"];
    const STATE_CLASSES = [...PICK_CLASSES, ...NAV_CLASSES];
    const shown = node => node.getClientRects().length > 0 && !node.closest(".hidden");
    const pickOn = node => {
      for (const attr of PICK_ATTRS) if (node.hasAttribute(attr)) return node.getAttribute(attr) === "true";
      return PICK_CLASSES.some(name => node.classList.contains(name));
    };
    const navOn = node => node.getAttribute("aria-selected") === "true" || NAV_CLASSES.some(name => node.classList.contains(name));
    const baseClass = node => [...node.classList].filter(name => !STATE_CLASSES.includes(name)).sort().join(".");
    const paint = node => {
      const style = getComputedStyle(node);
      return { fill: `${style.backgroundColor} ${style.backgroundImage}`, ink: style.color, ring: `${style.borderTopWidth} ${style.borderTopColor} ${style.boxShadow}` };
    };
    const describe = node => (node.getAttribute("aria-label") || node.textContent || "").trim().replace(/\s+/g, " ").slice(0, 40);
    const interactive = node => node.matches("button, a[href], [role]:not([role=article]), input, select") || getComputedStyle(node).cursor === "pointer";
    const marked = [...document.querySelectorAll("body *")].filter(node => shown(node) && interactive(node) && (PICK_ATTRS.some(attr => node.hasAttribute(attr)) || STATE_CLASSES.some(name => node.classList.contains(name)) || node.hasAttribute("aria-selected")));
    const seen = new Set();
    const found = [];
    for (const node of marked) {
      const parent = node.parentElement;
      const kind = `${node.tagName}.${baseClass(node)}`;
      const key = `${baseClass(parent)}>${kind}`;
      if (!parent || seen.has(parent.dataset.pickProbe + key)) continue;
      parent.dataset.pickProbe ||= String(found.length) + "-" + Math.random().toString(36).slice(2, 7);
      seen.add(parent.dataset.pickProbe + key);
      const siblings = [...parent.children].filter(child => shown(child) && `${child.tagName}.${baseClass(child)}` === kind);
      if (siblings.length < 2) continue;
      const isPick = siblings.some(child => PICK_ATTRS.some(attr => child.hasAttribute(attr)) || PICK_CLASSES.some(name => child.classList.contains(name)));
      const on = siblings.filter(isPick ? pickOn : navOn);
      const off = siblings.filter(child => !(isPick ? pickOn : navOn)(child));
      if (!on.length || !off.length) continue;
      found.push({ group: key, kind: isPick ? "pick" : "nav", on: { label: describe(on[0]), ...paint(on[0]) }, off: { label: describe(off[0]), ...paint(off[0]) } });
    }
    return found;
    }
  });
}

export function lookAlikePicks(states) {
  return states.filter(({ kind, on, off }) => kind === "pick" ? on.fill === off.fill : on.fill === off.fill && on.ink === off.ink);
}

export const LONGEST = {
  displayName: "Maximiliana 🇮🇹 Wolfeschlegelsteinhausenberger-Fitzgerald",
  serverName: "The Extremely Long Named Community For Testing How Names Fit 🇮🇹 Everywhere In The Whole App Today",
  channelName: "an-extremely-long-channel-name-for-tight-places",
  roleName: "Extraordinarily Long Role Name For Layout Checks",
};

export async function giveEveryoneLongNames(page) {
  await page.evaluate(async longest => {
    const fill = (text, bytes) => {
      let out = text;
      while (new TextEncoder().encode(out).length > bytes) out = [...out].slice(0, -1).join("");
      return out;
    };
    const name = fill(longest.displayName, 60);
    for (const server of Object.values(mock.servers)) {
      for (const member of server.members || []) if (member.id !== "me") member.name = `${name} ${member.id}`;
      for (const channel of server.channels || []) if (!server.group) channel.name = fill(`${longest.channelName}-${channel.kind}`, 50);
      for (const role of server.roles || []) role.name = fill(`${longest.roleName} ${role.id}`, 50);
      if (!server.group) server.name = fill(longest.serverName, 100);
    }
    for (const [id, dm] of Object.entries(mock.dms)) dm.name = `${name} ${id}`;
    const friends = mockFriends();
    for (const person of [...friends.friends, ...friends.incoming, ...friends.outgoing]) person.name = `${name} ${person.id}`;
    await refreshServers();
    await selectServer(state.currentServer.id);
  }, LONGEST);
  await settle(page, 400);
}

export async function spillingText(page) {
  return page.evaluate(() => {
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest(".hidden, [aria-hidden=true]");
    const clipsX = node => { const style = getComputedStyle(node); return style.overflowX !== "visible" || style.contain.includes("paint"); };
    const visibleBox = (rect, node) => {
      let box = { left: rect.left, right: rect.right, top: rect.top, bottom: rect.bottom };
      for (let up = node; up && up !== document.documentElement; up = up.parentElement) {
        if (up !== node && !clipsX(up)) continue;
        if (up === node && !clipsX(up)) continue;
        const clip = up.getBoundingClientRect();
        box = { left: Math.max(box.left, clip.left), right: Math.min(box.right, clip.right), top: Math.max(box.top, clip.top), bottom: Math.min(box.bottom, clip.bottom) };
      }
      return box;
    };
    const ROW_SHARE_OF_SCREEN = 0.25;
    const sameRow = (holder, control) => {
      let shared = holder.parentElement;
      while (shared && !shared.contains(control)) shared = shared.parentElement;
      if (!shared) return false;
      const box = shared.getBoundingClientRect();
      return box.width * box.height < innerWidth * innerHeight * ROW_SHARE_OF_SCREEN;
    };
    const area = box => Math.max(0, box.right - box.left) * Math.max(0, box.bottom - box.top);
    const overlap = (a, b) => area({ left: Math.max(a.left, b.left), right: Math.min(a.right, b.right), top: Math.max(a.top, b.top), bottom: Math.min(a.bottom, b.bottom) });
    const controls = [...document.querySelectorAll("button, [role=button], input, select, textarea")].filter(shown).map(node => ({ node, box: visibleBox(node.getBoundingClientRect(), node) })).filter(item => area(item.box) > 0);
    const found = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: text => text.textContent.trim().length > 3 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT });
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      const holder = text.parentElement;
      if (!holder || !shown(holder) || holder.closest("svg, script, style, textarea, .ctx-title")) continue;
      const range = document.createRange();
      range.selectNodeContents(text);
      for (const rect of range.getClientRects()) {
        const box = visibleBox(rect, holder);
        if (area(box) < 4) continue;
        const topAt = (x, y) => document.elementFromPoint(x, y);
        const textOnTop = [0.1, 0.5, 0.9].some(f => {
          const x = box.left + (box.right - box.left) * f;
          const y = (box.top + box.bottom) / 2;
          const top = topAt(x, y);
          return top && (top === holder || holder.contains(top));
        });
        if (!textOnTop) continue;
        const hit = controls.find(control => {
          if (control.node.contains(holder) || holder.contains(control.node) || overlap(box, control.box) <= 6) return false;
          if (!sameRow(holder, control.node)) return false;
          const x = (Math.max(box.left, control.box.left) + Math.min(box.right, control.box.right)) / 2;
          const y = (Math.max(box.top, control.box.top) + Math.min(box.bottom, control.box.bottom)) / 2;
          const top = topAt(x, y);
          return Boolean(top && (top === control.node || control.node.contains(top)));
        });
        if (hit) found.push({ text: text.textContent.trim().slice(0, 50), under: (hit.node.getAttribute("aria-label") || hit.node.textContent || hit.node.id || hit.node.className).trim().slice(0, 30), at: holder.className || holder.tagName });
        const offPage = box.right > innerWidth + 1 || box.left < -1;
        if (offPage) found.push({ text: text.textContent.trim().slice(0, 50), under: "screen edge", at: holder.className || holder.tagName });
      }
    }
    return found;
  });
}

export async function voicePanelControls(page) {
  return page.evaluate(() => {
    const offered = node => !node.closest(".hidden, [hidden]");
    return [...document.querySelectorAll("#voice-panel button[id]")].filter(offered).map(node => node.id);
  });
}

export async function phoneRoomReaches(page) {
  return page.evaluate(async () => {
    openSheet("pt-voice-open");
    await new Promise(done => setTimeout(done, 300));
    syncRoomKeys();
    const shown = node => node.getClientRects().length > 0 || !node.closest(".hidden") && !node.classList.contains("hidden");
    toggleRoomMore(true);
    const live = node => !node.classList.contains("hidden") && !node.closest(".hidden, .gone, [hidden]");
    const keys = [...document.querySelectorAll("[data-room-key]")].filter(live).map(node => node.dataset.roomKey);
    const rows = [...document.querySelectorAll("[data-room-menu]")].filter(live).map(node => node.dataset.roomMenu);
    const offered = [...new Set([...keys, ...rows])];
    toggleRoomMore(false);
    const reached = new Set();
    const click = HTMLElement.prototype.click;
    HTMLElement.prototype.click = function () { if (this.id) reached.add(this.id); };
    try {
      for (const id of offered) if (id !== "leave" && id !== "more") pressRoomKey(id);
    } finally {
      HTMLElement.prototype.click = click;
    }
    return { offered, reached: [...reached] };
  });
}
