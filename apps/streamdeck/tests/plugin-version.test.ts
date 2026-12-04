import assert from "node:assert/strict";
import test from "node:test";

import { FINAL_BUILD, pluginVersion } from "../src/plugin-version.ts";

const MANIFEST = "0.1.0.0";

test("a release candidate packs as its version with the candidate number last", () => {
  assert.equal(pluginVersion("v1.2.1-rc.10", MANIFEST), "1.2.1.10");
  assert.equal(pluginVersion("v1.2.1-rc.1", MANIFEST), "1.2.1.1");
});

test("a final release packs above every candidate before it", () => {
  assert.equal(pluginVersion("v1.2.1", MANIFEST), `1.2.1.${FINAL_BUILD}`);
  assert.ok(FINAL_BUILD > 99);
});

test("each newer release packs as a higher Stream Deck version", () => {
  const order = ["v1.2.0", "v1.2.1-rc.9", "v1.2.1-rc.10", "v1.2.1", "v1.2.2-rc.1", "v1.10.0"];
  const versions = order.map(tag => pluginVersion(tag, MANIFEST).split(".").map(Number));
  for (let i = 1; i < versions.length; i++) {
    const [a, b] = [versions[i - 1], versions[i]];
    const first = a.findIndex((part, at) => part !== b[at]);
    assert.ok(first >= 0 && b[first] > a[first], `${order[i]} should pack above ${order[i - 1]}`);
  }
});

test("branch builds and odd tags keep the manifest version", () => {
  assert.equal(pluginVersion("", MANIFEST), MANIFEST);
  assert.equal(pluginVersion("main", MANIFEST), MANIFEST);
  assert.equal(pluginVersion("web-0.2.4.1", MANIFEST), MANIFEST);
  assert.equal(pluginVersion("v1.2.1-beta", MANIFEST), MANIFEST);
});
