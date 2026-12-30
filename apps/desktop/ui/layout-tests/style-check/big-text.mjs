import { pathInPage } from "./keyboard.mjs";

function crampedInPage() {
  const RULED_OUT = ".hidden, [hidden], [aria-hidden=true], .msg-content, #toast, #said-aloud";
  const found = new Map();
  const note = (node, what) => {
    const path = PATH.call(node);
    if (!found.has(path)) found.set(path, what);
  };
  const lines = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const text = walker.currentNode;
    const node = text.parentElement;
    if (!text.data.trim() || !node || node.closest(RULED_OUT) || node.matches("script, style, option, title")) continue;
    if (!node.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const range = document.createRange();
    range.selectNodeContents(text);
    for (const box of range.getClientRects()) {
      if (box.width < 4 || box.height < 4 || box.bottom < 0 || box.top > innerHeight) continue;
      const ink = box.height * 0.2;
      lines.push({ node, left: box.left, right: box.right, top: box.top + ink, bottom: box.bottom - ink });
    }
  }
  const scrolls = value => value === "auto" || value === "scroll";
  for (const line of lines) {
    let shown = { left: line.left, right: line.right, top: line.top, bottom: line.bottom };
    let away = false;
    for (let up = line.node; up && up !== document.body; up = up.parentElement) {
      const style = getComputedStyle(up);
      if (style.position === "fixed") break;
      if (style.overflowX === "visible" && style.overflowY === "visible") continue;
      const edge = up.getBoundingClientRect();
      if (scrolls(style.overflowY) || scrolls(style.overflowX)) {
        const sliver = scrolls(style.overflowY) && edge.height < (line.bottom - line.top) * 2 && up.scrollHeight > edge.height * 2;
        if (sliver) note(up, "is squeezed to a sliver");
        if (line.top < edge.top || line.bottom > edge.bottom || line.left < edge.left || line.right > edge.right) away = true;
        break;
      }
      if (line.bottom <= edge.top || line.top >= edge.bottom) {
        note(line.node, "is pushed out of sight");
        away = true;
        break;
      }
      const cut = Math.max(edge.top - line.top, line.bottom - edge.bottom);
      if (cut > 1.5) {
        note(line.node, "is cut off above or below");
        away = true;
        break;
      }
      const control = line.node.closest("button, [role=button], [role=menuitem], [role=tab], label, h1, h2, h3");
      if (control && line.right - edge.right > 2 && style.textOverflow === "ellipsis" && !line.node.closest("[data-reach], [data-reach-list]")) note(line.node, "is cut short");
      shown = { left: Math.max(shown.left, edge.left), right: Math.min(shown.right, edge.right), top: Math.max(shown.top, edge.top), bottom: Math.min(shown.bottom, edge.bottom) };
    }
    if (!away && (shown.right > innerWidth + 2 || shown.left < -2)) note(line.node, "runs off the side of the screen");
    line.shown = away || shown.right <= shown.left ? null : shown;
  }
  const onTop = line => {
    const { left, right, top, bottom } = line.shown;
    const hit = document.elementFromPoint(Math.min(innerWidth - 1, Math.max(0, (left + right) / 2)), (top + bottom) / 2);
    return Boolean(hit && (hit === line.node || hit.contains(line.node) || line.node.contains(hit)));
  };
  for (const line of lines) {
    const key = line.shown && line.node.closest("button, [role=button]:not([data-reach])");
    if (!key) continue;
    const edge = key.getBoundingClientRect();
    if (edge.top - line.top > 1.5 || line.bottom - edge.bottom > 1.5) note(line.node, "spills out of its key");
  }
  const layerOf = node => node.closest(".pop-menu, [role=menu], [role=dialog], .modal, .pt-sheet, .hzn") || document.body;
  const seen = lines.filter(line => line.shown && line.shown.bottom > 0 && line.shown.top < innerHeight && onTop(line));
  for (let a = 0; a < seen.length; a += 1) {
    for (let b = a + 1; b < seen.length; b += 1) {
      const one = seen[a].shown;
      const two = seen[b].shown;
      if (seen[a].node === seen[b].node || layerOf(seen[a].node) !== layerOf(seen[b].node)) continue;
      const across = Math.min(one.right, two.right) - Math.max(one.left, two.left);
      const down = Math.min(one.bottom, two.bottom) - Math.max(one.top, two.top);
      if (across > 3 && down > 3) note(seen[b].node, `sits on top of ${PATH.call(seen[a].node)}`);
    }
  }
  return [...found].map(([node, what]) => ({ node, what }));
}

const readCramped = page => page.evaluate(`(() => { const PATH = ${pathInPage.toString()}; return (${crampedInPage.toString()})(); })()`);

async function doubleText(page, layout) {
  if (layout.touch) await page.evaluate(() => holdTextScale(2));
  else await page.setViewportSize({ width: Math.round(layout.viewport.width / 2), height: Math.round(layout.viewport.height / 2) });
}

function newlyCramped(before, after) {
  const already = new Set(before.map(found => found.node));
  return after.filter(found => !already.has(found.node)).map(({ node, what }) => ({ rule: "big-text", node, what: `${what} at 200%` }));
}

export { doubleText, newlyCramped, readCramped };
