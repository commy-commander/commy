export const PIXEL_TOLERANCE = 24;
export const CHANGED_SHARE = 0.002;
export const BLEND_DISTANCE = 10;
export const BLEND_SHARE = 0.8;
export const LOW_CONTRAST = 3;

export async function pixelPage(browser) {
  const context = await browser.newContext({ viewport: { width: 200, height: 200 } });
  const page = await context.newPage();
  await page.setContent("<canvas></canvas>");
  await page.evaluate(() => {
    window.decode = async base64 => {
      const image = new Image();
      image.src = `data:image/png;base64,${base64}`;
      await image.decode();
      const canvas = new OffscreenCanvas(image.width, image.height);
      const draw = canvas.getContext("2d", { willReadFrequently: true });
      draw.drawImage(image, 0, 0);
      return { width: image.width, height: image.height, data: draw.getImageData(0, 0, image.width, image.height).data };
    };
    window.encode = async (width, height, data) => {
      const canvas = new OffscreenCanvas(width, height);
      canvas.getContext("2d").putImageData(new ImageData(data, width, height), 0, 0);
      const blob = await canvas.convertToBlob({ type: "image/png" });
      const bytes = new Uint8Array(await blob.arrayBuffer());
      let text = "";
      for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
      return btoa(text);
    };
  });
  return page;
}

export async function compareShots(pixels, current, baseline) {
  return pixels.evaluate(async ({ current, baseline, tolerance }) => {
    const now = await decode(current);
    const before = await decode(baseline);
    if (now.width !== before.width || now.height !== before.height) return { share: 1, sizeChanged: true, diff: null };
    const out = new Uint8ClampedArray(now.data.length);
    let changed = 0;
    for (let i = 0; i < now.data.length; i += 4) {
      const distance = Math.hypot(now.data[i] - before.data[i], now.data[i + 1] - before.data[i + 1], now.data[i + 2] - before.data[i + 2]);
      const grey = (now.data[i] + now.data[i + 1] + now.data[i + 2]) / 3;
      if (distance > tolerance) {
        changed++;
        out.set([255, 40, 90, 255], i);
      } else {
        out.set([grey * 0.35, grey * 0.35, grey * 0.35, 255], i);
      }
    }
    const share = changed / (now.width * now.height);
    return { share, sizeChanged: false, diff: changed ? await encode(now.width, now.height, out) : null };
  }, { current: current.toString("base64"), baseline: baseline.toString("base64"), tolerance: PIXEL_TOLERANCE });
}

export async function blendingLayers(pixels, shot, list) {
  if (!list.length) return [];
  return pixels.evaluate(async ({ shot, list, limit, share }) => {
    const image = await decode(shot);
    const at = (x, y) => {
      const px = Math.round(Math.min(Math.max(x, 0), image.width - 1)), py = Math.round(Math.min(Math.max(y, 0), image.height - 1));
      const i = (py * image.width + px) * 4;
      return [image.data[i], image.data[i + 1], image.data[i + 2]];
    };
    const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    const found = [];
    for (const layer of list) {
      for (const side of layer.sides) {
        const horizontal = side === "top" || side === "bottom";
        const edge = side === "top" ? layer.top : side === "bottom" ? layer.bottom : side === "left" ? layer.left : layer.right;
        const inward = side === "top" || side === "left" ? 1 : -1;
        const from = horizontal ? layer.left + 12 : layer.top + 12;
        const to = horizontal ? layer.right - 12 : layer.bottom - 12;
        if (to - from < 24) continue;
        let flat = 0, samples = 0;
        for (let along = from; along <= to; along += 6) {
          const point = offset => horizontal ? at(along, edge + inward * offset) : at(edge + inward * offset, along);
          const inside = point(6), outside = point(-6);
          const line = [point(0), point(1), point(-1)];
          const marked = line.some(color => distance(color, inside) > limit && distance(color, outside) > limit);
          samples++;
          if (!marked && distance(inside, outside) <= limit) flat++;
        }
        if (!samples || flat / samples < share) continue;
        let framed = 0;
        for (let along = from; along <= to; along += 6) {
          const point = offset => horizontal ? at(along, edge + inward * offset) : at(edge + inward * offset, along);
          const start = point(1);
          for (let depth = 2; depth <= 16; depth++) {
            if (distance(point(depth), start) > limit) { framed++; break; }
          }
        }
        if (framed / samples >= share) continue;
        const ground = horizontal ? at((from + to) / 2, edge - inward * 6) : at(edge - inward * 6, (from + to) / 2);
        let busy = 0, seen = 0;
        for (let along = from; along <= to; along += 3) {
          for (let depth = 4; depth <= 40; depth += 3) {
            const color = horizontal ? at(along, edge - inward * depth) : at(edge - inward * depth, along);
            seen++;
            if (distance(color, ground) > 60) busy++;
          }
        }
        if (busy / seen >= 0.01) found.push({ kind: "layer-blend", what: `the ${side} edge of ${layer.name} has no visible edge against the content next to it` });
      }
    }
    return found;
  }, { shot: shot.toString("base64"), list, limit: BLEND_DISTANCE, share: BLEND_SHARE });
}

const EMOJI_ONLY = /^(?:\p{Emoji_Presentation}|\p{Emoji}\uFE0F|\p{Emoji_Modifier}|[\u200D\u20E3\s])+$/u;

export const isPicture = text => EMOJI_ONLY.test(text);

export async function faintTexts(pixels, shot, everyText) {
  const texts = everyText.filter(({ text }) => !isPicture(text));
  if (!texts.length) return [];
  return pixels.evaluate(async ({ shot, texts, floor }) => {
    const image = await decode(shot);
    const lum = ([r, g, b]) => {
      const lin = value => { const c = value / 255; return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
      return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    };
    const ratio = (a, b) => { const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x); return (hi + 0.05) / (lo + 0.05); };
    const found = [];
    for (const text of texts) {
      const counts = new Map();
      const colors = [];
      const x0 = Math.max(0, Math.floor(text.left)), x1 = Math.min(image.width - 1, Math.ceil(text.right));
      const y0 = Math.max(0, Math.floor(text.top)), y1 = Math.min(image.height - 1, Math.ceil(text.bottom));
      for (let y = y0; y <= y1; y++) {
        for (let x = x0; x <= x1; x++) {
          const i = (y * image.width + x) * 4;
          const color = [image.data[i], image.data[i + 1], image.data[i + 2]];
          colors.push(color);
          const key = color.map(value => value >> 3).join(",");
          const entry = counts.get(key) || { n: 0, color };
          entry.n++;
          counts.set(key, entry);
        }
      }
      if (colors.length < 20) continue;
      const ground = [...counts.values()].sort((a, b) => b.n - a.n)[0].color;
      const contrasts = colors.map(color => ratio(color, ground)).sort((a, b) => a - b);
      const contrast = contrasts[Math.floor(contrasts.length * 0.98)];
      if (contrast < floor) found.push({ kind: "faint-text", what: `"${text.text}" on ${text.layer} has contrast ${contrast.toFixed(2)} (needs ${floor})` });
    }
    return found;
  }, { shot: shot.toString("base64"), texts, floor: LOW_CONTRAST });
}
