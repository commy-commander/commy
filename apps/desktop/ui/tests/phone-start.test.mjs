import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (...parts) => readFileSync(new URL(`../${parts.join("/")}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const css = read("styles", "phone-start.css");
const html = read("index.html");
const SLIM = 'html[data-look="studio"][data-fit="slim"]';

const rule = selector => {
  const at = css.indexOf(`${SLIM}${selector} {`);
  assert.notEqual(at, -1, selector);
  return css.slice(at, css.indexOf("}", at));
};

test("every phone startup rule is for the phone layout of the new look, with tokens and no comments", () => {
  const selectors = css.split("}").map(block => block.split("{").at(-2) || "").flatMap(head => head.replace(/\([^()]*\)/g, "()").replace(/\([^()]*\)/g, "()").split(",")).map(s => s.trim()).filter(Boolean);
  const plain = selectors.filter(s => !/^(@keyframes|@media|from|to|\d+%)/.test(s));
  assert.ok(plain.length > 5);
  for (const selector of plain) assert.ok(selector.startsWith(SLIM), selector);
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(css), false);
  assert.equal(css.includes("/*"), false);
});

test("the phone startup sheet sits with the other phone sheets, before the off-key sheet", () => {
  const links = [...html.matchAll(/<link rel="stylesheet" id="(studio-phone[a-z-]*)"/g)].map(m => m[1]);
  assert.ok(links.includes("studio-phone-start"));
  assert.equal(links.at(-1), "studio-phone-off");
});

test("the phone covers that still use the card wear the new look: the star, the title and a full-width key", () => {
  assert.match(rule(" .startup"), /padding: calc\(env\(safe-area-inset-top\) \+ 24px\) 20px calc\(env\(safe-area-inset-bottom\) \+ 24px\);/);
  assert.match(rule(" .startup"), /background: var\(--bg-darkest\);/);
  assert.match(rule(" .startup-card > .startup-logo"), /display: none;/);
  assert.match(rule(" .startup-card > .start-star"), /--star-size: 76px;\n  display: block;/);
  assert.match(rule(" .startup-title"), /font: 700 25px\/1\.14 var\(--font-display\);/);
  assert.match(rule(" .reopen-text"), /font: 400 16px\/1\.45 var\(--font\);/);
});

test("the phone apps leave updates out of the bar, because the store updates them", () => {
  assert.match(read("scripts", "app.js"), /startupShownSteps\(\{ phone: root\.classList\.contains\("mobile-app"\), browser: root\.classList\.contains\("web-app"\) \}\)/);
  assert.doesNotMatch(html, /id="startup-update"/);
  assert.doesNotMatch(css, /startup-(steps|step|mark|name|detail|skip)\b/);
});
