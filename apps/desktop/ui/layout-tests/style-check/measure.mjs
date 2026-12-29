export function parseColor(text) {
  if (!text) return null;
  const value = String(text).trim().toLowerCase();
  if (value === "transparent") return { r: 0, g: 0, b: 0, a: 0 };
  const hex = value.match(/^#([0-9a-f]{3,8})$/);
  if (hex) {
    const digits = hex[1];
    const full = digits.length <= 4 ? [...digits].map(d => d + d).join("") : digits;
    if (full.length !== 6 && full.length !== 8) return null;
    const part = i => parseInt(full.slice(i, i + 2), 16);
    return { r: part(0), g: part(2), b: part(4), a: full.length === 8 ? part(6) / 255 : 1 };
  }
  const call = value.match(/^([a-z]+)\((.*)\)$/s);
  if (!call) return null;
  const [, name, inner] = call;
  const [main, slash] = inner.split("/");
  const parts = main.replace(/,/g, " ").trim().split(/\s+/);
  const alphaOf = raw => raw === undefined ? 1 : raw.trim().endsWith("%") ? parseFloat(raw) / 100 : parseFloat(raw);
  const channel = (raw, scale) => raw.endsWith("%") ? parseFloat(raw) / 100 * scale : parseFloat(raw);
  if (name === "rgb" || name === "rgba") {
    const alpha = slash !== undefined ? alphaOf(slash) : parts[3] !== undefined ? alphaOf(parts[3]) : 1;
    return { r: channel(parts[0], 255), g: channel(parts[1], 255), b: channel(parts[2], 255), a: alpha };
  }
  if (name === "color" && parts[0] === "srgb") {
    return { r: channel(parts[1], 1) * 255, g: channel(parts[2], 1) * 255, b: channel(parts[3], 1) * 255, a: alphaOf(slash) };
  }
  if (name === "oklab" || name === "oklch") {
    const l = channel(parts[0], 1);
    let a = channel(parts[1], 0.4), b = channel(parts[2], 0.4);
    if (name === "oklch") {
      const chroma = a, hue = parseFloat(parts[2]) * Math.PI / 180;
      a = chroma * Math.cos(hue);
      b = chroma * Math.sin(hue);
    }
    return { ...oklabToRgb(l, a, b), a: alphaOf(slash) };
  }
  return null;
}

export function oklabToRgb(l, a, b) {
  const l_ = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m_ = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s_ = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const linear = [
    4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_,
    -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_,
    -0.0041960863 * l_ - 0.7034186147 * m_ + 1.707614701 * s_,
  ];
  const encode = c => {
    const v = Math.min(1, Math.max(0, c));
    return 255 * (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055);
  };
  return { r: encode(linear[0]), g: encode(linear[1]), b: encode(linear[2]) };
}

export function over(top, bottom) {
  const a = top.a + bottom.a * (1 - top.a);
  if (a === 0) return { r: 0, g: 0, b: 0, a: 0 };
  const mix = key => (top[key] * top.a + bottom[key] * bottom.a * (1 - top.a)) / a;
  return { r: mix("r"), g: mix("g"), b: mix("b"), a };
}

export function middleOf(colours) {
  const sum = colours.reduce((total, c) => ({ r: total.r + c.r, g: total.g + c.g, b: total.b + c.b, a: total.a + c.a }), { r: 0, g: 0, b: 0, a: 0 });
  return { r: sum.r / colours.length, g: sum.g / colours.length, b: sum.b / colours.length, a: sum.a / colours.length };
}

export function luminance({ r, g, b }) {
  const linear = c => {
    const v = c / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

export function contrastRatio(one, two) {
  const [light, dark] = [luminance(one), luminance(two)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

export function hsl({ r, g, b }) {
  const [rn, gn, bn] = [r / 255, g / 255, b / 255];
  const max = Math.max(rn, gn, bn), min = Math.min(rn, gn, bn);
  const lightness = (max + min) / 2;
  if (max === min) return { h: 0, s: 0, l: lightness };
  const d = max - min;
  const s = lightness > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === rn ? (gn - bn) / d + (gn < bn ? 6 : 0) : max === gn ? (bn - rn) / d + 2 : (rn - gn) / d + 4;
  return { h: h * 60, s, l: lightness };
}

export function isAmber(colour, limits) {
  if (!colour || colour.a === 0) return false;
  const { h, s, l } = hsl(colour);
  return h >= limits.hueFrom && h <= limits.hueTo && s >= limits.minSaturation && l >= limits.minLightness && l <= limits.maxLightness;
}

export function coloursIn(text) {
  return String(text).match(/#[0-9a-fA-F]{3,8}\b|(?:rgba?|oklab|oklch|color)\([^()]*\)/g) || [];
}

export function minimumContrast(ink, layers, ground) {
  const stacks = [[ground]];
  for (const layer of layers) {
    const options = layer.length ? layer : [{ r: 0, g: 0, b: 0, a: 0 }];
    const next = [];
    for (const stack of stacks) for (const option of options) next.push([...stack, option]);
    stacks.splice(0, stacks.length, ...next.slice(0, 16));
  }
  let worst = Infinity;
  for (const stack of stacks) {
    const behind = stack.reduce((below, layer) => over(layer, below));
    worst = Math.min(worst, contrastRatio(over(ink, behind), behind));
  }
  return worst;
}

export function largeText(sizePx, weight, limits) {
  return sizePx >= limits.largeSize || (weight >= 700 && sizePx >= limits.largeBoldSize);
}

export function tightRows(boxes, tightGap) {
  const sorted = [...boxes].sort((a, b) => a.top - b.top || a.left - b.left);
  const rows = [];
  for (const box of sorted) {
    const middle = box.top + box.height / 2;
    const row = rows.find(r => Math.abs(r.middle - middle) <= 6 && Math.abs(r.height - box.height) <= 10);
    if (row) row.boxes.push(box);
    else rows.push({ middle, height: box.height, boxes: [box] });
  }
  const runs = [];
  for (const row of rows) {
    const line = row.boxes.sort((a, b) => a.left - b.left);
    let run = [line[0]];
    for (let i = 1; i < line.length; i++) {
      const gap = line[i].left - (line[i - 1].left + line[i - 1].width);
      if (gap <= tightGap && gap > -2) run.push(line[i]);
      else {
        runs.push(run);
        run = [line[i]];
      }
    }
    runs.push(run);
  }
  return { rows: rows.length, runs };
}

export function desktopWordsIn(text) {
  const found = String(text).match(/\b(right[- ]?click|double[- ]?click|click|hover over|hover|mouse pointer|press enter|ctrl\s*\+|cmd\s*\+)|⌘/i);
  return found ? found[0] : null;
}

export function networkWordsIn(text) {
  const found = String(text).match(/\b(iroh|p2p|peer[- ]to[- ]peer|quic|relay(?:s|ed)?|ip address|hostname|port \d+)\b|\b\d{1,3}(\.\d{1,3}){3}\b/i);
  return found ? found[0] : null;
}

export function isRelayWord(word) {
  return /^relay/i.test(String(word));
}

export function revealedBy(selector, states) {
  const pattern = new RegExp(`:(${states.join("|")})(?![\\w-])`, "g");
  if (!pattern.test(selector)) return null;
  const stripped = selector.replace(pattern, "").replace(/::?(before|after|placeholder|marker|selection|backdrop)\b/g, "").trim();
  return stripped && !/[>+~]$/.test(stripped) ? stripped : null;
}

export function revealsSomething(style) {
  const opacity = style.opacity === "" ? null : parseFloat(style.opacity);
  return (opacity !== null && opacity > 0.2)
    || style.visibility === "visible"
    || (style.display !== "" && style.display !== "none")
    || style.pointerEvents === "auto";
}

export const IN_PAGE_HELPERS = [parseColor, oklabToRgb, over, middleOf, luminance, contrastRatio, hsl, isAmber, coloursIn, minimumContrast, largeText, tightRows, desktopWordsIn, networkWordsIn, isRelayWord, revealedBy, revealsSomething];
