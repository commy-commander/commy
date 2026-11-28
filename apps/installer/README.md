# Commy Setup

The small window people download to install Commy on Windows and macOS. It shows the Commy star in light while it:

1. Reads `https://releases.commy.chat/stable/latest.json`, the same file the app's self-update reads.
2. Downloads the file listed there for this computer: the Windows installer, or the macOS app archive.
3. Checks the download against its signature with the Commy release key, the same key the app's updater trusts. A file that does not match is never used.
4. Closes Commy if it is open, first by asking it to quit and then by ending it.
5. Installs it. On Windows it runs the normal Commy installer silently (`/S`, plus `/NS` when the desktop shortcut is switched off). Commy installs for the current user only, so Windows never asks for an administrator. On macOS it unpacks `Commy.app` and puts it in place of the one already installed, or in `/Applications`, or in `~/Applications` when `/Applications` cannot be written.
6. Opens Commy with `--start-with-computer` or `--no-start-with-computer`, following the "Start Commy when I sign in" switch.

On a Windows computer without the WebView2 runtime, the window cannot open. Commy Setup then downloads and checks the same installer and opens it with its own window, which adds WebView2.

## Building

```sh
cargo build --release -p commy-installer
```

The release workflow builds it for every release. On Windows it is published as `Commy-Setup.exe`. On macOS the arm64 and x64 builds are joined, bundled as `Commy Setup.app`, signed, notarized and published as `Commy-Setup-macOS.zip`. Both have a copy in each channel, such as `https://releases.commy.chat/stable/Commy-Setup.exe`. Release candidates build it with `COMMY_INSTALL_CHANNEL=rc`, so it installs the newest release candidate instead. `COMMY_RELEASES_URL` points it at another release server.

The window is plain HTML in `ui/`. `star.js` draws the star with WebGL and needs no library. The font is Geist, under the SIL Open Font License in `ui/fonts/OFL.txt`. On macOS the window keeps the system's own window buttons (`tauri.macos.conf.json`).
