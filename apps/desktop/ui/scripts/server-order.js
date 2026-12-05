const RAIL_LAYOUT_PREF = "rail.layout";
const LANDING_PREF = "rail.landing";
const MAX_KEPT_ABSENT = 200;
const LANDING_WAIT_MS = 30000;

function normalizeRailLayout(layout, serverIds) {
  const known = new Set(serverIds);
  const seen = new Set();
  const keep = id => known.has(id) && !seen.has(id) && seen.add(id);
  const out = [];
  for (const item of Array.isArray(layout) ? layout : []) {
    if (!item) continue;
    if (item.type === "server" && keep(item.id)) out.push({ type: "server", id: item.id });
    if (item.type === "folder") {
      const servers = (item.servers || []).filter(keep);
      if (servers.length > 1) out.push({ ...item, servers });
      else if (servers.length === 1) out.push({ type: "server", id: servers[0] });
    }
  }
  for (const id of serverIds) if (!seen.has(id)) out.push({ type: "server", id });
  return out;
}

function removeFromLayout(layout, id) {
  return layout
    .filter(item => !(item.type === "server" && item.id === id))
    .map(item => (item.type === "folder" ? { ...item, servers: item.servers.filter(s => s !== id) } : item));
}

function newFolderId(now = Date.now()) {
  return `f${now.toString(36)}`;
}

function applyRailDrop(layout, drag, target, zone, serverIds, now = Date.now()) {
  if (drag.id === target.id) return layout;
  if (drag.kind === "folder") {
    if (target.folder) return layout;
    const folder = layout.find(i => i.type === "folder" && i.id === drag.id);
    const rest = layout.filter(i => i !== folder);
    const at = rest.findIndex(i => i.id === target.id);
    if (!folder || at < 0) return layout;
    rest.splice(zone === "after" ? at + 1 : at, 0, folder);
    return rest;
  }
  let next = removeFromLayout(layout, drag.id);
  if (target.folder) {
    next = next.map(item => {
      if (item.type !== "folder" || item.id !== target.folder) return item;
      const servers = item.servers.slice();
      const at = servers.indexOf(target.id);
      servers.splice(zone === "after" ? at + 1 : Math.max(at, 0), 0, drag.id);
      return { ...item, servers };
    });
  } else if (zone === "into") {
    const at = next.findIndex(i => i.id === target.id);
    if (at < 0) return layout;
    const hit = next[at];
    next[at] = hit.type === "folder"
      ? { ...hit, servers: [...hit.servers, drag.id] }
      : { type: "folder", id: newFolderId(now), name: "", open: false, servers: [hit.id, drag.id] };
  } else {
    const at = next.findIndex(i => i.id === target.id);
    if (at < 0) return layout;
    next.splice(zone === "after" ? at + 1 : at, 0, { type: "server", id: drag.id });
  }
  return normalizeRailLayout(next, serverIds);
}

function railOrder(layout) {
  const ids = [];
  for (const item of Array.isArray(layout) ? layout : []) {
    if (item && item.type === "server") ids.push(item.id);
    if (item && item.type === "folder") ids.push(...(item.servers || []));
  }
  return ids;
}

function landingServerId(openable, layout, landing) {
  const known = new Set(openable);
  if (landing && known.has(landing)) return landing;
  return railOrder(layout).find(id => known.has(id)) || openable[0] || null;
}

function landingWait(choice, opened, now) {
  if (!choice || choice === opened) return null;
  return { id: choice, opened: opened || null, until: now + LANDING_WAIT_MS };
}

function lateLanding(wait, openable, shownId, now) {
  if (!wait || now > wait.until || (shownId || null) !== wait.opened) return { go: null, keep: false };
  if (openable.includes(wait.id)) return { go: wait.id, keep: false };
  return { go: null, keep: true };
}

function sharedRailLayout(layout) {
  return (Array.isArray(layout) ? layout : []).filter(Boolean).map(item => (item.type === "folder"
    ? { type: "folder", id: item.id, name: item.name || "", servers: (item.servers || []).slice() }
    : { type: "server", id: item.id }));
}

function withOpenFolders(shared, local) {
  const open = new Set((Array.isArray(local) ? local : []).filter(item => item && item.type === "folder" && item.open).map(item => item.id));
  return sharedRailLayout(shared).map(item => (item.type === "folder" ? { ...item, open: open.has(item.id) } : item));
}

function keepAbsentServers(stored, next, joined) {
  const here = new Set(joined);
  const placed = new Set(railOrder(next));
  const absent = id => !here.has(id) && !placed.has(id);
  const out = next.map(item => (item.type === "folder" ? { ...item, servers: item.servers.slice() } : item));
  let kept = 0;
  const room = () => kept < MAX_KEPT_ABSENT;
  for (const item of Array.isArray(stored) ? stored : []) {
    if (!item) continue;
    if (item.type === "server" && absent(item.id) && room()) {
      out.push({ type: "server", id: item.id });
      placed.add(item.id);
      kept += 1;
    }
    if (item.type !== "folder") continue;
    const missing = (item.servers || []).filter(absent).slice(0, Math.max(0, MAX_KEPT_ABSENT - kept));
    if (!missing.length) continue;
    const folder = out.find(other => other.type === "folder" && other.id === item.id);
    if (folder) folder.servers.push(...missing);
    else out.push(...missing.map(id => ({ type: "server", id })));
    for (const id of missing) placed.add(id);
    kept += missing.length;
  }
  return out;
}

function arrangedByHand(layout, serverIds) {
  const shown = normalizeRailLayout(layout, serverIds);
  if (shown.some(item => item.type === "folder")) return true;
  return shown.some((item, at) => item.id !== serverIds[at]);
}

function sameRailLayout(a, b) {
  return JSON.stringify(sharedRailLayout(a)) === JSON.stringify(sharedRailLayout(b));
}

function railPrefsToPublish(local, synced, serverIds) {
  const publish = {};
  const has = key => Object.prototype.hasOwnProperty.call(synced || {}, key);
  if (!has(RAIL_LAYOUT_PREF) && arrangedByHand(local.layout, serverIds)) publish[RAIL_LAYOUT_PREF] = sharedRailLayout(local.layout);
  if (!has(LANDING_PREF) && local.landing) publish[LANDING_PREF] = local.landing;
  return publish;
}

function dropZoneAt(x, rect, allowInto) {
  const at = rect.width > 0 ? (x - rect.left) / rect.width : 0.5;
  if (!allowInto) return at < 0.5 ? "before" : "after";
  return at < 0.25 ? "before" : at > 0.75 ? "after" : "into";
}

function edgeScrollStep(pos, start, size, edge = 40, most = 12) {
  if (size <= edge * 2) return 0;
  if (pos < start + edge) return -Math.ceil(most * Math.min(1, (start + edge - pos) / edge));
  if (pos > start + size - edge) return Math.ceil(most * Math.min(1, (pos - (start + size - edge)) / edge));
  return 0;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    RAIL_LAYOUT_PREF,
    LANDING_PREF,
    MAX_KEPT_ABSENT,
    LANDING_WAIT_MS,
    normalizeRailLayout,
    removeFromLayout,
    applyRailDrop,
    railOrder,
    landingServerId,
    landingWait,
    lateLanding,
    sharedRailLayout,
    withOpenFolders,
    keepAbsentServers,
    arrangedByHand,
    sameRailLayout,
    railPrefsToPublish,
    dropZoneAt,
    edgeScrollStep,
  };
}
