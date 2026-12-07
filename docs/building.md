# Building Commy

## Prerequisites

You need Rust (stable), Node.js and the Tauri 2 CLI.

Windows (PowerShell):

```powershell
winget install Rustlang.Rustup
winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive"
winget install OpenJS.NodeJS.LTS
winget install Git.Git
rustup default stable
cargo install tauri-cli --version "^2"
```

macOS:

```sh
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
brew install node
cargo install tauri-cli --version "^2"
```


## Build and run

```sh
git clone https://git.commy.chat/commy/commy.git
cd commy

# Run the Rust tests (core, net, audio, media, bot)
cargo test --workspace

# Run the desktop app
cd apps/desktop/src-tauri
cargo tauri dev
```

The frontend is embedded at build time, so UI edits need a rebuild. To preview
the UI alone in a browser with a mock backend, open `apps/desktop/ui/index.html`.

The web client runs the same UI in the browser. Building it needs the
`wasm32-unknown-unknown` target and `wasm-bindgen-cli` at the version in
`Cargo.lock`; see [apps/web/README.md](../apps/web/README.md).

## Testing on one machine

To test voice, streaming and direct messages on one machine, run a second
instance with its own data directory and join your own server with an invite.
Commy runs one copy per data directory, so starting it again with the same
one only brings the open window forward:

```powershell
$env:COMMY_DATA_DIR = "$env:APPDATA\chat.commy.desktop-2"
cargo run -p commy-desktop
```

`auth/docker-compose.dev.yml` runs a local account server with a mail catcher
and Redis.

## Commy Beta on the desktop

Desktop releases with an `-rc` version build against the staging servers as a
separate app, Commy Beta, so it installs next to Commy instead of replacing it.
The "Release config" action (`.github/actions/release-config/release-config.mjs`)
picks the names for each kind of build:

| | Commy (final) | Commy Beta (`-rc`) |
|---|---|---|
| Bundle identifier | `chat.commy.desktop` | `chat.commy.desktop.beta` |
| Windows install | `%LOCALAPPDATA%\Commy` | `%LOCALAPPDATA%\Commy Beta` |
| macOS app | `Commy.app` | `Commy Beta.app` |
| Linux packages | `commy`, `/usr/bin/commy-desktop` | `commy-beta`, `/usr/bin/commy-beta` |
| Flatpak | `chat.commy.desktop` | `chat.commy.desktop.beta` |
| Data folder | `<app data>/chat.commy.desktop` | `<app data>/chat.commy.desktop.beta` |
| Links | `commy://` | `commy-beta://` |
| Update feed | `stable` (and `nightly` on Preview) | `rc` |
| Icon | `icons/icon.png` | `icons/icon-beta.png` (amber BETA band) |

The app reads `COMMY_BETA_APP` at build time for its own names, data folder and
link scheme. Test builds from before Commy Beta installed over Commy and kept
their data in `chat.commy.desktop/test-build`. When one of those updates, the
Commy Beta installer sees a first install started by an updater, installs with
shortcuts, and removes the old test build's program (never its data). The first
Commy Beta start then moves the `test-build` folder to its own data folder, and
on macOS renames a `Commy.app` that the old updater replaced in place to
`Commy Beta.app`.

## Phone apps (early)

Android and iOS build from the same crate and UI. The UI switches to a phone
layout below 700px wide; add `?mobile` to the preview URL to also hide the
desktop-only settings. The native projects are generated, not committed:

```sh
cd apps/desktop/src-tauri

npm ci

# Android (needs Android Studio's SDK and NDK, NDK_HOME set)
npx tauri android init
npx tauri icon ../mobile/app-icon.png
node ../mobile/android-project.mjs
npx tauri android dev

# iOS (a Mac with Xcode)
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
npx tauri ios init
npx tauri icon ../mobile/app-icon.png
npx tauri ios dev
```

`npx tauri ios dev` lists the simulators and any plugged-in iPhone or iPad. A
real device needs your Apple team ID in `APPLE_DEVELOPMENT_TEAM` (or picked in
Xcode under Signing & Capabilities after `npx tauri ios dev --open`).
`apps/desktop/mobile/ios-build.sh 0.1.16` builds an App Store signed IPA with
the Apple account signed in to Xcode, and `--testflight` also uploads it, using
the App Store Connect API key named by `ASC_KEY_ID` and `ASC_ISSUER_ID` with its
`.p8` in `~/.appstoreconnect/private_keys`. An `-rc` version builds against the
staging servers as a separate app, Commy Beta (`chat.commy.mobile.beta`, its
own icon, its own TestFlight app record and the `commy-beta://` link scheme), so
testers keep the store app next to it. A final version builds Commy
(`chat.commy.mobile`). Android does the same: an `-rc` Play bundle is Commy
Beta (`chat.commy.mobile.beta`, amber launcher icon, `commy-beta://` links)
and goes to that app's Play testing track, while a final one goes to Commy.
`GOOGLE_SERVICES_JSON` needs both packages for push. A staging server that wakes the beta app sets
`APNS_TOPIC=chat.commy.mobile.beta` and lists `chat.commy.mobile.beta` in
`APPLE_APP_BUNDLE_IDS`.

The "Mobile builds" workflow builds a debug APK on every change to native or
phone files; iOS builds only when the workflow is run by hand. Its `ios` input
picks `simulator` (an Apple silicon simulator app plus an unsigned device build),
`signed` or `testflight`, which run `ios-build.sh` with the `version` input.
The iOS job runs on the Mac runner labelled `commy-mac`. Signing needs the
`APPLE_DEVELOPMENT_TEAM` secret and, with nothing else set, uses the Apple
account in that Mac's Xcode settings. Without one, set either an App Store
Connect API key with Admin access (`APPLE_API_KEY_ID`, `APPLE_API_ISSUER`, and
the `.p8` contents in `APPLE_API_KEY` or the `.p8` itself in
`~/.appstoreconnect/private_keys` on the Mac) or a distribution certificate and profile
(`IOS_CERTIFICATE` and `IOS_MOBILE_PROVISION` as base64,
`IOS_CERTIFICATE_PASSWORD`). TestFlight needs `APPLE_API_KEY_ID` and
`APPLE_API_ISSUER`, with the key's `.p8` either in `APPLE_API_KEY` or in
`~/.appstoreconnect/private_keys` on the Mac. To let the sync service wake the Android app with an empty push, set
`GOOGLE_SERVICES_JSON` to your Firebase project's `google-services.json` (its
contents, its base64 or a path) before running `android-project.mjs`; the workflow reads it
from the secret of the same name. Without it debug APKs build without push
wake-ups (with a warning), and Play bundles stop, because a release app must
wake phones (`COMMY_PUSH_REQUIRED=1`). CI signs each debug APK with a fresh key, so installing a newer one
means uninstalling the old one first; to keep one key, store a debug keystore
(password and key password `android`, alias `androiddebugkey`) as base64 in the
`ANDROID_DEBUG_KEYSTORE` secret. Running the workflow with `android: play` and a
`version` runs `apps/desktop/mobile/android-build.sh`, which builds a release
bundle for Google Play and a release APK, signed with the upload key from the
`ANDROID_UPLOAD_KEYSTORE` (base64 PKCS12, alias `commy-upload`) and
`ANDROID_UPLOAD_PASSWORD` secrets; without them it signs with a throwaway key
that Google Play rejects. When the `PLAY_SERVICE_ACCOUNT_JSON` secret holds a
Google service account key with permission to release to testing tracks,
`apps/desktop/mobile/play-upload.mjs` then sends the bundle to the Play testing
track picked in `play_testing` (internal by default, or closed or open). Test
builds with an `-rc` version are not sent, and production releases stay a manual
step in Play Console. Screen sharing, the overlay, hotkeys, the
tray and Stream Deck are desktop only.
