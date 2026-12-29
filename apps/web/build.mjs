import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { bundleWebPage } from "./bundle.mjs";
import { dirname, join, relative, sep } from "node:path";
import { injectWebShell, webRelayList } from "./shell.mjs";

const web = import.meta.dirname;
const repo = join(web, "..", "..");
const ui = join(repo, "apps", "desktop", "ui");
const dist = process.env.COMMY_WEB_OUT || join(web, "dist");
const release = !process.argv.includes("--dev");
const relays = webRelayList(process.env.COMMY_WEB_RELAYS, process.env.COMMY_DEFAULT_RELAY || "https://relay.commy.chat:8443");
const base = process.env.COMMY_WEB_BASE || "";

const SKIPPED = ["apps/desktop/ui/tests/", "apps/desktop/ui/overlay.html", "apps/desktop/ui/ink.html"];

const run = (cmd, args, env = {}) => execFileSync(cmd, args, { cwd: repo, stdio: "inherit", env: { ...process.env, ...env } });

run("cargo", ["build", "-p", "commy-web-client", "--target", "wasm32-unknown-unknown", ...(release ? ["--release"] : [])], {
  COMMY_DEFAULT_RELAY: relays[0],
});
const profile = release ? "release" : "debug";
const wasm = join(repo, "target", "wasm32-unknown-unknown", profile, "commy_web_client.wasm");

rmSync(dist, { recursive: true, force: true });
function uiFiles() {
  try {
    return execFileSync("git", ["ls-files", "-z", "--", "apps/desktop/ui"], { cwd: repo, stdio: ["ignore", "pipe", "ignore"] }).toString().split("\0");
  } catch {
    return readdirSync(ui, { recursive: true, withFileTypes: true })
      .filter(entry => entry.isFile() && !entry.parentPath.split(sep).includes("node_modules"))
      .map(entry => relative(repo, join(entry.parentPath, entry.name)).split(sep).join("/"));
  }
}

const tracked = uiFiles().filter(path => path && !SKIPPED.some(prefix => path.startsWith(prefix)));
for (const path of tracked) {
  const target = join(dist, path.slice("apps/desktop/ui/".length));
  mkdirSync(dirname(target), { recursive: true });
  cpSync(join(repo, path), target);
}
for (const [from, to] of [
  ["web-commands.js", "scripts/web-commands.js"],
  ["web-voice.js", "scripts/web-voice.js"],
  ["web-speech.js", "scripts/web-speech.js"],
  ["web-voice-worklet.js", "scripts/web-voice-worklet.js"],
  ["web-bridge.js", "scripts/web-bridge.js"],
  ["web.css", "styles/web.css"],
]) {
  cpSync(join(web, "ui", from), join(dist, to));
}
cpSync(join(repo, "apps", "desktop", "src-tauri", "voice-pack.json"), join(dist, "scripts", "voice-pack.json"));
run("wasm-bindgen", ["--target", "web", "--no-typescript", "--out-dir", join(dist, "scripts", "pkg"), wasm]);

const index = join(dist, "index.html");
const inDist = path => join(dist, ...path.split("/"));
const ENGLISH_IN_THE_BUNDLE = "en.js";
const localePaths = readdirSync(inDist("scripts/locales")).filter(file => file !== ENGLISH_IN_THE_BUNDLE).sort().map(file => `scripts/locales/${file}`);
const shell = injectWebShell(readFileSync(index, "utf8"), { relays, base });
writeFileSync(
  index,
  bundleWebPage(shell, {
    read: path => readFileSync(inDist(path)),
    write: (path, bytes) => {
      mkdirSync(dirname(inDist(path)), { recursive: true });
      writeFileSync(inDist(path), bytes);
    },
    remove: path => rmSync(inDist(path)),
    localePaths,
    wasmPackage: { js: "scripts/pkg/commy_web_client.js", wasm: "scripts/pkg/commy_web_client_bg.wasm" },
  }),
);
console.log(`web client built into ${dist}`);
