# Runbooks

Operational runbooks for Lumenqraph. Each page covers one alert or procedure and follows the same structure: **Symptoms**, **Impact**, **Diagnosis** (SQL and PromQL), **Remediation** (exact commands and flags), **Verification**, and **Rollback**.

Every alert in [`monitoring/prometheus_alerts.yml`](../../monitoring/prometheus_alerts.yml) carries a `runbook_url` annotation pointing at a page in this directory. If you add an alert, add its runbook and the annotation in the same change.

## Index

### Indexer health

| Runbook | Alert(s) | Use when |
| --- | --- | --- |
| [stuck-indexer.md](stuck-indexer.md) | `IndexerStuck` | The indexer has not advanced its ledger cursor for longer than the threshold. |
| [indexer-lag-high.md](indexer-lag-high.md) | `IndexerLagHigh` | The indexer is running but falling behind the chain head. |
| [indexer-lag-critical.md](indexer-lag-critical.md) | `IndexerLagCritical` | Lag is large enough that RPC retention is at risk. |
| [missed-ranges.md](missed-ranges.md) | `MissedLedgerRanges` | A ledger range was skipped or failed and must be recovered with `recover-gaps`. |
| [rpc-retention.md](rpc-retention.md) | `LedgerOutOfRPCRetention` | The indexer needs ledgers the RPC provider no longer serves. |

### Ingestion errors

| Runbook | Alert(s) | Use when |
| --- | --- | --- |
| [rate-limit-backend-errors.md](rate-limit-backend-errors.md) | `RateLimitBackendErrors` | Backend requests are being rate limited. |
| [spec-fetch-failures.md](spec-fetch-failures.md) | `SpecFetchFailures` | Contract spec fetches are failing. |
| [timestamp-parse-errors.md](timestamp-parse-errors.md) | `TimestampParseErrors` | Ledger timestamps cannot be parsed. |
| [consecutive-errors.md](consecutive-errors.md) | `ConsecutiveErrors` | The indexer is failing repeatedly in a row. |
| [enrichment-rate-low.md](enrichment-rate-low.md) | `EnrichmentRateLow` | Enrichment throughput has dropped below the expected rate. |

### Delivery and API

| Runbook | Alert(s) | Use when |
| --- | --- | --- |
| [webhook-backlog.md](webhook-backlog.md) | `WebhookBacklog` | Webhook deliveries are queued and not draining. |
| [sse-listener-down.md](sse-listener-down.md) | `SSEListenerDown` | No SSE listeners are connected. |
| [api-down.md](api-down.md) | `APIDown` | The API is not responding to probes. |

### Procedures

| Runbook | Use when |
| --- | --- |
| [key-rotation.md](key-rotation.md) | Rotating `WEBHOOK_ENCRYPTION_KEY`, including the `pgp_sym_encrypt` backfill. |
| [database-restore.md](database-restore.md) | Restoring the database from backup. |

## Conventions

- **Commands** assume the repository root and a shell with `DATABASE_URL` and `RPC_URL` exported. Replace placeholders such as `<from_ledger>` before running.
- **SQL** is written for PostgreSQL and can be run with `psql "$DATABASE_URL" -c '...'` or interactively.
- **PromQL** queries can be pasted into the Prometheus UI or evaluated with `curl` against `/api/v1/query`.
- **Rollback** sections describe how to undo the remediation. If a rollback is not possible (for example, a destructive restore), the section says so explicitly and lists the pre-checks that make the action safe.

## Related documentation

- [TROUBLESHOOTING.md](../TROUBLESHOOTING.md) — symptom-first troubleshooting guide.
- [DEPLOYMENT.md](../DEPLOYMENT.md) — deployment and configuration.
- [MIGRATIONS.md](../MIGRATIONS.md) — database migrations.
- [monitoring/prometheus_alerts.yml](../../monitoring/prometheus_alerts.yml) — alert definitions and thresholds.