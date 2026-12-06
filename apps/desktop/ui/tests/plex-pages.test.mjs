import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const {
  plexCleanFilters, plexFilterCount, plexWithFilter, plexTimeLeftMs, plexResumeMs, plexWatchState, plexShare, plexEndsAt, plexClock,
  plexRuntimeParts, plexResolutionLabel, plexChoiceLabel, plexRatingText, plexYearOf, plexShuffled, plexPlayableOnly, plexListLength,
  plexNextEpisodeKey, plexLibraryKeyOf,
} = require("../scripts/plex-pages.js");

test("only known filters with a value reach Plex", () => {
  assert.deepEqual(plexCleanFilters({ genre: "12", decade: "", studio: "x", status: "all" }), { genre: "12" });
  assert.deepEqual(plexCleanFilters({ status: "halfway" }), {});
  assert.deepEqual(plexCleanFilters(null), {});
  assert.equal(plexFilterCount({ genre: "12", decade: "2010", status: "unwatched" }), 3);
  assert.deepEqual(plexWithFilter({ genre: "12" }, "status", "watched"), { genre: "12", status: "watched" });
  assert.deepEqual(plexWithFilter({ genre: "12", status: "watched" }, "genre", ""), { status: "watched" });
  assert.deepEqual(plexWithFilter({ status: "watched" }, "status", "all"), {});
});

test("watch status reads from progress, ticks and episode counts", () => {
  assert.equal(plexWatchState({ kind: "movie", duration_ms: 6000, offset_ms: 2000 }), "in_progress");
  assert.equal(plexWatchState({ kind: "movie", watched: true }), "watched");
  assert.equal(plexWatchState({ kind: "movie" }), "unwatched");
  assert.equal(plexWatchState({ kind: "show", episodes: 18, watched_episodes: 12 }), "in_progress");
  assert.equal(plexWatchState({ kind: "show", episodes: 18, watched_episodes: 18 }), "watched");
  assert.equal(plexWatchState({ kind: "show", episodes: 18 }), "unwatched");
  assert.equal(plexShare({ episodes: 18, watched_episodes: 12 }), 67);
  assert.equal(plexShare({ duration_ms: 100, offset_ms: 63 }), 63);
  assert.equal(plexShare({ watched: true }), 100);
});

test("resume only offers itself when it saves real time", () => {
  assert.equal(plexTimeLeftMs({ duration_ms: 6_120_000, offset_ms: 3_852_000 }), 2_268_000);
  assert.equal(plexResumeMs({ duration_ms: 6_120_000, offset_ms: 3_852_000 }), 3_852_000);
  assert.equal(plexResumeMs({ duration_ms: 6_120_000, offset_ms: 30_000 }), 0, "under a minute in starts over");
  assert.equal(plexResumeMs({ duration_ms: 6_120_000, offset_ms: 6_060_000 }), 0, "the last two minutes start over");
  assert.equal(plexResumeMs({ duration_ms: 6_120_000 }), 0);
});

test("times read the way people say them", () => {
  assert.equal(plexClock(3_852_000), "1:04:12");
  assert.equal(plexClock(272_000), "4:32");
  assert.deepEqual(plexRuntimeParts(6_120_000), { hours: 1, minutes: 42 });
  assert.deepEqual(plexRuntimeParts(2_700_000), { hours: 0, minutes: 45 });
  assert.equal(plexEndsAt(1_000, 2_000).getTime(), 3_000);
});

test("labels for quality, rating and year", () => {
  assert.equal(plexResolutionLabel("4k"), "4K");
  assert.equal(plexResolutionLabel("1080"), "1080p");
  assert.equal(plexResolutionLabel("sd"), "SD");
  assert.equal(plexChoiceLabel("resolution", { value: "720", title: "720" }), "720p");
  assert.equal(plexChoiceLabel("genre", { value: "12", title: "Comedy" }), "Comedy");
  assert.equal(plexRatingText(7.84), "★ 7.8");
  assert.equal(plexRatingText(null), "");
  assert.equal(plexYearOf("2024-03-10"), 2024);
  assert.equal(plexYearOf(null), null);
});

test("playlists play their playable titles, in order or shuffled", () => {
  const items = [{ key: "1", playable: true, duration_ms: 10 }, { key: "2", playable: false }, { key: "3", playable: true, duration_ms: 5 }];
  assert.deepEqual(plexPlayableOnly(items).map(item => item.key), ["1", "3"]);
  assert.equal(plexListLength(items), 15);
  const order = plexShuffled(["a", "b", "c", "d"], () => 0);
  assert.deepEqual([...order].sort(), ["a", "b", "c", "d"]);
  assert.deepEqual(order, ["b", "c", "d", "a"]);
});

test("the next episode comes from Plex, or the first started or unwatched one", () => {
  assert.equal(plexNextEpisodeKey({ next: { key: "325" } }, []), "325");
  assert.equal(plexNextEpisodeKey({}, [{ key: "1", watched: true }, { key: "2", duration_ms: 10, offset_ms: 4 }, { key: "3" }]), "2");
  assert.equal(plexNextEpisodeKey({}, [{ key: "1", watched: true }, { key: "3" }]), "3");
  assert.equal(plexNextEpisodeKey(null, [{ key: "1", watched: true }]), null);
});

test("a library's sub views keep their library key", () => {
  assert.equal(plexLibraryKeyOf({ at: "library", key: "1" }), "1");
  assert.equal(plexLibraryKeyOf({ at: "categories", key: "2" }), "2");
  assert.equal(plexLibraryKeyOf({ at: "search", text: "x" }), null);
});
