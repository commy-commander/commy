import { writeFile } from "node:fs/promises";
import { join } from "node:path";

const KIND_NAMES = {
  overlap: "Controls overlap",
  "off-screen": "Runs off the screen",
  "across-fold": "Across the fold",
  "text-on-edge": "Text on a card's edge",
  "text-under": "Text runs under a control",
  "wrong-target": "Tap lands on something else",
  "dead-tap": "Tap does nothing",
  unreachable: "Nothing to tap",
  "swipe-tap": "Swipe also taps",
  "swipe-stuck": "Swipe does not scroll",
  "layer-blend": "Layer blends into the page",
  "faint-text": "Faint text on a layer",
  "tiny-target": "Tap target under 24 px",
  "small-target": "Small tap target",
  crowded: "Tap targets too close",
  "page-error": "Page error",
  "step-failed": "Step could not run",
};

const escape = text => String(text).replace(/[&<>"]/g, char => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[char]);

export async function writeReport(dir, results, { approved, serious }) {
  const file = key => key.replaceAll("/", "__");
  const fresh = result => result.findings.filter(item => !item.known && serious.has(item.kind));
  const failing = results.filter(result => result.compare.status === "changed" || fresh(result).length);
  const cards = results.map(result => {
    const problems = fresh(result);
    const state = problems.length ? "bad" : result.compare.status === "changed" ? "look" : "good";
    const status = { same: "Looks the same as approved", changed: `Looks different from approved (${(100 * result.compare.share).toFixed(2)}% of pixels)`, new: "No approved picture yet" }[result.compare.status];
    const items = result.findings.map(item => `<li class="${item.known ? "known" : serious.has(item.kind) ? "bad" : "warn"}"><b>${escape(KIND_NAMES[item.kind] || item.kind)}</b> ${escape(item.what)}${item.known ? " <i>(approved before)</i>" : ""}</li>`).join("");
    const pictures = result.compare.status === "changed"
      ? `<div class="shots"><figure><img loading="lazy" src="${file(result.key)}.png"><figcaption>Now</figcaption></figure><figure><img loading="lazy" src="${file(result.key)}.base.png"><figcaption>Approved</figcaption></figure><figure><img loading="lazy" src="${file(result.key)}.diff.png"><figcaption>What changed</figcaption></figure></div>`
      : `<div class="shots"><figure><img loading="lazy" src="${file(result.key)}.png"></figure></div>`;
    return `<section class="card ${state}" data-layout="${escape(result.layout)}" data-state="${state}"><h3>${escape(result.layout)} · ${escape(result.flow)} · ${escape(result.step)}</h3><p class="meta">${escape(result.about)}. ${escape(status)}.</p>${items ? `<ul>${items}</ul>` : ""}${pictures}</section>`;
  }).join("\n");
  const layouts = [...new Set(results.map(result => result.layout))];
  const html = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>UX bench report</title><style>
:root { --bg: #f6f7fb; --card: #fff; --ink: #1b1f2e; --muted: #5d6478; --bad: #c62848; --warn: #9a6400; --good: #1d7f52; --line: #dde1ec; }
@media (prefers-color-scheme: dark) { :root { --bg: #11131c; --card: #1a1d2a; --ink: #e8eaf3; --muted: #a2a8bb; --bad: #ff6b86; --warn: #f0b955; --good: #5fd39b; --line: #2c3144; } }
body { margin: 0; padding: 16px; background: var(--bg); color: var(--ink); font: 15px/1.45 system-ui, sans-serif; }
h1 { font-size: 22px; margin: 0 0 4px; } .lead { color: var(--muted); margin: 0 0 16px; }
nav { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 16px; } nav button { border: 1px solid var(--line); background: var(--card); color: var(--ink); border-radius: 999px; padding: 6px 12px; font: inherit; cursor: pointer; } nav button[aria-pressed=true] { background: var(--ink); color: var(--bg); }
.card { background: var(--card); border: 1px solid var(--line); border-left: 5px solid var(--good); border-radius: 10px; padding: 12px 14px; margin-bottom: 14px; }
.card.bad { border-left-color: var(--bad); } .card.look { border-left-color: var(--warn); }
.card h3 { margin: 0; font-size: 16px; } .meta { color: var(--muted); margin: 2px 0 8px; }
ul { margin: 0 0 10px; padding-left: 18px; } li.bad b { color: var(--bad); } li.warn b { color: var(--warn); } li.known { color: var(--muted); }
.shots { display: flex; gap: 10px; overflow-x: auto; } figure { margin: 0; } figure img { max-height: 520px; max-width: 100%; border: 1px solid var(--line); border-radius: 6px; } figcaption { color: var(--muted); font-size: 13px; }
</style></head><body>
<h1>UX bench</h1>
<p class="lead">${results.length} screens on ${layouts.length} layouts. ${failing.length ? `${failing.length} need a look.` : "Nothing new."}${approved ? " These pictures and findings were saved as the approved set." : ""}</p>
<nav><button data-filter="need" aria-pressed="true">Needs a look</button><button data-filter="all" aria-pressed="false">Everything</button>${layouts.map(name => `<button data-filter="layout:${escape(name)}" aria-pressed="false">${escape(name)}</button>`).join("")}</nav>
${cards}
<script>
const buttons = document.querySelectorAll("nav button");
function show(filter) {
  buttons.forEach(button => button.setAttribute("aria-pressed", String(button.dataset.filter === filter)));
  document.querySelectorAll(".card").forEach(card => {
    const keep = filter === "all" || (filter === "need" ? card.dataset.state !== "good" : card.dataset.layout === filter.slice(7));
    card.hidden = !keep;
  });
}
buttons.forEach(button => button.addEventListener("click", () => show(button.dataset.filter)));
show(document.querySelector(".card.bad, .card.look") ? "need" : "all");
</script></body></html>`;
  await writeFile(join(dir, "index.html"), html);
}
