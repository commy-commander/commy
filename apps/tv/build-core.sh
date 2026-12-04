#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
profile="${PROFILE:-release}"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
out="$here/app/Core"
targets=(aarch64-apple-tvos aarch64-apple-tvos-sim)
export TVOS_DEPLOYMENT_TARGET="${TVOS_DEPLOYMENT_TARGET:-17.0}"

cd "$root"
for target in "${targets[@]}"; do
  rustup target add "$target" >/dev/null
  cargo build -p commy-tv --lib --target "$target" --profile "$profile"
done

profile_dir="$profile"
[ "$profile" = "dev" ] && profile_dir="debug"

rm -rf "$out"
mkdir -p "$out/headers"
cargo run -p commy-tv --bin uniffi-bindgen -- generate \
  --library "$target_dir/aarch64-apple-tvos-sim/$profile_dir/libcommy_tv.a" \
  --language swift --out-dir "$out/generated"

mv "$out/generated/"*.swift "$out/"
cp "$out/generated/"*.h "$out/headers/"
cat "$out/generated/"*.modulemap > "$out/headers/module.modulemap"
rm -rf "$out/generated"

xcodebuild -create-xcframework \
  -library "$target_dir/aarch64-apple-tvos/$profile_dir/libcommy_tv.a" -headers "$out/headers" \
  -library "$target_dir/aarch64-apple-tvos-sim/$profile_dir/libcommy_tv.a" -headers "$out/headers" \
  -output "$out/CommyCore.xcframework"
rm -rf "$out/headers"
echo "Core ready in $out"
