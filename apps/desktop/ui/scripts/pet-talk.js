const PET_TALKER_NAME = "Buddy";
const PET_TALK_AGAIN_MS = 3000;
const PET_TALK_JOIN_TRIES = 40;
const PET_TALK_SIGN_IN_MS = 15 * 60 * 1000;
const PET_TALK_KEYS_PAGE = "https://openrouter.ai/settings/keys";

const PET_LOW_COST = 0.5;
const PET_MANNER_STARTS = ["cheerful", "host", "calm", "pirate"];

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

function petPrice(choice) {
  return choice && typeof choice.price === "number" ? petMoney(choice.price) : null;
}

function petModelGroups(choices) {
  const priced = choices.filter(petPrice).sort((a, b) => a.price - b.price);
  const unpriced = choices.filter(choice => !petPrice(choice));
  if (!priced.length) return [{ title: null, choices: unpriced }];
  return [
    { title: "pet.models-cheap", choices: priced.filter(choice => choice.price < PET_LOW_COST) },
    { title: "pet.models-more", choices: priced.filter(choice => choice.price >= PET_LOW_COST) },
    { title: "pet.models-unknown", choices: unpriced },
  ].filter(group => group.choices.length);
}

function petMannerFrom(written, start, starts) {
  const own = written.trim();
  if (!own || starts.includes(own)) return start;
  return own.includes(start) ? own : `${own}\n${start}`;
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

function petTalkAsk(ask, words = null) {
  return invoke("pet_talk", { serverId: petTalk.serverId, ask, words, botKey: petTalk.talker.key });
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
    toast(storeAddError(err, server.pet));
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

async function petTalkChange(ask, words = null) {
  let done = false;
  try {
    const said = await petTalkAsk(ask, words);
    done = said.status === "ok";
    if (done) petTalk.look = said;
  } catch (err) {
    toast(String(err));
  }
  renderPetTalk();
  return done;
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

function petTalkMember(server) {
  return petTalk.talker ? server.members.find(member => member.id === petTalk.talker.user) : null;
}

function petDisconnectText(name) {
  return t("pet.disconnect-text", { name });
}

function petGoodbyeText(name, server) {
  const leaving = t("pet.goodbye-text", { name, server });
  return petTalkConnected() ? `${leaving} ${petDisconnectText(name)}` : leaving;
}

function askPetSilence(title, text, label, run) {
  const server = petTalkServer();
  if (!server || !server.pet) return;
  const name = server.pet.name;
  askModeration({
    title: t(title, { name }),
    member: petTalkMember(server) || { id: server.id, name },
    text: text(name, shownServerName(server)),
    label: t(label),
    run: async () => {
      await run(server, name);
      return true;
    },
  });
  paintPetFace($("moderate-who").firstChild, server.pet);
}

function paintPetFace(avatar, pet) {
  const face = el("span", "avatar-face pet-face");
  face.innerHTML = petHeadSvg(pet.suit, pet.look);
  avatar.classList.remove("face-avatar");
  avatar.replaceChildren(face);
}

function confirmPetDisconnect() {
  askPetSilence("pet.disconnect-title", petDisconnectText, "pet.disconnect", async (server, name) => {
    await petTalkEnd(server);
    await refreshCurrentServer();
    renderPetTalk();
    toast(t("pet.disconnected", { name }));
  });
}

function confirmPetGoodbye() {
  askPetSilence("pet.goodbye-title", petGoodbyeText, "ui.say-goodbye", () => savePet(true));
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
    parts.push(row, petTalkBudget(name, look), petTalkModel(look), petTalkSpeech(name, look), petTalkManner(name, look));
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
  const choice = petModelChoices(look).find(choice => choice.id === look.model);
  const price = petPrice(choice);
  const line = price ? t("pet.model-now", { model: choice.name, price }) : choice ? choice.name : t("pet.model-text");
  return petTalkRow(t("pet.model"), line, petTalkChangeKey("pet.model", openPetModels));
}

function petTalkSpeech(name, look) {
  const voice = (look.voices || []).find(voice => voice.id === look.voice);
  const price = petPrice(voice);
  const line = !voice ? t("pet.speech-off", { name }) : price ? t("pet.speech-now", { voice: voice.name, price }) : voice.name;
  return petTalkRow(t("pet.speech"), line, petTalkChangeKey("pet.speech", openPetSpeech));
}

function openPetSpeech() {
  if (!petTalkConnected()) return;
  $("pet-speech-about").textContent = t("pet.speech-about", { name: petTalkServer().pet.name });
  renderPetSpeech();
  showModal("modal-pet-speech");
}

function petSpeechChoices(look) {
  const cost = voice => (petPrice(voice) ? voice.price : Infinity);
  return [{ id: "", name: t("pet.speech-none") }, ...[...(look.voices || [])].sort((a, b) => cost(a) - cost(b))];
}

function renderPetSpeech() {
  const now = petTalk.look.voice || "";
  $("pet-speech-list").replaceChildren(...petSpeechChoices(petTalk.look).map(voice => petChoiceRow(voice, voice.id === now, "voice", renderPetSpeech)));
}

function petTalkManner(name, look) {
  const row = petTalkRow(t("pet.manner", { name }), look.manner || t("pet.manner-usual"), petTalkChangeKey("pet.manner", openPetManner));
  row.classList.add("pet-talk-manner");
  return row;
}

function petTalkChangeKey(title, open) {
  const key = petTalkButton(t("pet.change"), "btn-secondary", open);
  key.setAttribute("aria-label", t("pet.change-what", { what: t(title, { name: petTalkServer().pet.name }) }));
  return key;
}

const PET_MODEL_MAKERS = { "z-ai": "Z.ai", deepseek: "DeepSeek", openai: "OpenAI", mistralai: "Mistral", anthropic: "Anthropic", google: "Google", microsoft: "Microsoft", elevenlabs: "ElevenLabs" };
const PET_SMART_MODELS = ["anthropic/claude-sonnet-5.6"];

function petModelNote(id) {
  const maker = PET_MODEL_MAKERS[id.split("/")[0]];
  if (!maker) return null;
  return t(PET_SMART_MODELS.includes(id) ? "pet.model-by-smart" : "pet.model-by", { maker });
}

function openPetModels() {
  if (!petTalkConnected()) return;
  renderPetModels();
  showModal("modal-pet-model");
}

function renderPetModels() {
  const look = petTalk.look;
  $("pet-model-list").replaceChildren(...petModelGroups(petModelChoices(look)).flatMap(group => {
    const rows = group.choices.map(choice => petChoiceRow(choice, choice.id === look.model, "model", renderPetModels));
    return group.title ? [el("div", "notify-label", t(group.title)), ...rows] : rows;
  }));
}

function petChoiceRow(choice, picked, ask, again) {
  const row = el("button", `notify-level${picked ? " picked" : ""}`);
  row.type = "button";
  row.setAttribute("role", "radio");
  row.setAttribute("aria-checked", String(picked));
  const words = el("span");
  words.append(el("span", "notify-level-name", choice.name));
  const note = petModelNote(choice.id);
  if (note) words.append(el("span", "notify-level-sub", note));
  row.append(el("span", "notify-mark"), words);
  const price = petPrice(choice);
  if (price) row.append(el("strong", "pet-model-price", price));
  row.onclick = async () => {
    if (picked) return;
    await petTalkChange(ask, choice.id);
    if (petTalkConnected()) again();
  };
  return row;
}

function openPetManner() {
  if (!petTalkConnected()) return;
  const name = petTalkServer().pet.name;
  const words = $("pet-manner-words");
  $("pet-manner-title").textContent = t("pet.manner", { name });
  $("pet-manner-about").textContent = t("pet.manner-about", { name });
  words.value = petTalk.look.manner || "";
  $("pet-manner-starts").replaceChildren(...PET_MANNER_STARTS.map(start => {
    return petTalkButton(t(`pet.start-${start}`), "btn-secondary", () => {
      words.value = petMannerFrom(words.value, t(`pet.start-${start}-words`), PET_MANNER_STARTS.map(other => t(`pet.start-${other}-words`))).slice(0, words.maxLength);
      renderPetMannerCount();
    });
  }));
  renderPetMannerCount();
  showModal("modal-pet-manner");
}

function renderPetMannerCount() {
  const words = $("pet-manner-words");
  $("pet-manner-count").textContent = t("pet.manner-count", { used: words.value.length, limit: words.maxLength });
}

async function savePetManner() {
  const save = $("pet-manner-save");
  save.disabled = true;
  const done = await petTalkChange("manner", $("pet-manner-words").value);
  save.disabled = false;
  if (done) hideModals();
}

function initPetTalk() {
  $("pet-model-done").onclick = hideModals;
  $("pet-speech-done").onclick = hideModals;
  $("pet-manner-cancel").onclick = hideModals;
  $("pet-manner-save").onclick = savePetManner;
  $("pet-manner-words").oninput = renderPetMannerCount;
}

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
  module.exports = { petTalkerIn, petCanTalk, petMoney, petBudget, petModelChoices, petModelGroups, petMannerFrom, petModelNote, PET_MANNER_STARTS, petVoiceIn, petSpeechChoices };
}
