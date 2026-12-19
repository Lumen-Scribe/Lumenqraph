#!/usr/bin/env bash
# One-shot historical catch-up from a start ledger to the current tip.
#
# Usage: ./scripts/backfill.sh [--docker] [--rpc-timeout <secs>] <start_ledger>
#        ./scripts/backfill.sh [--docker] [--rpc-timeout <secs>] recover-gaps
#        ./scripts/backfill.sh [--docker] [--rpc-timeout <secs>] deep-backfill <start_ledger>
#
# The subcommand defaults to `backfill` when the first positional argument is a
# ledger number. The installed `lumenqraph-indexer` binary is used when it is on
# PATH (e.g. inside the runtime Docker image); otherwise the script falls back
# to `cargo run -p lumenqraph-indexer --release --`. Pass --docker to run the
# command inside the compose `indexer` service instead.
#
# Note: bounded by RPC retention (~7 days); older ledgers are clamped.
#
# Concurrency: `backfill` is a maintenance command and does NOT take the live
# indexer's leader advisory lock. It can run alongside a live poller without
# blocking; its writes are idempotent (ON CONFLICT DO NOTHING) and it never
# moves indexer_cursor.last_processed_ledger backwards. See
# docs/DEEP_BACKFILL.md → "Concurrency model".
#
# RPC_TIMEOUT_SECS defaults to 30s, which is fine for the public SDF RPC. Slow
# archive or paid RPC endpoints used for deep historical backfills often need
# more headroom — 120s is a good starting point. A timeout aborts the whole
# batch and the retry uses the same value, so an RPC that is consistently slow
# never completes until the timeout is raised. Override it with --rpc-timeout,
# or by exporting RPC_TIMEOUT_SECS / setting it in .env.
# See docs/DEEP_BACKFILL.md → "Archive RPC timeouts".
set -euo pipefail

usage() {
  echo "usage: backfill.sh [--docker] [--rpc-timeout <secs>] <start_ledger>"
  echo "       backfill.sh [--docker] [--rpc-timeout <secs>] recover-gaps"
  echo "       backfill.sh [--docker] [--rpc-timeout <secs>] deep-backfill <start_ledger>"
}

DOCKER=0
SUBCOMMAND=""
ARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    --docker)
      DOCKER=1
      shift
      ;;
    --rpc-timeout)
      export RPC_TIMEOUT_SECS="${2:?--rpc-timeout needs a value in seconds}"
      shift 2
      ;;
    --rpc-timeout=*)
      export RPC_TIMEOUT_SECS="${1#*=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    --)
      shift
      ;;
    backfill|recover-gaps|deep-backfill)
      if [ -n "$SUBCOMMAND" ]; then
        echo "backfill.sh: unexpected argument '$1'" >&2
        usage >&2
        exit 2
      fi
      SUBCOMMAND="$1"
      shift
      ;;
    *)
      if [ -n "$SUBCOMMAND" ] && [ "$SUBCOMMAND" != "backfill" ] && [ "$SUBCOMMAND" != "deep-backfill" ]; then
        echo "backfill.sh: unexpected argument '$1'" >&2
        usage >&2
        exit 2
      fi
      if [ -n "$SUBCOMMAND" ] && [ ${#ARGS[@]} -gt 0 ]; then
        echo "backfill.sh: unexpected argument '$1'" >&2
        usage >&2
        exit 2
      fi
      ARGS+=("$1")
      shift
      ;;
  esac
done

if [ -z "$SUBCOMMAND" ]; then
  SUBCOMMAND="backfill"
fi

case "$SUBCOMMAND" in
  backfill|deep-backfill)
    if [ ${#ARGS[@]} -ne 1 ]; then
      echo "backfill.sh: $SUBCOMMAND needs exactly one <start_ledger>" >&2
      usage >&2
      exit 2
    fi
    ;;
  recover-gaps)
    if [ ${#ARGS[@]} -ne 0 ]; then
      echo "backfill.sh: recover-gaps takes no positional arguments" >&2
      usage >&2
      exit 2
    fi
    ;;
esac

if [ "$DOCKER" -eq 1 ]; then
  exec docker compose run --rm indexer lumenqraph-indexer "$SUBCOMMAND" "${ARGS[@]}"
elif command -v lumenqraph-indexer >/dev/null 2>&1; then
  exec lumenqraph-indexer "$SUBCOMMAND" "${ARGS[@]}"
else
  exec cargo run -p lumenqraph-indexer --release -- "$SUBCOMMAND" "${ARGS[@]}"
fi
