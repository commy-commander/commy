import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { addDataFolderPage, includesFor, BETA_TAKE_OVER } from "./add-data-folder-page.mjs";

const template = [
  "{{#if installer_hooks}}",
  '!include "{{installer_hooks}}"',
  "{{/if}}",
  "!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive",
  "!insertmacro MUI_PAGE_DIRECTORY",
  "",
  "Var AppStartMenuFolder",
].join("\r\n");

test("the data folder page follows the install location page", () => {
  const patched = addDataFolderPage(template, "C:\\build\\data-folder.nsh").split("\n");
  const directory = patched.indexOf("!insertmacro MUI_PAGE_DIRECTORY");
  assert.equal(patched[directory + 1], '!include "C:\\build\\data-folder.nsh"');
  assert.equal(patched.length, 8);
});

test("a template that moved on stops the build instead of shipping without the page", () => {
  assert.throws(() => addDataFolderPage(template.replace("MUI_PAGE_DIRECTORY", "MUI_PAGE_ELSEWHERE"), "x"), /found 0/);
  assert.throws(() => addDataFolderPage(`${template}\n!insertmacro MUI_PAGE_DIRECTORY`, "x"), /found 2/);
});

test("the page only uses variables the installer template declares before it", () => {
  const page = readFileSync(new URL("./data-folder.nsh", import.meta.url), "utf8");
  const used = new Set([...page.matchAll(/\$([A-Z][A-Za-z]+)/g)].map(m => m[1]));
  const declaredHere = new Set([...page.matchAll(/^Var (\w+)/gm)].map(m => m[1]));
  const builtIn = new Set(["APPDATA"]);
  const fromTemplate = [...used].filter(name => !declaredHere.has(name) && !builtIn.has(name)).sort();
  assert.deepEqual(fromTemplate, ["DeleteAppDataCheckboxState", "PassiveMode", "UpdateMode"]);
});

test("the beta installer also brings in the test build take over, before the page", () => {
  assert.deepEqual(includesFor("stable"), []);
  assert.deepEqual(includesFor("beta"), [BETA_TAKE_OVER]);
  const patched = addDataFolderPage(template, "page.nsh", ["take-over.nsh"]).split("\n");
  const directory = patched.indexOf("!insertmacro MUI_PAGE_DIRECTORY");
  assert.deepEqual(patched.slice(directory + 1, directory + 3), ['!include "take-over.nsh"', '!include "page.nsh"']);
});

test("the take over only uses names the installer template declares", () => {
  const takeOver = readFileSync(new URL(`./${BETA_TAKE_OVER}`, import.meta.url), "utf8");
  const used = new Set([...takeOver.matchAll(/\$([A-Z][A-Za-z]+)/g)].map(m => m[1]));
  const declaredHere = new Set([...takeOver.matchAll(/^Var (\w+)/gm)].map(m => m[1]));
  const builtIn = new Set(["INSTDIR"]);
  assert.deepEqual([...used].filter(name => !declaredHere.has(name) && !builtIn.has(name)).sort(), ["UpdateMode"]);
  const defines = [...takeOver.matchAll(/\$\{([A-Z_]+)\}/g)].map(m => m[1]);
  const definedHere = new Set([...takeOver.matchAll(/^!define (\w+)/gm)].map(m => m[1]));
  const logic = new Set(["If", "EndIf", "AndIf", "FileExists"]);
  assert.deepEqual([...new Set(defines.filter(name => !definedHere.has(name) && !logic.has(name)))].sort(), ["MANUFACTURER", "UNINSTKEY"]);
});

test("the take over only turns a first install from an old test build's updater into a full install", () => {
  const takeOver = readFileSync(new URL(`./${BETA_TAKE_OVER}`, import.meta.url), "utf8");
  assert.match(takeOver, /\$\{If\} \$UpdateMode = 1\s+ReadRegStr \$0 SHCTX "\$\{UNINSTKEY\}" "UninstallString"\s+\$\{If\} \$0 == ""/);
  assert.match(takeOver, /ExecWait '"\$0\\uninstall\.exe" \/S _\?=\$0'/);
  assert.doesNotMatch(takeOver, /DELETEAPPDATA|RMDir \/r/, "the old test build's data is never removed here");
});
