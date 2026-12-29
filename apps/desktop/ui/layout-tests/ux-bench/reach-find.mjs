export const NAMED = "button, [role=button], [role=tab], [role=switch], [role=menuitem], [role=option], [role=radio], [role=checkbox], a[href], input:not([type=hidden]), textarea, select, label, .kind-option, .setting-row, .channel, .dm-item, .server-icon, .toast-click";

export async function shownNames(page) {
  return page.evaluate(NAMED => {
    const out = [];
    for (const node of document.querySelectorAll(NAMED)) {
      if (node.parentElement && node.parentElement.closest(NAMED)) continue;
      const r = node.getBoundingClientRect();
      if (r.width < 2 || r.height < 2 || r.bottom <= 0 || r.right <= 0 || r.top >= innerHeight || r.left >= innerWidth) continue;
      const style = getComputedStyle(node);
      if (style.visibility === "hidden" || style.pointerEvents === "none" || node.closest(".hidden, [aria-hidden=true], [inert]")) continue;
      const x = Math.min(Math.max(r.left + r.width / 2, 0), innerWidth - 1), y = Math.min(Math.max(r.top + Math.min(r.height, 44) / 2, 0), innerHeight - 1);
      const hit = document.elementFromPoint(x, y);
      if (!hit || !(node.contains(hit) || hit.contains(node))) continue;
      const own = (node.getAttribute("aria-label") || node.title || node.placeholder || (node.innerText || "").split("\n")[0] || "").trim().replace(/\s+/g, " ");
      if (own) out.push(own.slice(0, 60));
    }
    return [...new Set(out)];
  }, NAMED);
}

export async function markByName(page, name, { scroll = true } = {}) {
  return page.evaluate(({ NAMED, name, scroll }) => {
    document.querySelectorAll("[data-reach-target]").forEach(node => node.removeAttribute("data-reach-target"));
    const want = name.toLowerCase();
    const raw = node => [node.getAttribute("aria-label"), node.title, node.placeholder, (node.innerText || "").split("\n")[0], (node.innerText || "").replace(/\s+/g, " ")].filter(Boolean).map(text => text.trim().replace(/\s+/g, " "));
    const named = node => raw(node).map(text => text.toLowerCase());
    const shown = node => {
      if (node.getClientRects().length === 0) return false;
      const style = getComputedStyle(node);
      return style.visibility !== "hidden" && style.pointerEvents !== "none" && !node.closest(".hidden, [aria-hidden=true], [inert]");
    };
    const hittable = node => {
      const r = node.getBoundingClientRect();
      if (r.bottom <= 0 || r.right <= 0 || r.top >= innerHeight || r.left >= innerWidth) return false;
      const x = Math.min(Math.max(r.left + r.width / 2, 0), innerWidth - 1), y = Math.min(Math.max(r.top + Math.min(r.height, 44) / 2, 0), innerHeight - 1);
      const hit = document.elementFromPoint(x, y);
      return Boolean(hit && (node.contains(hit) || hit.contains(node) && hit !== document.body));
    };
    const all = [...document.querySelectorAll(NAMED)].filter(node => !(node.parentElement && node.parentElement.closest(NAMED)) && shown(node));
    const score = node => {
      const names = named(node);
      if (raw(node).includes(name)) return 4;
      if (names.includes(want)) return 3;
      if (names.some(text => text.startsWith(want + " ") || text.startsWith(want + ":") || text.startsWith(want + "("))) return 2;
      return 0;
    };
    const group = node => node.querySelector(".group-avatar") ? 1 : 0;
    const ranked = all.map(node => ({ node, score: score(node) })).filter(item => item.score).sort((a, b) => b.score - a.score || group(a.node) - group(b.node) || a.node.getBoundingClientRect().width * a.node.getBoundingClientRect().height - b.node.getBoundingClientRect().width * b.node.getBoundingClientRect().height);
    let pick = ranked.find(item => hittable(item.node));
    if (!pick && scroll) {
      for (const item of ranked) {
        item.node.scrollIntoView({ block: "center", inline: "nearest" });
        if (hittable(item.node)) { pick = item; break; }
      }
    }
    if (!pick) return { found: false, hidden: ranked.length };
    const field = pick.node.matches("label") && pick.node.querySelector("input:not([type=hidden]), textarea, select");
    (field && hittable(field) ? field : pick.node).setAttribute("data-reach-target", "1");
    return { found: true };
  }, { NAMED, name, scroll });
}

export async function textOnScreen(page, text) {
  return page.evaluate(want => {
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (node.textContent.trim().replace(/\s+/g, " ") !== want) continue;
      const holder = node.parentElement;
      if (!holder || holder.closest(".hidden, .said-aloud, [aria-hidden=true], [inert]")) continue;
      const style = getComputedStyle(holder);
      if (style.visibility === "hidden" || parseFloat(style.opacity) === 0) continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      const r = range.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) continue;
      holder.scrollIntoView({ block: "nearest" });
      const box = range.getBoundingClientRect();
      if (box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth) return true;
    }
    for (const field of document.querySelectorAll("input, textarea")) {
      if (field.value.trim().replace(/\s+/g, " ") !== want || !field.getClientRects().length || field.closest(".hidden, [aria-hidden=true], [inert]")) continue;
      field.scrollIntoView({ block: "nearest" });
      const box = field.getBoundingClientRect();
      if (box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth) return true;
    }
    return false;
  }, text);
}
