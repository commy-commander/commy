const NARROW_WINDOW_PX = 1200;
const CHAT_FIRST_PX = 960;

const SIDEBAR_MIN_PX = 180;
const SIDEBAR_MAX_PX = 420;

function clampSidebarWidth(width, windowWidth) {
  const cap = Math.max(SIDEBAR_MIN_PX, Math.min(SIDEBAR_MAX_PX, Math.floor(windowWidth * 0.45)));
  return Math.round(Math.min(cap, Math.max(SIDEBAR_MIN_PX, width)));
}

const PEOPLE_MIN_PX = 200;
const PEOPLE_MAX_PX = 360;
const PEOPLE_CHAT_MIN_PX = 480;
const PEOPLE_KEY_STEP_PX = 16;

function peopleWidthCap(room) {
  return Math.max(PEOPLE_MIN_PX, Math.min(PEOPLE_MAX_PX, Math.floor(room - PEOPLE_CHAT_MIN_PX)));
}

function clampPeopleWidth(width, room) {
  return Math.round(Math.min(peopleWidthCap(room), Math.max(PEOPLE_MIN_PX, width)));
}

function peopleWidthShown(saved, natural, room) {
  if (saved != null) return clampPeopleWidth(saved, room);
  return natural > peopleWidthCap(room) ? peopleWidthCap(room) : null;
}

function peopleWidthKeyStep(key, width, room) {
  const moves = {
    ArrowLeft: width + PEOPLE_KEY_STEP_PX,
    ArrowRight: width - PEOPLE_KEY_STEP_PX,
    Home: PEOPLE_MIN_PX,
    End: PEOPLE_MAX_PX,
  };
  return key in moves ? clampPeopleWidth(moves[key], room) : null;
}

function pickConnLink(links, picked) {
  return links.find(l => l.user === picked) || links[0] || null;
}

function membersCollapsed(pref, width, narrow = NARROW_WINDOW_PX) {
  if (width < CHAT_FIRST_PX) return true;
  if (pref === "1") return true;
  if (pref === "0") return false;
  return width < narrow;
}

const VOICE_RING_LIMIT = 4;

function voiceRingSplit(count, limit = VOICE_RING_LIMIT) {
  if (count <= limit) return { shown: count, more: 0 };
  return { shown: limit - 1, more: count - limit + 1 };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { NARROW_WINDOW_PX, CHAT_FIRST_PX, SIDEBAR_MIN_PX, SIDEBAR_MAX_PX, clampSidebarWidth, PEOPLE_MIN_PX, PEOPLE_MAX_PX, PEOPLE_CHAT_MIN_PX, peopleWidthCap, clampPeopleWidth, peopleWidthShown, peopleWidthKeyStep, pickConnLink, membersCollapsed, VOICE_RING_LIMIT, voiceRingSplit };
}
