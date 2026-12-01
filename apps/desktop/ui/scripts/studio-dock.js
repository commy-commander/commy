const STUDIO_DOCK_BARS = 12;
const STUDIO_DOCK_LINES = {
  get afk() { return [t("ui.dock.afk"), t("ui.dock.afk.sub")]; },
  get deafened() { return [t("ui.dock.deafened"), t("ui.dock.deafened.sub")]; },
  get muted() { return [t("ui.dock.muted"), t("ui.dock.muted.sub")]; },
};

const STUDIO_DOCK_QUALITY = {
  get good() { return [t("ui.good-connection"), t("ui.voice-is-clear")]; },
  get ok() { return [t("ui.fair-connection"), t("ui.voice-may-break-up")]; },
  get bad() { return [t("ui.poor-connection"), t("ui.voice-is-breaking-up")]; },
};

const STUDIO_DOCK_SIGNAL_BARS = [
  "M40,184a8,8,0,0,0-8,8v8a8,8,0,0,0,16,0v-8A8,8,0,0,0,40,184Z",
  "M80,144a8,8,0,0,0-8,8v48a8,8,0,0,0,16,0V152A8,8,0,0,0,80,144Z",
  "M120,104a8,8,0,0,0-8,8v88a8,8,0,0,0,16,0V112A8,8,0,0,0,120,104Z",
  "M168,72V200a8,8,0,0,1-16,0V72a8,8,0,0,1,16,0Z",
  "M200,24a8,8,0,0,0-8,8V200a8,8,0,0,0,16,0V32A8,8,0,0,0,200,24Z",
];
const STUDIO_DOCK_SIGNAL_LIT = { good: 5, ok: 3, bad: 1 };

function studioDockSignalMarkup() {
  const bars = STUDIO_DOCK_SIGNAL_BARS.map(d => `<path d="${d}"/>`).join("");
  return `<svg class="i ai vp-bars" viewBox="0 0 256 256" fill="currentColor" aria-hidden="true" focusable="false">${bars}</svg>`;
}

function studioDockSignal(doc, size) {
  const holder = doc.createElement("template");
  holder.innerHTML = studioDockSignalMarkup();
  const svg = holder.content.firstElementChild;
  svg.setAttribute("width", size);
  svg.setAttribute("height", size);
  svg.style.width = `${size}px`;
  svg.style.height = `${size}px`;
  return svg;
}

function studioDockQuality(quality) {
  const words = STUDIO_DOCK_QUALITY[quality] || STUDIO_DOCK_QUALITY.good;
  return { line: words[0], sub: words[1] };
}

function studioDockWords({ status, where, muted, deafened, afk }) {
  const state = afk ? "afk" : deafened ? "deafened" : muted ? "muted" : "live";
  const lines = STUDIO_DOCK_LINES[state] || [status || "", where || ""];
  return { state, line: lines[0], sub: lines[1] };
}

function studioDockDesk(doc) {
  const root = doc.documentElement;
  return root.dataset.look === "studio" && root.dataset.fit !== "slim";
}

function studioDockKey(doc, id, cls, title, icon, makeIcon) {
  const key = doc.createElement("button");
  key.type = "button";
  key.id = id;
  key.className = cls;
  key.title = title;
  key.setAttribute("aria-label", title);
  const art = makeIcon ? makeIcon(icon, 18) : null;
  if (art) key.appendChild(art);
  return key;
}

function mountStudioDock(doc, makeIcon) {
  if (doc.documentElement.dataset.look !== "studio") return null;
  const panel = doc.getElementById("voice-panel");
  const row = panel ? panel.querySelector(".vp-voice") : null;
  if (!row) return null;
  const present = row.querySelector(".vp-invite");
  if (present) return present;
  const hand = studioDockKey(doc, "vp-hand-key", "icon-btn vp-hand-key hidden", t("ui.raise-hand"), "hand", makeIcon);
  hand.setAttribute("aria-pressed", "false");
  const invite = studioDockKey(doc, "vp-invite", "icon-btn vp-invite hidden", t("ui.invite"), "user-plus", makeIcon);
  const meter = doc.createElement("span");
  meter.className = "vp-meter";
  meter.setAttribute("aria-hidden", "true");
  for (let i = 0; i < STUDIO_DOCK_BARS; i += 1) meter.appendChild(doc.createElement("i"));
  row.prepend(hand);
  row.append(invite, meter);
  const camera = row.querySelector("#vp-camera-split");
  if (camera) camera.after(studioDockKey(doc, "vp-more", "icon-btn vp-more", t("ui.more"), "ellipsis", makeIcon));
  const actions = panel.querySelector(".vp-actions");
  if (actions) actions.appendChild(studioDockKey(doc, "vp-room-key", "vp-activities vp-room-key hidden", t("ui.open-the-room"), "maximize-2", makeIcon));
  return invite;
}

function studioDockSound(doc, heard) {
  const panel = doc.getElementById("voice-panel");
  if (!panel) return false;
  panel.classList.toggle("has-sound", Boolean(heard));
  return true;
}

if (typeof document !== "undefined") {
  mountStudioDock(document, typeof studioIconNode === "undefined" ? null : (name, size) => studioIconNode(name, size, false));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { STUDIO_DOCK_SIGNAL_BARS, STUDIO_DOCK_SIGNAL_LIT, studioDockSignalMarkup, studioDockSignal, STUDIO_DOCK_BARS, STUDIO_DOCK_LINES, STUDIO_DOCK_QUALITY, studioDockQuality, studioDockWords, studioDockDesk, mountStudioDock, studioDockSound };
}
