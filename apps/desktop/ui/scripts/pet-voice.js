const PET_VOICE_ASKED = "commy.pet-voice.asked";
const PET_VOICE_WORDS = "1";
const PET_VOICE_COMES_MS = 25 * 1000;
const PET_VOICE_RESTS_MS = 60 * 1000;

const petVoice = { channel: null, line: null, trouble: "", timer: null, said: "", key: null, server: null };

function petOutLoud(server) {
  return Boolean(server && server.pet && server.pet.voice && server.pet.out_loud);
}

function petMicOff(mic) {
  if (mic.muted || mic.afk || mic.hand) return "pet.voice-mic-off";
  return mic.talk && !mic.talking ? "pet.voice-mic-hold" : "";
}

function petVoiceStep(line, trouble) {
  if (line && line.step === "listening") return "listening";
  if (line && line.step === "asking") return "coming";
  if (line && line.with) return "taken";
  return trouble || (line && line.over && line.over !== "quiet" && line.over !== "busy") ? "trouble" : "off";
}

const PET_VOICE_TROUBLES = { time_up: "pet.voice-time-up", out_of_credit: "pet.voice-no-credit", key_refused: "pet.voice-refused" };

function petVoiceRests(line) {
  return Boolean(line && (line.over === "out_of_credit" || line.over === "key_refused"));
}

function petVoiceWords({ line, trouble, name, talker, mic }) {
  const step = petVoiceStep(line, trouble);
  const quiet = step === "listening" ? petMicOff(mic || {}) : "";
  const words = {
    listening: ["pet.voice-listening", quiet || "pet.voice-everyone"],
    coming: ["pet.voice-coming", "pet.voice-coming-text"],
    taken: [null, "pet.voice-taken"],
    trouble: [null, trouble || PET_VOICE_TROUBLES[line && line.over] || "pet.voice-trouble"],
    off: [null, "pet.voice-about"],
  }[step];
  return { step, title: words[0] ? t(words[0], { name }) : name, note: t(words[1], { name, talker: talker || t("ui.someone") }), micOff: Boolean(quiet), rests: step === "trouble" && petVoiceRests(line) };
}

function petVoiceServer() {
  const place = state.voiceServer;
  if (!place || place.call || !state.voiceChannelId) return null;
  if (state.currentServer && state.currentServer.id === place.id) petVoice.server = state.currentServer;
  const server = petVoice.server;
  return server && server.id === place.id && petOutLoud(server) ? server : null;
}

function petVoiceView() {
  const server = petVoiceServer();
  if (!server) return null;
  if (petVoice.channel !== state.voiceChannelId) petVoiceForget();
  const line = petVoice.line;
  const talker = line && line.with && server.members.find(member => member.id === line.with);
  return { id: server.pet.voice, name: server.pet.name, ...petVoiceWords({ line, trouble: petVoice.trouble, name: server.pet.name, talker: talker && talker.name, mic: roomVoice() }) };
}

function petVoiceForget() {
  clearTimeout(petVoice.timer);
  Object.assign(petVoice, { channel: state.voiceChannelId, line: null, trouble: "", timer: null });
}

function petVoiceAsked() {
  return `${PET_VOICE_ASKED}.${state.user ? state.user.id : ""}`;
}

function pressPetTalk() {
  const view = petVoiceView();
  if (!view) return;
  if (view.step === "listening" || view.step === "coming") return stopPetTalk();
  if (view.step === "taken" || view.rests) return;
  if (localStorage.getItem(petVoiceAsked()) === PET_VOICE_WORDS) return startPetTalk();
  $("pet-voice-title").textContent = t("pet.voice-ask", { name: view.name });
  $("pet-voice-hears").textContent = t("pet.voice-ask-hears", { name: view.name });
  $("pet-voice-goes").textContent = t("pet.voice-ask-goes", { name: view.name });
  $("pet-voice-yes").textContent = t("pet.voice-ask-yes", { name: view.name });
  showModal("modal-pet-voice");
}

function agreePetTalk() {
  localStorage.setItem(petVoiceAsked(), PET_VOICE_WORDS);
  hideModals();
  startPetTalk();
}

async function startPetTalk() {
  const server = petVoiceServer();
  if (!server) return;
  const channel = state.voiceChannelId;
  petVoiceForget();
  petVoice.line = { step: "asking" };
  paintPetVoice();
  petVoice.timer = setTimeout(() => endPetTalk(channel, "pet.voice-away"), PET_VOICE_COMES_MS);
  try {
    const said = await invoke("talk_to_pet", { serverId: server.id, pressed: true });
    if (said.here) return;
    const visit = await invoke("pet_talk", { serverId: server.id, ask: "visit", words: channel, botKey: await petVoiceKey() });
    if (visit.status !== "ok") await endPetTalk(channel, "pet.voice-trouble");
  } catch {
    await endPetTalk(channel, "pet.voice-trouble");
  }
}

async function petVoiceKey() {
  if (!petVoice.key) petVoice.key = (petTalkerIn(await invoke("store_crew")) || {}).key || null;
  return petVoice.key;
}

async function endPetTalk(channel, trouble) {
  if (petVoice.channel !== channel || petVoiceStep(petVoice.line, "") !== "coming") return;
  await stopPetTalk();
  petVoice.trouble = trouble;
  paintPetVoice();
}

async function stopPetTalk() {
  const server = petVoiceServer();
  petVoiceForget();
  paintPetVoice();
  if (server) await invoke("talk_to_pet", { serverId: server.id, pressed: false }).catch(() => {});
}

function onPetLine(line) {
  if (petVoice.channel !== state.voiceChannelId) petVoiceForget();
  petVoice.line = line;
  if (line.step !== "off") petVoice.trouble = "";
  if (line.step !== "asking") clearTimeout(petVoice.timer);
  if (petVoiceRests(line)) petVoice.timer = setTimeout(wakePetVoice, PET_VOICE_RESTS_MS);
  paintPetVoice();
}

function wakePetVoice() {
  petVoiceForget();
  paintPetVoice();
}

function paintPetVoice() {
  sayPetVoice();
  renderCamGrid();
  queueRoomPaint();
}

function sayPetVoice() {
  const view = petVoiceView();
  const step = view ? view.step : "off";
  if (step === petVoice.said) return;
  const spoken = { listening: view && view.title, trouble: view && view.note, off: petVoice.said === "listening" && view ? t("pet.voice-stopped", { name: view.name }) : "" }[step];
  petVoice.said = step;
  if (spoken) $("pet-voice-status").textContent = spoken;
  if (step === "trouble" && !petNoteShown()) toast(view.note);
}

function petNoteShown() {
  return studioSlim() ? roomOpen() : [...document.querySelectorAll(".vr-card.pet:not([data-snug])")].some(card => card.getClientRects().length);
}

function petVoiceKeyWords(view) {
  return view.step === "listening" ? t("ui.stop") : view.step === "coming" ? t("signin.cancel") : t("pet.voice-talk");
}

function paintPetVoiceKey(key, view, words) {
  const on = view.step === "listening" || view.step === "coming";
  key.textContent = words || petVoiceKeyWords(view);
  key.classList.toggle("hidden", view.step === "taken" || view.rests);
  key.classList.toggle("on", on);
  if (view.step === "coming") key.removeAttribute("aria-label");
  else key.setAttribute("aria-label", t(on ? "pet.voice-stop" : "pet.voice-ask-yes", { name: view.name }));
}

function petVoiceCard() {
  const card = el("div", "vr-card pet");
  const face = el("span", "vr-face");
  const key = petTalkButton("", "vr-pet-key", e => {
    e.stopPropagation();
    pressPetTalk();
  });
  const line = el("span", "vr-st");
  line.append(el("span", "vr-word"));
  const who = el("b", "vr-who");
  who.append(el("span", "long"), el("span", "short"));
  card.append(face, who, line, key);
  return card;
}

function petCardSnug({ form, w, h }) {
  return form === "tile" ? h < 160 : w < 300;
}

function petShortWord(view) {
  return view.micOff || view.step === "taken" ? view.note : view.name;
}

function paintPetVoiceCard(holder, view) {
  let card = holder.querySelector(".vr-card.pet");
  if (!view) return card && card.remove();
  card ||= petVoiceCard();
  if (card.dataset.user !== view.id || !card.querySelector(".vr-av")) {
    card.dataset.user = view.id;
    card.dataset.key = `person:${view.id}`;
    card.querySelector(".vr-face").replaceChildren(makeAvatar(view.id, view.name, "avatar vr-av"));
  }
  card.dataset.step = view.step;
  card.dataset.quiet = "";
  card.classList.toggle("speaking", state.speaking.has(view.id));
  card.querySelector(".long").textContent = view.title;
  card.querySelector(".short").textContent = petShortWord(view);
  card.querySelector(".vr-word").textContent = view.note;
  paintPetVoiceKey(card.querySelector(".vr-pet-key"), view);
  if (holder.lastElementChild !== card) holder.appendChild(card);
}

function paintRoomPet(view) {
  const stage = view && (view.step === "listening" || view.step === "coming");
  $("pt-room-pet").classList.toggle("hidden", !view || stage);
  $("pt-pet-stage").classList.toggle("hidden", !stage);
  $("pt-room-pet").parentNode.classList.toggle("pet-on", Boolean(stage));
  if (!view) return;
  const spot = $(stage ? "pt-pet-stage" : "pt-room-pet");
  const face = spot.querySelector(".pet-voice-face");
  if (face.dataset.user !== view.id || !face.firstChild) face.replaceChildren(makeAvatar(view.id, view.name, "avatar"));
  face.dataset.user = view.id;
  face.classList.toggle("speaking", state.speaking.has(view.id));
  spot.dataset.step = view.step;
  spot.querySelector("b").textContent = view.title;
  spot.querySelector("small").textContent = view.note;
  spot.querySelector("button").onclick = pressPetTalk;
  paintPetVoiceKey(spot.querySelector("button"), view, view.step === "listening" ? t("pet.voice-stop", { name: view.name }) : "");
}

function initPetVoice() {
  $("pet-voice-no").onclick = hideModals;
  $("pet-voice-yes").onclick = agreePetTalk;
}

if (typeof module !== "undefined") {
  module.exports = { petOutLoud, petMicOff, petVoiceStep, petVoiceWords, petCardSnug, petShortWord };
}
