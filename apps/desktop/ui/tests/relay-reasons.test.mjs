import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { relayReason, ownNetworkReason, relayReasonText, createRelayLog, connectionReportText, RELAY_SETTLE_MS } = require("../scripts/relay-reasons.js");
const { describeConnectionCheck } = require("../scripts/diagnostics.js");
const english = require("../scripts/locales/en.js");
const spanish = require("../scripts/locales/es.js");

const me = (over = {}) => ({ quality: "good", direct: "open", relay_reachable: true, relay_rtt_ms: 40, ipv6: false, sign_in_page: false, ...over });
const link = (over = {}) => ({ user: "ana", name: "Ana", path: "relay", linked_ms: 60_000, ...over });

test("direct links have no reason", () => {
  assert.equal(relayReason(link({ path: "direct" }), me()), null);
  assert.equal(relayReason(link({ path: "mixed" }), me()), null);
});

test("an open network points at the other side once the call has settled", () => {
  assert.equal(relayReason(link(), me()), "their_side");
  assert.equal(relayReason(link({ linked_ms: RELAY_SETTLE_MS - 1 }), me()), "still_trying");
  assert.equal(relayReason(link({ linked_ms: undefined }), me()), "their_side");
});

test("your own network explains it before the other side does", () => {
  assert.equal(relayReason(link(), me({ direct: "blocked" })), "your_network_blocks");
  assert.equal(relayReason(link({ linked_ms: 10 }), me({ direct: "blocked" })), "your_network_blocks");
  assert.equal(relayReason(link(), me({ direct: "limited" })), "your_router_strict");
  assert.equal(relayReason(link(), me({ sign_in_page: true })), "sign_in_page");
  assert.equal(relayReason(link(), me({ direct: "unchecked" })), "not_checked");
  assert.equal(relayReason(link(), null), "not_checked");
});

test("a link that was direct before says it dropped", () => {
  assert.equal(relayReason(link(), me({ direct: "blocked" }), { wasDirect: true }), "direct_dropped");
});

test("the web app always names itself", () => {
  assert.equal(relayReason(link({ linked_ms: 5 }), me({ direct: "unchecked" }), { browser: true, wasDirect: true }), "browser");
});

test("the connection test names a reason only when direct links are hard", () => {
  assert.equal(ownNetworkReason(me()), null);
  assert.equal(ownNetworkReason(me({ direct: "limited" })), "your_router_strict");
  assert.equal(ownNetworkReason(me({ direct: "blocked" })), "your_network_blocks");
  assert.equal(ownNetworkReason(me({ sign_in_page: true, direct: "blocked" })), "sign_in_page");
  assert.equal(ownNetworkReason(me({ direct: "unchecked" }), { browser: true }), "browser");
  assert.equal(ownNetworkReason(me({ quality: "offline", direct: "blocked" })), null);
  assert.equal(ownNetworkReason(null), null);
});

test("every reason has short and long words in English and Spanish", () => {
  const reasons = ["still_trying", "direct_dropped", "browser", "sign_in_page", "your_network_blocks", "your_router_strict", "their_side", "not_checked"];
  for (const reason of reasons) {
    assert.ok(relayReasonText(reason).length > 5, reason);
    assert.ok(relayReasonText(reason, "long").length > relayReasonText(reason).length, reason);
  }
  const keys = Object.keys(english).filter(key => key.startsWith("ui.relay-"));
  assert.ok(keys.length > 20);
  for (const key of keys) assert.ok(spanish[key], key);
  assert.equal(relayReasonText("nothing"), "");
});

test("the words never name how Commy connects", () => {
  const banned = /\b(iroh|p2p|quic|udp|nat|ip|port|ports|hostname|stun|upnp)\b/i;
  for (const [key, value] of Object.entries(english).filter(([key]) => key.startsWith("ui.relay-"))) {
    assert.doesNotMatch(value, banned, key);
  }
});

test("the log keeps a relayed call with its reason and closes it when the link goes direct", () => {
  const log = createRelayLog();
  const read = (links, at, own = me()) => log.read(own, links, { at });
  assert.equal(read([link({ linked_ms: 1000 })], 1_000)[0].relay_reason, "still_trying");
  assert.deepEqual(log.entries(), []);
  assert.equal(read([link()], 20_000)[0].relay_reason, "their_side");
  assert.deepEqual(log.entries(), [{ user: "ana", name: "Ana", start: 1_000, end: null, reason: "their_side" }]);
  assert.equal(read([link({ path: "direct" })], 30_000)[0].relay_reason, null);
  assert.deepEqual(log.entries(), [{ user: "ana", name: "Ana", start: 1_000, end: 30_000, reason: "their_side" }]);
  read([link({ linked_ms: 90_000 })], 40_000);
  assert.equal(log.entries()[0].reason, "direct_dropped");
  assert.equal(log.entries()[0].end, null);
});

test("a call that goes direct quickly is never logged", () => {
  const log = createRelayLog();
  log.read(me(), [link({ linked_ms: 500 })], { at: 1 });
  log.read(me(), [link({ path: "direct", linked_ms: 4000 })], { at: 2 });
  assert.deepEqual(log.entries(), []);
});

test("leaving the call or a person leaving closes their entry", () => {
  const log = createRelayLog();
  log.read(me(), [link(), link({ user: "ben", name: "Ben" })], { at: 10 });
  log.read(me(), [link()], { at: 20 });
  assert.equal(log.entries().find(entry => entry.user === "ben").end, 20);
  log.leave(30);
  assert.ok(log.entries().every(entry => entry.end !== null));
  log.read(me(), [link({ path: "direct" })], { at: 40 });
  log.leave(45);
  log.read(me(), [link()], { at: 50 });
  assert.equal(log.entries()[0].reason, "their_side");
});

test("the log keeps only its newest entries, newest first", () => {
  const log = createRelayLog({ limit: 2 });
  for (const at of [10, 20, 30]) {
    log.read(me(), [link({ user: `u${at}` })], { at });
    log.leave(at + 1);
  }
  assert.deepEqual(log.entries().map(entry => entry.user), ["u30", "u20"]);
});

test("the copied report reads in plain words with no addresses", () => {
  const check = me({ quality: "fair", direct: "limited", relay_rtt_ms: 61 });
  const text = connectionReportText({
    view: describeConnectionCheck(check),
    reason: ownNetworkReason(check),
    entries: [{ user: "ana", name: "Ana", start: Date.UTC(2026, 11, 17, 20, 2), end: null, reason: "their_side" }],
    at: Date.UTC(2026, 11, 17, 21, 0),
  });
  assert.match(text, /^Commy connection report/);
  assert.match(text, /Connection test: Fair\./);
  assert.match(text, /Direct connections: Sometimes/);
  assert.match(text, /Relay round trip: 61 ms/);
  assert.match(text, /Why the relay: Your router gives each person/);
  assert.match(text, /Since .*, Ana: Probably on their side/);
  assert.doesNotMatch(text, /\d+\.\d+\.\d+\.\d+|:\d{4,5}\b/);
});

test("a report before any test or relayed call still helps", () => {
  const text = connectionReportText({ at: 0 });
  assert.match(text, /Connection test: not run yet\./);
  assert.match(text, /No calls have gone through the relay/);
});
