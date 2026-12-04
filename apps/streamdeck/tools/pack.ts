import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

import { pluginVersion } from "../src/plugin-version.ts";

const PLUGIN = "chat.commy.soundboard.sdPlugin";
const manifestFile = new URL(`../${PLUGIN}/manifest.json`, import.meta.url);
const manifestText = readFileSync(manifestFile, "utf8");
const version = pluginVersion(process.env.RELEASE_TAG ?? "", JSON.parse(manifestText).Version);
console.log(`packing ${PLUGIN} as version ${version}`);
try {
  execFileSync("streamdeck", ["pack", PLUGIN, "--output", "dist", "--force", "--no-update-check", "--version", version], {
    stdio: "inherit",
    shell: process.platform === "win32",
  });
} finally {
  writeFileSync(manifestFile, manifestText);
}
