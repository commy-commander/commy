import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";

const require = createRequire(import.meta.url);
const {
  ACTIVITY_CREATE_KIND, AUTOPLAY_COUNTDOWN_SECS, pinnedActivity, isActivityChannel, channelAutoplay, rememberedPlexPlace,
  activityCreateKind, isActivityCreateKind, pinnedTakes, pinnedPick, episodePlace, nextEpisodeIn, seasonAfter, autoplayDriver, countdownLeft,
} = require("../scripts/activity-channels.js");

const room = (activity, kind = "voice") => ({ id: "c1", kind, activity_channel: activity });

test("only a voice channel with a known pinned kind counts as an activity channel", () => {
  assert.equal(pinnedActivity(room({ kind: "plex", plex: null, autoplay_off: false })), "plex");
  assert.equal(pinnedActivity(room({ kind: "watch" })), "watch");
  assert.equal(pinnedActivity(room({ kind: "plex" }, "text")), null);
  assert.equal(pinnedActivity(room({ kind: "listen" })), "listen");
  assert.equal(pinnedActivity(room({ kind: "karaoke" })), null);
  assert.equal(pinnedActivity(room(null)), null);
  assert.equal(pinnedActivity(null), null);
  assert.equal(isActivityChannel(room({ kind: "watch" })), true);
  assert.equal(isActivityChannel({ id: "c2", kind: "voice" }), false);
});

test("auto-play starts on and follows the channel's switch", () => {
  assert.equal(channelAutoplay(room({ kind: "plex", autoplay_off: false })), true);
  assert.equal(channelAutoplay(room({ kind: "plex" })), true);
  assert.equal(channelAutoplay(room({ kind: "plex", autoplay_off: true })), false);
  assert.equal(channelAutoplay({ kind: "voice" }), false);
});

test("a Plex channel remembers a whole place, and other channels remember none", () => {
  const place = { server: "9a8b7c", library: "1" };
  assert.deepEqual(rememberedPlexPlace(room({ kind: "plex", plex: place })), place);
  assert.equal(rememberedPlexPlace(room({ kind: "plex", plex: { server: "9a8b7c", library: "" } })), null);
  assert.equal(rememberedPlexPlace(room({ kind: "watch", plex: place })), null);
  assert.equal(rememberedPlexPlace(room({ kind: "plex", plex: null })), null);
});

test("the create dialog sends the pinned kind the app core understands", () => {
  assert.equal(ACTIVITY_CREATE_KIND, "activity");
  assert.equal(activityCreateKind("plex"), "activity-plex");
  assert.equal(activityCreateKind("watch"), "activity-watch");
  assert.equal(activityCreateKind("games"), null);
  assert.equal(isActivityCreateKind("activity-plex"), true);
  assert.equal(isActivityCreateKind("voice"), false);
  assert.equal(isActivityCreateKind(undefined), false);
});

test("a pinned channel takes only what its kind plays", () => {
  assert.equal(pinnedTakes(null, "tictactoe", null), true);
  assert.equal(pinnedTakes("watch", "watch", "youtube"), true);
  assert.equal(pinnedTakes("watch", "watch", "plex"), true);
  assert.equal(pinnedTakes("watch", "tictactoe", null), false);
  assert.equal(pinnedTakes("plex", "watch", "plex"), true);
  assert.equal(pinnedTakes("plex", "watch", "youtube"), false);
  assert.equal(pinnedTakes("plex", "tictactoe", null), false);
  assert.equal(pinnedTakes("listen", "listen", "youtube"), true);
  assert.equal(pinnedTakes("listen", "watch", "youtube"), false);
  assert.equal(pinnedTakes("watch", "listen", "youtube"), false);
  assert.equal(pinnedTakes("plex", "trivia", null), false);
});

test("a pinned room opens the picker on its own kind", () => {
  assert.equal(pinnedPick("listen"), "listen");
  assert.equal(pinnedPick("watch"), "watch");
  assert.equal(pinnedPick("plex"), "watch");
  assert.equal(activityCreateKind("listen"), "activity-listen");
});

test("an episode's place comes from the play view, and a movie has none", () => {
  assert.deepEqual(episodePlace({ show_key: "300", season_key: "3001", season: 1, index: 2 }), { show: "300", seasonKey: "3001", season: 1, index: 2 });
  assert.deepEqual(episodePlace({ show_key: "300", season_key: null, season: null, index: 4 }), { show: "300", seasonKey: null, season: null, index: 4 });
  assert.equal(episodePlace({ show_key: null, index: null }), null);
  assert.equal(episodePlace(null), null);
});

test("the next episode is the lowest later one, then the first of the next season", () => {
  const episodes = [
    { key: "e3", kind: "episode", index: 3, playable: true },
    { key: "e1", kind: "episode", index: 1, playable: true },
    { key: "e4", kind: "episode", index: 4, playable: true },
    { key: "x", kind: "other", index: 5, playable: true },
  ];
  assert.equal(nextEpisodeIn(episodes, 1).key, "e3");
  assert.equal(nextEpisodeIn(episodes, 3).key, "e4");
  assert.equal(nextEpisodeIn(episodes, 4), null);
  assert.equal(nextEpisodeIn(episodes, 0).key, "e1");
  assert.equal(nextEpisodeIn([{ key: "e2", kind: "episode", index: 2, playable: false }], 1), null);
  const seasons = [{ key: "s0", kind: "season", index: 0 }, { key: "s2", kind: "season", index: 2 }, { key: "s1", kind: "season", index: 1 }];
  assert.equal(seasonAfter(seasons, 1).key, "s2");
  assert.equal(seasonAfter(seasons, 0).key, "s1");
  assert.equal(seasonAfter(seasons, null).key, "s1");
  assert.equal(seasonAfter(seasons, 2), null);
});

test("the starter starts the next episode, or the first person left in the room", () => {
  assert.equal(autoplayDriver("a", ["a", "b"], ["a", "b"]), "a");
  assert.equal(autoplayDriver("a", ["a", "c", "b"], ["b", "c"]), "b");
  assert.equal(autoplayDriver("a", ["a", "b"], ["a"]), "a");
  assert.equal(autoplayDriver("a", ["d"], ["b", "c"]), null);
});

test("the countdown counts whole seconds down to zero", () => {
  assert.equal(AUTOPLAY_COUNTDOWN_SECS, 10);
  assert.equal(countdownLeft(10_000, 0), 10);
  assert.equal(countdownLeft(10_000, 9_001), 1);
  assert.equal(countdownLeft(10_000, 10_000), 0);
  assert.equal(countdownLeft(10_000, 12_000), 0);
});

test("Server Settings' channel type list offers both activity kinds", () => {
  const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
  const list = html.slice(html.indexOf('<select id="new-channel-kind">'), html.indexOf("</select>", html.indexOf('<select id="new-channel-kind">')));
  const kinds = [...list.matchAll(/<option value="([a-z-]+)"/g)].map(m => m[1]);
  assert.ok(kinds.includes(activityCreateKind("watch")));
  assert.ok(kinds.includes(activityCreateKind("plex")));
  assert.ok(kinds.filter(isActivityCreateKind).every(kind => activityCreateKind(kind.slice("activity-".length)) === kind));
});
