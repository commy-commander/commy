const ACTIVITY_CHANNEL_PICKS = ["plex", "watch", "listen"];
const ACTIVITY_CREATE_KIND = "activity";
const ACTIVITY_KIND_PREFIX = "activity-";
const AUTOPLAY_COUNTDOWN_SECS = 10;

function pinnedActivity(channel) {
  const pinned = channel && channel.kind === "voice" ? channel.activity_channel : null;
  return pinned && ACTIVITY_CHANNEL_PICKS.includes(pinned.kind) ? pinned.kind : null;
}

function isActivityChannel(channel) {
  return Boolean(pinnedActivity(channel));
}

function channelAutoplay(channel) {
  return isActivityChannel(channel) && !channel.activity_channel.autoplay_off;
}

function rememberedPlexPlace(channel) {
  if (pinnedActivity(channel) !== "plex") return null;
  const place = channel.activity_channel.plex;
  return place && place.server && place.library ? { server: place.server, library: place.library } : null;
}

function activityCreateKind(pick) {
  return ACTIVITY_CHANNEL_PICKS.includes(pick) ? ACTIVITY_KIND_PREFIX + pick : null;
}

function isActivityCreateKind(kind) {
  return typeof kind === "string" && kind.startsWith(ACTIVITY_KIND_PREFIX);
}

function pinnedTakes(pinned, kindKey, sourceKind) {
  if (!pinned) return true;
  if (pinned === "listen") return kindKey === "listen";
  if (kindKey !== "watch") return false;
  return pinned === "watch" || sourceKind === "plex";
}

function pinnedPick(pinned) {
  return pinned === "listen" ? "listen" : "watch";
}

function episodePlace(stream) {
  if (!stream || !stream.show_key || stream.index == null) return null;
  return { show: stream.show_key, seasonKey: stream.season_key || null, season: stream.season == null ? null : stream.season, index: stream.index };
}

function byIndex(a, b) {
  return (a.index || 0) - (b.index || 0);
}

function nextEpisodeIn(episodes, index) {
  const later = (episodes || []).filter(item => item.kind === "episode" && item.playable !== false && item.index != null && item.index > index);
  return later.sort(byIndex)[0] || null;
}

function seasonAfter(seasons, season) {
  const later = (seasons || []).filter(item => item.kind === "season" && item.index != null && item.index > (season || 0));
  return later.sort(byIndex)[0] || null;
}

function autoplayDriver(starter, participants, inRoom) {
  const here = (participants || []).filter(id => (inRoom || []).includes(id));
  if (here.includes(starter)) return starter;
  return here.slice().sort()[0] || null;
}

function countdownLeft(endsAt, now) {
  return Math.max(0, Math.ceil((endsAt - now) / 1000));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    ACTIVITY_CHANNEL_PICKS, ACTIVITY_CREATE_KIND, ACTIVITY_KIND_PREFIX, AUTOPLAY_COUNTDOWN_SECS,
    pinnedActivity, isActivityChannel, channelAutoplay, rememberedPlexPlace, activityCreateKind, isActivityCreateKind,
    pinnedTakes, pinnedPick, episodePlace, nextEpisodeIn, seasonAfter, autoplayDriver, countdownLeft,
  };
}
