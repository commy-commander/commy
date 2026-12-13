import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { BETA, STABLE, cameraFixPath, infoPlist, outputs, releaseConfig, variantFor } from "./release-config.mjs";

const tauriDir = fileURLToPath(new URL("../../../apps/desktop/src-tauri/", import.meta.url));
const baseConfig = JSON.parse(readFileSync(join(tauriDir, "tauri.conf.json"), "utf8"));

test("final releases stay the Commy app that is already installed", () => {
  const config = releaseConfig({ version: "1.2.0", variant: variantFor(false), os: "Windows", nsisTemplate: "C:/t/installer.nsi" });
  assert.equal(config.identifier, baseConfig.identifier);
  assert.equal(config.productName, baseConfig.productName);
  assert.equal(config.mainBinaryName, undefined);
  assert.deepEqual(config.plugins["deep-link"].desktop.schemes, ["commy"]);
  assert.deepEqual(config.bundle.windows.nsis, { installMode: "currentUser", template: "C:/t/installer.nsi" });
  assert.deepEqual(Object.keys(config.bundle.linux.deb.files), ["/usr/lib/commy/gstreamer-1.0/libgstcommycamerafix.so"]);
  assert.ok(config.bundle.icon.every(icon => icon.startsWith("icons/") && !icon.startsWith("icons/beta/")));
});

test("release candidates build as Commy Beta, which installs beside Commy", () => {
  const variant = variantFor("1");
  assert.equal(variant, BETA);
  const config = releaseConfig({ version: "1.2.0", variant, os: "macOS" });
  assert.equal(config.identifier, "chat.commy.desktop.beta");
  assert.equal(config.productName, "Commy Beta");
  assert.deepEqual(config.plugins["deep-link"].desktop.schemes, ["commy-beta"]);
  assert.ok(config.bundle.icon.every(icon => icon.startsWith("icons/beta/")));
  assert.equal(config.mainBinaryName, undefined, "only Linux packages need their own program name");
  assert.deepEqual(config.bundle.windows.nsis, { installMode: "currentUser" });
});

test("on Linux the beta packages own every path they install, so both packages fit on one computer", () => {
  const stable = releaseConfig({ version: "1.2.0", variant: STABLE, os: "Linux" });
  const beta = releaseConfig({ version: "1.2.0", variant: BETA, os: "Linux" });
  assert.equal(beta.mainBinaryName, "commy-beta");
  assert.notEqual(beta.mainBinaryName, stable.mainBinaryName ?? "commy-desktop");
  assert.notEqual(beta.productName, stable.productName);
  for (const kind of ["deb", "rpm"]) {
    const ours = Object.keys(beta.bundle.linux[kind].files);
    assert.deepEqual(ours, ["/usr/lib/commy-beta/gstreamer-1.0/libgstcommycamerafix.so"]);
    assert.ok(!ours.some(path => path in stable.bundle.linux[kind].files));
  }
  assert.equal(cameraFixPath(BETA), "/usr/lib/commy-beta/gstreamer-1.0/libgstcommycamerafix.so");
});

test("the beta keeps the app's own Linux and macOS names in step with the Rust side", () => {
  const cameraFix = readFileSync(join(tauriDir, "src/camera_fix.rs"), "utf8");
  assert.ok(cameraFix.includes(`"${cameraFixPath(BETA).replace("/libgstcommycamerafix.so", "")}"`));
  assert.ok(cameraFix.includes(`"${cameraFixPath(STABLE).replace("/libgstcommycamerafix.so", "")}"`));
  const instance = readFileSync(join(tauriDir, "src/instance.rs"), "utf8");
  assert.ok(instance.includes(`BETA_APP_ID: &str = "${BETA.appId}"`));
  assert.ok(instance.includes(`STABLE_APP_ID: &str = "${STABLE.appId}"`));
  assert.ok(instance.includes(`"${BETA.appName}"`));
});

test("the macOS app claims only its own link scheme", () => {
  const beta = infoPlist(BETA);
  assert.match(beta, /<string>chat\.commy\.desktop\.beta<\/string>/);
  assert.match(beta, /<array><string>commy-beta<\/string><\/array>/);
  assert.doesNotMatch(beta, /<string>commy<\/string>/);
  assert.match(infoPlist(STABLE), /<array><string>commy<\/string><\/array>/);
});

test("both icon sources are in the repository", () => {
  for (const variant of [STABLE, BETA]) assert.ok(existsSync(join(tauriDir, variant.iconSource)), variant.iconSource);
});

test("the command writes the config and the step outputs", () => {
  const out = mkdtempSync(join(tmpdir(), "commy-release-config-"));
  const github = join(out, "github-output");
  const script = fileURLToPath(new URL("./release-config.mjs", import.meta.url));
  execFileSync(process.execPath, [script, "--version", "1.2.0", "--os", "Linux", "--test-build", "1", "--out-dir", out, "--github-output", github]);
  const config = JSON.parse(readFileSync(join(out, "tauri.release.conf.json"), "utf8"));
  assert.equal(config.identifier, BETA.appId);
  assert.equal(config.version, "1.2.0");
  assert.match(readFileSync(join(out, "Info.plist"), "utf8"), /commy-beta/);
  const written = Object.fromEntries(readFileSync(github, "utf8").trim().split("\n").map(line => line.split("=")));
  assert.deepEqual(written, outputs(BETA));
  execFileSync(process.execPath, [script, "--version", "1.2.0", "--os", "Linux", "--out-dir", out]);
  assert.equal(JSON.parse(readFileSync(join(out, "tauri.release.conf.json"), "utf8")).identifier, STABLE.appId);
});

test("the Windows installer lets the updater roll back to an older version", () => {
  for (const variant of [variantFor(false), variantFor("1")]) {
    assert.equal(releaseConfig({ version: "1.2.0", variant, os: "Windows" }).bundle.windows.allowDowngrades, true);
  }
});
