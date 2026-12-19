#!/usr/bin/env bash
# Populate a realistic demo dataset for local exploration without a live RPC.
#
# Usage:
#   DATABASE_URL=... ./scripts/seed.sh
#
# Override the base ledger (defaults to the current tip reported by the
# configured RPC, or a documented fallback constant when the RPC is
# unreachable) so that /health reports a zero lag_ledgers value:
#   SEED_LEDGER=55000000 DATABASE_URL=... ./scripts/seed.sh
set -euo pipefail

: "${DATABASE_URL:=postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph}"
: "${STELLAR_RPC_URL:=https://soroban-testnet.stellar.org}"

# Fallback tip used when the RPC is unreachable.  This is a fixed, documented
# constant rather than a time-based estimate: mainnet close times have varied
# and the sequence has not advanced at exactly 5 s per ledger since genesis.
FALLBACK_SEED_LEDGER=55000000

# ---------------------------------------------------------------------------
# Determine SEED_LEDGER.
#
# If SEED_LEDGER is provided by the caller it is used as-is (and validated
# below).  Otherwise we ask the configured RPC for the real tip via
# getLatestLedger, falling back to FALLBACK_SEED_LEDGER when unreachable.
# ---------------------------------------------------------------------------
if [[ -z "${SEED_LEDGER:-}" ]]; then
  SEED_LEDGER=""
  if command -v curl >/dev/null 2>&1; then
    RPC_RESPONSE=$(curl -sS --max-time 5 -X POST "$STELLAR_RPC_URL" \
      -H 'Content-Type: application/json' \
      -d '{"jsonrpc":"2.0","id":1,"method":"getLatestLedger","params":[]}' \
      2>/dev/null || true)
    if [[ -n "$RPC_RESPONSE" ]]; then
      SEED_LEDGER=$(printf '%s' "$RPC_RESPONSE" \
        | sed -n 's/.*"sequence"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p' \
        | head -n 1)
    fi
  fi
  if [[ -z "$SEED_LEDGER" ]]; then
    echo "Could not fetch tip from ${STELLAR_RPC_URL}; using fallback ${FALLBACK_SEED_LEDGER}." >&2
    SEED_LEDGER="$FALLBACK_SEED_LEDGER"
  fi
fi

# Reject non-numeric values before any SQL runs.
if [[ ! "$SEED_LEDGER" =~ ^[0-9]+$ ]]; then
  echo "Error: SEED_LEDGER must be a non-negative integer (got '${SEED_LEDGER}')." >&2
  exit 1
fi

echo "Using SEED_LEDGER=${SEED_LEDGER}"
echo "Applying seed data to ${DATABASE_URL}..."

# Pass the ledger value into PostgreSQL as a session-level GUC so that
# seed.sql can read it via current_setting('seed.ledger', true).  The value is
# passed as a psql variable and quoted, never interpolated into SQL text.
psql "$DATABASE_URL" \
  -v ON_ERROR_STOP=1 \
  -v ledger="$SEED_LEDGER" \
  -c "SET seed.ledger = :'ledger';" \
  -f "$(dirname "$0")/seed.sql"

# ---------------------------------------------------------------------------
# Advance the indexer cursor to the tip ledger and record the same value as
# chain_tip_ledger so the /health endpoint reports zero lag after seeding.
# ---------------------------------------------------------------------------
echo "Setting indexer_cursor and chain_tip_ledger to ledger ${SEED_LEDGER}..."
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -v ledger="$SEED_LEDGER" <<'SQL'
INSERT INTO indexer_cursor (id, last_processed_ledger, updated_at)
VALUES (1, :'ledger'::bigint, NOW())
ON CONFLICT (id) DO UPDATE
    SET last_processed_ledger = :'ledger'::bigint,
        updated_at             = NOW();

INSERT INTO chain_tip_ledger (id, tip_ledger, updated_at)
VALUES (1, :'ledger'::bigint, NOW())
ON CONFLICT (id) DO UPDATE
    SET tip_ledger = :'ledger'::bigint,
        updated_at = NOW();
SQL

echo "Done! The explorer and API should now show meaningful data."
echo "Seed ledger: ${SEED_LEDGER}  (lag_ledgers in /health should be zero)"
