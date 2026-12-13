import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

export const STABLE = Object.freeze({
  name: "stable",
  appId: "chat.commy.desktop",
  appName: "Commy",
  linkScheme: "commy",
  linuxBinary: "commy-desktop",
  linuxLibFolder: "commy",
  iconSource: "icons/icon.png",
  iconDir: "icons",
});

export const BETA = Object.freeze({
  name: "beta",
  appId: "chat.commy.desktop.beta",
  appName: "Commy Beta",
  linkScheme: "commy-beta",
  linuxBinary: "commy-beta",
  linuxLibFolder: "commy-beta",
  iconSource: "icons/icon-beta.png",
  iconDir: "icons/beta",
});

const CAMERA_FIX = "libgstcommycamerafix.so";
const CAMERA_FIX_SOURCE = `linux/camera-fix/${CAMERA_FIX}`;

export function variantFor(testBuild) {
  return testBuild ? BETA : STABLE;
}

export function cameraFixPath(variant) {
  return `/usr/lib/${variant.linuxLibFolder}/gstreamer-1.0/${CAMERA_FIX}`;
}

function icons(variant) {
  return ["32x32.png", "128x128.png", "128x128@2x.png", "icon.icns", "icon.ico"].map(file => `${variant.iconDir}/${file}`);
}

export function releaseConfig({ version, variant, os, nsisTemplate }) {
  const nsis = { installMode: "currentUser", ...(nsisTemplate ? { template: nsisTemplate } : {}) };
  const cameraFix = { files: { [cameraFixPath(variant)]: CAMERA_FIX_SOURCE } };
  return {
    productName: variant.appName,
    ...(os === "Linux" && variant !== STABLE ? { mainBinaryName: variant.linuxBinary } : {}),
    version,
    identifier: variant.appId,
    bundle: {
      active: true,
      publisher: "Commy",
      copyright: "AGPL-3.0-only",
      category: "SocialNetworking",
      shortDescription: "Peer to peer voice, video and chat",
      icon: icons(variant),
      windows: { nsis, allowDowngrades: true },
      linux: {
        appimage: { bundleMediaFramework: true },
        deb: cameraFix,
        rpm: cameraFix,
      },
      macOS: { minimumSystemVersion: "11.0", signingIdentity: "-", entitlements: "Entitlements.macos.plist" },
    },
    plugins: { "deep-link": { desktop: { schemes: [variant.linkScheme] } } },
  };
}

export function infoPlist(variant) {
  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key>
      <string>${variant.appId}</string>
      <key>CFBundleURLSchemes</key>
      <array><string>${variant.linkScheme}</string></array>
    </dict>
  </array>
  <key>NSMicrophoneUsageDescription</key>
  <string>${variant.appName} uses the microphone for voice chat.</string>
  <key>NSCameraUsageDescription</key>
  <string>${variant.appName} uses the camera for video calls.</string>
</dict>
</plist>
`;
}

export function outputs(variant) {
  return {
    variant: variant.name,
    app_id: variant.appId,
    app_name: variant.appName,
    link_scheme: variant.linkScheme,
    linux_binary: variant.linuxBinary,
    camera_fix: cameraFixPath(variant),
    icon_source: variant.iconSource,
    icon_dir: variant.iconDir,
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: {
      version: { type: "string" },
      "test-build": { type: "string", default: "" },
      os: { type: "string" },
      "nsis-template": { type: "string" },
      "out-dir": { type: "string" },
      "github-output": { type: "string" },
    },
  });
  if (!values.version || !values.os || !values["out-dir"]) {
    throw new Error("usage: release-config.mjs --version V --os Windows|Linux|macOS --out-dir DIR [--test-build 1] [--nsis-template PATH] [--github-output FILE]");
  }
  const variant = variantFor(values["test-build"] !== "");
  const config = releaseConfig({ version: values.version, variant, os: values.os, nsisTemplate: values["nsis-template"] });
  writeFileSync(join(values["out-dir"], "tauri.release.conf.json"), `${JSON.stringify(config, null, 2)}\n`);
  writeFileSync(join(values["out-dir"], "Info.plist"), infoPlist(variant));
  const lines = Object.entries(outputs(variant)).map(([key, value]) => `${key}=${value}`).join("\n");
  if (values["github-output"]) writeFileSync(values["github-output"], `${lines}\n`, { flag: "a" });
  console.log(lines);
}
