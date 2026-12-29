import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { webCloseWarning } = require("../ui/web-commands.js");

const bridge = readFileSync(join(import.meta.dirname, "..", "ui", "web-bridge.js"), "utf8");

function page() {
  const handlers = new Map();
  return {
    addEventListener: (name, handler) => handlers.set(name, handler),
    close() {
      const event = { warned: false, preventDefault() { this.warned = true; } };
      handlers.get("beforeunload")(event);
      return event;
    },
  };
}

test("closing the tab asks first only while messages wait", () => {
  const tab = page();
  let waiting = 0;
  webCloseWarning({ page: tab, waiting: () => waiting });
  assert.equal(tab.close().warned, false);
  waiting = 2;
  const asked = tab.close();
  assert.equal(asked.warned, true);
  assert.equal(asked.returnValue, true, "older browsers only read the return value");
  waiting = 0;
  assert.equal(tab.close().warned, false, "sent messages stop the warning");
});

test("a reload Commy does itself never stops to ask", () => {
  const tab = page();
  const warning = webCloseWarning({ page: tab, waiting: () => 1 });
  warning.off();
  assert.equal(tab.close().warned, false);
});

test("a client that cannot answer lets the tab close", () => {
  const tab = page();
  webCloseWarning({ page: tab, waiting: () => { throw new Error("stopped"); } });
  assert.equal(tab.close().warned, false);
});

test("the browser asks the client how many messages wait, and a tab stepping aside for a newer one never asks", () => {
  assert.match(bridge, /webCloseWarning\(\{ page: window, waiting: \(\) => \(started \? started\.waiting_messages\(\) : 0\) \}\)/);
  assert.match(bridge, /function stepAside\(\) \{\s+closeWarning\.off\(\);\s+window\.location\.reload\(\);/);
  assert.match(bridge, /webOneTab\(\{[^}]*reload: stepAside/);
});
