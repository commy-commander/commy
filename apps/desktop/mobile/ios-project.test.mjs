import test from "node:test";
import assert from "node:assert/strict";
import { appTarget, appBundleId, appEntitlements, developmentTeam, keychainGroup, notificationSpec, withInclude, versionScript, EXTENSION, SPEC, SOUNDS, STORE_BUNDLE_ID, STORE_INVITE_LINKS, SYSTEM_LIBRARIES } from "./ios-project.mjs";

const generated = `name: Commy
options:
  bundleIdPrefix: chat.commy
targets:
  Commy_iOS:
    type: application
    platform: iOS
    entitlements:
      path: Commy_iOS/Commy_iOS.entitlements
    settings:
      base:
        DEVELOPMENT_TEAM: ABCDE12345
`;

test("finds the app target from its entitlements file", () => {
  assert.deepEqual(appTarget(generated), { dir: "Commy_iOS", name: "Commy_iOS" });
  assert.throws(() => appTarget("name: Commy\n"), /entitlements/);
});

test("the team comes from the environment first, then the generated project", () => {
  assert.equal(developmentTeam(generated, {}), "ABCDE12345");
  assert.equal(developmentTeam(generated, { APPLE_DEVELOPMENT_TEAM: "ZZZZZ99999" }), "ZZZZZ99999");
  assert.equal(developmentTeam("name: Commy\n", {}), null);
});

test("the extension is embedded in the app and shares one keychain group with it", () => {
  const spec = notificationSpec({ app: appTarget(generated), bundleId: "chat.commy.mobile", team: "ABCDE12345" });
  const extension = spec.targets[EXTENSION];
  assert.equal(extension.type, "app-extension");
  assert.equal(extension.settings.base.PRODUCT_BUNDLE_IDENTIFIER, "chat.commy.mobile.notifications");
  assert.equal(extension.settings.base.DEVELOPMENT_TEAM, "ABCDE12345");
  assert.equal(extension.info.properties.NSExtension.NSExtensionPointIdentifier, "com.apple.usernotifications.service");
  assert.deepEqual(extension.entitlements.properties["keychain-access-groups"], ["$(AppIdentifierPrefix)chat.commy.mobile.shared"]);
  assert.deepEqual(spec.targets.Commy_iOS.dependencies, [{ target: EXTENSION, embed: true }, ...SYSTEM_LIBRARIES]);
  assert.deepEqual(spec.targets.Commy_iOS.sources, [{ path: SOUNDS, buildPhase: "resources" }]);
  const unsigned = notificationSpec({ app: appTarget(generated), bundleId: "chat.commy.mobile", team: null });
  assert.equal("DEVELOPMENT_TEAM" in unsigned.targets[EXTENSION].settings.base, false);
});

test("the app links the system resolver that interface discovery needs on iOS", () => {
  const spec = notificationSpec({ app: appTarget(generated), bundleId: "chat.commy.mobile", team: null });
  assert.ok(spec.targets.Commy_iOS.dependencies.some(dependency => dependency.sdk === "libresolv.tbd"));
  assert.ok(spec.targets.Commy_iOS.dependencies.some(dependency => dependency.target === EXTENSION));
});

test("the extension takes the app's version from the app's Info.plist", () => {
  const script = versionScript("Commy_iOS");
  assert.match(script, /\$SRCROOT\/Commy_iOS\/Info\.plist/);
  assert.match(script, /CFBundleShortVersionString CFBundleVersion/);
});

test("the app entitlements share the same keychain group", async () => {
  const { readFileSync } = await import("node:fs");
  const plist = readFileSync(new URL("../src-tauri/Entitlements.ios.plist", import.meta.url), "utf8");
  assert.ok(plist.includes(`<string>${keychainGroup(STORE_BUNDLE_ID)}</string>`));
  assert.equal(appEntitlements(plist, STORE_BUNDLE_ID), plist);
});

test("only the store app opens commy.chat invite links", async () => {
  const { readFileSync } = await import("node:fs");
  const plist = readFileSync(new URL("../src-tauri/Entitlements.ios.plist", import.meta.url), "utf8");
  assert.ok(appEntitlements(plist, STORE_BUNDLE_ID).includes(`<string>${STORE_INVITE_LINKS}</string>`));
  const beta = appEntitlements(plist, "chat.commy.mobile.beta");
  assert.ok(!beta.includes(STORE_INVITE_LINKS));
  assert.ok(beta.includes("<string>webcredentials:commy.chat</string>"));
  assert.match(beta, /<array>\s*<string>webcredentials:commy\.chat<\/string>\s*<\/array>/);
});

test("the beta app and its extension keep their own keychain group apart from the store app", async () => {
  const { readFileSync } = await import("node:fs");
  const plist = readFileSync(new URL("../src-tauri/Entitlements.ios.plist", import.meta.url), "utf8");
  const beta = appEntitlements(plist, "chat.commy.mobile.beta");
  assert.ok(beta.includes("<string>$(AppIdentifierPrefix)chat.commy.mobile.beta.shared</string>"));
  assert.ok(!beta.includes("<string>$(AppIdentifierPrefix)chat.commy.mobile.shared</string>"));
  const spec = notificationSpec({ app: appTarget(generated), bundleId: "chat.commy.mobile.beta", team: null });
  assert.equal(spec.targets[EXTENSION].settings.base.PRODUCT_BUNDLE_IDENTIFIER, "chat.commy.mobile.beta.notifications");
  assert.deepEqual(spec.targets[EXTENSION].entitlements.properties["keychain-access-groups"], ["$(AppIdentifierPrefix)chat.commy.mobile.beta.shared"]);
  assert.throws(() => appEntitlements("<plist></plist>", "chat.commy.mobile.beta"), /keychain group/);
});

test("the build picks the app id from the release, then the Tauri config", () => {
  assert.equal(appBundleId({ identifier: "chat.commy.mobile" }, { COMMY_IOS_BUNDLE_ID: "chat.commy.mobile.beta" }), "chat.commy.mobile.beta");
  assert.equal(appBundleId({ identifier: "chat.commy.mobile" }, { COMMY_IOS_BUNDLE_ID: " " }), "chat.commy.mobile");
  assert.equal(appBundleId({ identifier: "chat.commy.mobile" }, {}), "chat.commy.mobile");
  assert.throws(() => appBundleId({}, {}), /identifier/);
});

test("the spec is included once, whatever was there before", () => {
  const once = withInclude(generated);
  assert.ok(once.startsWith(`include:\n  - ${SPEC}\n`));
  assert.equal(withInclude(once), once);
  const listed = withInclude(`include:\n  - other.yml\n${generated}`);
  assert.ok(listed.startsWith(`include:\n  - ${SPEC}\n  - other.yml\n`));
  assert.throws(() => withInclude(`include: [other.yml]\n${generated}`), /include/);
});

test("the app carries Commy's notification sounds and the extension picks one for each push", async () => {
  const { readFileSync, readdirSync } = await import("node:fs");
  const generatedProject = new URL("../src-tauri/gen/apple/", import.meta.url);
  const sounds = readdirSync(new URL(`${SOUNDS}/`, generatedProject)).sort();
  assert.deepEqual(sounds, ["commy_dm.wav", "commy_message.wav"]);
  const extension = readFileSync(new URL("./ios/notifications/NotificationService.swift", import.meta.url), "utf8");
  for (const name of sounds) assert.ok(extension.includes(`"${name}"`), name);
});

test("the extension shows a preview only when the named sender signed it", async () => {
  const { readFileSync } = await import("node:fs");
  const extension = readFileSync(new URL("./ios/notifications/NotificationService.swift", import.meta.url), "utf8");
  assert.ok(extension.includes("guard signedByAuthor(preview, key: raw, server: server, held: held) else { return nil }"));
  assert.ok(extension.includes('held["userKeys"]') && extension.includes('?["k"]'), "direct and server senders both have keys");
  assert.ok(extension.includes('"commy-wake-preview-signed/v1"'), "the same signed layout as the sending app");
  assert.ok(extension.includes("Curve25519.Signing.PublicKey(rawRepresentation: signer)"));
});

test("on iPhones the share menu rises from a stand-in line along the bottom, and on iPad it points at the key", async () => {
  const { readFileSync } = await import("node:fs");
  const swift = readFileSync(new URL("../apple-sign-in/ios/Sources/ShareSheet.swift", import.meta.url), "utf8");
  const plugin = readFileSync(new URL("../apple-sign-in/ios/Sources/AppleSignInPlugin.swift", import.meta.url), "utf8");
  assert.match(plugin, /weak var page: WKWebView\?\n[\s\S]*ScreenRegions\.watch\(webview\)\n\s+page = webview/);
  assert.match(swift, /let from: ShareSpot\?/);
  assert.match(swift, /if UIDevice\.current\.userInterfaceIdiom != \.pad \{\n\s+let floor = area\.maxY - max\(base\.safeAreaInsets\.bottom, 12\)\n\s+return CGRect\(x: area\.minX \+ 8, y: floor - 1, width: area\.width - 16, height: 1\)/);
  assert.match(swift, /let key = spot\.map \{ \$0\.rect\.intersection\(area\) \} \?\? \.null/);
  assert.match(swift, /popover\.sourceView = mark\n\s+popover\.sourceRect = mark\.bounds\n\s+popover\.permittedArrowDirections = \.any/);
  assert.match(swift, /answered = true\n\s+mark\.removeFromSuperview\(\)/);
  assert.match(swift, /guard let host = AppleSignInPlugin\.frontScreen\(\), !\(host is UIActivityViewController\) else \{/);
});
