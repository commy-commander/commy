#!/usr/bin/env bash
set -uo pipefail

DAMAGED_CACHE_SIGNS='required to be available in rlib format|found invalid metadata files for crate|found possibly newer version of crate|error\[E0463\]|failed to verify the checksum of'

log="$(mktemp)"
trap 'rm -f "$log"' EXIT

cargo "$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -eq 0 ]; then
  exit 0
fi

if ! grep -qE "$DAMAGED_CACHE_SIGNS" "$log"; then
  exit "$status"
fi

echo "::warning::The restored build cache is damaged, so cargo runs again from a clean target folder"
cargo clean
rm -rf "${CARGO_HOME:-$HOME/.cargo}/registry/src"
cargo "$@"
