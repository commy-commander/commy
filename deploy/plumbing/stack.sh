#!/usr/bin/env bash
set -euo pipefail

STACK="${STACK:-commy-plumbing-local}"
SYNC_IMAGE="${SYNC_IMAGE:-commy-sync:plumbing}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEPLOY="$(cd "$HERE/.." && pwd)"
ENV_OUT="${RUNNER_TEMP:-/tmp}/plumbing.env"

compose() {
  docker compose -p "$STACK" -f "$DEPLOY/docker-compose.yml" -f "$HERE/compose.yml" "$@"
}

own_container() {
  docker inspect "$(hostname)" >/dev/null 2>&1 && hostname
}

write_env() {
  cat > "$HERE/.env" <<VARS
DOMAIN=plumbing.localhost
ACME_EMAIL=ci@example.org
BETTER_AUTH_SECRET=$(openssl rand -hex 32)
POSTGRES_PASSWORD=$(openssl rand -hex 16)
AUTH_DB_PASSWORD=$(openssl rand -hex 16)
AUTH_DB_OWNER_PASSWORD=$(openssl rand -hex 16)
SYNC_DB_PASSWORD=$(openssl rand -hex 16)
SYNC_DB_OWNER_PASSWORD=$(openssl rand -hex 16)
SYNC_IMAGE=$SYNC_IMAGE
SYNC_PASSES_REQUIRED=false
SYNC_RELAY_FALLBACK=pause
VARS
}

wait_healthy() {
  local url="$1" deadline=$(( $(date +%s) + 180 ))
  until curl -sf -m 5 -o /dev/null "$url"; do
    if [ "$(date +%s)" -ge "$deadline" ]; then
      echo "FAIL - $url did not answer in 3 minutes"
      return 1
    fi
    sleep 2
  done
  echo "ok   - $url answers"
}

load_db_roles_script() {
  local holder volume="${STACK}_db_roles_script"
  docker volume create "$volume" >/dev/null
  holder="$(docker create -v "$volume:/db-roles" postgres:16-alpine true)"
  docker cp "$DEPLOY/postgres/." "$holder:/db-roles/"
  docker rm "$holder" >/dev/null
}

up() {
  write_env
  load_db_roles_script
  compose --env-file "$HERE/.env" up -d --no-build postgres sync
  local container sync_host port
  container="$(own_container || true)"
  if [ -n "$container" ]; then
    docker network connect "${STACK}_edge" "$container"
    sync_host="sync"
    port=3002
  else
    sync_host="127.0.0.1"
    port="$(compose --env-file "$HERE/.env" port sync 3002 | sed 's/.*://')"
  fi
  wait_healthy "http://$sync_host:$port/healthz"
  echo "COMMY_STACK_SYNC=ws://$sync_host:$port/sync" > "$ENV_OUT"
  echo "scripted clients use ws://$sync_host:$port/sync"
}

logs() {
  compose --env-file "$HERE/.env" ps -a || true
  compose --env-file "$HERE/.env" logs --tail 80 || true
}

down() {
  local container
  container="$(own_container || true)"
  [ -z "$container" ] || docker network disconnect "${STACK}_edge" "$container" >/dev/null 2>&1 || true
  [ -f "$HERE/.env" ] || write_env
  compose --env-file "$HERE/.env" down -v --remove-orphans >/dev/null 2>&1 || true
  docker volume rm "${STACK}_db_roles_script" >/dev/null 2>&1 || true
  rm -f "$HERE/.env"
}

case "${1:-}" in
  up) up ;;
  logs) logs ;;
  down) down ;;
  *) echo "usage: stack.sh up|logs|down"; exit 2 ;;
esac
