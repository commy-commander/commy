import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const html = read("../index.html");
const settings = read("../styles/studio-settings.css");
const base = read("../styles/styles.css");

test("settings text boxes stay boxes on desktop, not pills", () => {
  assert.ok(settings.includes('html[data-look="studio"] .settings-layer textarea,\nhtml[data-look="studio"]:not([data-fit="slim"]) .settings-layer textarea {\n  height: auto;\n  min-height: 112px;\n  padding: 13px 18px;\n  border-radius: var(--radius-lg);'));
  assert.ok(settings.includes("  resize: vertical;\n}"));
});

test("the Discovery counter sits under the description it counts", () => {
  const box = html.indexOf('id="discovery-description"');
  const count = html.indexOf('id="discovery-count"');
  const category = html.indexOf('id="discovery-category"');
  assert.ok(box < count && count < category);
  assert.match(base, /\.discovery-count \{ align-self: flex-end;/);
});

test("an off listing still reads clearly", () => {
  assert.doesNotMatch(base, /\.discovery-card\.readonly textarea, \.discovery-card\.readonly select \{ opacity/);
  assert.match(base, /\.discovery-card #discovery-hint \{ color: var\(--text-muted\); \}/);
  assert.ok(settings.includes('html[data-look="studio"] .settings-layer .discovery-card :is(textarea, select):disabled { color: var(--text-muted); }'));
});
