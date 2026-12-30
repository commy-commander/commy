import "./i18n-global.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const require = createRequire(import.meta.url);
const i18n = require("../scripts/i18n.js");
const { DEFAULT_LANGUAGE, registerLocale, availableLanguages, hasLanguage, setLanguage, interpolate, t, missingKeys } = i18n;

const ui = join(import.meta.dirname, "..");
const localesDir = join(ui, "scripts", "locales");
const localeFiles = readdirSync(localesDir).filter(f => f.endsWith(".js")).sort();
const locales = Object.fromEntries(localeFiles.map(f => [f.replace(/\.js$/, ""), require(join(localesDir, f))]));
for (const [code, strings] of Object.entries(locales)) registerLocale(code, strings);

const html = readFileSync(join(ui, "index.html"), "utf8");
const ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', middot: "\u00b7", uarr: "\u2191", darr: "\u2193", nbsp: "\u00a0" };
const decode = text => text
  .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)))
  .replace(/&([a-z]+);/g, (whole, name) => ENTITIES[name] ?? whole);
const flat = text => decode(text).replace(/\s+/g, " ").trim();
const SAME_IN_EVERY_LANGUAGE = new Set(["Commy", "GIPHY", "Tenor", "KLIPY", "YouTube", "Twitch", "Google", "Apple", "Ctrl", "Alt", "Shift", "OK"]);
const LARGEST_GAP_SHARE = 0.02;
const NEEDS_WORDS = /[A-Za-z]{2}/;
const VOID_TAGS = new Set(["input", "img", "br", "hr", "meta", "link", "source", "area", "col", "embed", "wbr", "track", "param", "base"]);
const UNTRANSLATED_TAGS = new Set(["script", "style", "svg", "template", "title", "code", "kbd"]);
const TRANSLATED_ATTRIBUTES = ["title", "placeholder", "aria-label", "alt"];
const wantsWords = text => {
  const shown = flat(text);
  return NEEDS_WORDS.test(shown) && !SAME_IN_EVERY_LANGUAGE.has(shown);
};

function attributesOf(source) {
  const found = {};
  for (const [, name, quoted] of source.matchAll(/([^\s=>/]+)(?:\s*=\s*("[^"]*"|'[^']*'|[^\s>]+))?/g)) {
    found[name] = quoted === undefined ? "" : quoted.replace(/^["']|["']$/g, "");
  }
  return found;
}

function untaggedPageText(page) {
  const stack = [];
  const loose = [];
  const tags = /<!--[\s\S]*?-->|<(\/?)([a-zA-Z][\w-]*)((?:\s+[^\s=>/]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?)*)\s*(\/?)>/g;
  let at = 0;
  const skipping = () => stack.some(open => UNTRANSLATED_TAGS.has(open.tag) || open.attrs.translate === "no");
  const textBefore = end => {
    const text = page.slice(at, end);
    const parent = stack[stack.length - 1];
    if (parent && !skipping() && wantsWords(text) && !("data-i18n" in parent.attrs)) loose.push(flat(text));
  };
  for (const match of page.matchAll(tags)) {
    textBefore(match.index);
    at = match.index + match[0].length;
    if (match[0].startsWith("<!--")) continue;
    const [, closing, rawTag, rawAttrs, selfClosing] = match;
    const tag = rawTag.toLowerCase();
    if (closing) {
      const open = stack.map(entry => entry.tag).lastIndexOf(tag);
      if (open >= 0) stack.length = open;
      continue;
    }
    const attrs = attributesOf(rawAttrs);
    if (!skipping() && !UNTRANSLATED_TAGS.has(tag)) {
      for (const name of TRANSLATED_ATTRIBUTES) {
        if (attrs[name] && wantsWords(attrs[name]) && !(`data-i18n-${name}` in attrs)) loose.push(`${name}: ${flat(attrs[name])}`);
      }
    }
    if (VOID_TAGS.has(tag) || selfClosing) continue;
    if (tag === "script" || tag === "style") {
      const end = page.indexOf(`</${tag}`, at);
      at = page.indexOf(">", end) + 1;
      tags.lastIndex = at;
      continue;
    }
    stack.push({ tag, attrs });
  }
  return loose;
}

test("English is the default, and the picker offers every shipped locale under its own name", () => {
  assert.equal(DEFAULT_LANGUAGE, "en");
  assert.ok(hasLanguage("en") && hasLanguage("es"));
  assert.deepEqual(availableLanguages().map(l => l.code).sort(), Object.keys(locales).sort());
  for (const { code, label } of availableLanguages()) assert.equal(label, locales[code]["language.name"]);
});

test("every language code is one the browser can format dates, numbers and plurals for", () => {
  for (const { code } of availableLanguages()) assert.deepEqual(Intl.PluralRules.supportedLocalesOf([code]), [code]);
});

test("t falls back to English, then to the key itself", () => {
  setLanguage("es");
  assert.equal(t("settings.tab.appearance"), "Apariencia");
  registerLocale("es-only-test", { "language.name": "Test" });
  setLanguage("es-only-test");
  assert.equal(t("settings.tab.appearance"), "Appearance");
  assert.equal(t("nothing.here"), "nothing.here");
  assert.equal(t("nothing.here", { a: 1 }), "nothing.here");
  setLanguage("en");
});

test("an unknown language falls back to English", () => {
  assert.equal(setLanguage("xx"), "en");
  assert.equal(t("settings.tab.updates"), "Updates");
});

test("interpolation fills named placeholders and leaves unknown ones visible", () => {
  assert.equal(interpolate("{host} (test server)", { host: "auth.example" }), "auth.example (test server)");
  assert.equal(interpolate("{a} and {b}", { a: "x" }), "x and {b}");
  assert.equal(interpolate("{a}", { a: 0 }), "0");
  assert.equal(interpolate("{a}", { a: null }), "{a}");
  assert.equal(t("signin.server.test", { host: "auth.example" }, "es"), "Servidor de pruebas de Commy (auth.example)");
});

test("every account server address problem the backend reports has a message", () => {
  for (const problem of ["https", "login", "ip", "domain", "ending"]) {
    const key = `signin.server.bad.${problem}`;
    for (const code of Object.keys(locales)) assert.notEqual(t(key, {}, code), key, `${code} lacks ${key}`);
  }
});

test("Spanish covers every English key and adds none of its own", () => {
  assert.deepEqual(missingKeys("es"), []);
  assert.deepEqual(missingKeys("en", "es"), []);
});

test("every other language stays within a small gap of English, and the gap shows English", () => {
  const largestGap = Math.floor(Object.keys(locales.en).length * LARGEST_GAP_SHARE);
  for (const code of Object.keys(locales)) {
    const gap = [...missingKeys(code), ...missingKeys("en", code)];
    assert.ok(gap.length <= largestGap, `${code} is ${gap.length} keys away from English; run node apps/desktop/tools/language-gaps.mjs`);
  }
});

test("a translation keeps the placeholders English has", () => {
  const EITHER_CASE = new Map([["lower", "category"]]);
  const names = text => [...new Set([...String(text).matchAll(/\{(\w+)\}/g)].map(m => EITHER_CASE.get(m[1]) ?? m[1]))].sort();
  const wrong = [];
  for (const [code, strings] of Object.entries(locales)) {
    for (const [key, text] of Object.entries(strings)) {
      if (!(key in locales.en)) continue;
      const wanted = names(locales.en[key]);
      const found = names(text);
      const mayCount = /\.(?:one|many)$/.test(key) ? ["count"] : [];
      const lost = wanted.filter(name => !found.includes(name) && !mayCount.includes(name));
      const added = found.filter(name => !wanted.includes(name) && !mayCount.includes(name));
      if (lost.length || added.length) wrong.push(`${code} ${key}: lost ${lost}, added ${added}`);
    }
  }
  assert.deepEqual(wrong, []);
});

test("a language that counts zero as one says the number in its singular", () => {
  for (const [code, strings] of Object.entries(locales)) {
    if (new Intl.PluralRules(code).select(0) !== "one") continue;
    for (const [key, text] of Object.entries(strings)) {
      const many = strings[key.replace(/\.one$/, ".many")];
      if (key.endsWith(".one") && String(many).includes("{count}")) assert.ok(text.includes("{count}"), `${code} ${key} would hide a zero`);
    }
  }
});

test("counts, numbers and lists follow the app language", () => {
  registerLocale("fr", { "ui.n.replies.one": "{count} réponse", "ui.n.replies.many": "{count} réponses" });
  setLanguage("en");
  assert.equal(i18n.tn("ui.n.replies", 0), "0 replies");
  assert.equal(i18n.tn("ui.n.replies", 1), "1 reply");
  assert.equal(i18n.tn("ui.keys-taken", 2, { keys: "F1 and F2" }), "F1 and F2 are already used by another app. Pick a different combination.");
  assert.equal(i18n.listText(["Admins", "Mods", "Donators"]), "Admins, Mods and Donators");
  assert.equal(i18n.listText(["Mods"]), "Mods");
  assert.equal(i18n.listText([]), "");
  assert.equal(i18n.numberText(12345), "12,345");
  assert.equal(i18n.decimalText(1023.25, 1), (1023.25).toFixed(1));
  setLanguage("es");
  assert.equal(i18n.tn("ui.n.replies", 2), "2 respuestas");
  assert.equal(i18n.listText(["Mods", "Donators"]), "Mods y Donators");
  assert.equal(i18n.decimalText(1.5, 1), "1,5");
  setLanguage("fr");
  assert.equal(i18n.tn("ui.n.replies", 0), "0 réponse");
  assert.equal(i18n.tn("ui.n.replies", 2), "2 réponses");
  setLanguage("en");
});

test("a run of items is separated the way the language writes it", () => {
  setLanguage("en");
  assert.equal(i18n.commaText(["#general", "Lounge"]), "#general, Lounge");
  setLanguage("zh-Hans");
  assert.equal(i18n.commaText(["#general", "Lounge"]), "#general、Lounge");
  assert.equal(i18n.tn("ui.n.replies", 1), "1 条回复");
  setLanguage("en");
});

test("no sentence glues an English plural or verb onto a translated string", () => {
  const scripts = readdirSync(join(ui, "scripts")).filter(f => f.endsWith(".js"));
  const glued = scripts.filter(f => /=== 1 \? "(?:s|is|)" : "(?:s|are|)"/.test(readFileSync(join(ui, "scripts", f), "utf8")));
  assert.deepEqual(glued, []);
});

test("text asked for without values has no blanks to fill", () => {
  const open = [];
  for (const file of readdirSync(join(ui, "scripts")).filter(f => f.endsWith(".js"))) {
    const source = readFileSync(join(ui, "scripts", file), "utf8");
    for (const [, key] of source.matchAll(/\bt\("([\w.-]+)"\)/g)) {
      if (/\{\w+\}/.test(locales.en[key] ?? "")) open.push(`${file}: ${key}`);
    }
  }
  assert.deepEqual(open, []);
});

test("every data-i18n key in the page exists in English and its markup text matches the English string", () => {
  const used = [...html.matchAll(/<([a-z0-9]+)[^>]*\sdata-i18n="([^"]+)"[^>]*>([^<]*)</g)];
  assert.ok(used.length > 40);
  for (const [, , key, text] of used) {
    assert.ok(Object.hasOwn(locales.en, key), `missing English for ${key}`);
    assert.equal(flat(text), locales.en[key], `markup for ${key} drifted from the dictionary`);
  }
  for (const name of TRANSLATED_ATTRIBUTES) {
    const tagged = [...html.matchAll(new RegExp(`\\s${name}="([^"]*)" data-i18n-${name}="([^"]+)"`, "g"))];
    for (const [, value, key] of tagged) {
      assert.ok(Object.hasOwn(locales.en, key), `missing English for ${key}`);
      assert.equal(flat(value), locales.en[key], `${name} for ${key} drifted from the dictionary`);
    }
  }
  assert.equal([...html.matchAll(/data-i18n-([a-z-]+)="/g)].filter(([, name]) => !TRANSLATED_ATTRIBUTES.includes(name)).length, 0);
});

test("every piece of text a person sees on the page goes through the dictionary", () => {
  assert.deepEqual(untaggedPageText(html), []);
});

test("the untagged text finder catches loose text, loose labels and skips code and brand names", () => {
  const page = '<div><p>Hello there</p><p data-i18n="a">Fine</p><b title="Tip">x</b><code>npm run</code><span>Commy</span><svg><text>Logo</text></svg></div>';
  assert.deepEqual(untaggedPageText(page), ["Hello there", "title: Tip"]);
});

test("a retranslation only replaces text that still shows a dictionary string", () => {
  registerLocale("es", {});
  assert.equal(i18n.isShownTranslation("settings.tab.appearance", "Appearance"), true);
  assert.equal(i18n.isShownTranslation("settings.tab.appearance", "  Apariencia "), true);
  assert.equal(i18n.isShownTranslation("settings.tab.appearance", "Someone's own words"), false);
  assert.equal(i18n.isShownTranslation("settings.tab.appearance", ""), false);
});

test("the page loads English and the language loader before the app, and no other language", () => {
  const order = [...html.matchAll(/<script src="scripts\/([^"]+)"><\/script>/g)].map(m => m[1]);
  assert.deepEqual(order.filter(name => name.startsWith("locales/")), ["locales/en.js"]);
  assert.ok(order.indexOf("accessibility.js") > order.indexOf("i18n-start.js"));
  assert.ok(order.indexOf("app.js") > order.indexOf("accessibility.js"));
});

test("only the chosen language is written into the page, right after the loader", () => {
  const { loadLocaleBeforeNextScript } = require("../scripts/i18n-start.js");
  const written = [];
  const page = attributes => ({ currentScript: { getAttribute: name => attributes[name] ?? null }, write: text => written.push(text) });
  loadLocaleBeforeNextScript(page({}), "es");
  loadLocaleBeforeNextScript(page({ "data-locale-es": "assets/es-1a2b.js" }), "es");
  assert.deepEqual(written, ['<script src="scripts/locales/es.js"></script>', '<script src="assets/es-1a2b.js"></script>']);
});

test("the app speaks the awaited language as soon as its words arrive, and English until then", () => {
  setLanguage("en");
  i18n.awaitLanguage("late-test");
  assert.equal(t("settings.tab.appearance"), "Appearance");
  registerLocale("es", {});
  assert.equal(i18n.currentLanguageCode(), "en");
  registerLocale("late-test", { "settings.tab.appearance": "Late" });
  assert.equal(t("settings.tab.appearance"), "Late");
  i18n.awaitLanguage(null);
  setLanguage("en");
});

test("dates follow the app language, and English keeps the system's own format", () => {
  i18n.setLanguage("es");
  assert.equal(i18n.dateLocale(), "es");
  assert.equal(new Date(Date.UTC(2026, 10, 15, 12)).toLocaleDateString(i18n.dateLocale(), { weekday: "short", timeZone: "UTC" }), "dom");
  i18n.setLanguage("en");
  assert.deepEqual(i18n.dateLocale(), []);
});

test("changing the language reloads the app so every screen switches, but never drops a call", () => {
  const app = readFileSync(new URL("../scripts/app.js", import.meta.url), "utf8");
  assert.match(app, /\$\("language-select"\)\.addEventListener\("change", e => \{\n\s+prefs\.language = e\.target\.value;\n\s+saveAccessibility\(prefs\);\n\s+if \(state\.voiceChannelId \|\| state\.call\) toast\(t\("accessibility\.language\.later"\)\);\n\s+else window\.location\.reload\(\);/);
  for (const locale of Object.values(locales)) assert.ok(locale["accessibility.language.later"]);
});

test("the saved language is chosen before any other script builds words", () => {
  for (const page of [html, readFileSync(join(ui, "overlay.html"), "utf8")]) {
    const order = [...page.matchAll(/<script src="scripts\/([^"]+)"><\/script>/g)].map(m => m[1]);
    assert.deepEqual(order.slice(0, 3), ["i18n.js", "locales/en.js", "i18n-start.js"]);
  }
  const { startingLanguage } = require("../scripts/i18n-start.js");
  assert.equal(startingLanguage('{"language":"es","theme":"dark"}'), "es");
  assert.equal(startingLanguage(null), "en");
  assert.equal(startingLanguage("not json"), "en");
  const source = readFileSync(new URL("../scripts/i18n-start.js", import.meta.url), "utf8");
  assert.ok(source.includes(`localStorage.getItem(${JSON.stringify(require("../scripts/accessibility.js").ACCESSIBILITY_KEY)})`));
});

test("the settings language picker lists every language on offer", () => {
  const app = readFileSync(join(ui, "scripts", "app.js"), "utf8");
  assert.match(app, /availableLanguages\(\)\.map\(l => new Option\(l\.label, l\.code\)\)/);
});

const TRAY_WORDS = {
  en: { tray: /tray/i, menuBar: /menu bar/i },
  es: { tray: /bandeja/i, menuBar: /barra de menús/i },
  "pt-BR": { tray: /bandeja/i, menuBar: /barra de menus/i },
  de: { tray: /infobereich/i, menuBar: /menüleiste/i },
  fr: { tray: /zone de notification/i, menuBar: /barre des menus/i },
  "zh-Hans": { tray: /托盘/, menuBar: /菜单栏/ },
};

test("on a Mac the tray settings say menu bar, in every language, and other systems keep the tray", () => {
  const trayKeys = Object.keys(locales.en).filter(key => /tray/i.test(locales.en[key]) || /tray/i.test(key));
  assert.ok(trayKeys.length >= 9);
  for (const code of Object.keys(locales)) {
    const words = TRAY_WORDS[code];
    assert.ok(words, `TRAY_WORDS needs the words ${code} uses`);
    i18n.setLanguage(code);
    i18n.setPlatform("mac");
    for (const key of trayKeys.filter(key => !key.endsWith(".mac"))) {
      assert.doesNotMatch(t(key), words.tray, `${code} ${key} still names the tray on a Mac`);
      assert.match(t(key), words.menuBar, `${code} ${key} should name the menu bar on a Mac`);
    }
    i18n.setPlatform(null);
    assert.doesNotMatch(t("ui.keep-running-in-the-tray"), words.menuBar);
  }
  i18n.setLanguage("en");
});

test("a Mac wording still counts as the shown translation so a later pass keeps it", () => {
  i18n.setPlatform("mac");
  assert.equal(i18n.isShownTranslation("ui.keep-running-in-the-tray", "Keep running in the menu bar"), true);
  assert.equal(i18n.isShownTranslation("ui.keep-running-in-the-tray", "Keep running in the tray"), true);
  i18n.setPlatform(null);
  assert.equal(i18n.isShownTranslation("ui.keep-running-in-the-tray", "Keep running in the menu bar"), false);
});

test("only a Mac computer gets the Mac wording, not an iPad or other systems", () => {
  const { wordingPlatform } = require("../scripts/i18n-start.js");
  assert.equal(wordingPlatform({ platform: "MacIntel", maxTouchPoints: 0 }), "mac");
  assert.equal(wordingPlatform({ platform: "MacIntel", maxTouchPoints: 5 }), null);
  assert.equal(wordingPlatform({ platform: "Win32" }), null);
  assert.equal(wordingPlatform({ platform: "Linux x86_64" }), null);
  assert.equal(wordingPlatform({ platform: "iPhone", maxTouchPoints: 5 }), null);
  assert.equal(wordingPlatform(undefined), null);
});

test("the AFK channel text sends people to the settings page that has the idle setting, by the name it has in each language", () => {
  const idlePage = html.slice(0, html.indexOf('id="afk-timeout"')).match(/data-page="([^"]+)"/g).at(-1);
  assert.equal(idlePage, 'data-page="voice"');
  for (const [code, strings] of Object.entries(locales)) {
    const text = strings["ui.members-in-voice-who-go-idle-are-moved"];
    assert.ok(text.includes(strings["nav.settings"]), `${code} names Settings`);
    const page = strings["settings.tab.voice"];
    assert.ok(text.includes(page), `${code} names the Voice page: ${text}`);
    assert.doesNotMatch(text.slice(text.lastIndexOf(page) + page.length), /^\s*(&|and |y |e |und |et |和|与)/, `${code} names the page alone: ${text}`);
  }
});
