#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
failures=0

run_case() {
  local name=$1 first_output=$2 first_status=$3 want_status=$4 want_calls=$5
  local sandbox
  sandbox="$(mktemp -d)"
  mkdir -p "$sandbox/bin" "$sandbox/cargo-home/registry/src/crate"
  cat > "$sandbox/bin/cargo" <<STUB
#!/usr/bin/env bash
echo "\$*" >> "$sandbox/calls"
if [ "\$1" = clean ]; then exit 0; fi
if [ ! -f "$sandbox/ran" ]; then
  touch "$sandbox/ran"
  echo "$first_output" >&2
  exit $first_status
fi
exit 0
STUB
  chmod +x "$sandbox/bin/cargo"
  local status=0
  PATH="$sandbox/bin:$PATH" CARGO_HOME="$sandbox/cargo-home" bash "$here/cargo-retry.sh" test --workspace > /dev/null 2>&1 || status=$?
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

run_case "a passing run runs once" "" 0 0 "test --workspace|sources kept"
run_case "a real test failure is not retried" "test result: FAILED. 1 failed" 101 101 "test --workspace|sources kept"
run_case "a crate left half restored triggers a clean retry" "error: crate \`zerofrom\` required to be available in rlib format, but was not found in this form" 101 0 "test --workspace;clean;test --workspace|sources wiped"
run_case "invalid crate metadata triggers a clean retry" "error[E0786]: found invalid metadata files for crate \`serde\`" 101 0 "test --workspace;clean;test --workspace|sources wiped"
run_case "a missing crate triggers a clean retry" "error[E0463]: can't find crate for \`tokio\`" 101 0 "test --workspace;clean;test --workspace|sources wiped"

[ "$failures" -eq 0 ]
