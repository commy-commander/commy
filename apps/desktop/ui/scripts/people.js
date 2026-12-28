function indexPeople(servers, meId) {
  const people = new Map();
  for (const server of servers) {
    for (const member of server.members || []) {
      if (meId && member.id === meId) continue;
      const person = people.get(member.id) || {
        id: member.id, name: member.name, presence: member.presence, presence_until: member.presence_until ?? null,
        custom_status: member.custom_status, status_emoji: member.status_emoji, activity: member.activity,
        activity_cover: member.activity_cover ?? null, activity_since: member.activity_since ?? null, phone: false, bot: Boolean(member.bot), servers: [],
      };
      person.phone ||= Boolean(member.phone);
      person.bot ||= Boolean(member.bot);
      if (person.presence === "offline" && member.presence !== "offline") person.presence = member.presence;
      person.presence_until ||= member.presence_until ?? null;
      person.custom_status ||= member.custom_status;
      person.status_emoji ||= member.status_emoji;
      if (!person.activity && member.activity) {
        person.activity = member.activity;
        person.activity_cover = member.activity_cover ?? null;
        person.activity_since = member.activity_since ?? null;
      }
      if (!server.group && !person.servers.some(s => s.id === server.id)) person.servers.push({ id: server.id, name: server.name });
      people.set(member.id, person);
    }
  }
  return people;
}

function mutualServers(people, userId) {
  const person = people.get(userId);
  return person ? person.servers.slice() : [];
}

function groupMembers(members, roles) {
  const hoisted = (roles || []).filter(r => r.hoist).sort((a, b) => b.position - a.position);
  const isOnline = m => m.presence !== "offline" && m.presence !== "invisible";
  const groups = hoisted.map(role => ({ id: role.id, title: role.name, color: role.color || null, members: [] }));
  const online = { id: "online", title: t("ui.online"), color: null, members: [] };
  const offline = { id: "offline", title: t("ui.offline-2"), color: null, members: [], dim: true };
  for (const member of members) {
    if (!isOnline(member)) {
      offline.members.push(member);
      continue;
    }
    const held = member.roles || [];
    const index = hoisted.findIndex(role => held.includes(role.id));
    (index === -1 ? online : groups[index]).members.push(member);
  }
  return [...groups, online, offline].filter(g => g.members.length);
}

function withOwnPresence(members, me) {
  if (!me) return members || [];
  const presence = me.presence || "online";
  return (members || []).map(member => (member.id === me.id && member.presence !== presence ? { ...member, presence } : member));
}

function inviteCandidates(people, friendIds, memberIds, query) {
  const needle = String(query || "").trim().toLowerCase();
  const friends = new Set(friendIds);
  const inServer = new Set(memberIds);
  return [...people.values()]
    .filter(p => !p.bot && !inServer.has(p.id))
    .filter(p => !needle || p.name.toLowerCase().includes(needle))
    .map(p => ({ ...p, friend: friends.has(p.id) }))
    .sort((a, b) => b.friend - a.friend || (a.presence === "offline") - (b.presence === "offline") || a.name.localeCompare(b.name));
}

const FRIEND_PICK_ORDER = { incoming: 0, none: 1, outgoing: 2 };

function friendCandidates(people, stateOf, query) {
  const needle = String(query || "").trim().toLowerCase();
  return [...people.values()]
    .filter(p => !p.bot && (!needle || p.name.toLowerCase().includes(needle)))
    .map(p => ({ ...p, friendState: stateOf(p.id) }))
    .filter(p => p.friendState in FRIEND_PICK_ORDER)
    .sort((a, b) => FRIEND_PICK_ORDER[a.friendState] - FRIEND_PICK_ORDER[b.friendState] || (a.presence === "offline") - (b.presence === "offline") || a.name.localeCompare(b.name));
}

function dmListEmptyWords({ query, threads, matches, extra }) {
  if (!query) return threads ? null : "ui.your-conversations-will-show-up-here";
  return matches || extra ? null : "ui.no-conversations-match";
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { indexPeople, mutualServers, groupMembers, inviteCandidates, withOwnPresence, friendCandidates, dmListEmptyWords };
}
