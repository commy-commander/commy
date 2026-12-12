#!/bin/sh
set -eu

HERE="$(cd "$(dirname "$0")" && pwd)"

fail() {
	echo "db-roles: $*" >&2
	exit 1
}

password_for() {
	name="$1"
	eval "value=\${$name:-}"
	[ -n "$value" ] || fail "set $name in .env"
	printf '%s' "$value"
}

give_its_roles() {
	database="$1"
	printf '%s' "$database" | grep -Eqx '[a-z_][a-z0-9_]{0,40}' || fail "unusable database name $database"
	prefix="$(printf '%s' "$database" | tr '[:lower:]' '[:upper:]')"
	OWNER_PASSWORD="$(password_for "${prefix}_OWNER_PASSWORD")"
	APP_PASSWORD="$(password_for "${prefix}_APP_PASSWORD")"
	export OWNER_PASSWORD APP_PASSWORD
	psql -X -q -v ON_ERROR_STOP=1 -d postgres \
		-v database="$database" -v owner="${database}_owner" -v app="${database}_app" \
		-f "$HERE/db-roles.sql"
	echo "db-roles: $database is owned by ${database}_owner and used by ${database}_app"
}

[ "$#" -gt 0 ] || fail "usage: db-roles.sh <database>..."
for database in "$@"; do
	give_its_roles "$database"
done
