#!/usr/bin/env bash
set -euo pipefail

root="$(readlink -f "$1")"
binary="$2"
plugin="$root$3"
exe="$root/usr/bin/$binary"
work="$(mktemp -d)"

fail() {
  echo "unpacked .deb camera fix check failed: $1"
  [ -f "$work/app.log" ] && tail -20 "$work/app.log"
  exit 1
}

HOME="$work" COMMY_DATA_DIR="$work/data" xvfb-run -a "$exe" >"$work/app.log" 2>&1 &
launcher=$!

stop() {
  pkill -f "^$exe" || true
  for _ in $(seq 1 20); do
    pgrep -f "^$exe" >/dev/null || break
    sleep 0.5
  done
  wait "$launcher" 2>/dev/null || true
  rm -rf "$work" || true
}
trap stop EXIT

web=""
for _ in $(seq 1 60); do
  app="$(pgrep -f "^$exe" | head -1 || true)"
  [ -n "$app" ] && web="$(pgrep -P "$app" -f WebKitWebProcess | head -1 || true)"
  [ -n "$web" ] && break
  sleep 1
done
[ -n "$web" ] || fail "the app run from the unpacked .deb never started a web view"

environ="$(tr '\0' '\n' < "/proc/$web/environ")"
printf '%s\n' "$environ" | grep -E '^GST_PLUGIN_PATH(_1_0)?=' | grep -qF "$(dirname "$plugin")" \
  || fail "the web view's GStreamer plugin path does not include $(dirname "$plugin")"
printf '%s\n' "$environ" | grep -E '^GST_TRACERS=' | grep -q commycamerafix \
  || fail "the web view does not ask GStreamer for the commycamerafix tracer"

for _ in $(seq 1 30); do
  grep -qF "$plugin" "/proc/$web/maps" 2>/dev/null && { echo "the app run from the unpacked .deb loads the camera fix from beside itself"; exit 0; }
  sleep 1
done
fail "the web view never loaded $plugin"
