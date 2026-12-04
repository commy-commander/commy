#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
failures=0

write_stub() {
  local sandbox=$1 program=$2 first_output=$3 first_status=$4
  cat > "$sandbox/bin/$program" <<STUB
#!/usr/bin/env bash
echo "$program \$*" >> "$sandbox/calls"
if [ "\$1" = clean ]; then exit 0; fi
if [ ! -f "$sandbox/ran" ]; then
  touch "$sandbox/ran"
  echo "$first_output" >&2
  exit $first_status
fi
exit 0
STUB
  chmod +x "$sandbox/bin/$program"
}

run_case() {
  local name=$1 first_output=$2 first_status=$3 want_status=$4 want_calls=$5
  shift 5
  local sandbox
  sandbox="$(mktemp -d)"
  mkdir -p "$sandbox/bin" "$sandbox/cargo-home/registry/src/crate"
  touch "$sandbox/calls"
  write_stub "$sandbox" cargo "$first_output" "$first_status"
  write_stub "$sandbox" npx "$first_output" "$first_status"
  local status=0
  PATH="$sandbox/bin:$PATH" CARGO_HOME="$sandbox/cargo-home" bash "$@" > /dev/null 2>&1 || status=$?
  local calls
  calls="$(paste -sd ';' "$sandbox/calls")"
  if [ -d "$sandbox/cargo-home/registry/src" ]; then calls="$calls|sources kept"; else calls="$calls|sources wiped"; fi
  if [ "$status" != "$want_status" ] || [ "$calls" != "$want_calls" ]; then
    echo "FAIL $name: status $status, calls $calls"
    failures=$((failures + 1))
  else
    echo "ok $name"
  fi
  rm -rf "$sandbox"
}

cargo_retry="$here/cargo-retry.sh"
any_build="$here/retry-on-damaged-cache.sh"
rlib_missing="error: crate \`zerofrom\` required to be available in rlib format, but was not found in this form"

run_case "a passing run runs once" "" 0 0 "cargo test --workspace|sources kept" "$cargo_retry" test --workspace
run_case "a real test failure is not retried" "test result: FAILED. 1 failed" 101 101 "cargo test --workspace|sources kept" "$cargo_retry" test --workspace
run_case "a crate left half restored triggers a clean retry" "$rlib_missing" 101 0 "cargo test --workspace;cargo clean;cargo test --workspace|sources wiped" "$cargo_retry" test --workspace
run_case "invalid crate metadata triggers a clean retry" "error[E0786]: found invalid metadata files for crate \`serde\`" 101 0 "cargo test --workspace;cargo clean;cargo test --workspace|sources wiped" "$cargo_retry" test --workspace
run_case "a missing crate triggers a clean retry" "error[E0463]: can't find crate for \`tokio\`" 101 0 "cargo test --workspace;cargo clean;cargo test --workspace|sources wiped" "$cargo_retry" test --workspace
run_case "a corrupt download triggers a clean retry" "error: failed to verify the checksum of \`ring v0.17.8\`" 101 0 "cargo test --workspace;cargo clean;cargo test --workspace|sources wiped" "$cargo_retry" test --workspace

run_case "an app build that passes runs once" "" 0 0 "npx tauri android build --ci|sources kept" "$any_build" npx tauri android build --ci
run_case "an app build that fails for its own reasons is not retried" "Execution failed for task ':app:mergeDebugResources'" 1 1 "npx tauri android build --ci|sources kept" "$any_build" npx tauri android build --ci
run_case "an app build on a damaged cache cleans with cargo and runs again" "$rlib_missing" 1 0 "npx tauri android build --ci;cargo clean;npx tauri android build --ci|sources wiped" "$any_build" npx tauri android build --ci
run_case "a second failure after the clean retry is reported" "$rlib_missing" 1 1 "npx tauri android build --ci;cargo clean;npx tauri android build --ci|sources wiped" "$any_build" bash -c 'npx tauri android build --ci; exit 1'
run_case "no command is a usage error" "" 0 2 "|sources kept" "$any_build"

[ "$failures" -eq 0 ]
