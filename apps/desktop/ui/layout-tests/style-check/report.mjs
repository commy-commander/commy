export function reportMarkdown({ rules, findings, fresh, fixed, failures, seconds, strict }) {
  const title = new Map(rules.map(rule => [rule.id, rule.title]));
  const lines = [];
  lines.push("# Style guide check");
  lines.push("");
  lines.push(`${findings.length} findings, ${fresh.length} not on the known list, ${fixed.length} known entries now fixed. ${strict ? "Strict" : "Report only"}, ${seconds} s.`);
  lines.push("");
  lines.push("Rules: docs/ui-rules.md. Known list: apps/desktop/ui/layout-tests/style-check/known.json (it only shrinks).");
  if (failures.length) {
    lines.push("");
    lines.push("## Screens that did not open");
    lines.push("");
    for (const failure of failures) lines.push(`- ${failure.language ? `${failure.language}, ` : ""}${failure.layout}, ${failure.screen}: ${failure.error}`);
  }
  if (fresh.length) {
    lines.push("");
    lines.push("## New findings");
    lines.push("");
    lines.push(...table(fresh, title));
  }
  if (fixed.length) {
    lines.push("");
    lines.push("## Fixed, take these off the known list");
    lines.push("");
    for (const entry of fixed) lines.push(`- \`${entry.key}\`${entry.was > 1 ? ` (${entry.was} to ${entry.now})` : ""}`);
  }
  lines.push("");
  lines.push("## By rule");
  lines.push("");
  lines.push("| Rule | Findings | New |");
  lines.push("|---|---|---|");
  for (const rule of rules.filter(r => r.check !== "review")) {
    const all = findings.filter(f => f.rule === rule.id).length;
    const added = fresh.filter(f => f.rule === rule.id).length;
    lines.push(`| ${rule.title} | ${all} | ${added} |`);
  }
  lines.push("");
  lines.push("## Every finding");
  lines.push("");
  lines.push(...table(findings, title));
  return lines.join("\n") + "\n";
}

function table(list, title) {
  const rows = ["| Rule | Layout | Screen | Where | What |", "|---|---|---|---|---|"];
  const cell = text => String(text ?? "").replace(/\|/g, "\\|").replace(/\n/g, " ");
  for (const f of list) rows.push(`| ${cell(title.get(f.rule) || f.rule)} | ${f.language ? `${cell(f.language)}, ` : ""}${cell(f.layout)}${f.theme && f.theme !== "night" ? ` (${f.theme})` : ""} | ${cell(f.screen)} | ${cell(f.where || f.node)} | ${cell(f.what)} |`);
  return rows;
}
