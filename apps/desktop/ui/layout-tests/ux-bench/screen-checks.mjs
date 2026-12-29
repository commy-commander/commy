import { spillingText } from "../sweep.mjs";

export const TINY_TAP = 24;
export const SMALLEST_TAP = 32;
export const NEIGHBOUR_GAP = 4;

function inPage(page, fn, arg) {
  return page.evaluate(fn, arg);
}

export async function controlsOverlap(page) {
  return inPage(page, () => {
    const CONTROLS = "button, [role=button], [role=tab], [role=switch], [role=menuitem], a[href], input:not([type=hidden]), textarea, select";
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest(".hidden, [aria-hidden=true]");
    const nameOf = node => (node.getAttribute("aria-label") || node.title || node.placeholder || node.textContent || node.id || node.className || node.tagName).trim().replace(/\s+/g, " ").slice(0, 40);
    const onTop = node => {
      const r = node.getBoundingClientRect();
      const points = [[0.5, 0.5], [0.2, 0.2], [0.8, 0.2], [0.2, 0.8], [0.8, 0.8]];
      return points.some(([fx, fy]) => {
        const x = r.left + r.width * fx, y = r.top + r.height * fy;
        if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) return false;
        const hit = document.elementFromPoint(x, y);
        return hit && node.contains(hit);
      });
    };
    const pointer = node => getComputedStyle(node).cursor === "pointer" && !(node.parentElement && getComputedStyle(node.parentElement).cursor === "pointer");
    const tappable = [...new Set([...document.querySelectorAll(CONTROLS), ...[...document.querySelectorAll("body *")].filter(pointer)])];
    const controls = tappable.filter(shown).filter(node => !node.parentElement.closest(CONTROLS)).filter(onTop);
    const small = (a, b) => {
      let shared = a.parentElement;
      while (shared && !shared.contains(b)) shared = shared.parentElement;
      if (!shared) return false;
      const box = shared.getBoundingClientRect();
      return box.width * box.height < innerWidth * innerHeight * 0.25;
    };
    const cutAtListEdge = node => {
      for (let box = node.parentElement; box && box !== document.body; box = box.parentElement) {
        const style = getComputedStyle(box);
        const rows = /(auto|scroll)/.test(style.overflowY) && box.scrollHeight > box.clientHeight;
        const across = /(auto|scroll)/.test(style.overflowX) && box.scrollWidth > box.clientWidth;
        if (!rows && !across) continue;
        const r = node.getBoundingClientRect(), edge = box.getBoundingClientRect();
        return (rows && (r.top < edge.top - 1 || r.bottom > edge.bottom + 1)) || (across && (r.left < edge.left - 1 || r.right > edge.right + 1));
      }
      return false;
    };
    const found = [];
    const pieces = controls.map(node => [...node.getClientRects()].filter(r => r.width > 0 && r.height > 0));
    for (let i = 0; i < controls.length; i++) {
      for (let j = i + 1; j < controls.length; j++) {
        if (controls[i].contains(controls[j]) || controls[j].contains(controls[i])) continue;
        if (cutAtListEdge(controls[i]) || cutAtListEdge(controls[j])) continue;
        let hit = null;
        for (const a of pieces[i]) {
          for (const b of pieces[j]) {
            const left = Math.max(a.left, b.left), right = Math.min(a.right, b.right), top = Math.max(a.top, b.top), bottom = Math.min(a.bottom, b.bottom);
            if (right - left < 3 || bottom - top < 3) continue;
            if (right <= 0 || bottom <= 0 || left >= innerWidth || top >= innerHeight) continue;
            hit = { left, right, top, bottom };
          }
        }
        if (!hit || !small(controls[i], controls[j])) continue;
        const top_ = document.elementFromPoint((hit.left + hit.right) / 2, (hit.top + hit.bottom) / 2);
        if (!top_ || !(controls[i].contains(top_) || controls[j].contains(top_))) continue;
        found.push({ kind: "overlap", what: `"${nameOf(controls[i])}" and "${nameOf(controls[j])}" overlap by ${Math.round(hit.right - hit.left)}x${Math.round(hit.bottom - hit.top)} px` });
      }
    }
    return found;
  });
}

export async function textOnEdges(page) {
  return inPage(page, () => {
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest(".hidden, [aria-hidden=true]");
    const framed = node => {
      const style = getComputedStyle(node);
      const border = parseFloat(style.borderTopWidth) > 0 && !/rgba\(\d+, \d+, \d+, 0\)|transparent/.test(style.borderTopColor);
      const ring = style.boxShadow !== "none" && /inset/.test(style.boxShadow) === false;
      const fill = !/rgba\(\d+, \d+, \d+, 0\)|transparent/.test(style.backgroundColor) && style.backgroundColor !== getComputedStyle(node.parentElement || node).backgroundColor;
      return border || ring || fill;
    };
    const floatingRoot = node => {
      for (let item = node; item && item !== document.body; item = item.parentElement) {
        const style = getComputedStyle(item);
        if (style.position === "fixed" || style.position === "sticky" || (style.position === "absolute" && parseInt(style.zIndex, 10) > 0)) return item;
        if (item.matches("[role=dialog], [role=menu], [role=tooltip], [popover], .toast")) return item;
      }
      return null;
    };
    const boxes = [...document.querySelectorAll("body *")].filter(node => shown(node) && framed(node)).map(node => ({ node, r: node.getBoundingClientRect() })).filter(({ r }) => r.width > 40 && r.height > 20);
    const found = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: text => text.textContent.trim().length > 3 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT });
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      const holder = text.parentElement;
      if (!holder || !shown(holder) || holder.closest("svg, script, style")) continue;
      const range = document.createRange();
      range.selectNodeContents(text);
      for (const t of range.getClientRects()) {
        if (t.width < 4 || t.height < 4) continue;
        const midX = (t.left + t.right) / 2;
        for (const { node, r } of boxes) {
          if (node.contains(holder) || holder.contains(node)) continue;
          if (floatingRoot(holder) !== floatingRoot(node)) continue;
          if (midX < r.left || midX > r.right) continue;
          const edges = [r.top, r.bottom].filter(y => y > t.top + 2 && y < t.bottom - 2);
          for (const y of edges) {
            const top = document.elementFromPoint(midX, y);
            const beside = [t.left - 12, t.right + 12].filter(x => x > r.left + 2 && x < r.right - 2 && x > 0 && x < innerWidth).map(x => document.elementFromPoint(x, y + (y === r.top ? 1 : -1)));
            const boxShows = beside.some(item => item && (node.contains(item) || (item.contains(holder) && !item.contains(node))));
            if (boxShows && top && (top === holder || holder.contains(top))) {
              found.push({ kind: "text-on-edge", what: `"${text.textContent.trim().slice(0, 50)}" sits on the edge of ${node.id ? "#" + node.id : "." + [...node.classList].join(".")}` });
            }
          }
        }
      }
    }
    return [...new Map(found.map(item => [item.what, item])).values()];
  });
}

export async function textUnderControls(page) {
  return (await spillingText(page)).map(found => ({ kind: "text-under", what: `"${found.text}" runs under ${found.under}` }));
}

export async function tapTargets(page, minTarget) {
  return inPage(page, ({ minTarget, smallest, tiny, gap }) => {
    const CONTROLS = "button, [role=button], [role=tab], [role=switch], [role=menuitem], a[href], input:not([type=hidden]), textarea, select";
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && getComputedStyle(node).pointerEvents !== "none" && !node.closest(".hidden, [aria-hidden=true]");
    const nameOf = node => (node.getAttribute("aria-label") || node.title || node.placeholder || node.textContent || node.id || node.className || node.tagName).trim().replace(/\s+/g, " ").slice(0, 40);
    const floatingRoot = node => {
      for (let item = node; item && item !== document.body; item = item.parentElement) {
        const style = getComputedStyle(item);
        if (style.position === "fixed" || style.position === "sticky" || (style.position === "absolute" && parseInt(style.zIndex, 10) > 0)) return item;
        if (item.matches("[role=dialog], [role=menu], [role=tooltip], [popover], .toast")) return item;
      }
      return null;
    };
    const onScreen = r => r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight;
    const scrolledPartlyOut = (node, r) => {
      for (let item = node.parentElement; item && item !== document.body; item = item.parentElement) {
        const style = getComputedStyle(item);
        const sr = item.getBoundingClientRect();
        if (/(auto|scroll)/.test(style.overflowY)) {
          if (r.bottom > sr.bottom - 1 && item.scrollTop + item.clientHeight < item.scrollHeight - 1) return true;
          if (r.top < sr.top + 1 && item.scrollTop > 0) return true;
        }
        if (/(auto|scroll)/.test(style.overflowX)) {
          if (r.right > sr.right - 1 && item.scrollLeft + item.clientWidth < item.scrollWidth - 1) return true;
          if (r.left < sr.left + 1 && item.scrollLeft > 0) return true;
        }
      }
      return false;
    };
    const pointer = node => getComputedStyle(node).cursor === "pointer" && !(node.parentElement && getComputedStyle(node.parentElement).cursor === "pointer");
    const rowOf = node => node.matches("[data-reach]") ? node.closest(".channel, .section-head, .voice-user, .member, .vr-card") || node : node;
    const tappable = [...new Set([...[...document.querySelectorAll(CONTROLS)].map(rowOf), ...[...document.querySelectorAll("body *")].filter(pointer)])];
    const controls = tappable.filter(shown).filter(node => !node.parentElement.closest(CONTROLS)).filter(node => { const r = node.getBoundingClientRect(); return r.width >= 2 && r.height >= 2 && onScreen(r); });
    const found = [];
    const reachable = [];
    for (const node of controls) {
      const r = node.getBoundingClientRect();
      const x = Math.min(Math.max((r.left + r.right) / 2, 1), innerWidth - 1), y = Math.min(Math.max((r.top + r.bottom) / 2, 1), innerHeight - 1);
      const hit = document.elementFromPoint(x, y);
      if (!hit) continue;
      if (!node.contains(hit)) {
        const corners = [[0.15, 0.15], [0.85, 0.15], [0.15, 0.85], [0.85, 0.85]].map(([fx, fy]) => document.elementFromPoint(Math.min(Math.max(r.left + r.width * fx, 0), innerWidth - 1), Math.min(Math.max(r.top + r.height * fy, 0), innerHeight - 1)));
        const partly = corners.some(item => item && node.contains(item));
        const blocker = hit.closest(CONTROLS);
        const cover = floatingRoot(blocker || hit);
        const passing = cover && !cover.contains(node) && (cover.matches("[role=dialog], [role=menu], [role=listbox], [popover], [aria-modal=true], .toast") || /menu|sheet|modal|pop|toast|backdrop|scrim/i.test(cover.className));
        let scroller = node.parentElement;
        while (scroller && !(/(auto|scroll)/.test(getComputedStyle(scroller).overflowY) && scroller.scrollHeight > scroller.clientHeight + 1)) scroller = scroller.parentElement;
        const scrolledUnder = scroller && !scroller.contains(blocker || hit);
        if (partly && blocker && !passing && !scrolledUnder) found.push({ kind: "wrong-target", what: `a tap on "${nameOf(node)}" lands on "${nameOf(blocker)}"` });
        continue;
      }
      let box = r;
      if (Math.min(r.width, r.height) < minTarget) {
        let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
        for (let py = Math.max(0, r.top - 24); py <= Math.min(innerHeight - 1, r.bottom + 24); py += 2) {
          for (let px = Math.max(0, r.left - 24); px <= Math.min(innerWidth - 1, r.right + 24); px += 2) {
            const item = document.elementFromPoint(px, py);
            if (!item || !(node.contains(item) || item.contains(node) && item !== document.body && item.getBoundingClientRect().width * item.getBoundingClientRect().height <= r.width * r.height * 1.01)) continue;
            left = Math.min(left, px); top = Math.min(top, py); right = Math.max(right, px + 2); bottom = Math.max(bottom, py + 2);
          }
        }
        if (right > left) box = { left, top, right, bottom, width: right - left, height: bottom - top };
      }
      reachable.push({ node, r: box });
      if (scrolledPartlyOut(node, r)) continue;
      const pad = document.getElementById("ux-keyboard");
      if (pad && r.bottom > pad.getBoundingClientRect().top) continue;
      const looks = getComputedStyle(node);
      const plainText = looks.display === "inline" || /rgba\(\d+, \d+, \d+, 0\)|transparent/.test(looks.backgroundColor) && parseFloat(looks.borderTopWidth) === 0 && !node.querySelector("svg, img, i[data-i]");
      if (plainText) continue;
      const size = Math.min(box.width, box.height);
      if (size < tiny && node.tagName !== "A") found.push({ kind: "tiny-target", what: `"${nameOf(node)}" answers taps on ${Math.round(box.width)}x${Math.round(box.height)} px (under ${tiny})` });
      else if (size < smallest && node.tagName !== "A") found.push({ kind: "small-target", what: `"${nameOf(node)}" answers taps on ${Math.round(box.width)}x${Math.round(box.height)} px (under ${smallest})` });
    }
    for (let i = 0; i < reachable.length; i++) {
      for (let j = i + 1; j < reachable.length; j++) {
        const a = reachable[i].r, b = reachable[j].r;
        if (Math.min(a.width, a.height, b.width, b.height) >= smallest) continue;
        const dx = Math.max(0, Math.max(a.left, b.left) - Math.min(a.right, b.right));
        const dy = Math.max(0, Math.max(a.top, b.top) - Math.min(a.bottom, b.bottom));
        const sideBySide = (dy === 0 && dx < gap) || (dx === 0 && dy < gap);
        if (sideBySide) found.push({ kind: "crowded", what: `"${nameOf(reachable[i].node)}" and "${nameOf(reachable[j].node)}" are ${Math.round(Math.max(dx, dy))} px apart and one is under ${smallest} px` });
      }
    }
    return found;
  }, { minTarget, smallest: SMALLEST_TAP, tiny: TINY_TAP, gap: NEIGHBOUR_GAP });
}

export async function layers(page) {
  return inPage(page, () => {
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest(".hidden, [aria-hidden=true]") && parseFloat(getComputedStyle(node).opacity) > 0.5;
    const painted = style => !/rgba\(\d+, \d+, \d+, 0\)|transparent/.test(style.backgroundColor) || style.backgroundImage !== "none" || style.backdropFilter !== "none";
    const found = [];
    for (const node of document.querySelectorAll("body *")) {
      const style = getComputedStyle(node);
      if (!["fixed", "sticky"].includes(style.position) && !(style.position === "absolute" && parseInt(style.zIndex, 10) > 0)) continue;
      if (!shown(node) || !painted(style)) continue;
      const r = node.getBoundingClientRect();
      if (r.width < 60 || r.height < 24) continue;
      if (r.width * r.height > innerWidth * innerHeight * 0.85) continue;
      const cx = Math.min(Math.max((r.left + r.right) / 2, 1), innerWidth - 1), cy = Math.min(Math.max((r.top + r.bottom) / 2, 1), innerHeight - 1);
      const atCenter = document.elementFromPoint(cx, cy);
      if (!atCenter || !node.contains(atCenter)) continue;
      if (node.parentElement && node.parentElement.closest("body *") && found.some(layer => layer.node.contains(node))) continue;
      const sides = [["top", r.top > 2], ["bottom", r.bottom < innerHeight - 2], ["left", r.left > 2], ["right", r.right < innerWidth - 2]].filter(([, open]) => open).map(([side]) => side);
      const name = node.id ? `#${node.id}` : `.${[...node.classList].slice(0, 3).join(".")}`;
      found.push({ node, name, sides, left: r.left, top: r.top, right: r.right, bottom: r.bottom });
    }
    return found.map(({ node, ...layer }) => layer);
  });
}

export async function layerTexts(page, rects) {
  return inPage(page, list => {
    const out = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: text => text.textContent.trim().length > 1 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT });
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      const holder = text.parentElement;
      if (!holder || holder.getClientRects().length === 0 || holder.closest(".hidden, [aria-hidden=true], svg")) continue;
      const range = document.createRange();
      range.selectNodeContents(text);
      const r = range.getBoundingClientRect();
      if (r.width < 6 || r.height < 8 || r.bottom < 0 || r.top > innerHeight) continue;
      const top = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2);
      if (!top || !(top === holder || holder.contains(top))) continue;
      const inLayer = list.find(layer => r.left >= layer.left - 1 && r.right <= layer.right + 1 && r.top >= layer.top - 1 && r.bottom <= layer.bottom + 1);
      if (!inLayer) continue;
      const style = getComputedStyle(holder);
      if (/rgba\(\d+, \d+, \d+, 0\)|transparent/.test(style.color) || style.webkitTextFillColor && /rgba\(\d+, \d+, \d+, 0\)|transparent/.test(style.webkitTextFillColor) || style.backgroundClip === "text" || style.webkitBackgroundClip === "text") continue;
      out.push({ text: text.textContent.trim().slice(0, 40), layer: inLayer.name, ink: style.color, size: parseFloat(style.fontSize), weight: parseInt(style.fontWeight, 10) || 400, left: r.left, top: r.top, right: r.right, bottom: r.bottom });
    }
    return out;
  }, rects);
}

export async function offScreen(page) {
  return inPage(page, () => {
    const CONTROLS = "button, [role=button], [role=menuitem], [role=option], [role=tab], a[href], input:not([type=hidden]), textarea, select";
    const floating = node => {
      const style = getComputedStyle(node);
      return style.position === "fixed" || (style.position === "absolute" && parseInt(style.zIndex, 10) > 0) || node.matches("[role=dialog], [role=menu], [popover]");
    };
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && parseFloat(getComputedStyle(node).opacity) > 0.05 && !node.closest(".hidden, [aria-hidden=true], [inert]");
    const canScroll = (node, layer) => {
      for (let item = node.parentElement; item && item !== layer.parentElement; item = item.parentElement) {
        const style = getComputedStyle(item);
        if (/(auto|scroll)/.test(style.overflowY + style.overflowX) && (item.scrollHeight > item.clientHeight + 1 || item.scrollWidth > item.clientWidth + 1)) {
          const box = item.getBoundingClientRect();
          if (box.top >= -1 && box.left >= -1 && box.bottom <= innerHeight + 1 && box.right <= innerWidth + 1) return true;
        }
      }
      return false;
    };
    const pinnedToScreen = layer => getComputedStyle(layer).position === "fixed" || layer.matches("[role=dialog], [role=menu], [popover]");
    const scrollsIntoView = (node, layer) => {
      const r = node.getBoundingClientRect();
      for (let item = layer.parentElement; item && item !== document.documentElement; item = item.parentElement) {
        const style = getComputedStyle(item);
        const rows = /(auto|scroll)/.test(style.overflowY), across = /(auto|scroll)/.test(style.overflowX);
        if (!rows && !across) continue;
        const edge = item.getBoundingClientRect();
        if (edge.top < -1 || edge.left < -1 || edge.bottom > innerHeight + 1 || edge.right > innerWidth + 1) continue;
        const need = { up: Math.max(0, edge.top - r.top), down: Math.max(0, r.bottom - edge.bottom), left: Math.max(0, edge.left - r.left), right: Math.max(0, r.right - edge.right) };
        const room = { up: rows ? item.scrollTop : 0, down: rows ? item.scrollHeight - item.clientHeight - item.scrollTop : 0, left: across ? item.scrollLeft : 0, right: across ? item.scrollWidth - item.clientWidth - item.scrollLeft : 0 };
        if (Object.keys(need).every(side => room[side] + 1 >= need[side])) return true;
      }
      return false;
    };
    const found = [];
    const layersSeen = new Set();
    for (const node of document.querySelectorAll(CONTROLS)) {
      if (!shown(node)) continue;
      let layer = null;
      for (let item = node; item && item !== document.body; item = item.parentElement) if (floating(item)) { layer = item; break; }
      if (!layer || layersSeen.has(layer)) continue;
      const r = node.getBoundingClientRect();
      const seenWidth = Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0)), seenHeight = Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0));
      const out = r.width > 0 && r.height > 0 && (seenWidth * seenHeight) / (r.width * r.height) < 0.5;
      if (!out || canScroll(node, layer) || (!pinnedToScreen(layer) && scrollsIntoView(node, layer))) continue;
      const box = layer.getBoundingClientRect();
      if (box.width >= innerWidth * 0.98 && box.height >= innerHeight * 0.98) continue;
      layersSeen.add(layer);
      const name = layer.id ? `#${layer.id}` : `.${[...layer.classList].slice(0, 3).join(".")}`;
      const label = (node.getAttribute("aria-label") || node.textContent || node.id).trim().replace(/\s+/g, " ").slice(0, 40);
      found.push({ kind: "off-screen", what: `${name} runs off the screen and "${label}" cannot be reached` });
    }
    return found;
  });
}

export async function acrossFold(page, hinge) {
  if (!hinge || hinge.orientation !== "vertical") return [];
  return inPage(page, ({ from, to }) => {
    const CONTROLS = "button, [role=button], [role=tab], a[href], input:not([type=hidden]), textarea, select";
    const shown = node => node.getClientRects().length > 0 && getComputedStyle(node).visibility !== "hidden" && !node.closest(".hidden, [aria-hidden=true]");
    const visibleAt = (node, x, y) => { const hit = document.elementFromPoint(x, y); return hit && node.contains(hit); };
    const found = [];
    for (const node of document.querySelectorAll(CONTROLS)) {
      if (!shown(node) || node.parentElement.closest(CONTROLS)) continue;
      const r = node.getBoundingClientRect();
      if (r.left >= from || r.right <= to || r.bottom < 0 || r.top > innerHeight) continue;
      const y = (r.top + r.bottom) / 2;
      if (!visibleAt(node, r.left + 2, y) || !visibleAt(node, r.right - 2, y)) continue;
      const name = (node.getAttribute("aria-label") || node.title || node.textContent || node.id).trim().replace(/\s+/g, " ").slice(0, 40);
      found.push({ kind: "across-fold", what: `"${name}" sits across the fold` });
    }
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: text => text.textContent.trim().length > 2 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT });
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      const holder = text.parentElement;
      if (!holder || !shown(holder) || holder.closest(CONTROLS)) continue;
      const range = document.createRange();
      range.selectNodeContents(text);
      for (const r of range.getClientRects()) {
        if (r.left >= from - 2 || r.right <= to + 2 || r.bottom < 0 || r.top > innerHeight) continue;
        if (!visibleAt(holder, (from + to) / 2, (r.top + r.bottom) / 2)) continue;
        found.push({ kind: "across-fold", what: `"${text.textContent.trim().slice(0, 40)}" runs across the fold` });
        break;
      }
    }
    return [...new Map(found.map(item => [item.what, item])).values()];
  }, { from: hinge.offset, to: hinge.offset + hinge.maskLength });
}

export async function keyboardCover(page) {
  return inPage(page, () => {
    const pad = document.getElementById("ux-keyboard");
    const resized = window.__uxKeyboard && window.__uxKeyboard.resizes && window.__uxKeyboard.isUp();
    const field = document.activeElement;
    if ((!pad && !resized) || !field || field === document.body) return [];
    const nameOf = node => (node.getAttribute("aria-label") || node.placeholder || node.title || node.textContent || node.id || node.tagName).trim().replace(/\s+/g, " ").slice(0, 40);
    const found = [];
    const top = pad ? pad.getBoundingClientRect().top : innerHeight;
    const r = field.getBoundingClientRect();
    const name = nameOf(field);
    let open = { top: r.top, bottom: r.bottom };
    for (let box = field.parentElement; box && box !== document.body; box = box.parentElement) {
      if (getComputedStyle(box).overflowY === "visible") continue;
      const clip = box.getBoundingClientRect();
      open = { top: Math.max(open.top, clip.top), bottom: Math.min(open.bottom, clip.bottom) };
    }
    const showing = Math.max(0, open.bottom - open.top);
    if (r.bottom > top + 1) found.push({ kind: "keyboard-cover", what: `the keyboard covers the field "${name}" while typing in it` });
    else if (r.top < 0) found.push({ kind: "keyboard-cover", what: `the field "${name}" is pushed above the screen while typing in it` });
    else if (showing < Math.min(r.height, 32) - 2) found.push({ kind: "keyboard-cover", what: `only ${Math.round(showing)} px of the field "${name}" shows while typing in it` });
    else {
      const hit = document.elementFromPoint(Math.min(Math.max((r.left + r.right) / 2, 1), innerWidth - 1), (r.top + r.bottom) / 2);
      const owner = field.closest("label");
      if (hit && !field.contains(hit) && !(owner && owner.contains(hit) && !hit.closest("p, .hint, .sub, small"))) found.push({ kind: "keyboard-cover", what: `"${nameOf(hit)}" sits on the field "${name}" while typing in it` });
    }
    const sheet = field.closest(".modal, .pt-sheet, .pt-profile, .pt-picker, .pt-page, [role=dialog]") || document.body;
    const walker = document.createTreeWalker(sheet, NodeFilter.SHOW_TEXT);
    const seen = new Set();
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      if (!text.textContent.trim()) continue;
      const holder = text.parentElement;
      if (!holder || seen.has(holder) || field.contains(holder) || holder.contains(field)) continue;
      seen.add(holder);
      const style = getComputedStyle(holder);
      if (style.visibility === "hidden" || parseFloat(style.opacity) === 0 || holder.closest(".hidden, [aria-hidden=true]")) continue;
      const range = document.createRange();
      range.selectNodeContents(text);
      let clip = { left: -Infinity, top: -Infinity, right: Infinity, bottom: Infinity };
      for (let box = holder; box && box !== document.body; box = box.parentElement) {
        if (box.contains(field)) break;
        const overflow = getComputedStyle(box);
        if (overflow.overflowX === "visible" && overflow.overflowY === "visible") continue;
        const edge = box.getBoundingClientRect();
        clip = { left: Math.max(clip.left, edge.left), top: Math.max(clip.top, edge.top), right: Math.min(clip.right, edge.right), bottom: Math.min(clip.bottom, edge.bottom) };
      }
      for (const raw of range.getClientRects()) {
        const box = { left: Math.max(raw.left, clip.left), top: Math.max(raw.top, clip.top), right: Math.min(raw.right, clip.right), bottom: Math.min(raw.bottom, clip.bottom) };
        const dx = Math.min(box.right, r.right) - Math.max(box.left, r.left);
        const dy = Math.min(box.bottom, r.bottom) - Math.max(box.top, r.top);
        if (dx > 4 && dy > 4 && box.top < top) {
          found.push({ kind: "keyboard-cover", what: `the words "${text.textContent.trim().slice(0, 40)}" run over the field "${name}" while typing in it` });
          break;
        }
      }
    }
    return found;
  });
}

export async function focusFirstSheetField(page) {
  return inPage(page, () => {
    const TYPING = "input:not([type=checkbox], [type=radio], [type=range], [type=file], [type=button], [type=color], [type=submit], [type=hidden], [readonly], :disabled), textarea:not([readonly], :disabled)";
    const sheets = [...document.querySelectorAll(".modal, .pt-sheet, .pt-profile, .pt-picker, .pt-page, [role=dialog]")].filter(node => node.getClientRects().length && !node.closest(".hidden") && getComputedStyle(node).visibility !== "hidden");
    for (const sheet of sheets.reverse()) {
      for (const field of sheet.querySelectorAll(TYPING)) {
        if (!field.getClientRects().length || field.closest(".hidden") || getComputedStyle(field).visibility === "hidden") continue;
        const r = field.getBoundingClientRect();
        const hit = document.elementFromPoint(Math.min(Math.max((r.left + r.right) / 2, 1), innerWidth - 1), Math.min(Math.max((r.top + r.bottom) / 2, 1), innerHeight - 1));
        if (!hit || !(field.contains(hit) || (field.closest("label") && field.closest("label").contains(hit)))) continue;
        document.querySelectorAll("[data-ux-field]").forEach(node => node.removeAttribute("data-ux-field"));
        field.setAttribute("data-ux-field", "1");
        return (field.getAttribute("aria-label") || field.placeholder || field.id || "a field").trim().slice(0, 40);
      }
    }
    return null;
  });
}
