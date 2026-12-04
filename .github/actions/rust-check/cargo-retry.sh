#!/usr/bin/env bash
set -uo pipefail

exec bash "$(dirname "$0")/retry-on-damaged-cache.sh" cargo "$@"
