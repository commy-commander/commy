import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { launchBrowser } from "./browser.mjs";
import { contrastRatio, desktopWordsIn, isAmber, isRelayWord, middleOf, minimumContrast, networkWordsIn, parseColor, revealedBy, tightRows } from "./style-check/measure.mjs";
import { declarations, hoverMovesLayout, literalColours, missingFlagFace, movingSelectors } from "./style-check/css.mjs";
import { compareWithKnown, findingKey, grouped, knownFrom } from "./style-check/known.mjs";
import { ringless, stuckMenus, unreached } from "./style-check/keyboard.mjs";
import { isNameless, spokenNames } from "./style-check/names.mjs";
import { inspectSource } from "./style-check/page.mjs";

const rules = JSON.parse(readFileSync(new URL("./style-check/rules.json", import.meta.url), "utf8"));
const limits = Object.fromEntries(rules.rules.filter(rule => rule.limits).map(rule => [rule.id, rule.limits]));
const page = readFileSync(new URL("../../../../docs/ui-rules.md", import.meta.url), "utf8");

test("every rule in the rules file has a section on the rules page", () => {
  for (const rule of rules.rules) assert.ok(page.includes(`\`${rule.id}\``), `docs/ui-rules.md does not name ${rule.id}`);
  assert.equal(new Set(rules.rules.map(rule => rule.id)).size, rules.rules.length);
  for (const rule of rules.rules) assert.ok(rules.layouts[rule.on], `${rule.id} applies to unknown group ${rule.on}`);
});

test("every rule cites its numbered rule in the guide's list of checked rules", () => {
  for (const rule of rules.rules) {
    const number = rule.guide.match(/^16 Rule (\d\d) /);
    assert.ok(number, `${rule.id} does not cite a guide section 16 rule`);
    assert.ok(page.split("\n").some(line => line.startsWith(`| ${number[1]} |`) && line.includes(`\`${rule.id}\``)), `docs/ui-rules.md does not list ${rule.id} under rule ${number[1]}`);
  }
});

test("colours parse from the forms a browser computes", () => {
  assert.deepEqual(parseColor("rgb(98, 115, 248)"), { r: 98, g: 115, b: 248, a: 1 });
  assert.deepEqual(parseColor("rgba(0, 0, 0, 0.5)"), { r: 0, g: 0, b: 0, a: 0.5 });
  assert.deepEqual(parseColor("#fff"), { r: 255, g: 255, b: 255, a: 1 });
  const srgb = parseColor("color(srgb 1 0 0 / 0.25)");
  assert.equal(Math.round(srgb.r), 255);
  assert.equal(srgb.a, 0.25);
  const white = parseColor("oklab(1 0 0)");
  assert.ok(white.r > 254 && white.g > 254 && white.b > 254);
  assert.equal(parseColor("var(--x)"), null);
});

test("contrast follows the WCAG formula", () => {
  assert.equal(Math.round(contrastRatio(parseColor("#000"), parseColor("#fff"))), 21);
  assert.equal(contrastRatio(parseColor("#777"), parseColor("#777")), 1);
  const ink = parseColor("#ffffff");
  const ratio = minimumContrast(ink, [[parseColor("rgba(28, 34, 72, 0.72)")]], parseColor("#0b0e24"));
  assert.ok(ratio > 15);
  assert.deepEqual(middleOf([parseColor("#000"), parseColor("#fff")]), { r: 127.5, g: 127.5, b: 127.5, a: 1 });
});

test("amber is found and periwinkle and orchid are not", () => {
  const amber = limits["no-yellow"];
  assert.ok(isAmber(parseColor("#f3b53b"), amber));
  assert.ok(isAmber(parseColor("#ffd36b"), amber));
  assert.ok(!isAmber(parseColor("#6273f8"), amber));
  assert.ok(!isAmber(parseColor("#b48cff"), amber));
  assert.ok(!isAmber(parseColor("#e5484d"), amber));
});

test("a tight row is one line of keys with small gaps", () => {
  const key = (left, top = 0) => ({ left, top, width: 40, height: 40 });
  const { rows, runs } = tightRows([key(0), key(48), key(96), key(144), key(192)], 24);
  assert.equal(rows, 1);
  assert.equal(runs[0].length, 5);
  assert.equal(tightRows([key(0), key(200)], 24).runs.length, 2);
  assert.equal(tightRows([key(0), key(0, 60)], 24).rows, 2);
});

test("desktop words are found in touch copy", () => {
  assert.equal(desktopWordsIn("Click to join voice"), "Click");
  assert.equal(desktopWordsIn("Right-click a server"), "Right-click");
  assert.equal(desktopWordsIn("Press Ctrl+K"), "Ctrl+");
  assert.equal(desktopWordsIn("Add a game and press Enter"), "press Enter");
  assert.equal(desktopWordsIn("Tap to join voice"), null);
  assert.equal(desktopWordsIn("mouse trap"), null);
});

test("network words are found in interface copy", () => {
  assert.equal(networkWordsIn("Connected through a relay"), "relay");
  assert.equal(networkWordsIn("Waiting for P2P"), "P2P");
  assert.equal(networkWordsIn("Reach 10.0.0.4"), "10.0.0.4");
  assert.equal(networkWordsIn("Connecting to your server"), null);
  assert.equal(networkWordsIn("Report a problem"), null);
  assert.equal(networkWordsIn("Relayed"), "Relayed");
  assert.ok(isRelayWord("relays"));
  assert.ok(!isRelayWord("P2P"));
});

test("a hover selector names what it reveals", () => {
  assert.equal(revealedBy(".msg:hover .msg-actions", ["hover"]), ".msg .msg-actions");
  assert.equal(revealedBy(".key:hover::after", ["hover"]), ".key");
  assert.equal(revealedBy(".msg .msg-actions", ["hover"]), null);
  assert.equal(revealedBy(".row:focus-within .x", ["focus-within", "focus"]), ".row .x");
});

test("the CSS reader finds font lists without the flag font, moving hovers and literal colours", () => {
  const css = `
:root { --font: var(--flag-face,) "Geist", sans-serif; --pick: #6273f8; }
.a { font-family: "Geist", sans-serif; color: #fff; }
.b, .b:hover { padding: 4px; }
.c:hover { padding: 6px; transform: scale(.98); }
.d:hover::after { width: 10px; }
@font-face { font-family: "X"; src: url(x.woff2); }
`;
  const list = declarations(css);
  assert.deepEqual(missingFlagFace(list).map(d => d.selector), [".a"]);
  assert.deepEqual(hoverMovesLayout(list).map(d => `${d.selector} ${d.property}`), [".c:hover padding"]);
  assert.deepEqual(literalColours(list).map(d => d.selector), [".a"]);
  assert.equal(list.find(d => d.selector === ".c:hover").line, 5);
  assert.deepEqual(movingSelectors(".b, .b:hover"), []);
});

test("findings group by element and compare against the known list, which only shrinks", () => {
  const raw = [
    { rule: "tap-target", layout: "iphone", screen: "chat", node: 'button.x "One"', what: "small" },
    { rule: "tap-target", layout: "iphone", screen: "chat", node: 'button.x "Two"', what: "small" },
    { rule: "tap-target", layout: "iphone", screen: "settings", node: 'button.x "One"', what: "small" },
    { rule: "text-size", layout: "iphone", screen: "chat", node: 'span.tag "BOT"', what: "10 px" },
  ];
  const findings = grouped(raw);
  assert.equal(findings.length, 2);
  assert.equal(findings.find(f => f.rule === "tap-target").count, 2);
  assert.equal(findingKey(findings[0]), "tap-target|iphone|button.x");
  const known = knownFrom(findings, "guide");
  assert.deepEqual(compareWithKnown(findings, known), { fresh: [], fixed: [] });
  const worse = grouped([...raw, { rule: "tap-target", layout: "iphone", screen: "chat", node: 'button.x "Three"', what: "small" }]);
  assert.equal(compareWithKnown(worse, known).fresh.length, 1);
  const better = grouped(raw.slice(3));
  assert.deepEqual(compareWithKnown(better, known).fixed, [{ key: "tap-target|iphone|button.x", was: 2, now: 0 }]);
});

const SYNTHETIC = `<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><style>
body { margin: 0; font: 16px "Commy Flags", sans-serif; background: #0b0e24; color: #fff; }
:root.emoji-flag-font body { font-family: "Commy Flags", sans-serif; }
.row { display: flex; gap: 8px; padding: 8px; }
.row button { width: 44px; height: 44px; font: inherit; }
.tiny { width: 20px; height: 20px; font: inherit; }
.card .act { opacity: 0; font: inherit; width: 48px; height: 48px; }
.card:hover .act { opacity: 1; }
.menu { position: fixed; left: 40px; top: 120px; width: 180px; height: 120px; background: #222; }
.faint { color: #333; }
.small { font-size: 9px; }
.wide { position: absolute; left: 0; width: 800px; height: 10px; }
.amber { background: #f3b53b; color: #000; }
.mono { font-family: monospace; }
.short { width: 60px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style></head><body>
<script>const locales = { en: { "ui.cut": "Words that need more room", "ui.whole": "Whole" } }; const currentLanguageCode = () => "en";</script>
<div class="row"><button>1</button><button>2</button><button>3</button><button>4</button><button>5</button><button>6</button></div>
<button class="tiny">x</button>
<div class="card"><p>Card</p><button class="act">Act</button></div>
<div class="menu" role="menu"><button style="width:100%;height:48px;font:inherit">Item</button></div>
<p class="faint">Hard to read</p>
<p class="small">Tiny words</p>
<p>Click here to start</p>
<p class="amber">Waiting</p>
<p class="mono">code words</p>
<p>Connected through a relay</p>
<div class="conn-test"><p>Relay round trip</p></div>
<p class="short">Words that need more room</p>
<p class="short">Whole</p>
<p class="short">A name somebody typed</p>
<div class="wide"></div>
</body></html>`;

test("each page check finds its rule broken on a page made to break it", async () => {
  const browser = await launchBrowser();
  try {
    const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
    const tab = await context.newPage();
    await tab.setContent(SYNTHETIC);
    const options = { rules: ["tap-target", "hover-only", "phone-sheets", "desktop-words", "network-words", "four-keys", "fits-screen", "whole-words", "text-size", "flag-face", "contrast", "no-yellow"], touch: true, phone: true, width: 390, ground: "#0b0e24", limits };
    const found = await tab.evaluate(`(() => {\n${inspectSource()}\nreturn inspectScreen(${JSON.stringify(options)});\n})()`);
    const broken = new Set(found.map(f => f.rule));
    for (const rule of options.rules) assert.ok(broken.has(rule), `${rule} found nothing: ${JSON.stringify(found.map(f => [f.rule, f.what]))}`);
    assert.ok(found.some(f => f.rule === "four-keys" && /6 keys/.test(f.what)));
    assert.deepEqual(found.filter(f => f.rule === "whole-words").map(f => f.what), ['the words are cut: "Words that need more room"']);
    assert.ok(found.some(f => f.rule === "tap-target" && /tiny/.test(f.node)));
    assert.ok(!found.some(f => f.rule === "tap-target" && /row/.test(f.node)), "44 px keys are big enough");
    assert.ok(found.some(f => f.rule === "network-words" && /through a relay/.test(f.what)), "relay outside its two places is found");
    assert.ok(!found.some(f => f.rule === "network-words" && /round trip/.test(f.what)), "relay in the connection test is allowed");
    await context.close();
  } finally {
    await browser.close();
  }
});

test("a control with no words is reported, and one named by its title, label or aria-label is not", async () => {
  const browser = await launchBrowser();
  try {
    const tab = await browser.newPage();
    await tab.setContent(`<button id="bare"><svg width="20" height="20"></svg></button><button id="plus">+</button><button title="Mute" id="titled"><svg width="20" height="20"></svg></button><label>Volume <input type="range" id="labelled"></label><input type="range" id="slider"><div role="dialog" id="box"><h2>Invite</h2></div><div role="menu" aria-label="Server" id="menu"><button role="menuitem">Leave</button></div><div style="display:none"><button id="gone"></button></div>`);
    const found = await spokenNames(tab);
    assert.deepEqual(found.map(finding => finding.node).sort(), ["button#bare", "button#plus", "div#box", "input#slider"]);
    assert.match(found.find(finding => finding.node === "input#slider").what, /only says "slider"/);
  } finally {
    await browser.close();
  }
});

test("a clickable thing the keyboard can't land on is reported, and a row that takes focus is not", async () => {
  const browser = await launchBrowser();
  try {
    const tab = await browser.newPage();
    await tab.setContent(`<div id="dead">Open</div><div id="row" tabindex="-1">Row</div><div id="holder"><span data-reach tabindex="0">Name</span><button>Edit</button></div><button id="key"><span id="inside">Go</span></button><div id="away" style="display:none">Gone</div>`);
    await tab.evaluate(() => { for (const id of ["dead", "row", "holder", "key", "inside", "away"]) document.getElementById(id).onclick = () => {}; });
    assert.deepEqual((await unreached(tab)).map(finding => finding.node), ["div#dead"]);
  } finally {
    await browser.close();
  }
});

test("a control that looks the same with the keyboard on it is reported", async () => {
  const browser = await launchBrowser();
  try {
    const tab = await browser.newPage();
    await tab.setContent(`<style>:focus-visible { outline: 2px solid blue; } #flat, #picked { outline: none !important; } #field { outline: none; } #around:focus-within { box-shadow: 0 0 0 2px blue; }</style><button id="good">A</button><button id="flat">B</button><button id="picked" class="active">C</button><div id="around"><input id="field"></div>`);
    assert.deepEqual((await ringless(tab)).map(finding => finding.node), ["button#flat", "button#picked"]);
  } finally {
    await browser.close();
  }
});

test("a menu that leaves the keyboard outside, or loses it on Escape, is reported", async () => {
  const browser = await launchBrowser();
  try {
    const tab = await browser.newPage();
    await tab.setContent(`<button id="good" aria-haspopup="menu">A</button><button id="outside" aria-haspopup="menu">B</button><button id="lost" aria-haspopup="menu">C</button><button id="plain">D</button><div id="menu" hidden><button id="item">One</button></div>`);
    await tab.evaluate(() => {
      const at = id => document.getElementById(id);
      let opener = null;
      for (const id of ["good", "lost"]) at(id).onclick = () => { opener = at(id); at("menu").hidden = false; at("item").focus(); };
      document.onkeydown = e => { if (e.key !== "Escape" || !opener) return; at("menu").hidden = true; if (opener.id === "good") opener.focus(); opener = null; };
    });
    const found = await stuckMenus(tab);
    assert.deepEqual(found.map(({ node, what }) => [node, /outside/.test(what)]), [["button#outside", true], ["button#lost", false]]);
  } finally {
    await browser.close();
  }
});

test("only roles a person acts on or stops at need a name", () => {
  const node = (role, name = "", more = {}) => ({ backendDOMNodeId: 1, role: { value: role }, name: { value: name }, ...more });
  assert.ok(isNameless(node("button")));
  assert.ok(isNameless(node("button", " · ")));
  assert.ok(!isNameless(node("button", "\u{1F600}")));
  assert.ok(!isNameless(node("generic")));
  assert.ok(!isNameless(node("button", "", { ignored: true })));
});
