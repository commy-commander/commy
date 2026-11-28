import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const DIRECTORY_PAGE = "!insertmacro MUI_PAGE_DIRECTORY";
const OUR_HOOKS = /\{\{#if installer_hooks\}\}/;

export const BETA_TAKE_OVER = "take-over-test-build.nsh";

export function addDataFolderPage(template, pagePath, alsoInclude = []) {
  const lines = template.split(/\r?\n/);
  const at = lines.flatMap((line, index) => (line.trim() === DIRECTORY_PAGE ? [index] : []));
  if (at.length !== 1) throw new Error(`expected one "${DIRECTORY_PAGE}" line in the installer template, found ${at.length}`);
  if (!OUR_HOOKS.test(template)) throw new Error("the installer template no longer offers installer hooks");
  lines.splice(at[0] + 1, 0, ...[...alsoInclude, pagePath].map(path => `!include "${path}"`));
  return lines.join("\n");
}

export function includesFor(variant) {
  return variant === "beta" ? [BETA_TAKE_OVER] : [];
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [upstream, output, variant = "stable"] = process.argv.slice(2);
  if (!upstream || !output) throw new Error("usage: add-data-folder-page.mjs <upstream installer.nsi> <output installer.nsi> [stable|beta]");
  const here = name => fileURLToPath(new URL(`./${name}`, import.meta.url));
  const extra = includesFor(variant).map(here);
  writeFileSync(output, addDataFolderPage(readFileSync(upstream, "utf8"), here("data-folder.nsh"), extra));
}
