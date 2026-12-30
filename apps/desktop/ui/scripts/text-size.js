const TEXT_SCALE = { bodyPx: 17, most: 2, bigFrom: 1.25, probePx: 20 };

const TEXT_SIZE_CHANGED = "commy-text-size";

let textScaleHeld = null;

function clampTextScale(scale) {
  return Number.isFinite(scale) ? Math.min(TEXT_SCALE.most, Math.max(1, scale)) : 1;
}

function iosTextScale(bodyPx) {
  return clampTextScale(Number(bodyPx) / TEXT_SCALE.bodyPx);
}

function textScaleLook(shown) {
  const scale = Number.isFinite(shown) ? Math.max(0.5, Math.round(shown * 100) / 100) : 1;
  return { scale, big: scale >= TEXT_SCALE.bigFrom };
}

function buildTextProbe() {
  const probe = document.createElement("div");
  probe.setAttribute("aria-hidden", "true");
  probe.style.cssText = "position: fixed; top: 0; left: 0; width: 1px; overflow: hidden; visibility: hidden; pointer-events: none;";
  const system = document.createElement("div");
  system.style.cssText = "font: -apple-system-body; height: 1em; -webkit-text-size-adjust: 100%; text-size-adjust: 100%;";
  const shown = document.createElement("div");
  shown.style.cssText = `font-size: ${TEXT_SCALE.probePx}px; line-height: ${TEXT_SCALE.probePx}px;`;
  shown.textContent = "A";
  probe.append(system, shown);
  document.body.appendChild(probe);
  return { probe, system, shown };
}

function followTextSize({ system, shown }) {
  const root = document.documentElement;
  const wanted = textScaleHeld || (CSS.supports("font", "-apple-system-body") ? iosTextScale(parseFloat(getComputedStyle(system).fontSize)) : 1);
  root.style.setProperty("--text-size-adjust", `${Math.round(wanted * 100)}%`);
  const { scale, big } = textScaleLook(shown.getBoundingClientRect().height / TEXT_SCALE.probePx);
  root.style.setProperty("--text-scale", String(scale));
  if (big) root.dataset.text = "big";
  else delete root.dataset.text;
  window.dispatchEvent(new Event(TEXT_SIZE_CHANGED));
}

function wireTextSize() {
  if (!document.body.classList.contains("mobile-app")) return;
  const parts = buildTextProbe();
  followTextSize(parts);
  new ResizeObserver(() => followTextSize(parts)).observe(parts.probe);
  document.addEventListener("visibilitychange", () => followTextSize(parts));
  window.holdTextScale = scale => {
    textScaleHeld = scale;
    followTextSize(parts);
  };
}

function longestThatFits(words, room, widthOf) {
  return words.find(each => widthOf(each) <= room) || words.at(-1);
}

function placeholderThatFits(field, words) {
  const style = getComputedStyle(field);
  const room = field.clientWidth - (parseFloat(style.paddingLeft) || 0) - (parseFloat(style.paddingRight) || 0);
  if (room <= 0) return words[0];
  const ruler = document.createElement("canvas").getContext("2d");
  ruler.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  return longestThatFits(words, room, each => ruler.measureText(each).width + 2);
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { TEXT_SCALE, iosTextScale, textScaleLook, longestThatFits };
}
