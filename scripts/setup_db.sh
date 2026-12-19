#!/usr/bin/env bash
# Apply migrations manually via psql.
#
# Prefer `lumenqraph-indexer migrate` (or `make migrate`): it records each
# migration in _sqlx_migrations, which every service checks at startup. This
# script does NOT record them, so the API, webhooks and MCP server will refuse
# to start against a database set up only with it. Keep it for inspecting or
# hand-applying SQL.
#
# Each migration file is applied inside a single transaction (-1) and the
# script stops on the first error. Duplicate numeric version prefixes abort
# the script before anything is applied.
#
# Usage: DATABASE_URL=... ./scripts/setup_db.sh [--i-know]
set -euo pipefail
: "${DATABASE_URL:?set DATABASE_URL}"

I_KNOW=0
for arg in "$@"; do
  case "$arg" in
    --i-know) I_KNOW=1 ;;
    *)
      echo "unknown argument: $arg" >&2
      echo "usage: DATABASE_URL=... $0 [--i-know]" >&2
      exit 2
      ;;
  esac
done

DIR="$(cd "$(dirname "$0")/../migrations" && pwd)"

shopt -s nullglob
files=("$DIR"/*.sql)
shopt -u nullglob

if [ "${#files[@]}" -eq 0 ]; then
  echo "no migration files found in $DIR" >&2
  exit 1
fi

# Extract numeric version prefixes and abort on duplicates.
declare -A seen=()
duplicates=0
for f in "${files[@]}"; do
  base="$(basename "$f")"
  prefix="${base%%_*}"
  if ! [[ "$prefix" =~ ^[0-9]+$ ]]; then
    echo "error: migration '$base' does not start with a numeric version prefix" >&2
    exit 1
  fi
  if [ -n "${seen[$prefix]:-}" ]; then
    if [ "${seen[$prefix]}" != "__dup__" ]; then
      echo "error: duplicate migration version prefix '$prefix':" >&2
      echo "  ${seen[$prefix]}" >&2
      seen[$prefix]="__dup__"
    fi
    echo "  $base" >&2
    duplicates=1
  else
    seen[$prefix]="$base"
  fi
done

if [ "$duplicates" -ne 0 ]; then
  echo "aborting: resolve duplicate version prefixes before applying migrations" >&2
  exit 1
fi

# Warn about gaps in the version sequence (informational only).
versions=()
for prefix in "${!seen[@]}"; do
  versions+=("$((10#$prefix))")
done
IFS=$'\n' sorted=($(printf '%s\n' "${versions[@]}" | sort -n))
unset IFS
prev=""
for v in "${sorted[@]}"; do
  if [ -n "$prev" ] && [ "$v" -gt $((prev + 1)) ]; then
    for missing in $(seq $((prev + 1)) $((v - 1))); do
      printf 'warning: no migration file for version %04d\n' "$missing" >&2
    done
  fi
  prev="$v"
done

for f in "${files[@]}"; do
  echo "applying $(basename "$f")"
  psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -1 -f "$f"
done

cat >&2 <<'EOF'

********************************************************************************
WARNING: migrations were applied manually and are NOT recorded in
_sqlx_migrations. The API, webhooks and MCP server will refuse to start against
this database. Use `lumenqraph-indexer migrate` (or `make migrate`) instead.
********************************************************************************
EOF

if [ "$I_KNOW" -ne 1 ]; then
  echo "exiting non-zero; re-run with --i-know to accept this state" >&2
  exit 1
fi

echo "done"