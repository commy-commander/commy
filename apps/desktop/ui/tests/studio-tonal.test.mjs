import { englishSource } from "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = path => englishSource(readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n"));
const css = read("../styles/studio-tonal.css");
const html = read("../index.html");
const app = read("../scripts/app.js");
const T = 'html[data-look="studio"]:root';
const line = selector => {
  const start = css.indexOf(`${selector} {`);
  assert.ok(start >= 0, selector);
  return css.slice(start, css.indexOf("}", start));
};

test("the tonal sheet loads last before the contrast sheet and brings Geist with it", () => {
  const tonal = html.indexOf('id="studio-tonal" href="styles/studio-tonal.css"');
  assert.ok(tonal > 0);
  assert.ok(tonal < html.indexOf('id="studio-contrast"'));
  assert.match(css, /@font-face \{ font-family: "Geist"; src: url\(\.\.\/fonts\/geist-latin-wght-normal\.woff2\) format\("woff2"\);/);
  assert.match(css, /--font: "Commy Emoji", "Geist", "Commy Keycaps"/);
});

test("keys that are on wear the periwinkle fill, and Cancel beside a red key goes plain", () => {
  assert.match(css, /--on-top: #7686ff;/);
  assert.match(css, /--on-bot: #5466f0;/);
  assert.match(css, /--on-flat: var\(--accent-strong\);/);
  assert.match(css, /--accent: #6273f8;/);
  assert.match(css, /--accent: #5466f0;/);
  assert.match(css, /:has\(> \.key\.danger\) > \.key\.key\.primary:not\(\.danger\)/);
});

const WHITE_TEXT_MINIMUM = 4.5;
const channel = value => {
  const share = value / 255;
  return share <= 0.04045 ? share / 12.92 : ((share + 0.055) / 1.055) ** 2.4;
};
const luminance = hex => {
  const [r, g, b] = [1, 3, 5].map(at => channel(parseInt(hex.slice(at, at + 2), 16)));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const againstWhite = hex => 1.05 / (luminance(hex) + 0.05);
const highContrast = read("../styles/studio-contrast.css");
const tokenValues = (sheet, name) => [...sheet.matchAll(new RegExp(`--${name}: (#[0-9a-f]{6});`, "g"))].map(match => match[1]);

test("the default look keeps the Tonal 2.0 periwinkle behind white text, as the owner picked", () => {
  assert.deepEqual(tokenValues(css, "accent-strong"), ["#6273f8", "#5466f0"]);
  assert.deepEqual(tokenValues(css, "accent-strong-hover"), ["#7686ff", "#4a5ae0"]);
});

test("High contrast puts white text on an accent fill at 4.5 to 1 or more in Night and Day, resting and hovered", () => {
  const fills = ["accent-strong", "accent-strong-hover", "on-top", "on-bot"].flatMap(name => tokenValues(highContrast, name));
  assert.equal(fills.length, 8);
  for (const fill of fills) assert.ok(againstWhite(fill) >= WHITE_TEXT_MINIMUM, `${fill} reaches ${againstWhite(fill).toFixed(2)}`);
});

test("chips, primary keys and count badges sit on accent-strong, not the brighter accent", () => {
  assert.match(line(`${T} :is(.count-badge, .server-icon.active + .count-badge, .pin-count, .studio-more-badge)`), /background: var\(--accent-strong\);/);
  const base = read("../styles/styles.css");
  for (const rule of [".btn-primary {", ".discover-chip[aria-pressed=\"true\"], .discover-chip[aria-pressed=\"true\"]:hover {", ".catalog-chip.active {", ".btn-primary:hover {"]) {
    const start = base.indexOf(rule);
    assert.ok(start >= 0, rule);
    assert.match(base.slice(start, base.indexOf("}", start)), /background: var\(--accent-strong(-hover)?\);/, rule);
  }
});

test("glass, grain and the horizon are gone from every pane", () => {
  assert.match(css, /--grain: none;/);
  assert.match(css, /\* \{ -webkit-backdrop-filter: none !important; backdrop-filter: none !important; \}/);
  assert.match(css, /\.hzn-line/);
});

test("an event card leads with its date tile, and a live one fills it and says Happening now", () => {
  assert.match(line(`${T} #events-body .event-card`), /border-radius: 22px; background: var\(--ev-card\);/);
  assert.match(line(`${T} #events-body .event-card.is-now`), /background: var\(--ev-now\);/);
  assert.match(app, /const card = el\("article", "event-card" \+ \(live \? " is-now" : ""\)\);/);
  assert.match(app, /el\("h3", "events-sec", t\("ui\.happening-now"\)\)|el\("h3", "events-sec", "Happening now"\)/);
  assert.doesNotMatch(app, /event-when live/);
});

test("Interested and Going are one switch, and the chosen side wears the check", () => {
  assert.match(line(`${T} #events-body .event-rsvp`), /border-radius: 999px; background: var\(--rsvp-well\);/);
  assert.match(app, /answers\.setAttribute\("role", "group"\);/);
  assert.match(app, /answer\.setAttribute\("aria-pressed", String\(mine\)\);/);
  assert.match(app, /if \(mine\) answer\.appendChild\(svgIcon\("check", 15\)\);/);
  assert.match(app, /more\.onclick = \(\) => openEventMenu\(event, more\);/);
});

test("the event description has four keys: Aa, emoji, GIF and stickers, and Aa opens bold, italic and strikethrough", () => {
  const bar = html.slice(html.indexOf('<div class="rich-bar"'), html.indexOf("</div>", html.indexOf('<div class="rich-bar"')));
  assert.equal((bar.match(/<button /g) || []).length, 4);
  for (const id of ["event-aa", "event-emoji", "event-gif", "event-sticker"]) assert.ok(bar.includes(`id="${id}"`), id);
  for (const mark of ['data-wrap="**"', 'data-wrap="*"', 'data-wrap="~~"']) assert.ok(html.includes(mark), mark);
  assert.match(line(`${T} #event-rich .rich-bar > button.on`), /background: var\(--pw-tint\); color: var\(--pw-lit\);/);
});

test("GIFs and stickers in a description sit on their own lines and show as pictures under the words", () => {
  assert.match(app, /function splitEventDescription\(text\)/);
  assert.match(app, /if \(isEventMediaLine\(line\)\) media\.push\(line\.trim\(\)\);/);
  assert.match(app, /const MAX_EVENT_MEDIA = 4;/);
  assert.match(app, /const MAX_EVENT_DESCRIPTION_BYTES = 1500;/);
  assert.match(app, /description: eventDescriptionDraft\(\),/);
});

test("the mic, headphones and Share Screen keys carry no lamp dots", () => {
  assert.match(css, /\.vp-voice :is\(#mute-btn, #deafen-btn, #vp-camera, \.vp-hand-key, #vp-more\)::after,\n[^{]*\.vp-activities\.vp-share::after \{ content: none !important; display: none !important; \}/);
});

test("floating panels lift off the pane with their own fill, a hairline and a soft shadow", () => {
  assert.match(css, /--float: #212856;/);
  assert.match(css, /--float: #ffffff;/);
  assert.match(css, /:is\(\.soundboard-pop, \.audio-pop, \.voice-pop, \.vr-pop, \.emoji-picker, \.emoji-pop, \.gif-picker, \.search-pop, \.pins-pop, \.pop-menu, \.profile-pop, \.text-style-pop\):not\(\.pt-tray\) \{ background: var\(--float\) !important; box-shadow: 0 0 0 1px var\(--float-line\), var\(--shadow-2\) !important; \}/);
});

test("the app sits on the website's sky: a deep navy with stars and two periwinkle glows, and panes let it show through", () => {
  assert.match(css, /--sky-stars: url\("\.\.\/images\/stars-a\.svg"\) 0 0 \/ 620px 620px, url\("\.\.\/images\/stars-b\.svg"\) 310px 140px \/ 910px 910px;/);
  assert.match(css, /--sky-ground: #0b0e24;/);
  assert.match(css, /--sky-pane: rgba\(28, 34, 72, \.72\);/);
  assert.match(css, /html\[data-look="studio"\]:root body \{ background: var\(--sky-glow\), var\(--sky-stars\), var\(--sky-ground\); \}/);
  assert.match(css, /:is\(\.members, \.thread-panel, \.dm-profile\) \{ background: var\(--sky-pane\); \}/);
});

test("unread and pin counts wear periwinkle with white ink on desktop and web, like the phone", () => {
  assert.match(css, /:root :is\(\.count-badge, \.server-icon\.active \+ \.count-badge, \.pin-count, \.studio-more-badge\) \{ background: var\(--accent-strong\); color: #ffffff; \}/);
  assert.match(css, /:root \.header-actions > #studio-more-btn\[data-dot\]::after \{ background: var\(--accent\); \}/);
  assert.match(css, /:root \.app\[data-pane\] \.rail-btn\.strip-tile \.strip-badge \{ background: var\(--accent-strong\); color: #ffffff; \}/);
});

test("mentions of you and other waiting things are orchid, with a clean wash behind the row and no yellow left", () => {
  const css = readFileSync(new URL("../styles/studio-tonal.css", import.meta.url), "utf8");
  assert.ok(css.includes('html[data-look="studio"]:root .theme-dark { --accent-2: #b48cff; --accent-2-top: #cdb2ff; --accent-2-ink: #1c0d3f; --accent-2-deep: #7a52d6; --mention-me-ink: #1c0d3f; }'));
  assert.ok(css.includes('html[data-look="studio"]:root .theme-light { --accent-2: #a57bff; --accent-2-top: #c2a6ff; --accent-2-ink: #1c0d3f; --accent-2-deep: #6a43c8; --mention-me-ink: #1c0d3f; }'));
  assert.ok(css.includes('html[data-look="studio"]:root .mention.me.mention.me { background: linear-gradient(180deg in oklab, var(--accent-2-top), var(--accent-2));'));
  assert.match(css, /--mention-wash: linear-gradient\(90deg in oklab, color-mix\(in oklab, var\(--accent-2\) 24%, var\(--bg-raised\)\)/);
  assert.ok(css.includes('html[data-look="studio"][data-fit="slim"]:root .msg:has(.mention.me) { margin-block: 4px; padding-inline: 12px; border-radius: 18px; background: var(--mention-wash); box-shadow: none; }'));
  assert.ok(css.includes('html[data-look="studio"][data-fit="slim"]:root .msg:has(.mention.me) + .msg,\nhtml[data-look="studio"][data-fit="slim"]:root .msg + .msg:has(.mention.me) { margin-top: 4px; }'));
  assert.ok(css.includes('html[data-look="studio"]:root .star { --star-wait: var(--accent-2); }'));
  assert.ok(css.includes('html[data-look="studio"]:root .msg.flash { animation-name: tonal-msg-flash; }'));
  assert.doesNotMatch(css, /#ffb347|255, 200, 61/i);
});

test("a role a member does not hold reads as a plain key and a held role as a filled pick", () => {
  assert.ok(css.includes(`${T} .role-chip.held:not(.readonly),\n`));
  assert.ok(css.includes(`${T} .role-chip {\n  gap: 6px;\n  height: 30px;\n  padding: 0 12px;\n  border: 0;\n  border-radius: var(--radius-pill);\n  background: var(--bg-raised);`));
  assert.equal(/role-chip[^\n]*\n[^\n]*borderColor/.test(app), false);
  assert.ok(app.includes('chip.setAttribute("aria-pressed", String(held));'));
  assert.equal((app.match(/(= |\()roleChip\(role, /g) || []).length, 3);
});

test("picked rows and cards wear the soft periwinkle tint with an accent edge, and High contrast fills them deep", () => {
  const soft = line(`${T} .srow.pick[aria-checked="true"]`);
  assert.match(soft, /background: var\(--pick\) !important;/);
  assert.match(soft, /box-shadow: inset 0 0 0 1\.5px var\(--accent-lit\) !important;/);
  assert.ok(css.includes(`${T} .notify-level.picked,\n`));
  assert.match(highContrast, /\[data-high-contrast\] \.srow\.pick\[aria-checked="true"\] \{\n {2}background: var\(--accent-strong\) !important;\n {2}color: var\(--accent-ink\) !important;/);
});
