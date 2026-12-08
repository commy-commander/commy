import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, sep } from "node:path";
import { asStepOutputs, webImageSettings } from "../image-settings.mjs";

const REPO = new URL("../../../", import.meta.url);
const IMAGES_THAT_COMPILE_RUST = ["auth/Dockerfile", "crates/commy-sync-server/Dockerfile"];

function runInstructions(dockerfile) {
  return dockerfile.replace(/\\\r?\n/g, " ").split(/\r?\n/).filter(line => line.startsWith("RUN "));
}

function readImage(path) {
  return readFileSync(new URL(path, REPO), "utf8");
}

for (const path of IMAGES_THAT_COMPILE_RUST) {
  test(`${path} compiles the checked-out source, never a build left in the shared target cache`, () => {
    const cached = runInstructions(readImage(path)).filter(run => run.includes("target=/src/target"));
    assert.ok(cached.length > 0, "the image keeps a target cache");
    for (const run of cached) {
      assert.match(run, /target=\/src\/target,sharing=locked/, "one build at a time uses the target cache");
      const touch = run.indexOf("-exec touch {} +");
      assert.ok(touch > 0, "every source file is touched before the build");
      assert.match(run, /find \/src -path \/src\/target -prune/, "the target cache itself is left alone");
      assert.ok(touch < Math.max(run.indexOf("cargo build"), run.indexOf("node apps/web/build.mjs")), "the touch runs before the build");
    }
  });
}

test("the run instruction reader joins continued lines", () => {
  const runs = runInstructions("FROM x\nRUN a \\\n    && b\nCOPY . .\n");
  assert.deepEqual(runs, ["RUN a      && b"]);
});

function readWorkflow(name) {
  return readImage(`.github/workflows/${name}`).replace(/\r\n/g, "\n");
}

test("the account server image takes its web client from a files-only stage that CI can hand in prebuilt", () => {
  const dockerfile = readImage("auth/Dockerfile");
  assert.match(dockerfile, /^FROM scratch AS web\nCOPY --from=web-build \/out \/$/m);
  assert.match(dockerfile, /^COPY --from=web \/ \.\/web$/m);
  assert.doesNotMatch(dockerfile, /--from=web-build \/out \.\/web/);
});

test("the web client settings come from the account server Dockerfile", () => {
  const settings = webImageSettings(readImage("auth/Dockerfile"));
  assert.match(settings.rust, /^\d+\.\d+/);
  assert.equal(settings.base, "/web/");
  assert.ok(settings.relays.split(",").includes("https://relay.commy.chat:8443"));
});

test("the settings reader names what the Dockerfile no longer has", () => {
  assert.throws(() => webImageSettings("FROM rust:1.97-slim AS web-build\nRUN COMMY_WEB_BASE=/web/ node x\n"), /web relays/);
  assert.throws(() => webImageSettings("FROM rust:1.97-slim AS web\nARG COMMY_WEB_RELAYS=https://r\n"), /Rust version/);
});

test("settings are written as one step output per line", () => {
  assert.equal(asStepOutputs({ rust: "1.97", base: "/web/" }), "rust=1.97\nbase=/web/\n");
});

test("the bundle workflow builds with the image's settings and keeps the result for the image builds", () => {
  const workflow = readWorkflow("web-client.yml");
  assert.match(workflow, /node apps\/web\/image-settings\.mjs auth\/Dockerfile >> "\$GITHUB_OUTPUT"/);
  assert.match(workflow, /toolchain: \$\{\{ steps\.image\.outputs\.rust \}\}/);
  assert.match(workflow, /COMMY_WEB_BASE: \$\{\{ steps\.image\.outputs\.base \}\}/);
  assert.match(workflow, /COMMY_WEB_RELAYS: \$\{\{ steps\.image\.outputs\.relays \}\}/);
  assert.match(workflow, /name: web-client-bundle\n\s+path: \$\{\{ runner\.temp \}\}\/commy-web-client/);
});

test("both account server image builds use the one prebuilt web client", () => {
  const workflow = readWorkflow("images.yml");
  assert.match(workflow, /web-client:\n\s+name: Web client\n\s+needs: changes\n.*\n\s+uses: \.\/\.github\/workflows\/web-client\.yml/);
  assert.match(workflow, /docker build -q -f auth\/Dockerfile --build-context web="\$RUNNER_TEMP\/web-client"/);
  assert.match(workflow, /build-contexts: web=\$\{\{ runner\.temp \}\}\/web-client/);
  assert.equal(workflow.match(/name: web-client-bundle\n\s+path: \$\{\{ runner\.temp \}\}\/web-client/g)?.length, 2);
  assert.match(workflow, /stack-e2e:\n\s+name: .*\n\s+needs: \[changes, web-client\]/);
  assert.match(workflow, /image:\n\s+name: .*\n\s+needs: web-client/);
});

function triggerPaths(workflow, event) {
  const header = "\n    paths:\n";
  const start = workflow.indexOf(header, workflow.indexOf(`\n  ${event}:\n`)) + header.length;
  const paths = [];
  for (const line of workflow.slice(start).split("\n")) {
    const entry = line.match(/^ {6}- "(.*)"$/);
    if (!entry) break;
    paths.push(entry[1]);
  }
  return paths;
}

function workspaceCratesOf(manifest, found = new Set()) {
  for (const [, name] of readImage(manifest).matchAll(/^(commy-[a-z-]+) = \{ workspace = true/gm)) {
    if (found.has(name)) continue;
    found.add(name);
    workspaceCratesOf(`crates/${name}/Cargo.toml`, found);
  }
  return found;
}

function stepScript(workflow, job, id) {
  const jobStart = workflow.indexOf(`\n  ${job}:\n`);
  const runHeader = "run: |\n";
  const start = workflow.indexOf(runHeader, workflow.indexOf(`- id: ${id}\n`, jobStart)) + runHeader.length;
  const body = [];
  for (const line of workflow.slice(start).split("\n")) {
    if (line.trim() && !line.startsWith(" ".repeat(10))) break;
    body.push(line.slice(10));
  }
  return body.join("\n");
}

function pickedServerChecks(env, changedFiles) {
  const fakeGit = `git() { case "$1" in cat-file) return 0 ;; diff) printf '%s\\n' ${changedFiles.map(file => `'${file}'`).join(" ")} ;; esac; }\n`;
  const outputFile = join(mkdtempSync(join(tmpdir(), "server-checks-")), "output");
  writeFileSync(outputFile, "");
  execFileSync("bash", ["-c", fakeGit + stepScript(readWorkflow("images.yml"), "changes", "pick")], {
    env: { ...process.env, BASE: "", BEFORE: "", ...env, GITHUB_OUTPUT: outputFile.split(sep).join("/") },
    stdio: "ignore",
  });
  const output = readFileSync(outputFile, "utf8");
  return Object.fromEntries([...output.matchAll(/^(\w+)=(true|false)$/gm)].map(([, check, value]) => [check, value]));
}

const SERVER_CHECKS = ["auth", "sync", "agent", "stack", "sync_host"];
const everyCheck = value => Object.fromEntries(SERVER_CHECKS.map(check => [check, value]));

test("a main merge republishes the account server image when anything its web client is built from changes", () => {
  const build = readImage("apps/web/build.mjs");
  assert.match(build, /join\(repo, "apps", "desktop", "ui"\)/);
  assert.match(build, /join\(repo, "apps", "desktop", "src-tauri", "voice-pack\.json"\)/);
  const mainInputs = triggerPaths(readWorkflow("images.yml"), "push");
  const webClientInputs = ["apps/web/**", "apps/desktop/ui/**", "apps/desktop/src-tauri/voice-pack.json", "Cargo.toml", "Cargo.lock", ".cargo/config.toml"];
  for (const input of webClientInputs) assert.ok(mainInputs.includes(input), `${input} republishes :dev`);
  const crates = workspaceCratesOf("apps/web/Cargo.toml");
  assert.ok(crates.has("commy-core") && crates.has("commy-sync"), "the web client's workspace crates are found");
  for (const crate of crates) assert.ok(mainInputs.includes(`crates/${crate}/**`), `${crate} republishes :dev`);
  assert.ok(mainInputs.includes("!apps/desktop/ui/tests/**"), "UI tests are not part of the bundle");
});

test("pull requests that change only the UI do not start the server image checks", () => {
  const prInputs = triggerPaths(readWorkflow("images.yml"), "pull_request");
  assert.ok(prInputs.includes("auth/**"));
  assert.ok(!prInputs.some(input => input.startsWith("apps/desktop/")));
});

test("pull requests that change a crate the sync service is built from, or the lockfile, run the sync tests", () => {
  const prInputs = triggerPaths(readWorkflow("images.yml"), "pull_request");
  const crates = workspaceCratesOf("crates/commy-sync-server/Cargo.toml");
  assert.ok(crates.has("commy-core") && crates.has("commy-privacy") && crates.has("commy-sync"), "the sync service's workspace crates are found");
  const inputs = [...[...crates].map(crate => `crates/${crate}/**`), "Cargo.toml", "Cargo.lock"];
  for (const input of inputs) assert.ok(prInputs.includes(input), `${input} starts the server checks on a pull request`);
  for (const file of [...[...crates].map(crate => `crates/${crate}/src/lib.rs`), "Cargo.toml", "Cargo.lock"]) {
    assert.equal(pickedServerChecks({ BASE: "main" }, [file]).sync, "true", `${file} runs the sync tests`);
  }
});

test("a main merge that only changes what the web client is built from skips the server checks", () => {
  assert.deepEqual(pickedServerChecks({ BEFORE: "a1" }, ["apps/desktop/ui/scripts/app.js"]), everyCheck("false"));
  assert.deepEqual(pickedServerChecks({ BEFORE: "a1" }, ["apps/desktop/ui/index.html", "apps/desktop/src-tauri/voice-pack.json"]), everyCheck("false"));
});

test("a main merge that touches anything beyond the web client runs every server check", () => {
  assert.deepEqual(pickedServerChecks({ BEFORE: "a1" }, ["apps/desktop/ui/scripts/app.js", "crates/commy-core/src/lib.rs"]), everyCheck("true"));
  assert.deepEqual(pickedServerChecks({ BEFORE: "a1" }, ["auth/src/index.ts"]), everyCheck("true"));
  assert.deepEqual(pickedServerChecks({ BEFORE: "a1" }, ["apps/desktop/ui-kit/a.js"]), everyCheck("true"));
});

test("tags and manual runs always run every server check", () => {
  assert.deepEqual(pickedServerChecks({}, ["apps/desktop/ui/scripts/app.js"]), everyCheck("true"));
});

test("the images are still published when the server checks were skipped, and never after one failed", () => {
  const workflow = readWorkflow("images.yml");
  assert.match(workflow, /\n  publish:\n\s+name: .*\n\s+needs: \[changes, tagged-from-main, auth-tests, sync-tests, agent-tests, stack-e2e, sync-host-e2e, image, sync-image, relay-image, crew-image\]\n\s+if: github\.event_name != 'pull_request' && !cancelled\(\) && !failure\(\)\n/);
  assert.match(workflow, /BEFORE: \$\{\{ github\.event_name == 'push' && github\.ref == 'refs\/heads\/main' && github\.event\.before \|\| '' \}\}/);
});
