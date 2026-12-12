import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, sep } from "node:path";

const workflow = readFileSync(new URL("../../../.github/workflows/mobile.yml", import.meta.url), "utf8").replace(/\r\n/g, "\n");

function stepRun(name) {
  const start = workflow.indexOf(`- name: ${name}`);
  assert.ok(start >= 0, `step "${name}" exists`);
  const next = workflow.indexOf("\n      - ", start + 1);
  return workflow.slice(start, next < 0 ? undefined : next);
}

test("a versioned simulator build takes the same servers, version and app id as the signed build of that version", () => {
  const step = stepRun("Build the simulator app and an unsigned device app");
  assert.match(step, /if \[ -n "\$APP_VERSION_INPUT" \]; then/);
  assert.match(step, /source \.\.\/mobile\/release-env\.sh "\$APP_VERSION_INPUT"/);
  assert.match(step, /npx tauri icon "\$release_app_icon"/);
  assert.match(step, /\.\.\/mobile\/ios-entitlements\.sh/);
  assert.match(step, /--config "\$\(ios_build_config\)"/);
  assert.match(step, /npx tauri ios build --ci --debug --no-sign --target aarch64-sim --target aarch64 "\$\{version_config\[@\]\}"/);
});

test("a versioned simulator build checks which servers it was built for", () => {
  const step = stepRun("Collect the apps");
  assert.match(step, /source apps\/desktop\/mobile\/release-env\.sh "\$APP_VERSION_INPUT"/);
  assert.match(step, /tar -cf - -C "\$app" \. \| expect_built_servers "The simulator app"/);
  assert.match(step, /expect_ios_bundle_id "The simulator app" < "\$app\/Info\.plist"/);
});

test("a Play bundle goes to the app its version belongs to: rc builds to Commy Beta, finals to Commy", () => {
  const step = stepRun("Send the bundle to Google Play testing");
  assert.doesNotMatch(step, /test build that uses the staging servers/);
  assert.match(step, /source apps\/desktop\/mobile\/release-env\.sh "\$PLAY_RELEASE_NAME"/);
  assert.match(step, /export PLAY_PACKAGE="\$COMMY_ANDROID_APP_ID"/);
});

test("a device build is development signed for the test iPhone and never takes the App Store profile", () => {
  const step = stepRun("Build the signed app");
  assert.match(step, /if \[ "\$IOS_MODE" = device \]; then\n\s+unset IOS_CERTIFICATE IOS_CERTIFICATE_PASSWORD IOS_MOBILE_PROVISION/);
  assert.match(step, /\[ "\$IOS_MODE" != device \] \|\| upload=\(--device\)/);
  const build = readFileSync(new URL("./ios-build.sh", import.meta.url), "utf8");
  assert.match(build, /\[\[ "\$upload" != --device \]\] \|\| export_method=debugging/);
  assert.match(build, /--export-method "\$export_method"/);
});

test("the phone smoke check runs only on the device runner, only when asked, and always puts the phones back to sleep", () => {
  const start = workflow.indexOf("\n  devices:\n");
  assert.ok(start >= 0, "devices job exists");
  const job = workflow.slice(start, workflow.indexOf("\n  tvos:\n"));
  assert.match(job, /runs-on: commy-devices\n/);
  assert.match(job, /if: always\(\) && needs\.changes\.outputs\.devices == 'smoke' && /);
  assert.match(job, /\[ "\$status" = 0 \] \|\| \[ "\$status" = 3 \] \|\| exit "\$status"/);
  assert.match(job, /- name: Put the phones to sleep\n\s+if: always\(\)/);
});

test("every Mac job hides the personal name on the development signing identity before anything can print it", () => {
  const masks = workflow.split("- name: Keep the runner's home folder and signing names out of the log").slice(1);
  assert.equal(masks.length, 3);
  for (const step of masks) {
    const body = step.slice(0, step.indexOf("\n      - "));
    assert.match(body, /security find-identity -v -p codesigning/);
    assert.match(body, /sed -En 's\/\^\.\*"\(Apple Development\|iPhone Developer\): \(\.\*\) \\\(\[A-Z0-9\]\+\\\)"\$\/\\2\/p'/);
    assert.match(body, /echo "::add-mask::\$name"/);
  }
});

function job(name) {
  const start = workflow.indexOf(`\n  ${name}:\n`);
  assert.ok(start >= 0, `${name} job exists`);
  const next = workflow.slice(start + 1).search(/\n  [a-z-]+:\n/);
  return workflow.slice(start, next < 0 ? undefined : start + 1 + next);
}

function pickScript() {
  const changes = job("changes");
  const runHeader = "run: |\n";
  const start = changes.indexOf(runHeader, changes.indexOf("- id: pick\n")) + runHeader.length;
  return changes.slice(start).split("\n").map(line => line.slice(10)).join("\n");
}

function pickedBuilds(env, changedFiles = []) {
  const fakeGit = `git() { printf '%s\\n' ${changedFiles.map(file => `'${file}'`).join(" ")}; }\n`;
  const outputFile = join(mkdtempSync(join(tmpdir(), "phone-builds-")), "output");
  writeFileSync(outputFile, "");
  execFileSync("bash", ["-c", fakeGit + pickScript()], {
    env: { ...process.env, BASE: "", ...env, GITHUB_OUTPUT: outputFile.split(sep).join("/") },
    stdio: "ignore",
  });
  const output = readFileSync(outputFile, "utf8");
  return Object.fromEntries([...output.matchAll(/^(\w+)=(true|false)$/gm)].map(([, build, value]) => [build, value === "true"]));
}

const pullRequestTouching = (...files) => pickedBuilds({ BASE: "main" }, files);
const builds = (android, ios, tvos) => ({ android, ios, tvos });

test("a pull request builds the iPhone app when it touches iOS code, Swift or the iOS build scripts", () => {
  assert.deepEqual(pullRequestTouching("apps/desktop/call-pip/ios/Sources/PipView.swift"), builds(true, true, false));
  assert.deepEqual(pullRequestTouching("apps/desktop/mobile/ios/notifications/NotificationService.swift"), builds(true, true, false));
  assert.deepEqual(pullRequestTouching("apps/desktop/mobile/ios-build.sh"), builds(true, true, false));
  assert.deepEqual(pullRequestTouching("apps/desktop/mobile/ios-entitlements.sh"), builds(true, true, false));
  assert.deepEqual(pullRequestTouching("apps/desktop/src-tauri/Info.ios.plist"), builds(true, true, false));
  assert.deepEqual(pullRequestTouching("apps/desktop/src-tauri/tauri.ios.conf.json"), builds(true, true, false));
});

test("a pull request builds the Apple TV app when it touches the TV app or its core", () => {
  assert.deepEqual(pullRequestTouching("apps/tv/app/Sources/HomeView.swift"), builds(false, false, true));
  assert.deepEqual(pullRequestTouching("apps/tv/core/src/lib.rs"), builds(false, false, true));
  assert.deepEqual(pullRequestTouching("apps/tv/build-core.sh"), builds(false, false, true));
});

test("a pull request that changes the shared release settings or this workflow builds every phone app", () => {
  assert.deepEqual(pullRequestTouching("apps/desktop/mobile/release-env.sh"), builds(true, true, true));
  assert.deepEqual(pullRequestTouching(".github/workflows/mobile.yml"), builds(true, true, true));
});

test("a pull request keeps building Android for the phone code it did before", () => {
  assert.deepEqual(pullRequestTouching("apps/desktop/src-tauri/src/lib.rs"), builds(true, false, false));
  assert.deepEqual(pullRequestTouching("crates/commy-media/src/capture.rs"), builds(true, false, false));
  assert.deepEqual(pullRequestTouching("apps/desktop/mobile/android-build.sh"), builds(true, false, false));
});

test("a pull request with no phone code, or only tests and notes, starts no phone build", () => {
  assert.deepEqual(pullRequestTouching("apps/desktop/ui/scripts/app.js"), builds(false, false, false));
  assert.deepEqual(pullRequestTouching("apps/tv/core/tests/session.rs", "apps/desktop/mobile/README.md"), builds(false, false, false));
  assert.deepEqual(pullRequestTouching("apps/desktop/mobile/ios-project.test.mjs"), builds(true, false, false));
});

test("pushes, nightly runs and manual runs build what was asked, as before", () => {
  assert.deepEqual(pickedBuilds({ ANDROID_ASKED: "true", IOS_ASKED: "false", TVOS_ASKED: "false" }), builds(true, false, false));
  assert.deepEqual(pickedBuilds({ ANDROID_ASKED: "false", IOS_ASKED: "true", TVOS_ASKED: "true" }), builds(false, true, true));
  const changes = job("changes");
  assert.match(changes, /ANDROID_ASKED: \$\{\{ steps\.phones\.outputs\.android_mode != 'none' \}\}/);
  assert.match(changes, /IOS_ASKED: \$\{\{ steps\.phones\.outputs\.ios_mode != 'none' \}\}/);
  assert.match(changes, /run: node apps\/desktop\/mobile\/phone-builds\.mjs >> "\$GITHUB_OUTPUT"/);
  assert.match(changes, /TVOS_ASKED: \$\{\{ github\.event_name == 'workflow_dispatch' && inputs\.tvos != 'none' && inputs\.tvos != '' \}\}/);
});

test("the pull request trigger includes the Apple code the picker builds", () => {
  const trigger = workflow.slice(workflow.indexOf("\n  pull_request:\n"), workflow.indexOf("\n  workflow_dispatch:\n"));
  for (const path of ["apps/tv/**", "**/*.swift", "apps/desktop/mobile/**", ".github/workflows/mobile.yml"]) {
    assert.ok(trigger.includes(`- "${path}"\n`), `${path} starts the workflow on a pull request`);
  }
});

test("every build waits for the picker and runs only when it picked that build", () => {
  for (const name of ["android", "ios", "tvos"]) {
    assert.match(job(name), new RegExp(`\\n    needs: changes\\n    if: needs\\.changes\\.outputs\\.${name} == 'true'\\n`));
  }
});

test("pull request Apple builds are unsigned simulator builds on the CI Mac, with no secrets and no upload", () => {
  for (const [name, mode] of [["ios", "IOS_MODE"], ["tvos", "TVOS_MODE"]]) {
    const body = job(name);
    assert.match(body, /runs-on: \$\{\{ github\.event_name == 'pull_request' && 'commy-mac-ci' \|\| 'commy-mac' \}\}\n/);
    assert.match(body, new RegExp(`${mode}: \\$\\{\\{ (needs\\.changes\\.outputs\\.${name}_mode|inputs\\.${name} \\|\\| 'simulator') \\}\\}`));
    const secretSteps = body.split("\n      - ").filter(step => step.includes("secrets."));
    assert.ok(secretSteps.length > 0);
    for (const step of secretSteps) {
      assert.match(step, new RegExp(`if: env\\.${mode} (!= 'simulator'|== 'testflight')`), "secrets are only read for signed builds");
    }
    const upload = body.slice(body.indexOf("forgejo/upload-artifact"));
    assert.match(upload, /^[^\n]*\n\s+if: github\.event_name != 'pull_request'\n/);
  }
});

test("every night and every rc tag puts a development build on the test iPhone and tablet", () => {
  assert.match(workflow, /- cron: "23 10 \* \* \*"/);
  assert.match(workflow, /\n    tags: \["v\*-rc\.\*"\]\n/);
  assert.ok(workflow.includes("IOS_MODE: ${{ needs.changes.outputs.ios_mode }}"), "the iOS build takes the picked mode");
  assert.ok(workflow.includes("ANDROID_MODE: ${{ needs.changes.outputs.android_mode }}"), "the Android build takes the picked mode");
  assert.ok(workflow.includes("IOS_BUILT: ${{ needs.ios.result == 'success' && needs.changes.outputs.ios_mode == 'device' }}"), "the phones job installs the development IPA");
  assert.ok(workflow.includes("if: env.ANDROID_MODE == 'play' && needs.changes.outputs.play_testing != 'none'"), "a tag or nightly build never goes to Play");
});

test("a newer push to main replaces the phone builds of an older one still in the queue", () => {
  assert.match(workflow, /\n  cancel-in-progress: \$\{\{ github\.event_name == 'pull_request' \|\| \(github\.event_name == 'push' && github\.ref == 'refs\/heads\/main'\) \}\}\n/);
});

test("the phone smoke check puts only a Play build on the tablet, and skips it for a debug build", () => {
  const devices = job("devices");
  assert.match(devices, /ANDROID_BUILT: \$\{\{ needs\.android\.result == 'success' && needs\.changes\.outputs\.android_mode == 'play' \}\}/);
});
