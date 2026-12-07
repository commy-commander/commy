import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const { JOIN_AGAIN_AFTER_MS, watchAway, joinAgainWhenBack, findInviteLink, looksLikeInviteLink, typedInviteLink, checkInviteName, inviteTimeLeft, inviteLabel, sortInvites, inviteShareWay, inviteShareTitle, inviteLinkKeyLabels, shareSpot } = require("../scripts/invites.js");

const repo = join(import.meta.dirname, "..", "..", "..", "..");
const long = "q".repeat(43);
const short = "Zx9-_".repeat(4) + "ab";

test("random codes and custom names with their key are found in messages", () => {
  assert.equal(findInviteLink("join https://commy.chat/i/KQ7M3N4P now"), "https://commy.chat/i/KQ7M3N4P");
  assert.equal(findInviteLink(`see https://commy.chat/i/KQ7M3N4P#${long}!`), `https://commy.chat/i/KQ7M3N4P#${long}`);
  assert.equal(findInviteLink(`come to https://commy.chat/i/pixel-pioneers#${short} tonight`), `https://commy.chat/i/pixel-pioneers#${short}`);
  assert.equal(findInviteLink(`commy://i/commy.chat/team42#${short}`), `commy://i/commy.chat/team42#${short}`);
  assert.equal(findInviteLink(`open commy-beta://i/staging.commy.chat/team42#${short} on the phone`), `commy-beta://i/staging.commy.chat/team42#${short}`);
  assert.equal(findInviteLink("commy-alpha://i/commy.chat/team42"), null);
  assert.equal(findInviteLink(`https://commy.chat/i/partyzzz#${short}`), `https://commy.chat/i/partyzzz#${short}`);
  assert.ok(looksLikeInviteLink(`https://commy.chat/i/gabagool#${short}`));
  assert.ok(looksLikeInviteLink(`  https://commy.chat/i/pixel-pioneers#${short} `));
});

test("links with a short key people can type are found too", () => {
  assert.equal(findInviteLink("join https://commy.chat/i/KQ7M3N4P#k7m2x9q4t8 now"), "https://commy.chat/i/KQ7M3N4P#k7m2x9q4t8");
  assert.equal(findInviteLink("come to https://commy.chat/i/pixel-pioneers#K7M2X9Q4T8."), "https://commy.chat/i/pixel-pioneers#K7M2X9Q4T8");
  assert.ok(looksLikeInviteLink("commy://i/commy.chat/team42#k7m2x9q4t8"));
  assert.equal(looksLikeInviteLink("https://commy.chat/i/pixel-pioneers#k7m2x9q4t"), false);
  assert.equal(looksLikeInviteLink("https://commy.chat/i/pixel-pioneers#k7m2x9q4tu"), false);
  assert.equal(looksLikeInviteLink("https://commy.chat/i/pixel-pioneers#k7m2x9q4t8z"), false);
});

test("custom links that are just a name are found on Commy's own sites and app links", () => {
  assert.equal(findInviteLink("join https://commy.chat/i/pixel-pioneers tonight"), "https://commy.chat/i/pixel-pioneers");
  assert.equal(findInviteLink("try https://staging.commy.chat/i/pixel-pioneers."), "https://staging.commy.chat/i/pixel-pioneers");
  assert.ok(looksLikeInviteLink("commy://i/friends.example/club"));
  assert.equal(findInviteLink("https://commy.chat/i/pixel-pioneers#broken"), null);
  assert.equal(findInviteLink("https://evilcommy.chat/i/pixel-pioneers"), null);
});

test("a name link typed into Join Server works with or without https", () => {
  assert.equal(typedInviteLink("commy.chat/i/pixel-pioneers"), "https://commy.chat/i/pixel-pioneers");
  assert.equal(typedInviteLink(" https://friends.example/i/club "), "https://friends.example/i/club");
  assert.equal(typedInviteLink("commy.chat/i/pixel--pioneers"), null);
  assert.equal(typedInviteLink("pixel-pioneers"), null);
  assert.equal(typedInviteLink("Staging.commy.chat/i/KQ7M3N4P#k7m2x9q4t8"), "https://staging.commy.chat/i/KQ7M3N4P#k7m2x9q4t8");
});

test("ordinary links that only look a little like invites are left alone", () => {
  for (const text of [
    "https://example.org/i/pixel-pioneers",
    "https://example.org/i/KQ7M3N4O",
    `https://commy.chat/i/pixel-pioneers#${short}x`,
    `https://commy.chat/i/pixel--pioneers#${short}`,
    "https://example.org/images/cat.png",
  ]) {
    assert.equal(looksLikeInviteLink(text), false, text);
  }
});

test("custom names follow the same rules as the app's backend", () => {
  assert.deepEqual(checkInviteName("  Pixel-Pioneers "), { name: "pixel-pioneers", error: null });
  assert.deepEqual(checkInviteName(""), { name: "", error: null });
  for (const bad of ["ab", "-lead", "trail-", "two--dashes", "has space", "admin", "a".repeat(33)]) {
    assert.ok(checkInviteName(bad).error, bad);
  }
  assert.equal(checkInviteName("pixel-pi").error, null);
  assert.equal(checkInviteName("Gabagool").error, null);
  assert.equal(checkInviteName("partyzzz").error, null);
  const rust = readFileSync(join(repo, "crates", "commy-net", "src", "invite.rs"), "utf8");
  const reserved = /const RESERVED_NAMES: &\[&str\] = &\[([\s\S]*?)\];/.exec(rust)[1].match(/"([^"]+)"/g).map(s => s.slice(1, -1));
  assert.ok(reserved.length > 10);
  for (const name of reserved) assert.match(checkInviteName(name).error || "", /reserved/, name);
});

test("time left reads plainly and counts down", () => {
  const now = 1_000_000_000_000;
  assert.equal(inviteTimeLeft(null, now), "Never expires");
  assert.equal(inviteTimeLeft(now - 1, now), "Expired");
  assert.equal(inviteTimeLeft(now + 30e3, now), "Less than a minute left");
  assert.equal(inviteTimeLeft(now + 60e3, now), "1 minute left");
  assert.equal(inviteTimeLeft(now + 45 * 60e3, now), "45 minutes left");
  assert.equal(inviteTimeLeft(now + 90 * 60e3, now), "1h 30m left");
  assert.equal(inviteTimeLeft(now + 12 * 3600e3, now), "12 hours left");
  assert.equal(inviteTimeLeft(now + 26 * 3600e3, now), "1 day left");
  assert.equal(inviteTimeLeft(now + 7 * 86400e3, now), "7 days left");
});

test("invites list newest first by their link", () => {
  const a = { origin: "https://commy.chat", host: "commy.chat", code: "KQ7M3N4P", created_at: 1 };
  const b = { origin: "https://commy.chat", host: "commy.chat", code: "pixel-pioneers", created_at: 2 };
  assert.equal(inviteLabel(b), "https://commy.chat/i/pixel-pioneers");
  assert.deepEqual(sortInvites([a, b]), [b, a]);
  assert.deepEqual(sortInvites(null), []);
});

test("the phone apps always share invites through the phone's share menu", () => {
  assert.equal(inviteShareWay({ mobileApp: true, browserApp: false, webShare: false, touch: true }), "app");
  assert.equal(inviteShareWay({ mobileApp: true, browserApp: false, webShare: false, touch: false }), "app");
});

test("the web app shares through the browser only on a touch screen that offers it", () => {
  assert.equal(inviteShareWay({ mobileApp: false, browserApp: true, webShare: true, touch: true }), "browser");
  assert.equal(inviteShareWay({ mobileApp: false, browserApp: true, webShare: true, touch: false }), null);
  assert.equal(inviteShareWay({ mobileApp: false, browserApp: true, webShare: false, touch: true }), null);
});

test("the desktop app keeps copying invite links", () => {
  assert.equal(inviteShareWay({ mobileApp: false, browserApp: false, webShare: true, touch: true }), null);
  assert.deepEqual(inviteLinkKeyLabels(false), { dialog: "Copy Invite Link", create: "Create and Copy", row: "Copy Link" });
});

test("where the share menu opens, every invite key says Share", () => {
  assert.deepEqual(inviteLinkKeyLabels(true), { dialog: "Share Invite Link", create: "Create and Share", row: "Share" });
});

test("the share menu title names the server when there is one", () => {
  assert.equal(inviteShareTitle("Pixel Pioneers"), "Join Pixel Pioneers on Commy");
  assert.equal(inviteShareTitle("  "), "Join me on Commy");
  assert.equal(inviteShareTitle(null), "Join me on Commy");
});

test("every invite key on the phone hands the whole link, key and all, to the share menu", () => {
  const app = readFileSync(join(repo, "apps", "desktop", "ui", "scripts", "app.js"), "utf8");
  const link = readFileSync(join(repo, "apps", "desktop", "ui", "scripts", "invite-link.js"), "utf8");
  assert.match(app, /await shareFullInviteLink\(invite\.url, server\.name, button\);/);
  assert.match(app, /await shareFullInviteLink\(await invoke\("invite_full_link", \{ serverId: server\.id, origin: invite\.origin, code: invite\.code \}\), server\.name, button\);/);
  assert.match(link, /if \(share\) await shareFullInviteLink\(url, state\.currentServer\?\.name, button\);/);
  assert.match(link, /return giveInviteLink\(\$\("invite-link-copy"\), Boolean\(inviteShareHere\(\)\)\);/);
  assert.match(app, /if \(way !== "app"\) return navigator\.share\(\{ title, url \}\);\n\s+const spot = shareSpot\(from\?\.getBoundingClientRect\(\)\);\n\s+document\.activeElement\?\.blur\?\.\(\);\n\s+await invoke\("share_link", \{ url, title, from: spot \}\);/);
  const rust = readFileSync(join(repo, "apps", "desktop", "src-tauri", "src", "lib.rs"), "utf8");
  assert.ok(rust.includes("share_sheet::share_link,"));
  assert.ok(rust.includes(".plugin(share_sheet::init())"));
});

function fakeDocument(hidden) {
  const listeners = new Set();
  return {
    hidden,
    addEventListener: (name, fn) => name === "visibilitychange" && listeners.add(fn),
    removeEventListener: (name, fn) => listeners.delete(fn),
    turn(hidden) {
      this.hidden = hidden;
      for (const fn of [...listeners]) fn();
    },
    listening: () => listeners.size,
  };
}

test("a join that fails while the app is in the background is tried again once the app is back", () => {
  const doc = fakeDocument(false);
  const watch = watchAway(doc);
  doc.turn(true);
  const timers = [];
  let tries = 0;
  assert.equal(joinAgainWhenBack(doc, watch, () => tries++, (fn, ms) => timers.push([fn, ms])), true);
  assert.equal(timers.length, 0, "nothing runs while the app is still away");
  doc.turn(false);
  assert.deepEqual(timers.map(([, ms]) => ms), [JOIN_AGAIN_AFTER_MS]);
  timers[0][0]();
  assert.equal(tries, 1);
  watch.stop();
  doc.turn(true);
  doc.turn(false);
  assert.equal(timers.length, 1, "only one more try");
  assert.equal(doc.listening(), 0);
});

test("a join that fails in the foreground shows its error instead of trying again", () => {
  const doc = fakeDocument(false);
  const watch = watchAway(doc);
  assert.equal(joinAgainWhenBack(doc, watch, () => assert.fail("no retry"), () => assert.fail("no timer")), false);
  watch.stop();
  assert.equal(doc.listening(), 0);
});

test("a join that fails after a trip to the background but once the app is back again tries after a short wait", () => {
  const doc = fakeDocument(false);
  const watch = watchAway(doc);
  doc.turn(true);
  doc.turn(false);
  const timers = [];
  assert.equal(joinAgainWhenBack(doc, watch, () => {}, (fn, ms) => timers.push(ms)), true);
  assert.deepEqual(timers, [JOIN_AGAIN_AFTER_MS]);
  watch.stop();
});

test("the phone share menu is told where the key that opened it sits", () => {
  assert.deepEqual(shareSpot({ left: 23.6, top: 610.2, width: 120.4, height: 44 }), { x: 24, y: 610, width: 120, height: 44 });
  assert.equal(shareSpot({ left: 0, top: 0, width: 0, height: 0 }), null);
  assert.equal(shareSpot(undefined), null);
});

test("the typing field lets go before the phone share menu opens, so the keyboard coming back can't close the menu", () => {
  const app = readFileSync(join(repo, "apps", "desktop", "ui", "scripts", "app.js"), "utf8");
  const open = app.slice(app.indexOf("async function openShareMenu("), app.indexOf("async function shareFullInviteLink("));
  assert.ok(open.indexOf("document.activeElement?.blur?.();") < open.indexOf('await invoke("share_link"'));
});
