# Deep Historical Backfill

> **Issue #84** — Gapless Soroban event history beyond the ~7-day RPC retention
> window via a captive-core / data-lake source.

## Background

The Lumenqraph live poller and the built-in `backfill` subcommand both call
`getEvents` on a Soroban RPC. SDF's public RPC retains ~7 days (~120 000
ledgers) of event history, and `START_LEDGER` is clamped to that window.
Analytics, audits, and "since inception" dashboards need history older than
7 days — that requires an alternate ingest source.

## Concurrency model

The live poller and the maintenance subcommands (`backfill`, `reenrich`,
`deep-backfill`) use **separate advisory locks**, so maintenance commands run
to completion while the live indexer is polling — no downtime required.

- The live poller takes the **leader lock** and is the only writer that
  advances `indexer_cursor.last_processed_ledger`.
- Maintenance commands take a **separate maintenance lock** (distinct lock ID)
  and never move the cursor backwards. Their writes are idempotent
  (`INSERT … ON CONFLICT DO NOTHING` on `event_id`), so they can safely run
  alongside the live poller and overlap its window.
- Migrations run under a short, separate **migration lock** rather than the
  leader lock.
- If a command genuinely requires exclusivity, it fails fast with a clear
  message (via `pg_try_advisory_lock`) instead of blocking indefinitely.

Because the maintenance lock is distinct from the leader lock, you no longer
need to stop the live indexer to repair history or re-enrich events.

## Archive RPC timeouts

If you are backfilling recent history (inside the ~7-day RPC window) with the
RPC-based `backfill` subcommand — usually via `scripts/backfill.sh` — against a
slow archive or paid RPC endpoint, raise the RPC timeout.

`RPC_TIMEOUT_SECS` defaults to `30`, which suits the public SDF RPC. Archive
endpoints answering deep `getEvents` queries are frequently slower than that. A
timeout aborts the entire batch, and the automatic retry reuses the same
timeout, so a consistently slow RPC turns into a permanent failure until the
value is raised. **120 seconds** is a good starting point for archive RPCs;
increase further if you still see timeouts.

Set it any of these ways (highest precedence first):

```bash
# 1. Per-run flag on the backfill script:
./scripts/backfill.sh --rpc-timeout 120 <start_ledger>

# 2. Exported in the environment:
RPC_TIMEOUT_SECS=120 ./scripts/backfill.sh <start_ledger>

# 3. Persisted in .env (picked up by the indexer, not overridden if already set):
echo 'RPC_TIMEOUT_SECS=120' >> .env
```

The data-lake `deep-backfill` path below does not talk to an RPC, so
`RPC_TIMEOUT_SECS` has no effect there.

## Architecture

```
Data lake export               deep-backfill           Postgres
(Galexie NDJSON)  ──parse──▶  HistoricalSource  ──insert──▶  events
                                                              token_transfers

 Soroban RPC      ──poll──▶   live poller        ──insert──▶  (same tables)
```

The two paths write to the same tables. `INSERT … ON CONFLICT DO NOTHING` on
`event_id` makes every write idempotent, so:

- Running both paths concurrently is safe.
- Restarting a backfill from an earlier ledger is safe.
- Overlapping the backfill range with the live poller's window is safe.

## Supported sources

| Source | Flag | Description |
|---|---|---|
| Galexie / Stellar CDP | `--source galexie` | Newline-delimited JSON export |

New sources can be added by implementing the `HistoricalSource` trait in
`crates/lumenqraph-indexer/src/deep_backfill.rs`.

> **Note (issue #598):** Horizon is **not** a supported deep-history source.
> Horizon's transaction resource carries no Soroban contract events — they
> exist only inside `result_meta_xdr` (and Horizon is deprecating Soroban
> data). A Horizon-based source therefore yields zero events, and paging it
> from genesis to a recent ledger is impractical. For history older than the
> RPC retention window, use the Galexie / data-lake path below, or a
> `stellar-rpc` instance configured with long retention.

## Obtaining a Galexie export

[Galexie](https://github.com/stellar/galexie) is the Stellar Development
Foundation's data-lake exporter. It writes per-ledger JSON to GCS/S3. The
[Stellar Hubble / CDP pipeline](https://github.com/stellar/stellar-etl) can
also export events as newline-delimited JSON.

For a quick test export from a captive-core instance:

```bash
# Install galexie: https://github.com/stellar/galexie
galexie export \
  --start-ledger 1000000 \
  --end-ledger   5000000 \
  --output events.ndjson
```

## Running a deep backfill

### Local development (Rust toolchain)

```bash
# Build the indexer binary first:
cargo build --release -p lumenqraph-indexer

# Backfill from ledger 1 000 000 to 5 000 000 from a single file:
DATABASE_URL=postgres://… ./target/release/lumenqraph-indexer deep-backfill \
  --from   1000000    \
  --to     5000000    \
  --source galexie    \
  --input  /data/events.ndjson

# Multiple files (processed in order, must be in ascending ledger order):
./target/release/lumenqraph-indexer deep-backfill \
  --from 1000000 \
  --to   9000000 \
  --input /data/2023.ndjson \
  --input /data/2024.ndjson \
  --input /data/2025.ndjson

# From stdin (e.g. pipe from gsutil or S3):
gsutil cat gs://my-bucket/events-*.ndjson | \
  ./target/release/lumenqraph-indexer deep-backfill \
    --from 1000000 \
    --input -
```

### Docker Compose (prebuilt image, no Rust toolchain)

The runtime image ships `/usr/local/bin/lumenqraph-indexer`, so no build is
needed. Mount the export into the container and run the installed binary:

```bash
docker compose run --rm \
  -v /data:/data \
  indexer lumenqraph-indexer deep-backfill \
    --from   1000000 \
    --to     5000000 \
    --source galexie \
    --input  /data/events.ndjson
```

The helper script wraps this for you with `--docker`:

```bash
./scripts/backfill.sh --docker deep-backfill \
  --from 1000000 --to 5000000 --source galexie --input /data/events.ndjson
```

### Fly.io

```bash
fly ssh console -C "lumenqraph-indexer deep-backfill --from 1000000 --to 5000000 --source galexie --input /data/events.ndjson"
```

### Render

```bash
render ssh <service-id> -- lumenqraph-indexer deep-backfill \
  --from 1000000 --to 5000000 --source galexie --input /data/events.ndjson
```

## HistoricalSource Trait Contract

Any historical ingest provider implements the `HistoricalSource` trait defined in `crates/lumenqraph-indexer/src/deep_backfill.rs`:

```rust
pub trait HistoricalSource: Send + Sync {
    /// Stream events without buffering the complete range.
    fn stream_range<'a>(
        &'a self,
        from_ledger: i64,
        to_ledger: i64,
        contract_ids: &'a [String],
    ) -> BoxStream<'a, anyhow::Result<HistoricalEvent>>;
}
```

### Event Shape: `HistoricalEvent`

Each event collected must populate `HistoricalEvent`:

```rust
pub struct HistoricalEvent {
    pub event_id: String,
    pub contract_id: String,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
    pub event_type: String,
    pub topics: Vec<String>,     // Base64 XDR ScVal strings
    pub value: String,          // Base64 XDR ScVal string
    pub tx_hash: String,
    pub in_successful_call: bool,
    pub paging_token: String,
}
```

- **Ascending order:** Streamed events must be ordered by ledger sequence in ascending order.
- **Contract filtering:** When `contract_ids` is non-empty, only events belonging to one of the specified contracts should be collected. When empty, all contract events are collected.
- **Idempotency:** Inserts into Postgres are executed with `ON CONFLICT (event_id) DO NOTHING`. Even if a source returns duplicate events or overlaps with the live poller, storage is idempotent.

## Extension Guide: Writing a New Source

To implement an archive source (e.g. Stellar Core DB, BigQuery, AWS S3 / GCS bucket):

1. **Define your source struct:**
   Store configuration such as database connection pools, HTTP client endpoints, or credentials.
2. **Implement `HistoricalSource`:**
   In `stream_range`, query your storage layer for ledgers between `from_ledger` and `to_ledger`.
3. **Handle Pagination and Memory:**
   Yield pages or records incrementally. Do not collect the complete requested range before returning.
4. **Register in CLI:**
   Add your source variant to `run_deep_backfill` in `crates/lumenqraph-indexer/src/main.rs`.

## Reference Implementations

Lumenqraph provides one reference implementation:

### `GalexieSource` (Data-Lake NDJSON Exports)
Reads newline-delimited JSON exports produced by Galexie or stellar-etl. Supports both native per-ledger envelopes and flat per-event records. Stream-reads from files or stdin (`--input -`).

The former `HorizonSource` was removed (issue #598): Horizon transaction
records do not expose Soroban contract events, so it could never produce any.


## Seam / hand-off to the live poller

The live poller picks up from where its cursor left off. To ensure no gap
between the deep backfill and the live tail:

1. Run the deep backfill with `--to <overlap_ledger>` where `overlap_ledger`
   is a few thousand ledgers inside the RPC retention window (~100k ledgers
   from the current tip).
2. Start the live poller with `START_LEDGER=<overlap_ledger>` (or just let it
   start from the tip — it will catch up the small overlap window
   automatically).

Because inserts are idempotent, any events in the overlap zone are safely
de-duplicated.

```
Timeline:
  ←──────────────────────────────────────────────────────────────────────→
  genesis           overlap_ledger - 100k      overlap_ledger         tip
  |←─── deep backfill covers this range ────→|
                                    |←── live poller covers this →|
                                              ↑ overlap is safe
```

## Input format

### Galexie envelope (native)

```json
{
  "ledger": 1000000,
  "ledger_close_time": "2024-01-01T00:00:00Z",
  "events": [
    {
      "id": "0001000000000000-000",
      "contract_id": "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC",
      "type": "contract",
      "topic": ["AAAADw==", "AAAAB3RyYW5zZmVy"],
      "value": "AAAACv//…",
      "tx_hash": "3664562a…",
      "in_successful_contract_call": true
    }
  ]
}
```

### Flat per-event record

```json
{
  "id": "0001000000000000-000",
  "contract_id": "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC",
  "ledger": 1000000,
  "ledger_closed_at": "2024-01-01T00:00:00Z",
  "type": "contract",
  "topic": ["AAAADw=="],
  "value": "AAAACv//…",
  "tx_hash": "3664562a…",
  "in_successful_contract_call": true
}
```

Both formats are auto-detected per line (by the presence of the `"events"` key).

### Notes

- Lines starting with `#` are treated as comments and ignored.
- Empty lines are ignored.
- Unknown fields are ignored.
- `in_successful_contract_call` defaults to `true` when absent.
- `type` defaults to `"contract"` when absent.
- `paging_token` defaults to `id` when absent.

## Known limitations

- Deep backfill does not require archive RPC access. It loads the persisted
  `contract_spec_versions` entry in force at each event ledger, falling back to
  the current `contract_specs` row when no historical version is available.
- Archive input is streamed and flushed every 1,000 events, so memory remains
  bounded independently of the requested ledger range.
- Compressed inputs (`.gz`) are not decompressed automatically — decompress
  first with `gzip -d` or pipe through `gunzip`.

## Reconciling `missed_ranges`

After a bounded run (`--to` given) with no contract filter completes without
errors, `deep-backfill` reconciles `missed_ranges` (#755):

- unrecovered rows fully inside `[from, to]` get `recovered_at = now()` and
  `recovered_by=deep-backfill` appended to `reason`;
- partially overlapping rows are split: the covered part is marked recovered
  and the uncovered remainder stays as a new unrecovered row;
- a summary log line reports how many ranges were recovered fully and partially.

Unbounded runs and runs filtered to specific contracts leave `missed_ranges` untouched.
