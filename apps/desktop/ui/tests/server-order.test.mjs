import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const {
  RAIL_LAYOUT_PREF,
  LANDING_PREF,
  MAX_KEPT_ABSENT,
  LANDING_WAIT_MS,
  normalizeRailLayout,
  applyRailDrop,
  railOrder,
  landingServerId,
  landingWait,
  lateLanding,
  sharedRailLayout,
  withOpenFolders,
  keepAbsentServers,
  arrangedByHand,
  sameRailLayout,
  railPrefsToPublish,
  dropZoneAt,
  edgeScrollStep,
} = require("../scripts/server-order.js");

const server = id => ({ type: "server", id });
const folder = (id, servers, extra = {}) => ({ type: "folder", id, name: "", servers, ...extra });

test("servers not in the saved order show at the end and gone ones drop out", () => {
  const shown = normalizeRailLayout([server("b"), server("gone"), folder("f1", ["a", "gone"])], ["a", "b", "c"]);
  assert.deepEqual(shown, [server("b"), server("a"), server("c")]);
});

test("dropping a server before another moves it there", () => {
  const ids = ["a", "b", "c"];
  const layout = normalizeRailLayout([], ids);
  assert.deepEqual(applyRailDrop(layout, { kind: "server", id: "c" }, { kind: "server", id: "a", folder: null }, "before", ids), [server("c"), server("a"), server("b")]);
  assert.deepEqual(applyRailDrop(layout, { kind: "server", id: "a" }, { kind: "server", id: "c", folder: null }, "after", ids), [server("b"), server("c"), server("a")]);
});

test("dropping a server into another makes a folder of the two", () => {
  const ids = ["a", "b", "c"];
  const next = applyRailDrop(normalizeRailLayout([], ids), { kind: "server", id: "c" }, { kind: "server", id: "a", folder: null }, "into", ids, 36 ** 3);
  assert.deepEqual(next, [{ type: "folder", id: "f1000", name: "", open: false, servers: ["a", "c"] }, server("b")]);
});

test("a folder moves as one and never lands inside another folder", () => {
  const ids = ["a", "b", "c", "d"];
  const layout = [folder("f1", ["a", "b"]), server("c"), server("d")];
  assert.deepEqual(railOrder(applyRailDrop(layout, { kind: "folder", id: "f1" }, { kind: "server", id: "d", folder: null }, "after", ids)), ["c", "d", "a", "b"]);
  assert.equal(applyRailDrop(layout, { kind: "folder", id: "f1" }, { kind: "server", id: "a", folder: "f1" }, "before", ids), layout);
});

test("the landing server is the chosen one while it is still joined", () => {
  const layout = [server("b"), server("a")];
  assert.equal(landingServerId(["a", "b"], layout, "a"), "a");
  assert.equal(landingServerId(["a", "b"], layout, "left"), "b");
  assert.equal(landingServerId(["a", "b"], layout, null), "b");
});

test("without a choice the top server of the list opens, folders included", () => {
  assert.equal(landingServerId(["a", "b", "c"], [folder("f1", ["c", "a"]), server("b")], null), "c");
  assert.equal(landingServerId(["a", "b"], [server("removed"), server("b")], null), "b");
  assert.equal(landingServerId(["a"], [], null), "a");
  assert.equal(landingServerId([], [server("a")], "a"), null);
});

test("what syncs leaves out whether a folder is open on this device", () => {
  const local = [folder("f1", ["a", "b"], { name: "Games", open: true }), server("c")];
  assert.deepEqual(sharedRailLayout(local), [folder("f1", ["a", "b"], { name: "Games" }), server("c")]);
  const incoming = [server("c"), folder("f1", ["b", "a"], { name: "Games" }), folder("f2", ["d", "e"])];
  assert.deepEqual(withOpenFolders(incoming, local), [server("c"), folder("f1", ["b", "a"], { name: "Games", open: true }), folder("f2", ["d", "e"], { open: false })]);
  assert.equal(sameRailLayout(local, sharedRailLayout(local)), true);
  assert.equal(sameRailLayout(local, [folder("f1", ["a", "b"], { name: "Games", open: false }), server("c")]), true);
});

test("servers this device has not joined yet keep their place in what it saves", () => {
  const stored = [server("x"), folder("f1", ["a", "y"]), server("b")];
  const next = [server("b"), server("a")];
  assert.deepEqual(keepAbsentServers(stored, next, ["a", "b"]), [server("b"), server("a"), server("x"), server("y")]);
  const kept = keepAbsentServers(stored, [server("b"), folder("f1", ["a"])], ["a", "b"]);
  assert.deepEqual(kept, [server("b"), folder("f1", ["a", "y"]), server("x")]);
  assert.deepEqual(keepAbsentServers(stored, stored, ["a", "b"]), stored);
});

test("only so many absent servers are kept", () => {
  const stored = Array.from({ length: MAX_KEPT_ABSENT + 20 }, (_, i) => server(`s${i}`));
  assert.equal(keepAbsentServers(stored, [], []).length, MAX_KEPT_ABSENT);
});

test("a list counts as arranged once it has a folder or a different order", () => {
  assert.equal(arrangedByHand([], ["a", "b"]), false);
  assert.equal(arrangedByHand([server("a"), server("b")], ["a", "b"]), false);
  assert.equal(arrangedByHand([server("b"), server("a")], ["a", "b"]), true);
  assert.equal(arrangedByHand([folder("f1", ["a", "b"])], ["a", "b"]), true);
});

test("at start a device shares its order and landing only when the account has none yet", () => {
  const local = { layout: [server("b"), server("a")], landing: "a" };
  assert.deepEqual(railPrefsToPublish(local, {}, ["a", "b"]), { [RAIL_LAYOUT_PREF]: [server("b"), server("a")], [LANDING_PREF]: "a" });
  assert.deepEqual(railPrefsToPublish(local, { [RAIL_LAYOUT_PREF]: [], [LANDING_PREF]: null }, ["a", "b"]), {});
  assert.deepEqual(railPrefsToPublish({ layout: [server("a"), server("b")], landing: null }, {}, ["a", "b"]), {});
});

test("a drop lands before, into or after a tile by where the finger is", () => {
  const rect = { left: 100, width: 40 };
  assert.equal(dropZoneAt(102, rect, true), "before");
  assert.equal(dropZoneAt(120, rect, true), "into");
  assert.equal(dropZoneAt(138, rect, true), "after");
  assert.equal(dropZoneAt(118, rect, false), "before");
  assert.equal(dropZoneAt(122, rect, false), "after");
});

test("dragging near an edge of the list scrolls it that way", () => {
  assert.equal(edgeScrollStep(200, 0, 400), 0);
  assert.ok(edgeScrollStep(5, 0, 400) < 0);
  assert.ok(edgeScrollStep(395, 0, 400) > 0);
  assert.equal(edgeScrollStep(10, 0, 60), 0);
});

test("Commy waits a while for a chosen server that was not there at start", () => {
  assert.equal(landingWait(null, "a", 0), null);
  assert.equal(landingWait("a", "a", 0), null);
  assert.deepEqual(landingWait("b", "a", 100), { id: "b", opened: "a", until: 100 + LANDING_WAIT_MS });
  assert.deepEqual(landingWait("b", null, 0), { id: "b", opened: null, until: LANDING_WAIT_MS });
});

test("a late chosen server opens only while the first view is still showing and in time", () => {
  const wait = landingWait("b", "a", 0);
  assert.deepEqual(lateLanding(wait, ["a"], "a", 10), { go: null, keep: true });
  assert.deepEqual(lateLanding(wait, ["a", "b"], "a", 10), { go: "b", keep: false });
  assert.deepEqual(lateLanding(wait, ["a", "b"], "c", 10), { go: null, keep: false });
  assert.deepEqual(lateLanding(wait, ["a", "b"], "a", LANDING_WAIT_MS + 1), { go: null, keep: false });
  assert.deepEqual(lateLanding(landingWait("b", null, 0), ["b"], null, 10), { go: "b", keep: false });
  assert.deepEqual(lateLanding(null, ["b"], "a", 10), { go: null, keep: false });
});
