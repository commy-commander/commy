#!/bin/sh

here="$(cd "$(dirname "$0")" && pwd)"
FAKE="$(mktemp -d)"
BIN="$FAKE/bin"
mkdir -p "$BIN" "$FAKE/stack" "$FAKE/volumes/crewdata" "$FAKE/tmp"
failures=0

cat >"$BIN/docker" <<EOF
#!/bin/sh
echo "docker \$*" >>"$FAKE/calls"
case "\$1 \$2" in
"ps -q") echo pg123 ;;
"volume inspect") case "\$5" in *_crewdata) echo "$FAKE/volumes/crewdata" ;; *) exit 1 ;; esac ;;
"exec pg123") case "\$3 \$4" in *pg_dump*) echo DUMP ;; *) cat >/dev/null ;; esac ;;
"exec -i") cat >/dev/null; [ ! -f "$FAKE/bad_dump" ] ;;
esac
EOF
cat >"$BIN/restic" <<EOF
#!/bin/sh
echo "restic \$*" >>"$FAKE/calls"
[ "\$1" != cat ] || [ -f "$FAKE/repo_exists" ]
EOF
chmod +x "$BIN/docker" "$BIN/restic"

write_env() {
	cat >"$FAKE/env" <<EOF
RESTIC_REPOSITORY=s3:https://example.r2.cloudflarestorage.com/backups
RESTIC_PASSWORD=pw
AWS_ACCESS_KEY_ID=id
AWS_SECRET_ACCESS_KEY=secret
BACKUP_PROJECT=commy-prod
BACKUP_STACK_DIR=$FAKE/stack
$1
EOF
}

reset() {
	: >"$FAKE/calls"
	rm -f "$FAKE/repo_exists" "$FAKE/bad_dump"
	write_env "${1:-}"
}

backup() { PATH="$BIN:$PATH" BACKUP_ENV="$FAKE/env" TMPDIR="$FAKE/tmp" sh "$here/commy-backup.sh" run >"$FAKE/out" 2>&1; }

check() {
	if [ "$2" = "$3" ]; then
		echo "ok   - $1"
	else
		echo "FAIL - $1: expected [$3] got [$2]"
		failures=$((failures + 1))
	fi
}

called() { grep -c -- "$1" "$FAKE/calls" | tr -d ' '; }

reset
touch "$FAKE/repo_exists"
backup
check "a backup run succeeds" "$?" 0
check "both databases are dumped" "$(called 'pg_dump -U commy -Fc')" 2
check "roles are dumped" "$(called 'pg_dumpall -U commy --globals-only')" 1
check "an existing repository is not created again" "$(called 'restic init')" 0
check "the stack folder is backed up" "$(grep 'restic backup' "$FAKE/calls" | grep -c " $FAKE/stack\( \|$\)")" 1
check "an existing volume is backed up" "$(grep 'restic backup' "$FAKE/calls" | grep -c "$FAKE/volumes/crewdata")" 1
check "a missing volume is skipped out loud" "$(grep -c 'commy-prod_redisdata does not exist' "$FAKE/out")" 1
check "old snapshots are pruned by the retention rule" "$(called 'forget --quiet --host commy-prod --tag nightly --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune')" 1
check "dumps are cleaned up after the run" "$(find "$FAKE/tmp" -mindepth 1 | wc -l | tr -d ' ')" 0

reset
backup
check "a missing repository is created" "$(called 'restic init')" 1

reset
touch "$FAKE/repo_exists" "$FAKE/bad_dump"
backup
check "an unreadable dump fails the run" "$?" 1
check "nothing is uploaded after a bad dump" "$(called 'restic backup')" 0

reset
sed -i '/RESTIC_PASSWORD/d' "$FAKE/env"
backup
check "a missing password fails the run" "$?" 1
check "the failure names the missing setting" "$(grep -c 'RESTIC_PASSWORD is not set' "$FAKE/out")" 1

reset "BACKUP_DATABASES=commy_auth"
touch "$FAKE/repo_exists"
backup
check "the database list can be narrowed" "$(called 'pg_dump -U commy -Fc')" 1

rm -rf "${FAKE:?}"
[ "$failures" -eq 0 ] || exit 1
