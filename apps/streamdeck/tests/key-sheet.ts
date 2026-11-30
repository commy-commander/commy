import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

import { everyKeyTitle, keySheet } from "./key-titles.ts";

const plugin = new URL("../chat.commy.soundboard.sdPlugin/", import.meta.url);
const manifest = JSON.parse(readFileSync(new URL("manifest.json", plugin), "utf8"));
const out = new URL("../dist/", import.meta.url);
mkdirSync(out, { recursive: true });
writeFileSync(new URL("key-sheet.html", out), keySheet(everyKeyTitle(), manifest.Actions, path => readFileSync(new URL(path, plugin), "utf8")));
console.log(`key sheet: ${new URL("key-sheet.html", out).pathname}`);
