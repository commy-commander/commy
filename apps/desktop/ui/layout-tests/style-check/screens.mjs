export const SCREENS = [
  {
    name: "chat",
    on: "all",
    open: async () => {
      const server = Object.values(mock.servers).find(s => s.name === "Rust Hangout");
      server.needs_rules = false;
      await selectServer(server.id);
      await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
    },
  },
  {
    name: "messages tab",
    on: "phone",
    open: async () => { await setPhoneTab("messages"); },
    close: async () => { await setPhoneTab("home"); },
  },
  {
    name: "you tab",
    on: "phone",
    open: async () => { await setPhoneTab("you"); },
    close: async () => { await setPhoneTab("home"); },
  },
  {
    name: "server menu",
    on: "all",
    keyboard: false,
    open: () => openServerMenu(state.currentServer, 80, 80),
  },
  {
    name: "channel menu",
    on: "all",
    keyboard: false,
    open: () => openChannelMenu(state.currentServer.channels.find(c => c.kind === "text"), 80, 80),
  },
  {
    name: "member menu",
    on: "all",
    keyboard: false,
    open: () => openMemberMenu(state.currentServer.members.find(m => m.id === "m2"), 80, 80),
  },
  {
    name: "message menu",
    on: "all",
    keyboard: false,
    open: () => {
      const msg = [...document.querySelectorAll(".msg")].find(node => node.querySelector(":scope > .msg-actions"));
      const bar = msg.querySelector(":scope > .msg-actions");
      openMessageMenu(messageOfActions.get(bar), msg, null, actionsOfBar.get(bar));
    },
  },
  {
    name: "message being edited",
    on: "all",
    open: async () => {
      if (studioSlim()) setPhonePane("chat", { fromHistory: true });
      startEditMessage(state.renderedMessages.filter(isOwnMessage).at(-1).id);
    },
    close: () => {
      if (document.activeElement) document.activeElement.blur();
      renderMessages(state.renderedMessages);
      if (studioSlim()) setPhonePane("list", { fromHistory: true });
    },
  },
  {
    name: "profile card",
    on: "all",
    keyboard: false,
    open: () => openMemberCard(fullMember(state.currentServer.members.find(member => member.id === "m1")), { getBoundingClientRect: () => ({ left: 200, top: 200, right: 240, bottom: 240, width: 40, height: 40 }) }),
  },
  {
    name: "emoji picker",
    on: "all",
    keyboard: false,
    open: () => openEmojiPop(document.getElementById("channel-list"), () => {}),
  },
  {
    name: "user settings",
    on: "all",
    open: () => openUserSettings(),
  },
  {
    name: "accessibility settings",
    on: "all",
    open: () => openUserSettings("accessibility"),
  },
  {
    name: "sounds settings",
    on: "all",
    open: () => openUserSettings("sounds"),
  },
  {
    name: "voice settings",
    on: "all",
    open: () => openUserSettings("voice"),
  },
  {
    name: "server settings",
    on: "all",
    open: () => openServerSettings(),
  },
  {
    name: "bots settings",
    on: "all",
    open: () => openServerSettings("bots"),
  },
  {
    name: "Cosmo in the Store",
    on: "all",
    open: async () => {
      await openBotStore();
      await openStoreBot("cosmo");
      const free = botStore.choices.find(choice => choice.can && !choice.on);
      if (free) document.getElementById("store-addon-server").value = free.id;
      paintStoreAddonButton();
    },
    close: async () => {
      hideModals();
      await new Promise(done => setTimeout(done));
      await phoneDialogStepsDone();
      if (studioSlim()) setPhonePane("list");
    },
  },
  {
    name: "soundboard",
    on: "all",
    keyboard: false,
    open: async () => {
      const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
      await selectChannel(voice);
      await toggleVoice(voice);
      await refreshCurrentServer();
      const pause = ms => new Promise(done => setTimeout(done, ms));
      if (studioSlim()) {
        await pause(300);
        openSheet("pt-voice-open");
        for (let waited = 0; !roomOpen() && waited < 3000; waited += 50) await pause(50);
      } else {
        await showCallGrid();
        placeVoiceRoom();
      }
      await toggleSoundboardPop();
      document.getElementById("toast").classList.add("hidden");
    },
    close: async () => {
      if (!studioSlim()) document.getElementById("soundboard-pop").classList.add("hidden");
      const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
      if (state.voiceChannelId) await toggleVoice(voice);
      for (let waited = 0; state.voiceChannelId && waited < 3000; waited += 50) await new Promise(done => setTimeout(done, 50));
      await refreshCurrentServer();
      await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
      document.getElementById("toast").classList.add("hidden");
    },
  },
  {
    name: "sounds and expressions",
    on: "all",
    open: () => openServerSettings("sounds-expressions"),
  },
  {
    name: "voice room",
    on: "all",
    open: async () => {
      const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
      await selectChannel(voice);
      await toggleVoice(voice);
      await refreshCurrentServer();
      await showCallGrid();
      placeVoiceRoom();
    },
    close: async () => {
      const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
      if (state.voiceChannelId) await toggleVoice(voice);
      for (let waited = 0; state.voiceChannelId && waited < 3000; waited += 50) await new Promise(done => setTimeout(done, 50));
      await refreshCurrentServer();
      await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
    },
  },
  {
    name: "talking to the pet",
    on: "all",
    open: async () => {
      const server = mock.servers[state.currentServer.id];
      server.members.push({ id: "bot-buddy", name: "Cosmo", presence: "online", custom_status: "", bot: true, roles: [] });
      server.pet = { ...server.pet, voice: "bot-buddy", out_loud: true };
      const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
      await selectChannel(voice);
      await toggleVoice(voice);
      await refreshCurrentServer();
      const pause = ms => new Promise(done => setTimeout(done, ms));
      if (studioSlim()) {
        await pause(300);
        openSheet("pt-voice-open");
        for (let waited = 0; !roomOpen() && waited < 3000; waited += 50) await pause(50);
      } else {
        await showCallGrid();
        placeVoiceRoom();
      }
      onPetLine({ pet: "bot-buddy", step: "listening", with: null, over: null });
    },
    close: async () => {
      const voice = state.currentServer.channels.find(channel => channel.kind === "voice");
      if (studioSlim()) closeSheets();
      if (state.voiceChannelId) await toggleVoice(voice);
      for (let waited = 0; state.voiceChannelId && waited < 3000; waited += 50) await new Promise(done => setTimeout(done, 50));
      const server = mock.servers[state.currentServer.id];
      server.members = server.members.filter(member => member.id !== "bot-buddy");
      server.pet = { ...server.pet, voice: null, out_loud: false };
      await refreshCurrentServer();
      await selectChannel(state.currentServer.channels.find(c => c.name === "welcome"));
    },
  },
  {
    name: "server pet settings",
    on: "touch",
    keyboard: false,
    open: async () => {
      openServerSettings();
      await new Promise(done => setTimeout(done, 300));
      document.getElementById("pet-save").scrollIntoView({ block: "center" });
    },
  },
  {
    name: "bot in the store",
    on: "touch",
    keyboard: false,
    open: () => openStoreBot("airlock"),
  },
];

export function screensFor(layoutName, groups, wanted) {
  return SCREENS.filter(screen => groups[screen.on].includes(layoutName)).filter(screen => !wanted || wanted.includes(screen.name));
}
