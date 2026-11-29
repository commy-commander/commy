import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { WEB_TAB_LOCK, WEB_ELSEWHERE_KEY, webOneTab, webStartupView } = require("../ui/web-commands.js");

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
      if (options.ifAvailable) {
        if (holder) return Promise.resolve(callback(null));
      } else {
        assert.equal(options.steal, true, "the newest tab takes over");
      }
      return new Promise((resolve, reject) => {
        if (holder) holder.reject(Object.assign(new Error("stolen"), { name: "AbortError" }));
        holder = { reject };
        Promise.resolve(callback({ name })).then(resolve, reject);
      });
    },
    free() {
      holder = null;
    },
  };
}

function page() {
  const handlers = new Map();
  return {
    addEventListener: (name, handler) => handlers.set(name, handler),
    fire: (name, event = {}) => handlers.get(name)?.(event),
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

test("a mark left behind with no other tab holding Commy does not keep this tab waiting", async () => {
  const locks = browserLocks();
  const tab = { storage: storage(), reloads: 0 };
  tab.storage.setItem(WEB_ELSEWHERE_KEY, "1");
  const reopened = webOneTab({ locks, storage: tab.storage, reload: () => tab.reloads++ });
  assert.equal(await reopened.claim(), "here");
  assert.equal(tab.storage.getItem(WEB_ELSEWHERE_KEY), null);
  assert.equal(tab.reloads, 0);
});

test("reloading the same tab never leaves it waiting on itself", async () => {
  const locks = browserLocks();
  const tab = { storage: storage(), reloads: 0 };
  const view = page();
  const before = webOneTab({ locks, storage: tab.storage, reload: () => tab.reloads++, page: view });
  assert.equal(await before.claim(), "here");
  view.fire("pagehide");
  const after = webOneTab({ locks, storage: tab.storage, reload: () => tab.reloads++, page: page() });
  assert.equal(await after.claim(), "here");
  await settle();
  assert.equal(tab.storage.getItem(WEB_ELSEWHERE_KEY), null, "the page being left does not mark the tab");
  assert.equal(tab.reloads, 0);
});

test("a page brought back from history after losing the lock reloads to take it again", async () => {
  const locks = browserLocks();
  const tab = { storage: storage(), reloads: 0 };
  const view = page();
  assert.equal(await webOneTab({ locks, storage: tab.storage, reload: () => tab.reloads++, page: view }).claim(), "here");
  view.fire("pagehide");
  assert.equal(await webOneTab({ locks, storage: storage(), reload: () => {} }).claim(), "here");
  await settle();
  assert.equal(tab.reloads, 0);
  view.fire("pageshow", { persisted: true });
  assert.equal(tab.reloads, 1);
  assert.equal(tab.storage.getItem(WEB_ELSEWHERE_KEY), null);
});

test("a lock the browser never hands over still opens Commy", async () => {
  const stuck = { request: () => new Promise(() => {}) };
  assert.equal(await webOneTab({ locks: stuck, storage: storage(), reload: () => assert.fail("no reload"), waitMs: 5 }).claim(), "here");
});

test("the sync cover steps aside so the open-in-another-tab card shows", () => {
  assert.equal(webStartupView({ signedIn: true, unlock: "elsewhere" }), null);
  const bridge = readFileSync(join(repo, "apps", "web", "ui", "web-bridge.js"), "utf8");
  assert.match(bridge, /if \(where === "elsewhere"\) \{\n\s+starting\.unlock = "elsewhere";/);
  assert.match(bridge, /webOneTab\(\{[^}]*page: window \}\)/);
});
