const PET_SUITS = [
  { id: "white", get label() { return t("ui.moon-white"); }, color: "#e9e6dc" },
  { id: "orange", get label() { return t("ui.mars-orange"); }, color: "#ff8a3d" },
  { id: "blue", get label() { return t("ui.earth-blue"); }, color: "#4d9bff" },
  { id: "pink", get label() { return t("ui.nebula-pink"); }, color: "#ff6fb5" },
  { id: "green", get label() { return t("ui.aurora-green"); }, color: "#3ec98a" },
  { id: "purple", get label() { return t("ui.deep-space-purple"); }, color: "#9b7bff" },
];
const PET_NAME_MAX = 24;
const PET_HOUR = 60 * 60 * 1000;
const PET_SKEW = 5 * 60 * 1000;
const PET_CARES = [
  { kind: "feed", get label() { return t("ui.feed"); }, field: "fed", done: "munches a space snack" },
  { kind: "pat", get label() { return t("ui.pat"); }, field: "patted", done: "does a happy wiggle" },
  { kind: "play", get label() { return t("ui.pet-play"); }, field: "played", done: "chases a floating ball" },
];

function petSuitColor(suit) {
  return (PET_SUITS.find(s => s.id === suit) || PET_SUITS[0]).color;
}

function petAgo(at, now) {
  if (!at || at > now + PET_SKEW) return Infinity;
  return Math.max(0, now - at);
}

function petMood(pet, now) {
  if (!pet) return null;
  const name = pet.name;
  const last = pet.last || {};
  const fed = petAgo(last.fed, now);
  const fun = Math.min(petAgo(last.patted, now), petAgo(last.played, now));
  const cared = fed !== Infinity || fun !== Infinity;
  if (!cared && now - pet.adopted < PET_HOUR) return { mood: "new", line: `${name} just landed. Say hi!` };
  if (fed > 12 * PET_HOUR) return { mood: "hungry", line: `${name}'s tummy is rumbling.` };
  if (fun > 8 * PET_HOUR) return { mood: "bored", line: `${name} is floating around, looking for something to do.` };
  if (fun < PET_HOUR) return { mood: "happy", line: `${name} is doing zero-g flips.` };
  if (fed < PET_HOUR) return { mood: "full", line: `${name} is full and happy.` };
  return { mood: "content", line: `${name} is watching the stars.` };
}

function petCareWait(pet, kind, now) {
  const care = PET_CARES.find(c => c.kind === kind);
  if (!pet || !care) return 0;
  const mine = (pet.mine || {})[care.field] || 0;
  if (!mine) return 0;
  return Math.max(0, mine + (pet.cooldown_ms || 0) - now);
}

function petCareDone(pet, kind) {
  const care = PET_CARES.find(c => c.kind === kind);
  return pet && care ? `${pet.name} ${care.done}` : "";
}

function petLevelLabel(pet) {
  return pet ? t("ui.level", { level: pet.level }) : "";
}

function petProgress(pet) {
  if (!pet) return 0;
  const from = 3 * (pet.level - 1) * (pet.level - 1);
  const span = Math.max(1, pet.next_level_xp - from);
  return Math.min(1, Math.max(0, (pet.xp - from) / span));
}

function petCleanName(name) {
  return [...String(name || "").trim()].filter(c => !/[\u0000-\u001f\u007f-\u009f]/.test(c)).slice(0, PET_NAME_MAX).join("");
}

const PET_FACES = {
  new: { eyes: "M26 21.5a1.8 2.4 0 1 0 0.01 0zM38 21.5a1.8 2.4 0 1 0 0.01 0z", mouth: "M29 27.5 Q32 30 35 27.5" },
  happy: { eyes: "M24.5 23 Q26.5 20.5 28.5 23M35.5 23 Q37.5 20.5 39.5 23", mouth: "M28 27 Q32 31.5 36 27" },
  full: { eyes: "M24.5 22.5 Q26.5 21 28.5 22.5M35.5 22.5 Q37.5 21 39.5 22.5", mouth: "M29 27.5 Q32 30 35 27.5" },
  content: { eyes: "M26 21.5a1.8 2.4 0 1 0 0.01 0zM38 21.5a1.8 2.4 0 1 0 0.01 0z", mouth: "M29.5 28 Q32 29.5 34.5 28" },
  hungry: { eyes: "M26 21.5a1.8 2.4 0 1 0 0.01 0zM38 21.5a1.8 2.4 0 1 0 0.01 0z", mouth: "M32 26.5a2 2.2 0 1 0 0.01 0z" },
  bored: { eyes: "M24.5 22.5 H28.5M35.5 22.5 H39.5", mouth: "M29.5 28.5 H34.5" },
};

function petFace(face, ink, transform) {
  return `<g fill="none" stroke="${ink}" stroke-width="1.6" stroke-linecap="round"${transform ? ` transform="${transform}"` : ""}>`
    + `<path d="${face.eyes}" fill="${ink}"/><path d="${face.mouth}"/></g>`;
}

function astronautArt(color, face) {
  return `<g class="astro-float">`
    + `<rect x="15" y="33" width="8" height="16" rx="3" fill="${color}" opacity=".75"/>`
    + `<rect x="11" y="37" width="11" height="6" rx="3" fill="${color}"/>`
    + `<rect x="42" y="37" width="11" height="6" rx="3" fill="${color}"/>`
    + `<rect x="20" y="33" width="24" height="20" rx="8" fill="${color}"/>`
    + `<rect x="23" y="49" width="7" height="10" rx="3.5" fill="${color}"/>`
    + `<rect x="34" y="49" width="7" height="10" rx="3.5" fill="${color}"/>`
    + `<rect x="28" y="38" width="8" height="6" rx="2" fill="#0b0d17" opacity=".35"/>`
    + `<line x1="32" y1="9" x2="32" y2="4" stroke="#f2efe6" stroke-width="2" stroke-linecap="round"/>`
    + `<circle class="astro-light" cx="32" cy="3.5" r="2.5" fill="#ff4d4d"/>`
    + `<circle cx="32" cy="23" r="15" fill="#f2efe6" stroke="${color}" stroke-width="3"/>`
    + `<rect x="21" y="15" width="22" height="16" rx="8" fill="#0b0d17"/>`
    + petFace(face, "#f2efe6")
    + `<path d="M24 18 Q27 16 30 16.5" fill="none" stroke="#f2efe6" stroke-width="1.2" stroke-linecap="round" opacity=".45"/>`
    + `</g>`;
}

function moonArt(color, face) {
  return `<g class="astro-float">`
    + `<circle cx="32" cy="33" r="19" fill="${color}"/>`
    + `<circle cx="32" cy="33" r="19" fill="#ffffff" opacity=".4"/>`
    + `<path d="M45 19.2A19 19 0 1 1 18.2 46 22 22 0 0 0 45 19.2Z" fill="${color}"/>`
    + `<g fill="#0b0d17" opacity=".14"><circle cx="22" cy="20.5" r="2.6"/><circle cx="44" cy="43" r="3.2"/><circle cx="35" cy="17.8" r="1.6"/></g>`
    + petFace(face, "#1b1740", "translate(-6.4 3.6) scale(1.2)")
    + `</g>`
    + `<g class="astro-orbit"><circle class="astro-light" cx="57" cy="20" r="3" fill="${color}"/></g>`;
}

const PET_LOOKS = [
  { id: "astronaut", get label() { return t("ui.astronaut"); }, get tint() { return t("ui.suit"); }, get tints() { return t("ui.suit-colour"); }, get name() { return t("ui.cosmo"); }, head: "12 3 40 40", art: astronautArt },
  { id: "moon", get label() { return t("ui.moon"); }, get tint() { return t("ui.colour"); }, get tints() { return t("ui.colour"); }, get name() { return t("ui.buddy"); }, head: "8 9 48 48", art: moonArt },
];

function petLook(id) {
  return PET_LOOKS.find(look => look.id === id) || PET_LOOKS[0];
}

function petSvg(suit, mood, look) {
  const face = PET_FACES[mood] || PET_FACES.content;
  return `<svg viewBox="0 0 64 64" class="astro mood-${mood in PET_FACES ? mood : "content"}" aria-hidden="true">${petLook(look).art(petSuitColor(suit), face)}</svg>`;
}

function petHeadSvg(suit, look) {
  return petSvg(suit, "content", look).replace('viewBox="0 0 64 64"', `viewBox="${petLook(look).head}"`);
}

if (typeof module !== "undefined") {
  module.exports = { PET_SUITS, PET_LOOKS, PET_NAME_MAX, PET_CARES, petSuitColor, petMood, petCareWait, petCareDone, petLevelLabel, petProgress, petCleanName, petLook, petSvg, petHeadSvg };
}
