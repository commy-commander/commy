#!/usr/bin/env bash
set -uo pipefail

DAMAGED_CACHE_SIGNS='required to be available in rlib format|found invalid metadata files for crate|found possibly newer version of crate|error\[E0463\]|failed to verify the checksum of'

if [ "$#" -eq 0 ]; then
  echo "usage: retry-on-damaged-cache.sh <command> [args...]" >&2
  exit 2
fi

log="$(mktemp)"
trap 'rm -f "$log"' EXIT

"$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -eq 0 ]; then
  exit 0
fi

if ! grep -qE "$DAMAGED_CACHE_SIGNS" "$log"; then
  exit "$status"
fi

echo "::warning::The restored build cache is damaged, so the build runs again from a clean target folder"
cargo clean
rm -rf "${CARGO_HOME:-$HOME/.cargo}/registry/src"
"$@"
