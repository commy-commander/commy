const PET_TALKER_NAME = "Buddy";
const PET_TALK_AGAIN_MS = 3000;
const PET_TALK_JOIN_TRIES = 40;
const PET_TALK_SIGN_IN_MS = 15 * 60 * 1000;
const PET_TALK_KEYS_PAGE = "https://openrouter.ai/settings/keys";

const petTalk = { serverId: null, talker: null, look: null, step: "", page: null, timer: null, until: 0 };

function petTalkerIn(roster) {
  const bots = (roster && roster.bots) || [];
  const found = bots.find(bot => String(bot.name || "").toLowerCase() === PET_TALKER_NAME.toLowerCase());
  return found && found.user && found.key ? { user: found.user, key: found.key } : null;
}

function petCanTalk(server, talker) {
  return Boolean(talker && server && server.pet && server.can_manage_server);
}

function petMoney(amount) {
  if (amount > 0 && amount < 0.01) return "<$0.01";
  return `$${amount.toFixed(2)}`;
}

function petBudget(name, look) {
  if (!look || typeof look.used !== "number") return { line: t("pet.budget-unknown"), part: null };
  const used = petMoney(look.used);
  if (typeof look.limit !== "number") return { line: t("pet.budget-open", { used }), part: null };
  const spent = look.limit <= 0 || look.used >= look.limit;
  const limit = petMoney(look.limit);
  return { line: t(spent ? "pet.budget-spent" : "pet.budget", { name, used, limit }), part: spent ? 1 : look.used / look.limit };
}

function petModelChoices(look) {
  const choices = (look && look.choices) || [];
  if (!look || !look.model || choices.some(choice => choice.id === look.model)) return choices;
  return [...choices, { id: look.model, name: look.model, about: "" }];
}

function petVoiceIn(server, userId) {
  return Boolean(server && server.pet && server.pet.voice && server.pet.voice === userId);
}

function petVoiceOf(userId) {
  const server = [state.currentServer, state.voiceServer].find(place => petVoiceIn(place, userId));
  return server ? server.pet : null;
}

function aiTag() {
  const chip = el("span", "bot-tag ai-tag", t("pet.ai"));
  chip.title = t("pet.ai-title");
  return chip;
}

function petTalkServer() {
  const server = state.currentServer;
  return server && server.id === petTalk.serverId ? server : null;
}

function petTalkAsk(ask, model = null) {
  return invoke("pet_talk", { serverId: petTalk.serverId, ask, model, botKey: petTalk.talker.key });
}

function petTalkStop() {
  clearTimeout(petTalk.timer);
  Object.assign(petTalk, { step: "", page: null, timer: null, until: 0 });
}

function petTalkerHere(server) {
  return server.members.some(member => member.id === petTalk.talker.user);
}

async function loadPetTalk(server) {
  if (petTalk.serverId !== server.id) {
    petTalkStop();
    Object.assign(petTalk, { serverId: server.id, talker: null, look: null });
  }
  renderPetTalk();
  if (!server.pet || !server.can_manage_server) return;
  const roster = await invoke("store_crew").catch(() => null);
  if (petTalk.serverId !== server.id) return;
  petTalk.talker = petTalkerIn(roster);
  renderPetTalk();
  if (!petTalk.talker || !petTalkerHere(server) || petTalk.step) return;
  await petTalkLook().catch(() => {});
}

async function petTalkLook() {
  const serverId = petTalk.serverId;
  const said = await petTalkAsk("look");
  if (petTalk.serverId !== serverId) return null;
  petTalk.look = said.status === "ok" ? said : null;
  if (petTalk.look && petTalk.look.connected) await petTalkGiveVoice();
  renderPetTalk();
  return petTalk.look;
}

async function petTalkGiveVoice() {
  const server = petTalkServer();
  if (!server || !server.pet || server.pet.voice === petTalk.talker.user) return;
  try {
    await invoke("set_pet_voice", { serverId: server.id, bot: petTalk.talker.user });
    await refreshCurrentServer();
  } catch {}
}

async function petTalkConnect() {
  const server = petTalkServer();
  if (!server || petTalk.step) return;
  petTalk.step = "joining";
  renderPetTalk();
  try {
    if (!petTalkerHere(server)) {
      await invoke("add_store_bot", { serverId: server.id, bot: PET_TALKER_NAME, botUser: petTalk.talker.user, botKey: petTalk.talker.key });
    }
    const page = await petTalkPage(server.id);
    if (!page) return;
    Object.assign(petTalk, { step: "sign-in", page, until: Date.now() + PET_TALK_SIGN_IN_MS });
    renderPetTalk();
    petTalkOpenPage();
    petTalkWatch(server.id);
  } catch (err) {
    if (petTalk.serverId !== server.id) return;
    petTalkStop();
    renderPetTalk();
    toast(String(err));
  }
}

async function petTalkPage(serverId) {
  for (let tries = 0; tries < PET_TALK_JOIN_TRIES; tries++) {
    const said = await petTalkAsk("connect");
    if (petTalk.serverId !== serverId || petTalk.step !== "joining") return null;
    if (said.page) return said.page;
    await new Promise(done => { petTalk.timer = setTimeout(done, PET_TALK_AGAIN_MS); });
    if (petTalk.serverId !== serverId || petTalk.step !== "joining") return null;
  }
  throw t("pet.still-joining", { name: petTalkServer().pet.name });
}

function petTalkOpenPage() {
  if (petTalk.page) invoke("open_url", { url: petTalk.page }).catch(err => toast(String(err)));
}

function petTalkWatch(serverId) {
  clearTimeout(petTalk.timer);
  petTalk.timer = setTimeout(async () => {
    const look = await petTalkAsk("look").catch(() => null);
    if (petTalk.serverId !== serverId || petTalk.step !== "sign-in") return;
    if (look && look.connected && look.account !== "refused") {
      petTalkStop();
      petTalk.look = look;
      await petTalkGiveVoice();
      renderPetTalk();
      const server = petTalkServer();
      if (server && server.pet) toast(t("pet.can-talk", { name: server.pet.name }));
    } else if (Date.now() < petTalk.until) {
      petTalkWatch(serverId);
    } else {
      petTalkStop();
      renderPetTalk();
    }
  }, PET_TALK_AGAIN_MS);
}

async function petTalkChange(ask, model = null) {
  try {
    const said = await petTalkAsk(ask, model);
    if (said.status === "ok") petTalk.look = said;
  } catch (err) {
    toast(String(err));
  }
  renderPetTalk();
}

async function petTalkEnd(server) {
  const bot = server.members.find(member => member.id === petTalk.talker.user);
  if (bot) await petTalkAsk("disconnect");
  if (server.pet && server.pet.voice) await invoke("set_pet_voice", { serverId: server.id, bot: null });
  if (bot && server.can_kick) await invoke("kick_member", { serverId: server.id, userId: bot.id }).catch(() => {});
  petTalkStop();
  petTalk.look = null;
}

function petTalkConnected() {
  return Boolean(petTalkServer() && petTalk.look && petTalk.look.connected);
}

function askPetSilence(title, label, run) {
  const server = petTalkServer();
  if (!server || !server.pet) return;
  const name = server.pet.name;
  askModeration({
    title: t(title, { name }),
    member: server.members.find(member => member.id === petTalk.talker.user) || { id: petTalk.talker.user, name },
    text: t("pet.disconnect-text", { name }),
    label: t(label),
    run: async () => {
      await run(server, name);
      return true;
    },
  });
}

function confirmPetDisconnect() {
  askPetSilence("pet.disconnect-title", "pet.disconnect", async (server, name) => {
    await petTalkEnd(server);
    await refreshCurrentServer();
    renderPetTalk();
    toast(t("pet.disconnected", { name }));
  });
}

function confirmPetGoodbye() {
  askPetSilence("pet.goodbye-title", "ui.say-goodbye", () => savePet(true));
}

function petTalkButton(label, cls, onclick, icon = null) {
  const button = el("button", cls, label);
  button.type = "button";
  if (icon) button.appendChild(svgIcon(icon, 16));
  button.onclick = onclick;
  return button;
}

function petTalkFact(title, text) {
  const fact = el("div");
  fact.append(el("div", "setting-title", title), el("div", "setting-sub", text));
  return fact;
}

function petTalkRow(title, text, control) {
  const row = el("div", "setting-row");
  row.append(petTalkFact(title, text), control);
  return row;
}

function petTalkIntro(name) {
  const facts = [["sends", "sends-text"], ["gets", "gets-text"], ["costs", "costs-text"]];
  return [
    el("div", "setting-sub", t("pet.intro", { name })),
    ...facts.map(([title, text]) => petTalkFact(t(`pet.${title}`), t(`pet.${text}`, { name }))),
    petTalkButton(t("pet.connect"), "btn-primary pet-talk-key pet-talk-main", petTalkConnect),
  ];
}

function petTalkWaiting(name) {
  const status = el("div");
  status.setAttribute("role", "status");
  const signing = petTalk.step === "sign-in";
  status.append(el("div", "setting-title", signing ? t("pet.finish") : t("pet.joining", { name })), el("div", "setting-sub", signing ? t("pet.finish-text") : t("pet.joining-text")));
  const actions = el("div", "form-actions");
  actions.append(petTalkButton(t("signin.cancel"), "btn-secondary", () => {
    petTalkStop();
    renderPetTalk();
  }));
  if (signing) actions.append(petTalkButton(t("pet.open"), "btn-primary pet-talk-key pet-talk-out", petTalkOpenPage, "openExternal"));
  return [status, actions];
}

function petTalkSettings(name) {
  const look = petTalk.look;
  const parts = [];
  const refused = look.account === "refused";
  if (!refused) {
    const talking = el("input", "switch");
    talking.type = "checkbox";
    talking.checked = Boolean(look.talking);
    talking.setAttribute("aria-label", t("pet.talking"));
    talking.onchange = () => petTalkChange(talking.checked ? "resume" : "pause");
    const row = el("label", "setting-row");
    row.append(petTalkFact(t("pet.talking"), t(look.talking ? "pet.talking-on" : "pet.talking-off", { name })), talking);
    parts.push(row, petTalkBudget(name, look), petTalkModel(look));
  }
  const by = petTalkServer().members.find(member => member.id === look.by);
  const mine = !by || (state.user && by.id === state.user.id);
  const status = refused ? t("pet.refused", { name }) : mine ? t("pet.connected") : t("pet.connected-by", { name: by.name });
  const actions = el("div", "pet-talk-account");
  if (refused) actions.append(petTalkButton(t("pet.connect-again"), "btn-primary", petTalkConnect));
  actions.append(petTalkButton(t("pet.disconnect"), "btn-danger", confirmPetDisconnect));
  parts.push(petTalkRow("OpenRouter", status, actions));
  return parts;
}

function petTalkBudget(name, look) {
  const budget = petBudget(name, look);
  const box = petTalkFact(t("pet.limit"), budget.line);
  box.className = "pet-talk-budget";
  if (budget.part !== null) {
    const bar = el("div", "pet-bar");
    const fill = el("span");
    fill.style.width = `${Math.round(budget.part * 100)}%`;
    bar.appendChild(fill);
    box.appendChild(bar);
  }
  box.appendChild(petTalkButton(t("pet.limit-change"), "btn-secondary pet-talk-out", () => invoke("open_url", { url: PET_TALK_KEYS_PAGE }).catch(err => toast(String(err))), "openExternal"));
  return box;
}

function petTalkModel(look) {
  const choices = petModelChoices(look);
  const pick = el("select", "compact-select");
  pick.setAttribute("aria-label", t("pet.model"));
  for (const choice of choices) {
    const option = el("option", null, choice.name);
    option.value = choice.id;
    option.selected = choice.id === look.model;
    pick.appendChild(option);
  }
  pick.onchange = () => petTalkChange("model", pick.value);
  const current = PET_MODEL_NOTES[look.model];
  return petTalkRow(t("pet.model"), current ? t(current) : t("pet.model-text"), pick);
}

const PET_MODEL_NOTES = {
  "anthropic/claude-haiku-5.5": "pet.model-quick-cheap",
  "anthropic/claude-sonnet-5.6": "pet.model-smart",
  "google/gemini-3.8-flash": "pet.model-quick",
  "mistralai/mistral-5-flash": "pet.model-quick-cheap",
  "deepseek/deepseek-v4.1-flash": "pet.model-quick-cheap",
};

function renderPetTalk() {
  const server = petTalkServer();
  const shown = petCanTalk(server, petTalk.talker);
  $("pet-talk-title").classList.toggle("hidden", !shown);
  const card = $("pet-talk-card");
  card.classList.toggle("hidden", !shown);
  if (!shown) return card.replaceChildren();
  const name = server.pet.name;
  const [before, after] = t("pet.talk-title", { name: "\n" }).split("\n");
  $("pet-talk-title").replaceChildren(before, el("span", "pet-talk-name", name), after);
  const parts = petTalk.step ? petTalkWaiting(name) : petTalkConnected() ? petTalkSettings(name) : petTalkIntro(name);
  card.replaceChildren(...parts);
}

if (typeof module !== "undefined") {
  module.exports = { petTalkerIn, petCanTalk, petMoney, petBudget, petModelChoices, petVoiceIn };
}
