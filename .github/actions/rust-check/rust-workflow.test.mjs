import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, sep } from "node:path";

const repo = new URL("../../../", import.meta.url);
const workflow = readFileSync(new URL(".github/workflows/rust.yml", repo), "utf8").replace(/\r\n/g, "\n");

const FILES_RUST_TESTS_READ = [
  { file: "docs/developers/first-bot.md", trigger: "docs/developers/**" },
  { file: "crates/commy-bot/clients/node/examples/ping.mjs", trigger: "crates/**" },
  { file: "apps/file-store/worker.js", trigger: "apps/file-store/worker.js" },
  { file: "apps/desktop/mobile/sounds/commy_dm.wav", trigger: "apps/desktop/mobile/sounds/**" },
  { file: "apps/desktop/ui/images/commy-star-512.png", trigger: "apps/desktop/ui/images/commy-star-512.png" },
];

const WORKSPACE_FOLDERS_OUTSIDE_CRATES = ["apps/desktop/call-pip/**", "apps/tv/core/**"];

function triggerPaths() {
  const start = workflow.indexOf("    paths: &rust-paths\n");
  const end = workflow.indexOf("\n  pull_request:\n");
  return [...workflow.slice(start, end).matchAll(/^      - "([^"]+)"$/gm)].map(([, path]) => path);
}

function pickScript() {
  const header = "        run: |\n";
  const start = workflow.indexOf(header, workflow.indexOf("      - id: pick\n")) + header.length;
  const end = workflow.indexOf("\n\n  linux:\n");
  return workflow.slice(start, end).split("\n").map(line => line.slice(10)).join("\n");
}

function pickedFor(changedFiles) {
  const fakeGit = `git() { printf '%s\\n' ${changedFiles.map(file => `'${file}'`).join(" ")}; }\n`;
  const outputFile = join(mkdtempSync(join(tmpdir(), "rust-platforms-")), "output");
  writeFileSync(outputFile, "");
  execFileSync("bash", ["-c", fakeGit + pickScript()], {
    env: { ...process.env, PR: "1", BASE: "main", GITHUB_OUTPUT: outputFile.split(sep).join("/") },
    stdio: "ignore",
  });
  const output = readFileSync(outputFile, "utf8");
  return Object.fromEntries([...output.matchAll(/^(\w+)=(true|false)$/gm)].map(([, name, value]) => [name, value === "true"]));
}

test("every file a Rust test reads is still in the repo", () => {
  for (const { file } of FILES_RUST_TESTS_READ) {
    assert.ok(existsSync(new URL(file, repo)), `${file} exists`);
  }
});

test("changing a file a Rust test reads starts the Rust checks", () => {
  const paths = triggerPaths();
  for (const { trigger } of FILES_RUST_TESTS_READ) {
    assert.ok(paths.includes(trigger), `${trigger} is in the trigger paths`);
  }
  assert.ok(workflow.includes("  pull_request:\n    paths: *rust-paths\n"), "pull requests use the same paths");
});

test("workspace members outside the crates folder start the Rust checks", () => {
  const members = readFileSync(new URL("Cargo.toml", repo), "utf8");
  const paths = triggerPaths();
  for (const folder of WORKSPACE_FOLDERS_OUTSIDE_CRATES) {
    assert.ok(paths.includes(folder), `${folder} is in the trigger paths`);
  }
  assert.match(members, /"apps\/tv\/core"/);
  assert.match(readFileSync(new URL("apps/desktop/src-tauri/Cargo.toml", repo), "utf8"), /path = "\.\.\/call-pip"/);
});

test("a pull request that changes only a file a Rust test reads runs the Linux tests", () => {
  for (const { file } of FILES_RUST_TESTS_READ) {
    assert.equal(pickedFor([file]).linux, true, `${file} runs the Linux tests`);
  }
});

test("a pull request with only notes or the bot's client code still skips the Rust builds", () => {
  assert.deepEqual(pickedFor(["README.md", "crates/commy-core/NOTES.md"]), { camera_fix: false, linux: false, windows: false, macos: false });
  assert.equal(pickedFor(["crates/commy-bot/clients/node/index.mjs"]).linux, false);
});

test("a pull request with Rust code runs the Linux tests", () => {
  assert.equal(pickedFor(["crates/commy-core/src/lib.rs"]).linux, true);
  assert.equal(pickedFor(["apps/tv/core/src/lib.rs"]).linux, true);
});
