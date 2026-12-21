#!/usr/bin/env bash
# Run the indexer and the API together in ONE container.
#
# Lumenqraph normally runs these as separate services (see docker-compose.full.yml
# and fly.toml), which is what you want when you can scale them independently.
# This script exists for hosts that give you a single always-on process — notably
# Render's free tier, which has no background-worker type. See docs/DEPLOYMENT.md.
#
# Both processes share one DB pool budget and one CPU here, so this trades
# isolation for fitting in a free slot. If either process exits, the container
# exits, and the platform restarts the pair — never leave the API up serving a
# silently frozen index, which would look healthy while going stale.
#
# Optionally runs a SECOND indexer+API pair against another network in the same
# container: set TESTNET_DATABASE_URL (plus TESTNET_CONTRACT_IDS etc.) and the
# testnet pair starts on an internal port, with the public API reverse-proxying
# it under /testnet (INSTANCE_MOUNTS). One container, one URL, two networks.

# NOTE: `-e` is deliberately NOT set here. This script supervises background
# children (indexers + APIs) and must keep running while they are alive; with
# `-e`, any non-zero status from a backgrounded command or a `wait` would abort
# the whole container. Instead:
#   * the migration steps below are checked explicitly (`if ! ...; then exit 1`),
#   * child processes are supervised via `wait -n`, whose status becomes the
#     container's exit status (see the end of this file).
# The error behaviour is covered by `--self-test` (see below) and CI.
set -uo pipefail

# ---- Self-test mode ----------------------------------------------------------
# `run-all-in-one.sh --self-test` verifies the documented error behaviour: a
# failing first step (migrations) must abort startup with a non-zero exit and
# the abort message, without starting any long-running process.
if [[ "${1:-}" == "--self-test" ]]; then
  tmpdir="$(mktemp -d)"
  trap 'rm -rf "${tmpdir}"' EXIT

  # Stub binaries: `migrate` fails, everything else would hang if reached.
  cat >"${tmpdir}/lumenqraph-indexer" <<'STUB'
#!/usr/bin/env bash
if [[ "${1:-}" == "migrate" ]]; then
  echo "stub: migrate failing on purpose" >&2
  exit 7
fi
echo "stub: indexer should not have been started" >&2
exit 99
STUB
  cat >"${tmpdir}/lumenqraph-api" <<'STUB'
#!/usr/bin/env bash
echo "stub: api should not have been started" >&2
exit 99
STUB
  chmod +x "${tmpdir}/lumenqraph-indexer" "${tmpdir}/lumenqraph-api"

  output="$(PATH="${tmpdir}:${PATH}" bash "$0" 2>&1)"
  status=$?

  if [[ "${status}" -eq 0 ]]; then
    echo "self-test FAILED: expected non-zero exit when migrations fail, got 0" >&2
    echo "${output}" >&2
    exit 1
  fi
  if [[ "${output}" != *"migrations FAILED — aborting startup"* ]]; then
    echo "self-test FAILED: abort message not printed" >&2
    echo "${output}" >&2
    exit 1
  fi
  if [[ "${output}" == *"should not have been started"* ]]; then
    echo "self-test FAILED: a service was started despite failed migrations" >&2
    echo "${output}" >&2
    exit 1
  fi
  echo "self-test OK: failing migration aborts startup (exit ${status})" >&2
  exit 0
fi

# Render (and most PaaS) inject the port to listen on as $PORT; the API reads
# $API_BIND_ADDR. Bridge them, without overriding an explicit setting.
if [[ -n "${PORT:-}" && -z "${API_BIND_ADDR:-}" ]]; then
  export API_BIND_ADDR="0.0.0.0:${PORT}"
fi

# ---- Run migrations FIRST ---------------------------------------------------
# Migrations are an explicit prerequisite: the API verifies the schema at
# startup and refuses to run against an unmigrated database, so apply them
# before starting anything. If this step fails the whole container exits
# immediately rather than starting a partially-configured stack.
echo "run-all-in-one: running database migrations…" >&2
if ! lumenqraph-indexer migrate; then
  echo "run-all-in-one: migrations FAILED — aborting startup" >&2
  exit 1
fi
echo "run-all-in-one: migrations complete" >&2

# Run migrations for the optional testnet database as well, before any of its
# services start.
if [[ -n "${TESTNET_DATABASE_URL:-}" ]]; then
  echo "run-all-in-one: running testnet database migrations…" >&2
  if ! DATABASE_URL="${TESTNET_DATABASE_URL}" lumenqraph-indexer migrate; then
    echo "run-all-in-one: testnet migrations FAILED — aborting startup" >&2
    exit 1
  fi
  echo "run-all-in-one: testnet migrations complete" >&2
fi

# Migrations have already been applied above; the indexers only verify them.

pids=()

# ---- Optional testnet pair (must start before the public API so it can be
# told about the mount) -------------------------------------------------------
if [[ -n "${TESTNET_DATABASE_URL:-}" ]]; then
  testnet_port="${TESTNET_API_PORT:-8081}"
  echo "run-all-in-one: starting testnet pair (internal port ${testnet_port})" >&2

  # START_LEDGER=0 (start at the tip): a ledger number configured for the
  # primary network would be meaningless on this one.
  DATABASE_URL="${TESTNET_DATABASE_URL}" \
  RPC_URL="${TESTNET_RPC_URL:-https://soroban-testnet.stellar.org}" \
  CONTRACT_IDS="${TESTNET_CONTRACT_IDS:-}" \
  RETENTION_LEDGERS="${TESTNET_RETENTION_LEDGERS:-${RETENTION_LEDGERS:-0}}" \
  START_LEDGER=0 \
  INDEXER_HTTP_BIND_ADDR="127.0.0.1:${TESTNET_INDEXER_HTTP_PORT:-9092}" \
    lumenqraph-indexer &
  pids+=($!)

  # No explorer on the inner API: the outer one serves the UI for both.
  DATABASE_URL="${TESTNET_DATABASE_URL}" \
  RPC_URL="${TESTNET_RPC_URL:-https://soroban-testnet.stellar.org}" \
  API_BIND_ADDR="127.0.0.1:${testnet_port}" \
  EXPLORER_DIR="/nonexistent" \
    lumenqraph-api &
  pids+=($!)

  export INSTANCE_MOUNTS="${INSTANCE_MOUNTS:-testnet=http://127.0.0.1:${testnet_port}}"
fi

# ---- Primary pair ------------------------------------------------------------
lumenqraph-indexer &
pids+=($!)
lumenqraph-api &
pids+=($!)

shutdown() {
  trap - TERM INT
  # All handle SIGTERM and stop cleanly (the indexers commit their cursors first).
  kill -TERM "${pids[@]}" 2>/dev/null || true
  wait
}
trap shutdown TERM INT

# Wake on whichever process exits first; its status becomes the container's.
wait -n
status=$?
echo "run-all-in-one: a process exited (status ${status}); stopping the container" >&2
kill -TERM "${pids[@]}" 2>/dev/null || true
wait
exit "${status}"
