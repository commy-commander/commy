import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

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
  assert.match(job, /github\.event_name == 'workflow_dispatch' && inputs\.devices == 'smoke'/);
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

test("every night a development build goes on the test iPhone and tablet", () => {
  const nightly = "github.event.schedule == '23 10 * * *'";
  assert.match(workflow, /- cron: "23 10 \* \* \*"/);
  assert.ok(workflow.includes(`if: (github.event_name == 'workflow_dispatch' && inputs.ios != 'none') || ${nightly}`), "the iOS build runs on the nightly");
  assert.ok(workflow.includes(`IOS_MODE: \${{ ${nightly} && 'device' || inputs.ios || 'simulator' }}`), "the nightly iOS build is the development IPA");
  assert.ok(workflow.includes(`inputs.devices == 'smoke') || ${nightly})`), "the phones job runs on the nightly");
  assert.ok(workflow.includes(`(inputs.ios == 'device' || ${nightly})`), "the phones job installs the nightly IPA");
});
