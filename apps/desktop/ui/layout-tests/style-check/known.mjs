export function nodePath(node) {
  const label = String(node).indexOf(' "');
  return label === -1 ? String(node) : String(node).slice(0, label);
}

export function findingKey(finding) {
  if (finding.layout === "css") return `${finding.rule}|css|${finding.key}`;
  const theme = finding.theme && finding.theme !== "night" ? `|${finding.theme}` : "";
  return `${finding.rule}|${finding.layout}|${nodePath(finding.node)}${theme}`;
}

export function grouped(findings) {
  const groups = new Map();
  for (const finding of findings) {
    const key = findingKey(finding);
    const group = groups.get(key);
    if (!group) {
      groups.set(key, { ...finding, count: 1, examples: [finding.node], seen: new Set([finding.node]) });
      continue;
    }
    if (group.seen.has(finding.node)) continue;
    group.seen.add(finding.node);
    group.count++;
    if (group.examples.length < 3) group.examples.push(finding.node);
  }
  return [...groups.values()].map(group => {
    const { examples, seen, ...rest } = group;
    if (group.count === 1) {
      const { count, ...single } = rest;
      return single;
    }
    const labels = examples.map(example => (String(example).match(/ "(.*)"$/) || [])[1]).filter(Boolean);
    return { ...rest, what: `${group.count} like this, e.g. ${labels.length ? labels.map(l => `"${l}"`).join(", ") : nodePath(group.node)}: ${group.what}` };
  });
}

export function compareWithKnown(findings, known) {
  const knownCounts = new Map((known.findings || []).map(entry => [entry.key, entry.count ?? 1]));
  const seenCounts = new Map();
  for (const finding of findings) {
    const key = findingKey(finding);
    seenCounts.set(key, (seenCounts.get(key) || 0) + (finding.count ?? 1));
  }
  const fresh = [];
  for (const finding of findings) {
    const key = findingKey(finding);
    const allowed = knownCounts.get(key) || 0;
    if (seenCounts.get(key) > allowed) fresh.push({ ...finding, known: allowed });
  }
  const fixed = [];
  for (const [key, count] of knownCounts) {
    const now = seenCounts.get(key) || 0;
    if (now < count) fixed.push({ key, was: count, now });
  }
  return { fresh, fixed };
}

export function knownFrom(findings, guide) {
  const counts = new Map();
  for (const finding of findings) {
    const key = findingKey(finding);
    counts.set(key, (counts.get(key) || 0) + (finding.count ?? 1));
  }
  const entries = [...counts].sort(([a], [b]) => a.localeCompare(b)).map(([key, count]) => (count === 1 ? { key } : { key, count }));
  return { guide, findings: entries };
}
