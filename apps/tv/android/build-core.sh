#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
profile="${PROFILE:-release}"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
out="$here/core-out"
abis=(${CORE_ABIS:-arm64-v8a armeabi-v7a x86_64})
: "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the Android NDK}"
export CARGO_PROFILE_RELEASE_STRIP=debuginfo

cd "$root"
for abi in "${abis[@]}"; do
  case "$abi" in
    arm64-v8a) rustup target add aarch64-linux-android >/dev/null ;;
    armeabi-v7a) rustup target add armv7-linux-androideabi >/dev/null ;;
    x86_64) rustup target add x86_64-linux-android >/dev/null ;;
  esac
done

targets=()
for abi in "${abis[@]}"; do targets+=(-t "$abi"); done
rm -rf "$out"
mkdir -p "$out/jni" "$out/kotlin"
cargo ndk "${targets[@]}" --platform 28 -o "$out/jni" build -p commy-tv --lib --profile "$profile"

first="$(find "$out/jni" -name libcommy_tv.so | head -n 1)"
cargo run -p commy-tv --bin uniffi-bindgen -- generate --library "$first" --language kotlin --out-dir "$out/kotlin"

strip="$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -name llvm-strip | head -n 1)"
find "$out/jni" -name '*.so' -exec "$strip" --strip-unneeded {} \;
du -sh "$out/jni"/*
echo "Core ready in $out"
