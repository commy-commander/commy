import { giveEveryoneLongNames, joinVoiceRoom, settle } from "../sweep.mjs";

async function rustHangout(go, { rules = false, channel = "welcome" } = {}) {
  await go.page.evaluate(async ({ rules, channel, phone }) => {
    const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
    server.needs_rules = rules;
    await selectServer(server.id);
    hideModals();
    if (!phone) await selectChannel(state.currentServer.channels.find(c => c.name === channel));
    hideModals();
  }, { rules, channel, phone: Boolean(go.layout.phone) });
  await settle(go.page, 400);
  if (go.layout.phone) {
    await go.tap(`#${channel}`, [`#channel-list .channel:has-text("${channel}")`]);
    await go.page.evaluate(() => hideModals());
    await settle(go.page, 300);
  }
}

async function openServerMenuByTap(go) {
  if (go.layout.phone) await go.tap("Back", ["#phone-back"], { optional: true });
  if (go.layout.phone && await go.tap("the server name", ["#server-name"], { optional: true })) {
    if (await go.tap("Server options", ["#pt-servers-options"], { optional: true })) return;
  }
  await go.page.evaluate(() => { hideModals(); closeFloating(); if (typeof closeServerSwitcher === "function") closeServerSwitcher(); });
  await go.tap("the server icon", [".server-icon.active", ".server-icon.selected", `.server-icon[title^="${"Rust"}"]`], { press: "long" });
}

export const FLOWS = {
  "rules-card": {
    about: "A server that asks new members to accept its rules, with messages still waiting to arrive",
    steps: [
      { name: "chat with the rules card", run: go => rustHangout(go, { rules: true }) },
      { name: "read rules", run: go => go.tap("Read Rules", ["#rules-gate-open"]) },
    ],
  },
  chat: {
    about: "Reading and scrolling a busy channel, then opening a message's actions",
    steps: [
      { name: "channel", swipe: true, run: go => rustHangout(go) },
      { name: "message actions", run: go => go.tap("a message", [".msg:has-text('Patch notes')", ".message:has-text('Patch notes')"], { press: "long" }) },
    ],
  },
  "server-menu": {
    about: "Server menu, then Invite People and copying the link",
    steps: [
      { name: "server", run: go => rustHangout(go) },
      { name: "server menu", run: go => openServerMenuByTap(go) },
      { name: "invite", run: go => go.tap("Invite People", ["#sm-invite"]) },
      { name: "copy link", run: go => go.tap("Copy Invite Link", ["#invite-link-copy"], { expect: "clipboard" }) },
    ],
  },
  "members-roles": {
    about: "Server settings, Members, giving someone a role",
    steps: [
      { name: "server menu", run: async go => { await rustHangout(go); await openServerMenuByTap(go); } },
      { name: "settings", run: go => go.tap("Server Settings", ["#sm-settings"]) },
      { name: "members", run: go => go.tap("Members", ["#tab-members"]) },
      { name: "role chip", run: go => go.tap("a role chip", [".role-chips .role-chip:not(.picked)", ".role-chips button"]) },
      { name: "roles", run: async go => {
        if (go.layout.phone) await go.tap("Back", [".settings-phone-back"]);
        await go.tap("Roles", ["#tab-roles"]);
      } },
    ],
  },
  "voice-room": {
    about: "Joining voice and reaching Activities and Watch together",
    steps: [
      { name: "voice room", run: async go => {
        await rustHangout(go);
        await joinVoiceRoom(go.page);
        if (go.layout.phone) await go.tap("the room", ["#pt-room-chip"]);
      } },
      { name: "more", only: "phone", run: go => go.tap("More", ["[data-room-key=more]"]) },
      { name: "activities", run: go => go.layout.phone ? go.tap("Activities", ["[data-room-menu=activities]"]) : go.tap("Activities", ["#vr-activities"]) },
    ],
  },
  "friend-requests": {
    about: "Opening messages and accepting a friend request",
    steps: [
      { name: "messages", run: go => go.layout.phone ? go.tap("Messages", [".hzn-tabs .tab[data-tab=messages]"]) : go.tap("DMs", ["#home-btn"]) },
      { name: "accept", run: go => go.tap("Accept", ["button:text-is('Accept')", "[aria-label='Accept']", "button[title='Accept']"]) },
    ],
  },
  "long-names": {
    about: "Every name filled to the longest the app accepts",
    steps: [
      { name: "server", run: async go => { await rustHangout(go); await giveEveryoneLongNames(go.page); await settle(go.page, 400); } },
      { name: "server menu", run: go => openServerMenuByTap(go) },
      { name: "member card", run: async go => {
        await go.page.evaluate(() => { hideModals(); closeFloating(); openMemberCard(fullMember(state.currentServer.members.find(member => member.id === "m1")), { getBoundingClientRect: () => ({ left: 200, top: 200, right: 240, bottom: 240, width: 40, height: 40 }) }); });
        await settle(go.page, 400);
      } },
      { name: "messages", run: async go => {
        await go.page.evaluate(() => { hideModals(); closeFloating(); });
        if (go.layout.phone) await go.tap("Back", ["#phone-back"], { optional: true });
        if (go.layout.phone) await go.tap("Messages", [".hzn-tabs .tab[data-tab=messages]"]);
        else await go.tap("DMs", ["#home-btn"]);
      } },
    ],
  },
  profile: {
    about: "Your profile settings",
    steps: [
      { name: "profile", run: async go => { await go.page.evaluate(() => openUserSettings("profile")); await settle(go.page, 400); } },
    ],
  },
};

export function pickFlows(names) {
  if (!names) return Object.entries(FLOWS);
  const wanted = names.split(",").map(name => name.trim());
  for (const name of wanted) if (!FLOWS[name]) throw new Error(`unknown flow ${name}; known: ${Object.keys(FLOWS).join(", ")}`);
  return wanted.map(name => [name, FLOWS[name]]);
}
