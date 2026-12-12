#!/bin/sh

set -eu

BACKUP_ENV="${BACKUP_ENV:-/etc/commy-backup.env}"
BACKUP_BIN="${BACKUP_BIN:-/usr/local/sbin/commy-backup}"
SYSTEMD_DIR="${SYSTEMD_DIR:-/etc/systemd/system}"
KEEP_FLAGS="--keep-daily 7 --keep-weekly 4 --keep-monthly 6"
POSTGRES_IMAGE="${POSTGRES_IMAGE:-postgres:16-alpine}"

say() { echo "commy-backup: $*"; }
fail() {
	say "$*" >&2
	exit 1
}

load_env() {
	[ -r "$BACKUP_ENV" ] || fail "cannot read $BACKUP_ENV"
	set -a
	# shellcheck disable=SC1090
	. "$BACKUP_ENV"
	set +a
	for name in RESTIC_REPOSITORY RESTIC_PASSWORD AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY BACKUP_PROJECT BACKUP_STACK_DIR; do
		eval "value=\${$name:-}"
		[ -n "$value" ] || fail "$name is not set in $BACKUP_ENV"
	done
	export AWS_DEFAULT_REGION="${AWS_DEFAULT_REGION:-auto}"
	BACKUP_DATABASES="${BACKUP_DATABASES:-commy_auth commy_sync}"
	BACKUP_VOLUMES="${BACKUP_VOLUMES:-crewdata redisdata relay_meter_data}"
	BACKUP_HOST="${BACKUP_HOST:-$BACKUP_PROJECT}"
}

service_container() {
	docker ps -q \
		--filter "label=com.docker.compose.project=$BACKUP_PROJECT" \
		--filter "label=com.docker.compose.service=$1" | head -n 1
}

volume_path() {
	docker volume inspect -f '{{.Mountpoint}}' "${BACKUP_PROJECT}_$1" 2>/dev/null || true
}

dump_databases() {
	postgres="$(service_container postgres)"
	[ -n "$postgres" ] || fail "no running postgres container in compose project $BACKUP_PROJECT"
	docker exec "$postgres" pg_dumpall -U commy --globals-only >"$1/globals.sql"
	for db in $BACKUP_DATABASES; do
		docker exec "$postgres" pg_dump -U commy -Fc "$db" >"$1/$db.dump"
		docker exec -i "$postgres" pg_restore --list <"$1/$db.dump" >/dev/null || fail "$db.dump is not a readable dump"
		say "dumped $db ($(wc -c <"$1/$db.dump" | tr -d ' ') bytes)"
	done
}

volume_paths() {
	for volume in $BACKUP_VOLUMES; do
		path="$(volume_path "$volume")"
		if [ -n "$path" ] && [ -d "$path" ]; then
			echo "$path"
		else
			say "volume ${BACKUP_PROJECT}_$volume does not exist, skipped" >&2
		fi
	done
}

ensure_repository() {
	restic cat config >/dev/null 2>&1 && return 0
	say "no restic repository at $RESTIC_REPOSITORY yet, creating it"
	restic init
}

run_backup() {
	load_env
	ensure_repository
	work="$(mktemp -d "${TMPDIR:-/var/tmp}/commy-backup.XXXXXX")"
	trap 'rm -rf "$work"' EXIT
	chmod 700 "$work"
	dump_databases "$work"
	# shellcheck disable=SC2046
	restic backup --quiet --host "$BACKUP_HOST" --tag nightly --exclude "$BACKUP_STACK_DIR/.git" \
		"$work" "$BACKUP_STACK_DIR" $(volume_paths)
	# shellcheck disable=SC2086
	restic forget --quiet --host "$BACKUP_HOST" --tag nightly $KEEP_FLAGS --prune
	if [ "$(date -u +%u)" = 7 ]; then
		restic check --read-data-subset=5%
	fi
	say "backup done"
	restic snapshots --host "$BACKUP_HOST" --latest 1 --compact
}

restore_test() {
	load_env
	target="$(mktemp -d "${TMPDIR:-/var/tmp}/commy-restore.XXXXXX")"
	name="commy-restore-test-$$"
	trap 'docker rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$target"' EXIT
	restic restore latest --host "$BACKUP_HOST" --target "$target" >/dev/null
	dumps="$(find "$target" -name '*.dump' | sort)"
	[ -n "$dumps" ] || fail "the latest snapshot holds no database dumps"
	docker run -d --rm --name "$name" --network none --memory 512m -e POSTGRES_PASSWORD=restore-test -e POSTGRES_USER=commy "$POSTGRES_IMAGE" >/dev/null
	tries=0
	until docker exec "$name" pg_isready -U commy >/dev/null 2>&1; do
		tries=$((tries + 1))
		[ "$tries" -lt 60 ] || fail "the throwaway postgres did not start"
		sleep 1
	done
	sleep 2
	for dump in $dumps; do
		db="$(basename "$dump" .dump)"
		docker exec "$name" createdb -U commy "$db"
		docker exec -i "$name" pg_restore -U commy --no-owner --no-privileges -d "$db" <"$dump"
		docker exec "$name" psql -U commy -d "$db" -qc 'ANALYZE' >/dev/null
		tables="$(docker exec "$name" psql -U commy -d "$db" -tAc "select count(*) from pg_stat_user_tables")"
		rows="$(docker exec "$name" psql -U commy -d "$db" -tAc "select coalesce(sum(n_live_tup), 0) from pg_stat_user_tables")"
		[ "$tables" -gt 0 ] || fail "$db restored with no tables"
		say "restored $db: $tables tables, $rows rows"
	done
	for volume in $BACKUP_VOLUMES; do
		path="$(volume_path "$volume")"
		[ -n "$path" ] || continue
		restored="$(find "$target$path" -type f 2>/dev/null | wc -l | tr -d ' ')"
		say "restored volume $volume: $restored files"
	done
	[ -f "$target$BACKUP_STACK_DIR/.env" ] || fail "the latest snapshot has no $BACKUP_STACK_DIR/.env"
	say "restored $BACKUP_STACK_DIR/.env"
}

service_unit() {
	cat <<EOF
[Unit]
Description=Nightly encrypted backup of the Commy databases and data to R2
Wants=network-online.target docker.service
After=network-online.target docker.service

[Service]
Type=oneshot
ExecStart=$BACKUP_BIN run
CacheDirectory=commy-backup
Environment=RESTIC_CACHE_DIR=/var/cache/commy-backup
Nice=10
IOSchedulingClass=idle
EOF
}

timer_unit() {
	cat <<EOF
[Unit]
Description=Run the Commy backup every night

[Timer]
OnCalendar=*-*-* ${BACKUP_TIME:-11:00}:00 UTC
RandomizedDelaySec=10m
Persistent=true

[Install]
WantedBy=timers.target
EOF
}

install_backup() {
	command -v restic >/dev/null || {
		DEBIAN_FRONTEND=noninteractive apt-get update -qq
		DEBIAN_FRONTEND=noninteractive apt-get install -y -qq restic
	}
	[ -f "$BACKUP_ENV" ] || fail "write $BACKUP_ENV first"
	chmod 600 "$BACKUP_ENV"
	install -m 0755 "$0" "$BACKUP_BIN"
	service_unit >"$SYSTEMD_DIR/commy-backup.service"
	timer_unit >"$SYSTEMD_DIR/commy-backup.timer"
	systemctl daemon-reload
	systemctl enable --now commy-backup.timer
	say "installed; next run: $(systemctl show -p NextElapseUSecRealtime --value commy-backup.timer)"
}

if [ -z "${COMMY_BACKUP_LIB:-}" ]; then
	case "${1:-run}" in
	run) run_backup ;;
	restore-test) restore_test ;;
	install) install_backup ;;
	*) fail "usage: $0 [run | restore-test | install]" ;;
	esac
fi
