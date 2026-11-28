import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { WEB_TAB_LOCK, WEB_ELSEWHERE_KEY, webOneTab } = require("../ui/web-commands.js");

const repo = join(import.meta.dirname, "..", "..", "..");

function storage() {
  const items = new Map();
  return {
    getItem: (key) => (items.has(key) ? items.get(key) : null),
    setItem: (key, value) => items.set(key, String(value)),
    removeItem: (key) => items.delete(key),
    items,
  };
}

function browserLocks() {
  let holder = null;
  return {
    request(name, options, callback) {
      assert.equal(name, WEB_TAB_LOCK);
      assert.equal(options.steal, true, "the newest tab takes over");
      return new Promise((resolve, reject) => {
        if (holder) holder.reject(Object.assign(new Error("stolen"), { name: "AbortError" }));
        holder = { reject };
        Promise.resolve(callback({ name })).then(resolve, reject);
      });
    },
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

test("the newest tab runs Commy and the older one steps aside until asked back", async () => {
  const locks = browserLocks();
  const first = { storage: storage(), reloads: 0 };
  const second = { storage: storage(), reloads: 0 };
  const firstTab = webOneTab({ locks, storage: first.storage, reload: () => first.reloads++ });
  assert.equal(await firstTab.claim(), "here");
  const secondTab = webOneTab({ locks, storage: second.storage, reload: () => second.reloads++ });
  assert.equal(await secondTab.claim(), "here");
  await settle();
  assert.equal(first.reloads, 1, "the older tab reloads so its connection closes");
  assert.equal(first.storage.getItem(WEB_ELSEWHERE_KEY), "1");
  assert.equal(second.reloads, 0);

  const reloaded = webOneTab({ locks, storage: first.storage, reload: () => first.reloads++ });
  assert.equal(await reloaded.claim(), "elsewhere", "after the reload it waits instead of taking the lock back");
  reloaded.takeOver();
  assert.equal(first.reloads, 2);
  assert.equal(first.storage.getItem(WEB_ELSEWHERE_KEY), null);
});

test("browsers without tab locks or storage still open Commy", async () => {
  assert.equal(await webOneTab({ locks: undefined, storage: storage(), reload: () => {} }).claim(), "here");
  const broken = { getItem: () => { throw new Error("blocked"); }, setItem: () => { throw new Error("blocked"); }, removeItem: () => {} };
  assert.equal(await webOneTab({ locks: undefined, storage: broken, reload: () => {} }).claim(), "here");
  const refusing = { request: () => Promise.reject(new Error("SecurityError")) };
  assert.equal(await webOneTab({ locks: refusing, storage: storage(), reload: () => assert.fail("no reload") }).claim(), "here");
});

test("the browser node starts only once this tab holds the lock", () => {
  const bridge = readFileSync(join(repo, "apps", "web", "ui", "web-bridge.js"), "utf8");
  assert.match(bridge, /oneTab\.claim\(\)\.then\(where => \{\n\s+if \(where === "elsewhere"\) \{[\s\S]*?backend\("web_unlock"\)/);
  assert.equal((bridge.match(/backend\("web_unlock"\)/g) || []).length, 1);
});
