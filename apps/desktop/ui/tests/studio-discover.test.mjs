import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { discoverEmptyLook, discoverKeyNames } = require("../scripts/studio-discover.js");
const read = path => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const html = read("../index.html");
const app = read("../scripts/app.js");
const glue = read("../scripts/studio-discover.js");
const css = read("../styles/studio-discover.css");
const R = 'html[data-look="studio"]:not([data-fit="slim"])';
const SLIM = 'html[data-look="studio"][data-fit="slim"]';
const selectors = [...css.replace(/@keyframes[^{]+\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, "").replace(/@media[^{]+\{/g, "").matchAll(/(^|\})\s*([^{}@]+)\{/g)]
  .flatMap(match => match[2].split(/,\n/).map(part => part.trim()).filter(Boolean));
const rule = selector => {
  const start = css.indexOf(`${selector} {`);
  assert.ok(start >= 0, selector);
  return css.slice(start, css.indexOf("}", start));
};

test("discover loads with the new look, roomy only, from the tokens", () => {
  const link = '<link rel="stylesheet" id="studio-discover" href="styles/studio-discover.css" media="not all" />';
  assert.ok(html.indexOf(link) > html.indexOf('<link rel="stylesheet" id="studio-float" href="styles/studio-float.css" media="not all" />'));
  assert.ok(html.includes('<script src="scripts/overlay-view.js"></script>\n  <script src="scripts/studio-discover.js"></script>'));
  assert.ok(app.includes('  window.addEventListener("resize", applyMembersLayout);\n  if (studioLook()) studioDiscover();\n'));
  assert.ok(selectors.length > 25);
  for (const selector of selectors) assert.ok(selector.startsWith(R) || selector === `${SLIM} .discover-star`, selector);
  assert.equal(css.includes("/*"), false);
  assert.deepEqual(css.match(/#[0-9a-fA-F]{3,8}\b/g), null);
  assert.doesNotMatch(css, /rgba?\(\s*\d/);
  assert.doesNotMatch(glue, /\/\/|\/\*/);
});

test("discover stands in the chat's place with a big title and a capsule search", () => {
  assert.match(rule(`${R} .discover`), /background: none;/);
  assert.match(rule(`${R} .discover-head`), /padding: 24px 22px 0;/);
  assert.match(rule(`${R} .discover-head`), /gap: 20px;/);
  assert.match(rule(`${R} .discover-title h2`), /font: 700 28px\/1\.1 var\(--font-display\);/);
  assert.match(rule(`${R} .discover-title p`), /font: 400 14px\/1\.35 var\(--font\);/);
  assert.match(rule(`${R} .discover-search`), /flex: 0 0 300px;/);
  assert.match(rule(`${R} .discover-search`), /height: 42px;/);
  assert.match(rule(`${R} .discover-search`), /border-radius: var\(--radius-pill\);/);
  assert.match(rule(`${R} .discover-search:focus-within`), /0 0 0 2px var\(--accent\);/);
  assert.match(css, /visibility: hidden;/);
});

test("category chips are ringed when picked and sit over a hairline", () => {
  assert.match(rule(`${R} .discover-chips`), /margin: 18px 22px 0;/);
  assert.match(rule(`${R} .discover-chips`), /padding: 0 0 18px;/);
  assert.match(rule(`${R} .discover-chip`), /height: 32px;/);
  assert.match(rule(`${R} .discover-chip`), /font: 500 13\.5px\/1 var\(--font\);/);
  assert.match(css, /\.discover-chip\[aria-pressed="true"\]:hover \{\n  background: var\(--bg-active\);\n  box-shadow: inset 0 0 0 1\.5px var\(--accent-lit\);/);
});

test("cards fill the row at 250 px or wider with a glass Join key", () => {
  assert.match(rule(`${R} .discover-grid`), /grid-template-columns: repeat\(auto-fill, minmax\(250px, 1fr\)\);/);
  assert.match(rule(`${R} .discover-grid`), /gap: 12px;/);
  assert.match(rule(`${R} .discover-card`), /min-height: 196px;/);
  assert.match(rule(`${R} .discover-card`), /border-radius: 20px;/);
  assert.match(rule(`${R} .discover-card`), /padding: 18px 18px 16px;/);
  assert.match(rule(`${R} .discover-card:hover`), /translate: 0 -2px;/);
  assert.match(rule(`${R} .discover-card-name`), /font: 700 18px\/1\.2 var\(--font-display\);/);
  assert.match(rule(`${R} .discover-card-text`), /font: 400 14px\/1\.45 var\(--font\);/);
  assert.match(rule(`${R} .discover .key.sm`), /padding: 0 18px;/);
  assert.deepEqual(discoverKeyNames(true), { key: true, sm: true });
  assert.deepEqual(discoverKeyNames(false), { key: false, sm: false });
});

test("empty states show the quiet well or the quiet star, errors in red words", () => {
  assert.deepEqual(discoverEmptyLook("search"), { art: "well", tone: "" });
  assert.deepEqual(discoverEmptyLook("clock"), { art: "star", tone: "" });
  assert.deepEqual(discoverEmptyLook("triangle-alert"), { art: "star", tone: "error" });
  assert.deepEqual(discoverEmptyLook(""), { art: "well", tone: "" });
  assert.match(rule(`${R} .discover-empty`), /padding: 34px 18px 26px;/);
  assert.match(rule(`${R} .discover-empty-art`), /width: 64px;/);
  assert.match(rule(`${R} .discover-star`), /--star-size: 56px;/);
  assert.match(rule(`${R} .discover-empty h3`), /font: 700 17px\/1\.2 var\(--font-display\);/);
  assert.match(rule(`${R} .discover-empty[data-tone="error"] p`), /color: var\(--danger-text\);/);
  assert.match(rule(`${SLIM} .discover-star`), /display: none;/);
});

test("official servers lead with the Official seal and come first in the preview list", () => {
  assert.ok(app.includes('    meta: entry.official ? [officialServerMark(), el("span", "discover-dot"), category] : [category],'));
  assert.ok(app.includes('  card.classList.toggle("official", Boolean(entry.official));'));
  assert.ok(app.includes("Number(Boolean(b.official)) - Number(Boolean(a.official)) || b.members - a.members"));
});

test("the meta row stays one line with the member count beside Join, and names get two lines", () => {
  assert.ok(app.includes('  foot.append(el("span", "discover-card-members", note), key);'));
  assert.ok(app.includes("    note: listingMembersLabel(entry),\n    key: join,"));
  assert.ok(!app.includes('meta.appendChild(el("span", null, listingMembersLabel(entry)));'));
  const base = read("../styles/styles.css");
  assert.match(base, /\.discover-card-meta \{[^}]*white-space: nowrap;/);
  assert.doesNotMatch(base, /\.discover-card-meta \{[^}]*height: 18px;/);
  assert.match(base, /\.discover-card-meta > \.discover-card-category \{[^}]*text-overflow: ellipsis;/);
  assert.match(base, /\.discover-card-name \{[^}]*-webkit-line-clamp: 2;/);
  assert.match(base, /\.discover-card-members \{[^}]*font-size: 12\.5px;/);
  assert.doesNotMatch(rule(`${R} .discover-card-meta`), /^  height: 20px;/m);
});

test("a server the viewer is already in says Open, checked against the invite's server and not the name alone", () => {
  assert.ok(app.includes("  showOpenWhenJoined(join, entry);\n  return card;"));
  assert.ok(app.includes("  if (!joinedServerNamed(entry.name)) return;\n  const joined = joinedServerWithId(await discoverServerId(entry));\n  if (!joined || !button.isConnected) return;\n  button.textContent = t(\"ui.open-3\");"));
  assert.ok(app.includes('invoke("resolve_invite_link", { link: entry.link, password: null }).then(invite => invite.server_id || null, () => null)'));
});

test("a listed server's picture leads its Discover card, and listings follow the server picture", () => {
  assert.ok(app.includes("    picture: entry.picture ? discoverCardPicture(entry.picture) : null,\n    name: entry.name,"));
  assert.ok(app.includes("  if (picture) card.appendChild(picture);\n  card.appendChild(el(\"div\", \"discover-card-name\", name));"));
  assert.ok(app.includes("    if (!server.group && !server.host_removed) syncListingPicture(server);"));
  assert.ok(app.includes('    await invoke("set_listing_picture", { serverId: server.id, pictureOf: picture ? want : null, picture });'));
  assert.ok(app.includes("  followLateLanding();\n  keepListingPicturesCurrent();\n}"));
});

test("the search field has a clear key while it holds text, and Escape clears it too", () => {
  assert.ok(html.includes('<button type="button" class="discover-search-clear hidden" id="discover-search-clear" aria-label="Clear Search" data-i18n-aria-label="ui.clear-search"></button>'));
  assert.ok(app.includes('  $("discover-search-clear").classList.toggle("hidden", !$("discover-search").value);'));
  assert.ok(app.includes('    if (e.key !== "Escape" || !search.value) return;'));
  assert.ok(app.includes("    search.focus();\n    if (searchPage()) loadDiscover(true);"));
  assert.match(read("../styles/phone-discover.css"), /#discover-search-clear \{ width: 44px; height: 44px;/);
  assert.match(read("../styles/styles.css"), /\.discover-search-clear \{[^}]*width: 28px; height: 28px;/);
});

test("the Store is the same page as Discover: one header, one chip row, one grid and one card part", () => {
  assert.equal(html.match(/class="discover-head"/g).length, 1);
  assert.equal(html.match(/class="discover-grid"/g).length, 1);
  assert.match(html, /<section class="discover hidden" id="discover" data-page="discover"/);
  assert.doesNotMatch(html, /class="store-grid"|id="store-chips"|id="store-title"|id="store-sub"/);
  const card = app.slice(app.indexOf("function browseCard("), app.indexOf("function discoverCardPicture("));
  assert.equal(card.match(/el\("div", "discover-card"\)/g).length, 1);
  assert.match(card, /function discoverCard\(entry\) \{[^]*?const card = browseCard\(\{/);
  const store = app.slice(app.indexOf("function storeCard("), app.indexOf("function renderStoreGrid("));
  assert.match(store, /const card = browseCard\(\{/);
  assert.match(store, /el\("button", "btn-primary btn-small", t\("store\.view"\)\)/, "View is the same key as Join");
  assert.doesNotMatch(app, /store-pill|store-card-top|"store-grid"|"store-chips"/);
  assert.match(app, /function renderStoreChips\(\) \{\n  if \(!browsePageOpen\("store"\)\) return;\n  const box = \$\("discover-chips"\);/);
  assert.match(app, /function renderDiscoverCards\(outcome = \{\}\) \{\n  if \(!browsePageOpen\("discover"\)\) return;/);
});

test("each page lights its own rail key, names itself, and keeps its own search words", () => {
  assert.match(app, /discover: \{ key: "discover-btn", label: "nav\.discover", title: "ui\.discover", sub: "ui\.public-servers-listed-by-the-people-who", search: "ui\.search-servers", searchLabel: "ui\.search-public-servers" \}/);
  assert.match(app, /store: \{ key: "store-btn", label: "store\.title", title: "store\.title", sub: "store\.sub", search: "store\.search", searchLabel: "store\.search-label" \}/);
  assert.match(app, /\$\(key\)\.classList\.toggle\("active", on\);\n    \$\(key\)\.setAttribute\("aria-pressed", String\(on\)\);/);
  assert.match(app, /\$\("discover-search"\)\.value = browseSearchText\(page\);/);
  assert.match(app, /node\.dataset\.i18n = key;\n  node\.textContent = t\(key\);/, "the words follow a language change");
  const base = read("../styles/styles.css");
  assert.doesNotMatch(base, /\.store-grid|\.store-pill|\.store-card-top|\.store-chips/);
  assert.match(base, /\.discover-card-picture\.round \{ border-radius: 50%;/);
});

test("a browse page gives way to a channel or the voice room, and shows over an open room", () => {
  assert.ok(app.includes("    closeDiscover();\n    state.historyAnchor = null;\n    closeVoiceRoom();\n    selectChannel(channel);"));
  assert.ok(app.includes("  closeDiscover();\n  phoneShowChat();\n  if (openVoiceRoom()) return;"));
  assert.ok(app.includes("function showBrowsePage(page) {\n  closeVoiceRoom();\n  phoneShowChat();"));
  assert.match(rule(`${R} .discover-head`), /flex-wrap: wrap;/);
  assert.match(rule(`${R} .discover-title`), /flex: 1 1 280px;/);
});
