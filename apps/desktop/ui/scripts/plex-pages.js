const PLEX_STATUSES = ["all", "unwatched", "in_progress", "watched"];
const PLEX_FIELDS = ["genre", "decade", "content_rating", "resolution"];
const PLEX_LIBRARY_VIEWS = ["all", "collections", "categories"];
const PLEX_CATEGORY_FANS = 12;
const PLEX_FAN_SIZE = 4;
const PLEX_RESUME_MIN_MS = 60_000;
const PLEX_RESUME_TAIL_MS = 120_000;

function plexCleanFilters(filters) {
  const kept = {};
  for (const field of PLEX_FIELDS) {
    const value = filters && filters[field];
    if (typeof value === "string" && value) kept[field] = value;
  }
  const status = filters && filters.status;
  if (PLEX_STATUSES.includes(status) && status !== "all") kept.status = status;
  return kept;
}

function plexFilterCount(filters) {
  return Object.keys(plexCleanFilters(filters)).length;
}

function plexWithFilter(filters, field, value) {
  const next = { ...plexCleanFilters(filters) };
  if (value && value !== "all") next[field] = value;
  else delete next[field];
  return next;
}

function plexTimeLeftMs(item) {
  if (!item || !item.offset_ms || !item.duration_ms) return 0;
  return Math.max(0, item.duration_ms - item.offset_ms);
}

function plexResumeMs(item) {
  const left = plexTimeLeftMs(item);
  if (!left || item.offset_ms < PLEX_RESUME_MIN_MS || left < PLEX_RESUME_TAIL_MS) return 0;
  return item.offset_ms;
}

function plexWatchState(item) {
  if (!item) return "unwatched";
  if (item.kind === "show" || item.kind === "season" || item.kind === "collection" || item.kind === "playlist") {
    const seen = item.watched_episodes || 0;
    if (item.watched || (item.episodes && seen >= item.episodes)) return "watched";
    return seen > 0 ? "in_progress" : "unwatched";
  }
  if (plexTimeLeftMs(item) > 0) return "in_progress";
  return item.watched ? "watched" : "unwatched";
}

function plexShare(item) {
  if (!item) return 0;
  if (item.episodes) return Math.min(100, Math.round(((item.watched_episodes || 0) / item.episodes) * 100));
  if (item.duration_ms && item.offset_ms) return Math.min(100, Math.round((item.offset_ms / item.duration_ms) * 100));
  return item.watched ? 100 : 0;
}

function plexEndsAt(nowMs, leftMs) {
  return new Date(nowMs + Math.max(0, leftMs || 0));
}

function plexClock(ms) {
  const total = Math.max(0, Math.floor((ms || 0) / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  const two = n => String(n).padStart(2, "0");
  return hours ? `${hours}:${two(minutes)}:${two(seconds)}` : `${minutes}:${two(seconds)}`;
}

function plexRuntimeParts(ms) {
  const minutes = Math.max(0, Math.round((ms || 0) / 60000));
  return { hours: Math.floor(minutes / 60), minutes: minutes % 60 };
}

function plexResolutionLabel(value) {
  const text = String(value || "").trim();
  if (/^\d+$/.test(text)) return `${text}p`;
  return text.toUpperCase();
}

function plexChoiceLabel(field, choice) {
  if (!choice) return "";
  return field === "resolution" ? plexResolutionLabel(choice.value || choice.title) : choice.title;
}

function plexRatingText(rating) {
  return typeof rating === "number" && rating > 0 ? `★ ${rating.toFixed(1)}` : "";
}

function plexYearOf(aired) {
  const match = /^(\d{4})/.exec(String(aired || ""));
  return match ? Number(match[1]) : null;
}

function plexShuffled(items, random = Math.random) {
  const list = [...items];
  for (let i = list.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [list[i], list[j]] = [list[j], list[i]];
  }
  return list;
}

function plexPlayableOnly(items) {
  return (items || []).filter(item => item && item.playable && item.key);
}

function plexListLength(items) {
  return (items || []).reduce((sum, item) => sum + (item.duration_ms || 0), 0);
}

function plexNextEpisodeKey(show, episodes) {
  if (show && show.next && show.next.key) return show.next.key;
  const list = episodes || [];
  const started = list.find(item => plexTimeLeftMs(item) > 0);
  if (started) return started.key;
  const unseen = list.find(item => !item.watched);
  return unseen ? unseen.key : null;
}

function plexLibraryKeyOf(place) {
  return place && ["library", "collections", "categories"].includes(place.at) ? place.key || null : null;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    PLEX_STATUSES, PLEX_FIELDS, PLEX_LIBRARY_VIEWS, PLEX_CATEGORY_FANS, PLEX_FAN_SIZE, PLEX_RESUME_MIN_MS, PLEX_RESUME_TAIL_MS,
    plexCleanFilters, plexFilterCount, plexWithFilter, plexTimeLeftMs, plexResumeMs, plexWatchState, plexShare, plexEndsAt, plexClock,
    plexRuntimeParts, plexResolutionLabel, plexChoiceLabel, plexRatingText, plexYearOf, plexShuffled, plexPlayableOnly, plexListLength,
    plexNextEpisodeKey, plexLibraryKeyOf,
  };
}
