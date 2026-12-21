# Upgrading Lumenqraph

This guide documents every breaking change, required migration step, new or
renamed environment variable, and any manual action needed when upgrading from
one Lumenqraph release to another.

**Always read this file before upgrading a running deployment.**

Migrations are applied by an explicit step, `lumenqraph-indexer migrate`, which
the bundled compose, Fly and Render configs run before the services start. In
most cases the upgrade procedure is:

1. Read the relevant section below.
2. Set any new required environment variables before restarting.
3. Run `lumenqraph-indexer migrate` with the new image (automatic with the
   bundled configs).
4. Deploy the new binaries. Each service verifies the schema at startup and
   refuses to start if migrations are missing.

For a full deployment reference see [docs/DEPLOYMENT.md](DEPLOYMENT.md).

---

## Table of Contents

- [Unreleased → next release](#unreleased--next-release)
- [Fresh install / v0.1.0 (initial release)](#fresh-install--v010-initial-release)
- [General notes](#general-notes)

---

## Unreleased → next release

> These changes are on `main` and will ship in the next versioned release.
> If you are tracking `main` directly, apply them now.

### Breaking changes

#### 1. Webhook secrets are now encrypted at rest — `WEBHOOK_ENCRYPTION_KEY` required

Migration `0017_webhook_enhancements.sql` introduced a `pgcrypto`-encrypted
`encrypted_secret` column on `webhook_subscriptions`. Migration
`0020_webhook_secret_encryption_backfill.sql` backfills it and replaces the
plaintext `secret` column value with the placeholder `[encrypted]`.

The backfill migration reads the key from the Postgres session setting
`app.webhook_encryption_key`, which the webhooks service sets at startup from
the `WEBHOOK_ENCRYPTION_KEY` environment variable. **If this variable is not
set before the indexer runs migrations, the backfill will silently skip
existing rows and they will be undeliverable until re-created.** The API and
webhooks service also require the same non-empty key at startup and now fail
fast when it is missing.

**Action required — before deploying:**

```bash
# Generate a 256-bit key and record it somewhere safe (password manager, secret store)
openssl rand -hex 32
```

Then set it in your environment:

```bash
# Fly.io
fly secrets set WEBHOOK_ENCRYPTION_KEY="<64-char hex string>"

# Docker / local
export WEBHOOK_ENCRYPTION_KEY="<64-char hex string>"

# render.yaml — set the value via the Render dashboard when prompted (sync: false)
```

> [!IMPORTANT]
> The default value in older `.env` files (`"default-key-for-testing"` or
> `"change-this-to-a-secure-random-key-in-production"`) is **not secure**.
> Do not use it in production. Any deployment that does not set this variable
> keeps webhook payloads unencrypted on disk.

Once running, verify the backfill succeeded:

```sql
SELECT COUNT(*) FROM webhook_subscriptions WHERE encrypted_secret IS NULL AND secret != '[encrypted]';
-- Should return 0
```

If any rows remain un-migrated, the webhooks service will log a warning and
skip delivery for those subscriptions. Re-create them via `POST /webhooks` to
generate a fresh encrypted secret.

---

#### 2. `token_transfers.kind` column added — API response shape change

Migration `0015_sep41_balance_deltas.sql` adds a `kind` column to
`token_transfers` (values: `transfer` | `mint` | `burn` | `clawback`).

**API change:** `GET /contracts/:id/transfers` now includes a `kind` field on
every row. Existing rows default to `"transfer"`. If your client reads
transfer payloads by index (rather than by key name), update it to account for
the new field.

No manual database action is required — the `DEFAULT 'transfer'` backfill runs
inside the migration.

---

#### 3. Webhook delivery table schema change — `upgrade` subscriptions

Migration `0008_spec_versions.sql` makes `webhook_deliveries.event_id`
nullable and adds an `upgrade_id` column, so deliveries can target either an
event or a contract-spec upgrade. A `CHECK` constraint enforces exactly one is
set.

**This is a schema change on a table the webhooks service writes to
continuously.** For zero-downtime upgrades, stop the webhooks service before
deploying; it will resume correctly after migration.

No env var change is required for existing `event`-kind subscriptions — the
`kind` column defaults to `'event'` for all existing rows.

---

#### 4. GraphQL introspection and GraphiQL are **off** by default in production

The API now defaults `GRAPHQL_INTROSPECTION_ENABLED=false`. If you relied on
the GraphiQL IDE at `GET /graphql` in a non-development environment, set this
explicitly:

```bash
GRAPHQL_INTROSPECTION_ENABLED=true  # development / staging only
```

---

#### 5. CORS is now **same-origin only** by default

`CORS_ALLOWED_ORIGINS` is unset by default, meaning no `Access-Control-*`
headers are added. Previously, CORS was permissive (`*`) by default.

If your frontend is on a different origin from the API, set this explicitly:

```bash
CORS_ALLOWED_ORIGINS=https://yourdapp.com,https://app.yourdapp.com
# or, for development only:
CORS_ALLOWED_ORIGINS=*
```

#### 6. Indexer `/health` now answers **503 while degraded** (#756)

The indexer's own `/health` endpoint (on `INDEXER_HTTP_BIND_ADDR`) previously
always answered `200 OK` and only put `"status": "degraded"` in the JSON body,
so Docker `HEALTHCHECK`, Kubernetes probes and Fly checks could never detect a
stuck indexer. It now answers `503 Service Unavailable` when the cursor has not
advanced for `HEALTH_MAX_STALE_SECS`, when the ledger lag reaches
`HEALTH_MAX_LAG_LEDGERS`, when pending webhook deliveries reach
`HEALTH_MAX_PENDING_DELIVERIES`, or when the database is unreachable. The JSON
body is unchanged (plus new `seconds_since_progress`, `pending_deliveries` and
`degraded_reasons` fields).

Freshness is measured from the new `indexer_cursor.progress_at` column (set only
by real progress writes), not from `updated_at`, which every error-counter write
bumps — so a poller whose every cycle fails is now correctly reported as stuck
(#757).

New endpoints on the same listener: `/livez` (always 200 while the process is
up — point pure liveness checks here) and `/readyz` (503 while degraded, always
strict). The `healthcheck` subcommand (`lumenqraph-indexer healthcheck`, already
referenced by `docker-compose.full.yml`) probes `/health` and exits non-zero on
503.

If an orchestrator must keep the old behaviour for `/health`, set
`INDEXER_HEALTH_STRICT=false` — but prefer fixing the probe to handle 503, since
503-on-degraded is what lets it restart a stuck indexer.

---

### New environment variables

All new variables have safe defaults and are **optional** unless marked
**Required**.

| Variable | Default | Notes |
| --- | --- | --- |
| `WEBHOOK_ENCRYPTION_KEY` | *(none)* | **Required for the API and webhooks service.** Generate with `openssl rand -hex 32`; both fail to start if missing or empty. See breaking change #1 above. |
| `CORS_ALLOWED_ORIGINS` | *(unset — same-origin)* | Comma-separated origins, `*`, or unset. See breaking change #5 above. |
| `GRAPHQL_MAX_DEPTH` | `12` | GraphQL query depth limit. Prevents deeply nested DoS queries. |
| `GRAPHQL_MAX_COMPLEXITY` | `1000` | GraphQL query complexity limit. |
| `GRAPHQL_INTROSPECTION_ENABLED` | `false` | Set `true` in dev/staging to enable GraphiQL IDE. See breaking change #4 above. |
| `TRUSTED_PROXY_HOPS` | `0` | Number of trusted reverse proxies. Set to `1` behind one trusted proxy. The deprecated `RATE_LIMIT_TRUST_XFF` alias maps `true`/`false` to `1`/`0` only when this variable is unset. |
| `RATE_LIMIT_BACKEND` | `memory` | `memory` (per-instance) or `redis` (global across replicas). |
| `REDIS_URL` | *(none)* | Required when `RATE_LIMIT_BACKEND=redis`. |
| `RPC_ROUTE_RATE_LIMIT_PER_MIN` | `10` | Separate, tighter rate limit for `/call` and `/simulate` routes. |
| `RPC_REQUIRE_API_KEY` | `false` | Require auth on `/call` and `/simulate` even when `REQUIRE_API_KEY=false`. |
| `RPC_TIMEOUT_SECS` | `30` | HTTP timeout for all outbound RPC calls (indexer + API). |
| `READYZ_LAG_THRESHOLD` | `100` | Max ledger lag for `/readyz` to return `200`. |
| `READYZ_MAX_AGE_SECS` | `120` | Max cursor age (seconds) for `/readyz` to return `200`. |
| `HEALTH_MAX_LAG_LEDGERS` | `100` | Max ledger lag for the indexer's `/health`/`/readyz` to return `200`. |
| `HEALTH_MAX_STALE_SECS` | `120` | Max seconds since the cursor last advanced (`progress_at`) for the indexer's `/health`/`/readyz` to return `200` (#756, #757). |
| `HEALTH_MAX_PENDING_DELIVERIES` | `5000` | Pending webhook deliveries (queue depth) at which the indexer's `/health`/`/readyz` return `503`. |
| `INDEXER_HEALTH_STRICT` | `true` | When `false`, the indexer's `/health` keeps the legacy always-`200` behaviour; `/readyz` stays strict (#756). |
| `ENRICHMENT_WARN_THRESHOLD` | `0.5` | Warn if >N fraction of events fail enrichment in a poll cycle. `0.0` disables. |
| `SPEC_CACHE_MAX_ENTRIES` | `2000` | In-memory spec cache size. Reduce if memory is constrained. |
| `SPEC_VERSION_RETENTION` | `0` | Min interface versions to keep per contract when pruning. `0` = follow `RETENTION_LEDGERS`. |
| `KEY_TEMPLATES` | *(empty)* | JSON array of per-key indexing templates beyond the built-in balance tracker. |
| `BALANCE_KEY_SYMBOL` | `Balance` | Storage-key symbol for per-holder balance entries. |
| `BALANCE_KEY_DURABILITY` | `persistent` | Durability of balance entries (`persistent` or `temporary`). |
| `DATABASE_MAX_CONNECTIONS` | `10` | SQLx pool ceiling. Set per Postgres tier — see [Connection Pool Sizing](DEPLOYMENT.md#connection-pool-sizing). |
| `DATABASE_MIN_CONNECTIONS` | `1` | Connections kept warm at idle. |
| `DATABASE_ACQUIRE_TIMEOUT_SECS` | `30` | Fail a request rather than queue indefinitely. |
| `DATABASE_IDLE_TIMEOUT_SECS` | `600` | Reclaim idle connections after N seconds. |
| `MIGRATION_LOCK_TIMEOUT` | `5s` | Postgres `lock_timeout` applied by `lumenqraph-indexer migrate` (and the indexer's startup migration run). A migration that cannot take its table lock within this window fails fast instead of queueing behind long reads and stalling ingestion. Accepts a Postgres duration (`5s`, `500ms`, `1min`) or a bare number of milliseconds. |
| `MIGRATION_STATEMENT_TIMEOUT` | `0` | Postgres `statement_timeout` applied by the migration runner. `0` disables it (no limit); set e.g. `30min` to bound long index builds. |
=======

---

### Database migrations applied (0010–0021)

These run automatically on indexer startup. No manual SQL is required unless
noted.

| Migration | What it does |
| --- | --- |
| `0010_hot_query_indexes.sql` | Adds composite indexes for hot query paths (events, transfers, contract data). Index-only, safe to apply online. |
| `0011_observability_metrics.sql` | Adds enrichment and RPC observability counters to `indexer_cursor`. |
| `0012_amm_swaps.sql` | Creates `amm_swaps` table for materialized AMM swap events. |
| `0013_nft_events.sql` | Creates `nft_events` table for materialized NFT mint/transfer/burn events. |
| `0014_liquidity_events.sql` | Creates `liquidity_events` table for materialized AMM liquidity events. |
| `0015_sep41_balance_deltas.sql` | Adds `kind` column to `token_transfers` (see breaking change #2). |
| `0016_tx_hash_index.sql` | Adds index on `events.tx_hash` for `/transactions/:hash/events` queries. |
| `0017_spec_versions_ledger.sql` | Adds `observed_at_ledger` to `contract_spec_versions` for retention. |
| `0017_webhook_enhancements.sql` | Adds encryption, auto-disable tracking, and backfill columns to `webhook_subscriptions`. Requires `WEBHOOK_ENCRYPTION_KEY` (see breaking change #1). |
| `0018_audit_log.sql` | Creates `audit_log` table for API key and webhook management auditing. |
| `0019_enriched_gin_index.sql` | Replaces the existing GIN index on `events.enriched` with a `jsonb_path_ops` variant for faster containment queries. Safe online — uses `IF NOT EXISTS`. |
| `0020_webhook_secret_encryption_backfill.sql` | Backfills `encrypted_secret` and clears plaintext `secret` (see breaking change #1). Requires `WEBHOOK_ENCRYPTION_KEY`. |
| `0021_contract_summaries_delete.sql` | Replaces the `INSERT`-only `contract_summaries` trigger with one that handles `INSERT`, `UPDATE`, and `DELETE` correctly, so retention pruning keeps counts accurate. |

#### Migrations that create indexes without `CONCURRENTLY` (#998)

A plain `CREATE INDEX` takes a `SHARE` lock on the table for the duration of the
build, which blocks `INSERT`/`UPDATE`/`DELETE` (ingestion and API writes) until
it finishes. New migrations are required to use `CREATE INDEX CONCURRENTLY`
(enforced by squawk in CI), but the historic migrations below predate that rule.
On a fresh or small database they complete in milliseconds and are harmless; on
a populated deployment they can stall writes for the length of the build.

| Migration | Indexes created (non-concurrent) |
| --- | --- |
| `0002_production.sql` | Indexes on `events` (`seq`, decoded columns) and `webhook_deliveries` |
| `0003_materialized.sql` | Indexes on `token_transfers` |
| `0004_contract_specs.sql` | Index on `contract_specs` |
| `0005_contract_state.sql` | Indexes on `contract_state` |
| `0006_contract_data.sql` | Indexes on `contract_data` |
| `0007_retention.sql` | `idx_events_ledger` on `events` |
| `0008_spec_versions.sql` | Indexes on `contract_spec_versions` and `webhook_deliveries` |
| `0009_contract_summaries.sql` | Indexes on `contract_summaries` |
| `0010_hot_query_indexes.sql` | Composite indexes on `events`, `token_transfers` and `contract_data` |
| `0011_observability_metrics.sql` | Indexes on `indexer_cursor` |
| `0012_amm_swaps.sql` | Indexes on `amm_swaps` |
| `0013_nft_events.sql` | Indexes on `nft_events` |
| `0014_liquidity_events.sql` | Indexes on `liquidity_events` |
| `0015_sep41_balance_deltas.sql` | Indexes on `token_transfers` |
| `0016_tx_hash_index.sql` | Index on `events.tx_hash` |
| `0017_spec_versions_ledger.sql` | Index on `contract_spec_versions` |
| `0017_webhook_enhancements.sql` | Indexes on `webhook_subscriptions` |
| `0018_audit_log.sql` | Indexes on `audit_log` |
| `0020_webhook_secret_encryption_backfill.sql` | Index on `webhook_subscriptions` |
| `0021_contract_summaries_delete.sql` | Indexes on `contract_summaries` |

`0019_enriched_gin_index.sql` is the only migration that uses `CONCURRENTLY`,
but it is a no-op (see #837) and does not replace the existing index.

**Action for populated deployments:** before running `migrate` on a database
with a large `events` (or other) table, pre-create the index yourself with
`CREATE INDEX CONCURRENTLY` under the same name, so the migration's
`CREATE INDEX IF NOT EXISTS` becomes a no-op. For example:

```sql
-- Run outside a transaction; CONCURRENTLY cannot run inside one.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_events_tx_hash ON events (tx_hash);
```

The migration runner now sets `lock_timeout` (default `5s`, override with
`MIGRATION_LOCK_TIMEOUT`) and `statement_timeout` (default `0`/disabled,
override with `MIGRATION_STATEMENT_TIMEOUT`). If a migration cannot acquire its
lock within `lock_timeout` it fails fast rather than queueing behind long
reads; re-run `migrate` once the blocking transaction has finished.

---
=======

### Recommended upgrade procedure (Unreleased → next release)

```bash
# 1. Generate and store the encryption key
openssl rand -hex 32   # save the output

# 2. Set secrets before deploy (example: Fly.io)
fly secrets set WEBHOOK_ENCRYPTION_KEY="<output from step 1>"

# 3. Stop webhooks first (schema change on webhook_deliveries)
fly scale count webhooks=0   # or docker stop / systemctl stop

# 4. Deploy new binaries — the release_command / migrate service applies all
#    pending migrations before any service starts
fly deploy            # or docker compose up --build / cargo build --release

# 5. Verify migrations ran
fly logs   # look for "database migrations complete" from the release machine
# Or query directly:
# SELECT version FROM _sqlx_migrations ORDER BY version;

# 6. Verify encryption backfill
psql $DATABASE_URL -c "SELECT COUNT(*) FROM webhook_subscriptions WHERE encrypted_secret IS NULL AND secret != '[encrypted]';"
# Should be 0

# 7. Start webhooks
fly scale count webhooks=1
```

---

## Fresh install / v0.1.0 (initial release)

This section is for operators starting from scratch or from the initial
`v0.1.0` tag.

### Database migrations applied (0001–0009)

These are applied automatically by the indexer on first startup.

| Migration | What it creates |
| --- | --- |
| `0001_init.sql` | `events` table and `indexer_cursor` (ledger-tracking row). Core schema. |
| `0002_production.sql` | `decoded_topics`/`decoded_value` columns on `events`; monotonic `seq` for webhook ordering; `webhook_state` watermark; `api_keys` table; `webhook_subscriptions` and `webhook_deliveries` tables. |
| `0003_materialized.sql` | `token_transfers` table for materialized SEP-41 transfer events. |
| `0004_contract_specs.sql` | `contract_specs` table (typed, self-describing interface cache); `enriched` column on `events`. |
| `0005_contract_state.sql` | `contract_state` table (versioned instance-storage snapshots). |
| `0006_contract_data.sql` | `contract_data` table (versioned per-key storage snapshots, e.g. holder balances). |
| `0007_retention.sql` | `idx_events_ledger` index to support `RETENTION_LEDGERS` pruning. |
| `0008_spec_versions.sql` | `contract_spec_versions` table (append-only interface history + diffs); `kind` column on `webhook_subscriptions`; nullable `event_id` and new `upgrade_id` on `webhook_deliveries` for upgrade webhooks; `last_upgrade_id` watermark on `webhook_state`. |
| `0009_contract_summaries.sql` | `contract_summaries` table (denormalized event counts for fast `GET /contracts`); trigger and backfill. |

### Required environment variables for v0.1.0

| Variable | Example | Notes |
| --- | --- | --- |
| `DATABASE_URL` | `postgres://user:pass@host/db?sslmode=require` | PostgreSQL 15–19. Must include `?sslmode=require` for managed instances. |
| `RPC_URL` | `https://mainnet.sorobanrpc.com` | Soroban RPC endpoint for your target network. |

All other variables have working defaults. See [Configuration](../README.md#configuration) for the full list.

---

## General notes

### How migrations work

Lumenqraph uses [SQLx offline migrations](https://docs.rs/sqlx/latest/sqlx/macro.migrate.html).
Every binary embeds all migrations. `lumenqraph-indexer migrate` applies them
(under an advisory lock, so concurrent runs are safe) and exits; migration
state is tracked in the `_sqlx_migrations` table. The runner sets
`lock_timeout` (`MIGRATION_LOCK_TIMEOUT`, default `5s`) and `statement_timeout`
(`MIGRATION_STATEMENT_TIMEOUT`, default `0`, disabled) on its session so a
migration blocked by a long-running query fails fast instead of stalling
ingestion. At startup each service
=======
compares that table with its embedded migrations: it refuses to start if any
are missing, failed, or were changed after being applied, and warns if the
database has migrations it doesn't know (a newer version already migrated).

- Migrations are **forward-only**. There is no automatic rollback.
- For a rollback strategy (point-in-time restore, manual revert scripts), see
  [docs/MIGRATIONS.md](MIGRATIONS.md).
- If a migration fails mid-apply, `migrate` exits non-zero with a clear error
  and the deploy stops there.
  Fix the root cause (usually a missing env var or connection issue), then
  restart — SQLx will resume from the failed migration.

### Upgrade ordering

Always upgrade in this order to avoid downtime:

1. **Migrate** — `lumenqraph-indexer migrate` with the new image.
2. **Indexer** — resumes ingestion.
3. **API** — once the indexer is healthy at `/health`.
4. **Webhooks** — last.

Write migrations to be backwards compatible with the previous release, so old
API instances keep working (with a "schema is newer" warning) while a rolling
deploy replaces them.

### Checking which migrations have run

```sql
SELECT version, description, installed_on
FROM _sqlx_migrations
ORDER BY version;
```

### Verifying indexer health after upgrade

```bash
curl https://<your-host>/health
# Look for: "status": "ok", "lag_ledgers": < 100
```

### Rolling back a bad deploy

Lumenqraph does not ship automated down-migrations. Options:

1. **Restore a Postgres snapshot** taken before the upgrade (recommended for
   breaking schema changes).
2. **Redeploy the previous binary** — it will refuse to start if the database
   is ahead of its known migrations, so a snapshot is required if schema
   changes were applied.
3. See [docs/MIGRATIONS.md](MIGRATIONS.md) for detailed rollback strategies.
