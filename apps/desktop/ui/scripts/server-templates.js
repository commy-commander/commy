const TEMPLATE_CODE_PREFIX = "commy-template:";

function looksLikeTemplateCode(text) {
  return typeof text === "string" && text.trimStart().startsWith(TEMPLATE_CODE_PREFIX);
}

function templateGroups(template) {
  const channels = template.channels || [];
  const looseText = { category: t("ui.text-channels"), channels: [] };
  const looseVoice = { category: t("ui.voice-channels"), channels: [] };
  const groups = [looseText, looseVoice];
  const byIndex = new Map();
  channels.forEach((channel, index) => {
    if (channel.kind !== "category") return;
    const group = { category: channel.name, channels: [] };
    byIndex.set(index, group);
    groups.push(group);
  });
  for (const channel of channels) {
    if (channel.kind === "category") continue;
    const group = byIndex.get(channel.category) || (channel.kind === "voice" || channel.kind === "stage" ? looseVoice : looseText);
    group.channels.push({ name: channel.name, kind: channel.kind });
  }
  return groups.filter(g => g.channels.length);
}

function templateSummary(template) {
  const channels = (template.channels || []).filter(c => c.kind !== "category");
  const voice = channels.filter(c => c.kind === "voice" || c.kind === "stage").length;
  const parts = [tn("ui.n.text-channels", channels.length - voice), tn("ui.n.voice-channels", voice)];
  const roles = (template.roles || []).length;
  if (roles) parts.push(tn("ui.n.roles", roles));
  if (template.has_rules) parts.push(t("ui.rules-too"));
  return parts.join(", ");
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { looksLikeTemplateCode, templateGroups, templateSummary, TEMPLATE_CODE_PREFIX };
}
