import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const PAGES = ["../index.html", "../overlay.html", "../ink.html"];
const linkedSheets = page => [...read(page).matchAll(/<link rel="stylesheet"[^>]*href="(styles\/[^"]+\.css)"/g)].map(match => match[1]);
const declarations = css => css
  .replace(/@font-face\s*\{[^}]*\}/g, "")
  .split(/[;{}]/)
  .map(part => part.trim())
  .filter(Boolean);

test("every window loads the bundled emoji font", () => {
  for (const page of PAGES) assert.ok(linkedSheets(page).includes("styles/emoji-font.css"), page);
  const sheet = read("../styles/emoji-font.css");
  for (const [, file] of sheet.matchAll(/url\("([^"]+)"\)/g)) assert.ok(existsSync(new URL(file, new URL("../styles/", import.meta.url))), file);
  assert.ok(existsSync(new URL("../fonts/commy-emoji-LICENSE.txt", import.meta.url)), "the artwork's licence ships with the font");
});

test("the emoji face never claims digits or letters, so plain text keeps the app's font", () => {
  const [emoji] = read("../styles/emoji-font.css").match(/@font-face \{[^}]*"Commy Emoji";[^}]*\}/);
  const ranges = [...emoji.match(/unicode-range: ([^;]+);/)[1].matchAll(/U\+([0-9A-F]+)(?:-([0-9A-F]+))?/g)].map(([, from, to]) => [parseInt(from, 16), parseInt(to || from, 16)]);
  assert.ok(ranges.length > 50);
  assert.ok(ranges.every(([from]) => from >= 0x200D));
});

test("every font list puts the emoji font first and the keycaps after a font with digits, in every look", () => {
  const sources = [...new Set(PAGES.flatMap(linkedSheets))].map(sheet => [sheet, read(`../${sheet}`)]);
  sources.push(["overlay.html", read("../overlay.html").match(/<style>([\s\S]*?)<\/style>/)[1]]);
  let lists = 0;
  for (const [name, css] of sources) {
    for (const line of declarations(css)) {
      const list = line.match(/^(--font[\w-]*|--display|font-family|font)\s*:\s*(.*)$/s);
      if (!list) continue;
      const value = list[2];
      if (/^inherit$/.test(value) || /var\(--(font[\w-]*|display)[,)]/.test(value)) continue;
      if (!/,|"/.test(value)) continue;
      lists += 1;
      assert.match(value, /"Commy Emoji", (?!"Commy Keycaps").+, "Commy Keycaps"/, `${name}: ${line}`);
    }
  }
  assert.ok(lists >= 20, `only ${lists} font lists found`);
});

test("no font list names Apple's system font, which makes WebKit draw emoji from Apple's own set", () => {
  const sources = [...new Set(PAGES.flatMap(linkedSheets))].map(sheet => [sheet, read(`../${sheet}`)]);
  for (const page of PAGES) sources.push([page, read(page)]);
  for (const script of ["../scripts/app.js", "../scripts/ink-view.js"]) sources.push([script, read(script)]);
  for (const [name, text] of sources) {
    const lines = text.split("\n").filter(line => !line.startsWith(".signin-apple {"));
    for (const line of lines) assert.doesNotMatch(line, /\bsystem-ui\b|\bui-(?:monospace|sans-serif|serif|rounded)\b|-apple-system\b/, name);
  }
});

test("Chinese text gets a Chinese font right after the app's own in every look", () => {
  assert.match(read("../styles/styles.css"), /html:lang\(zh\) \{\n  --han-face: "PingFang SC", "Noto Sans SC",/);
  let lists = 0;
  for (const sheet of linkedSheets("../index.html")) {
    for (const line of declarations(read(`../${sheet}`)).filter(part => /^--font(-display)?\s*:/.test(part))) {
      lists += 1;
      assert.match(line, /", var\(--han-face,\)/, `${sheet}: ${line}`);
    }
  }
  assert.ok(lists >= 6, `only ${lists} font lists found`);
});
