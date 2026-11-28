import assert from "node:assert/strict";
import { test } from "node:test";
import { Expiring, GuestLimits, guestRefusalNote, homeWelcome, loadAccessConfig, otherHomes, ticketCheckUrls, ticketFrom, ticketParts, ticketUrl } from "../lib.mjs";

const NODE = "ab".repeat(32);
const HOME = "https://friends.example.org";
const TICKET = `v1.${Buffer.from(HOME).toString("base64url")}.${NODE}.1800000000000.${"cd".repeat(64)}`;

test("a ticket is read from the bearer header apps send, or the token browsers put on the address", () => {
  assert.equal(ticketFrom("/relay", { authorization: `Bearer ${TICKET}` }), TICKET);
  assert.equal(ticketFrom(`/relay?token=${TICKET}`, {}), TICKET);
  assert.equal(ticketFrom("/relay", {}), null);
  assert.equal(ticketFrom("/relay?token=nope", { authorization: "Bearer also-nope" }), null);
  assert.equal(ticketFrom(`/relay?token=${TICKET}x`, {}), null);
});

test("a ticket's home, device and end are read without trusting them", () => {
  assert.deepEqual(ticketParts(TICKET), { home: HOME, node: NODE, expires: 1800000000000 });
  assert.equal(ticketParts("v1.a.b.c.d"), null);
});

test("tickets go to the checker next to the relay's own access address", () => {
  assert.equal(ticketUrl("http://relay-access:3342/"), "http://relay-access:3342/ticket");
  assert.equal(ticketUrl("https://relay-access.commy.chat:8443/prod/"), "https://relay-access.commy.chat:8443/prod/ticket");
  assert.equal(ticketUrl("https://relay-access.commy.chat:8443/prod"), "https://relay-access.commy.chat:8443/prod/ticket");
  assert.equal(ticketUrl(""), null);
  assert.equal(ticketUrl(undefined), null);
  assert.deepEqual(ticketCheckUrls(["http://commy-staging-auth:3001/internal/relay-access"]), ["http://commy-staging-auth:3001/internal/relay-ticket"]);
});

test("guests from any home are welcome unless the relay names its homes or takes none", () => {
  assert.equal(homeWelcome(otherHomes(undefined), HOME), true);
  assert.equal(homeWelcome(otherHomes("any"), HOME), true);
  assert.equal(homeWelcome(otherHomes("none"), HOME), false);
  const listed = otherHomes(" https://friends.example.org/ , dev.commy.chat");
  assert.deepEqual(listed.hosts, ["friends.example.org", "dev.commy.chat"]);
  assert.equal(homeWelcome(listed, HOME), true);
  assert.equal(homeWelcome(listed, "https://strangers.example.org"), false);
});

test("each home gets a daily number of guest devices, and all homes together a larger one", () => {
  const day = Date.parse("2026-11-28T10:00:00Z");
  const limits = new GuestLimits({ perHome: 2, total: 3 });
  assert.equal(limits.admit("a", "1", day), true);
  assert.equal(limits.admit("a", "2", day), true);
  assert.equal(limits.admit("a", "1", day), true, "a device already let in today stays welcome");
  assert.equal(limits.admit("a", "3", day), false, "a home that brings too many devices waits for tomorrow");
  assert.equal(limits.admit("b", "4", day), true);
  assert.equal(limits.admit("c", "5", day), false, "all guests together are capped too");
  assert.deepEqual(limits.report(), { guests: 3, guestHomes: 2 });
  assert.equal(limits.admit("a", "3", day + 24 * 60 * 60 * 1000), true, "the count starts over each day");
});

test("kept answers end on time and the oldest go first", () => {
  const kept = new Expiring(2);
  kept.set("a", HOME, 10);
  assert.equal(kept.get("a", 9), HOME);
  assert.equal(kept.get("a", 10), undefined);
  kept.set("1", 1, 100);
  kept.set("2", 2, 100);
  kept.set("3", 3, 100);
  assert.equal(kept.get("1", 0), undefined);
  assert.equal(kept.get("3", 0), 3);
});

test("guest limits have defaults and can be changed", () => {
  const cfg = loadAccessConfig({});
  assert.equal(cfg.otherHomes.any, true);
  assert.equal(cfg.devicesPerHome, 200);
  assert.equal(cfg.otherHomeDevices, 5000);
  const set = loadAccessConfig({ RELAY_OTHER_HOMES: "none", RELAY_DEVICES_PER_HOME: "20", RELAY_OTHER_HOME_DEVICES: "100" });
  assert.equal(set.otherHomes.any, false);
  assert.equal(set.devicesPerHome, 20);
  assert.equal(set.otherHomeDevices, 100);
});

test("a turned away guest is logged by a short id and its home's name", () => {
  assert.equal(guestRefusalNote(NODE, HOME, "no room"), `[relay-access] turned away a guest ${NODE.slice(0, 10)} from friends.example.org: no room`);
});
