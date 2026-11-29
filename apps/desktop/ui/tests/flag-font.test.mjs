import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const html = read("../index.html");
const sheets = [...html.matchAll(/<link rel="stylesheet"[^>]*href="(styles\/[^"]+\.css)"/g)].map(match => match[1]);
const declarations = sheet => read(`../${sheet}`)
  .replace(/@font-face\s*\{[^}]*\}/g, "")
  .split(/[;{}]/)
  .map(part => part.trim())
  .filter(Boolean);

test("the app's stylesheets include the one that turns the bundled flag font on", () => {
  assert.ok(sheets.includes("styles/styles.css"));
  assert.ok(sheets.includes("styles/studio-tonal.css"));
  assert.match(read("../styles/styles.css"), /:root\.emoji-flag-font \{\n  --flag-face: "Commy Flags",;\n\}/);
});

test("every font list in the app puts the flag font first, so flags draw on devices without flag emoji in every look", () => {
  for (const sheet of sheets) {
    for (const line of declarations(sheet)) {
      const list = line.match(/^(--font[\w-]*|font-family|font)\s*:\s*(.*)$/s);
      if (!list) continue;
      const value = list[2];
      if (/^inherit$/.test(value) || /var\(--font[\w-]*[,)]/.test(value)) continue;
      if (!/,|"/.test(value)) continue;
      assert.match(value, /var\(--flag-face,\)/, `${sheet}: ${line}`);
    }
  }
});
