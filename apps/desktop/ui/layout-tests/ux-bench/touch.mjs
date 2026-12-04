export async function screenSignature(page) {
  return page.evaluate(() => {
    const parts = [location.hash, String(window.__uxActivity.length), document.activeElement ? document.activeElement.tagName + document.activeElement.id : ""];
    for (const node of document.querySelectorAll("body *")) {
      if (node.closest("svg") || node.getClientRects().length === 0) continue;
      const style = getComputedStyle(node);
      if (style.visibility === "hidden") continue;
      if (/\b(clock|timer|elapsed|since|live-time|vr-time)\b/i.test(node.className && node.className.baseVal === undefined ? node.className : "")) continue;
      const own = [...node.childNodes].filter(child => child.nodeType === 3).map(child => child.textContent.trim()).join(" ").replace(/\d{1,2}:\d{2}(:\d{2})?/g, "#");
      parts.push(`${node.tagName}.${node.className && node.className.baseVal === undefined ? node.className : ""}|${own}|${node.value || ""}|${node.getAttribute("aria-pressed") || ""}${node.getAttribute("aria-selected") || ""}${node.getAttribute("aria-checked") || ""}${node.checked ? "x" : ""}`);
    }
    return parts.join("\n");
  });
}

export async function centerOf(locator) {
  await locator.scrollIntoViewIfNeeded();
  const box = await locator.boundingBox();
  if (!box) throw new Error("nothing to tap: the control has no box");
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

export async function tapAt(page, layout, point, press = "tap") {
  if (press === "long" && layout.touch && page.uxEngine === "chromium") {
    const cdp = await page.context().newCDPSession(page);
    const at = [{ x: point.x, y: point.y, id: 1 }];
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at });
    await page.waitForTimeout(800);
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await cdp.detach();
  } else if (press === "long") await page.mouse.click(point.x, point.y, { button: "right" });
  else if (layout.touch) await page.touchscreen.tap(point.x, point.y);
  else await page.mouse.click(point.x, point.y);
}

export async function touchDrag(page, from, to, holdMs = 600, moves = 12) {
  const cdp = await page.context().newCDPSession(page);
  const point = (x, y) => [{ x: Math.round(x), y: Math.round(y), id: 1 }];
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: point(from.x, from.y) });
  await page.waitForTimeout(holdMs);
  for (let n = 1; n <= moves; n++) {
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: point(from.x + (to.x - from.x) * n / moves, from.y + (to.y - from.y) * n / moves) });
    await page.waitForTimeout(40);
  }
  await page.waitForTimeout(200);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await cdp.detach();
}

export async function realTap(page, layout, locator, label, press = "tap") {
  const found = [];
  const center = await centerOf(locator);
  const intended = await locator.evaluate((node, { x, y }) => {
    const hit = document.elementFromPoint(x, y);
    const name = item => item ? (item.getAttribute("aria-label") || item.title || item.textContent || item.id || item.tagName).trim().replace(/\s+/g, " ").slice(0, 40) : "nothing";
    if (hit && node.contains(hit)) return { ok: true, hit: name(hit), x, y };
    const r = node.getBoundingClientRect();
    const spots = [];
    for (let i = 1; i < 8; i++) for (let j = 1; j < 8; j++) spots.push({ x: r.left + r.width * i / 8, y: r.top + r.height * j / 8 });
    spots.sort((a, b) => Math.hypot(a.x - x, a.y - y) - Math.hypot(b.x - x, b.y - y));
    const open = spots.find(spot => spot.x >= 0 && spot.y >= 0 && spot.x < innerWidth && spot.y < innerHeight && node.contains(document.elementFromPoint(spot.x, spot.y)));
    return open ? { ok: true, hit: name(hit), x: open.x, y: open.y } : { ok: false, hit: name(hit), x, y };
  }, center);
  const point = { x: intended.x, y: intended.y };
  if (!intended.ok) found.push({ kind: "wrong-target", what: `tapping "${label}" lands on "${intended.hit}"` });
  const before = await screenSignature(page);
  await tapAt(page, layout, point, press);
  await page.waitForTimeout(450);
  const after = await screenSignature(page);
  if (before === after) found.push({ kind: "dead-tap", what: `${press === "long" ? "pressing and holding" : "tapping"} "${label}" changed nothing on screen` });
  return found;
}

async function drag(page, cdp, x, y, distance) {
  const steps = 12;
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
  for (let i = 1; i <= steps; i++) {
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + distance * i / steps }] });
    await page.waitForTimeout(16);
  }
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}

export async function swipeConflicts(page, layout) {
  if (!layout.touch || page.uxEngine !== "chromium") return [];
  const lists = await page.evaluate(() => {
    const out = [];
    for (const node of document.querySelectorAll("body *")) {
      const style = getComputedStyle(node);
      if (!/(auto|scroll)/.test(style.overflowY) || node.scrollHeight - node.clientHeight < 80) continue;
      if (node.getClientRects().length === 0 || node.closest(".hidden")) continue;
      const r = node.getBoundingClientRect();
      if (r.height < 160 || r.width < 120 || r.bottom < 0 || r.top > innerHeight) continue;
      const x = r.left + r.width / 2;
      const y = Math.min(r.bottom, innerHeight) - Math.min(r.height, innerHeight - Math.max(r.top, 0)) * 0.25;
      const hit = document.elementFromPoint(x, y);
      if (!hit || !node.contains(hit)) continue;

      if (!node.id) node.id = `ux-scroll-${out.length}`;
      const down = node.scrollTop > (node.scrollHeight - node.clientHeight) / 2;
      const y2 = down ? Math.max(r.top, 0) + Math.min(r.height, innerHeight - Math.max(r.top, 0)) * 0.25 : y;
      const start = document.elementFromPoint(x, y2);
      if (!start || !node.contains(start)) continue;
      out.push({ id: node.id, x, y: y2, distance: (down ? 1 : -1) * Math.min(220, r.height * 0.45), name: node.id.startsWith("ux-scroll") ? `.${[...node.classList].slice(0, 2).join(".")}` : `#${node.id}` });
    }
    return out;
  });
  const found = [];
  const cdp = await page.context().newCDPSession(page);
  for (const list of lists) {
    const before = await page.evaluate(id => {
      const node = document.getElementById(id);
      window.__uxClicks = 0;
      window.__uxCount = () => window.__uxClicks++;
      document.addEventListener("click", window.__uxCount, true);
      return { top: node.scrollTop, sign: document.body.innerText.length };
    }, list.id);
    await drag(page, cdp, list.x, list.y, list.distance);
    await page.waitForTimeout(300);
    const after = await page.evaluate(id => {
      document.removeEventListener("click", window.__uxCount, true);
      const node = document.getElementById(id);
      return { top: node ? node.scrollTop : null, clicks: window.__uxClicks };
    }, list.id);
    if (after.top === null) found.push({ kind: "swipe-tap", what: `a swipe on ${list.name} left the screen` });
    else if (Math.abs(after.top - before.top) < 8) found.push({ kind: "swipe-stuck", what: `a swipe on ${list.name} did not scroll it` });
    if (after.clicks > 0) found.push({ kind: "swipe-tap", what: `a swipe on ${list.name} also tapped what the finger started on` });
    await page.evaluate(({ id, top }) => { const node = document.getElementById(id); if (node) node.scrollTop = top; }, { id: list.id, top: before.top });
  }
  await cdp.detach();
  return found;
}
