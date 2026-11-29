import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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
