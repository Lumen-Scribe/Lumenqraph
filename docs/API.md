# API reference

Base URL defaults to `http://localhost:8080`.

Auth: data routes accept an API key via `Authorization: Bearer <key>` or
`x-api-key: <key>`. When `REQUIRE_API_KEY=false` (default), unauthenticated
callers are allowed up to `ANON_RATE_LIMIT_PER_MIN`. `/health` and `/metrics`
are always public. Rate-limit breaches return `429`; bad/revoked keys `401`.

## Error responses

Every error response includes a stable `code` field alongside the human-readable
`error` message:

```json
{ "code": "not_found", "error": "no event found with id '...'" }
```

Use the `code` field — not the `error` string — to branch in SDKs and integrations.
Error messages are intended for humans and may change between versions; codes are
stable and will not be renamed or removed.

**Concurrency limit:** each client IP may have at most `MAX_CONCURRENT_PER_IP` requests in flight.
A request over that limit gets `429 rate_limited` with `Retry-After: 1`. A slot is released when the
response is produced, or when the request is cancelled or times out. Server-Sent Event streams
(`/contracts/:contract_id/events/stream`) release their concurrency slot once the response headers are sent, so they do not
count toward `MAX_CONCURRENT_PER_IP`. They are capped separately: 1000 streams in total and 100 per
key (`routes/stream.rs`).

| Code                  | HTTP status | When                                                                  | Client action |
|-----------------------|-------------|-----------------------------------------------------------------------|---------------|
| `bad_request`         | 400         | Malformed input, invalid parameter value, or wrong argument type.    | Fix the request; do not retry unchanged. |
| `invalid_contract_id` | 400         | The `:contract_id` path segment is not a valid `C…` contract strkey. | Fix the contract id. |
| `unauthorized`        | 401         | Missing, invalid, or revoked API key.                                 | Supply a valid key; if revoked, request a new one. |
| `key_expired`         | 401         | The API key is past its `expires_at`.                                 | Re-authenticate with a non-expired key; request a new key or rotate. |
| `insufficient_scope`  | 403         | The key is valid but lacks the scope the route requires (e.g. `webhooks:write`). | Use a key with the required scope; do not retry with the same key. |
| `not_found`           | 404         | The requested resource does not exist.                                | Check the identifier; do not retry. |
| `conflict`            | 409         | The request conflicts with current state (e.g. ambiguous key prefix, already-revoked key, open secret-rotation grace window, inactive subscription). | Resolve the conflict (disambiguate, re-enable, wait) before retrying. |
| `rate_limited`        | 429         | Caller exceeded the requests-per-minute or concurrent-request limit. Concurrency rejections carry `Retry-After: 1` and `X-Concurrency-Limit`. | Back off and retry after the indicated delay. |
| `simulation_failed`   | 400         | RPC simulation returned an error (contract trap, bad call, etc.).    | Fix the call; inspect `contract_error` when present. |
| `not_a_view_function` | 400         | `/call` was asked to invoke a function that is not a view function (it may change state). | Use `/simulate`, or opt in with `allow_mutating=true` on `/call`. |
| `spec_unavailable`    | 404         | Contract has not been indexed yet. The indexer fetches the interface on first sighting — retry after the contract has been seen. | Retry after the contract has been seen. |
| `sac_not_supported`   | 422         | The contract is a Stellar Asset Contract (or has no WASM spec). Retrying will never help; use the token metadata endpoints instead of `/call` or `/simulate`. | Stop retrying; use the token metadata endpoints. |
| `feature_disabled`    | 501         | The endpoint or feature is disabled on this deployment (e.g. GraphQL introspection, admin API without `ADMIN_TOKEN`, or an indexer feature flag that is off). | Stop retrying; enable the feature or use another endpoint. |
| `internal_error`      | 500         | Unexpected server-side failure. Details are logged, not exposed.     | Retry with backoff; report if it persists. |

**`contract_error` on `simulation_failed`:** when the simulation failure is a
contract-level error, the response also carries a `contract_error` field with
the decoded error name (and code) so clients can branch on it without parsing
the message:

```json
{ "code": "simulation_failed", "error": "simulation failed: ...",
  "contract_error": { "type": "contract", "code": 1, "name": "Error" } }
```

`contract_error` is optional and omitted when the failure is not a contract
error (e.g. a malformed call or RPC transport failure).

## Public

### `GET /health`
Human-readable status: indexing freshness and chain-tip lag.
```json
{ "status": "ok", "network": "mainnet",
  "network_passphrase": "Public Global Stellar Network ; September 2015",
  "last_processed_ledger": 3550886, "chain_tip_ledger": 3550886,
  "lag_ledgers": 0, "seconds_since_cursor_update": 1,
  "events_ingested_total": 4895, "errors_total": 0 }
```
`network` is which Stellar network this deployment indexes (`mainnet` /
`testnet` / `futurenet` / `custom`), asked of the RPC itself and cached — so
clients (like the explorer) can adapt instead of asking the user. `null` while
the RPC is unreachable.

When the operator has mounted sibling instances (`INSTANCE_MOUNTS`, e.g. the
hosted demo serving a testnet deployment under the same origin), `/health` also
advertises them as `"mounts": { "testnet": "/testnet" }` — every endpoint
documented here works under that prefix, served by the sibling.

### `GET /livez`
Kubernetes-style liveness probe: returns `200 OK` if the process is running,
nothing else. Requires no database access and no logic beyond "is the server
listening?" Used by orchestrators to detect dead or stuck processes and restart
them.

### `GET /readyz`
Kubernetes-style readiness probe: returns `200 OK` only when the indexer is
caught up and healthy; otherwise `503 Service Unavailable`. Checks:
- Database is reachable
- Cursor has been created (at least one pass through the event stream)
- Indexing lag is below the threshold (default: 100 ledgers)
- Cursor was updated recently (default: within 120 seconds)

Used by orchestrators to route traffic only to ready instances and avoid
cascading restarts during slow startup. Configurable via environment:
- `READYZ_LAG_THRESHOLD` (ledgers, default 100)
- `READYZ_MAX_AGE_SECS` (seconds, default 120)

### `GET /metrics`
Prometheus text for API-owned metrics, including `lumenqraph_api_events_stored` and
`lumenqraph_api_requests_total`. Scrape the indexer separately for cursor and poll
metrics. See the [metric inventory](../monitoring/README.md#metric-inventory).

## Decoded JSON dialect

Every event row carries both the raw base64 XDR (`topics`, `value`) and the
decoded JSON (`decoded_topics`, `decoded_value`). The table below documents
exactly how each `ScVal` XDR variant is rendered in the generic decoder. The
spec-driven `enriched` field (present for contracts with an on-chain interface)
always adds explicit type names and resolves ambiguities.

Every row below is backed by a decoder output: the `json_dialect_snapshot`
`insta` test in `crates/lumenqraph-core/src/xdr.rs` decodes one sample of each
variant and snapshots the result (`crates/lumenqraph-core/src/snapshots/`).
If the decoder changes, that snapshot changes with it — the table and the code
cannot drift apart silently.

| XDR variant | JSON representation |
|---|---|
| `ScvBool` | `true` / `false` |
| `ScvVoid` | `null` |
| `ScvError` | `{"error":{"type":"<type>","code":<code>}}`, e.g. `{"error":{"type":"contract","code":1}}` |
| `ScvU32` | JSON number (safe for all 32-bit values) |
| `ScvI32` | JSON number (safe for all 32-bit values) |
| `ScvU64` | decimal string, e.g. `"18446744073709551615"` |
| `ScvI64` | decimal string, e.g. `"-9223372036854775808"` |
| `ScvTimepoint` | decimal string (same wire format as `u64`) |
| `ScvDuration` | decimal string (same wire format as `u64`) |
| `ScvU128` | decimal string |
| `ScvI128` | decimal string |
| `ScvU256` | `{"_u256_hex":"<64 hex chars>"}` |
| `ScvI256` | `{"_u256_hex":"<64 hex chars>"}` |
| `ScvBytes` | `"0x<hex>"`, e.g. `"0xdead"` |
| `ScvString` | UTF-8 string; `"0x<hex>"` if the bytes are not valid UTF-8 |
| `ScvSymbol` | UTF-8 string; `"0x<hex>"` if the bytes are not valid UTF-8 |
| `ScvVec` | JSON array; empty array for the absent/`None` variant |
| `ScvMap` (no key collisions) | JSON object keyed by string |
| `ScvMap` (collisions or non-string keys) | array of `{"key":…,"val":…}` pair objects |
| `ScvAddress` (account) | `G…` strkey, 56 chars |
| `ScvAddress` (contract) | `C…` strkey, 56 chars |
| `ScvAddress` (muxed account) | `M…` strkey |
| `ScvAddress` (claimable balance) | `B…` strkey |
| `ScvAddress` (liquidity pool) | `L…` strkey |
| `ScvAddress` (unknown type) | `null` — the address cannot be rendered as a strkey |
| `ScvContractInstance` (tag 19) | `{"_xdr_tag":19}` — payload consumed safely |
| `ScvLedgerKeyContractInstance` (tag 20) | `{"_xdr_tag":20}` — no payload |
| `ScvLedgerKeyNonce` (tag 21) | `{"_xdr_tag":21}` — payload consumed safely |
| unknown tag | whole value falls back to `{"_type":"unknown","xdr":"<base64>"}`; surrounding siblings unaffected |

**Known ambiguities in the generic decoder** (use `enriched` to distinguish):

- `Symbol("abc")` and `String("abc")` both decode to `"abc"`.
- `Bytes([0xde,0xad])` → `"0xdead"`, indistinguishable from `String("0xdead")`.
- `u64`, `i64`, `u128`, `i128`, `Timepoint`, and `Duration` all render as
  decimal strings — clients cannot distinguish them without the `enriched` type
  annotation.

**Map key collisions** — if a map contains two entries with the same
symbol/string key (which is technically invalid XDR but can appear in
wild-caught data), the generic decoder falls back to the `[{key,val}]` pair
form to preserve both entries rather than silently dropping one.

**Lossless guarantee** — the raw base64 XDR is always retained in the `topics`
and `value` fields, so no information is permanently lost even when a value
falls back to `{"_type":"unknown","xdr":"<base64>"}`.

## Data (authenticated / rate-limited)

### `GET /contracts`
Contracts seen, with `event_count`, `first_seen_ledger`, `last_seen_ledger`.

### `GET /contracts/:id/events`
Query: `limit` (1–1000, default 50), `offset`, `event_name` (e.g. `transfer`),
`after` (cursor for pagination).

**Pagination:** Use cursor pagination (`after` parameter) for production use.
Offset pagination is **deprecated** due to linear performance degradation and is
capped at 10,000 rows. For deeper pages, use the `next_cursor` from the previous
response as the `after` parameter.

**Filtering:**
- `param` matches a field of the `enriched` JSON as `name:value`, e.g. `?param=from:GXXX`.
  The name is split at the first `:`, so the value may contain colons. The value is matched as a
  string. A value without a `:` or with an empty name returns `400 bad_request`.
- `topic0`–`topic3` match the event's topic at that position (`topic1` is the second topic).
  A bare value is a string: `?topic0=transfer`, `?topic1=GXXX`. A value starting with `"`, `[`
  or `{` must be JSON, e.g. `?topic2=%22GXXX%22`. Invalid JSON returns `400 bad_request`.

The enriched column has a GIN index for efficient filtering.

Each row has raw base64 (`topics`, `value`) **and** decoded JSON
(`decoded_topics`, `decoded_value`), plus `event_name`, `tx_hash`, `ledger`, …

Response:
```json
{
  "data": [...],
  "has_more": true,
  "next_cursor": "3550885:0015250934946869248-0000000000"
}
```

### `GET /contracts/:id/events/stream`
Server-Sent Events (SSE) stream of new events for a contract. Query: `event_name`
(optional filter), `cursor` and `cursor_event_id` (resume cursor; the
`Last-Event-ID` header takes priority), `poll_interval` (seconds, 1–60, default
5). The stream starts at the current head when no cursor is supplied and sends
events with `(ledger, event_id)` after the cursor. Requires an API key like the
other data routes. Release the concurrency slot after the response headers are
sent; per-stream caps are not enforced yet ([#1019](https://github.com/Lumen-Scribe/Lumenqraph/issues/1019)).

### `GET /contracts/:id/stats`
Aggregated time-series event statistics for a contract, bucketed by a specified time resolution or ledger using Postgres `date_trunc`.

**Query parameters:**
- `resolution`: Time bucket granularity — `1m`, `1h`, `1d`, `1w`, or `1M` (also accepts `hour`, `day`). Default is `1d`.
- `window`: Relative lookback time window from now — e.g. `1h`, `24h`, `7d`, `30d`. Supported units: `m`, `h`, `d`, `w`.
- `bucket`: Alternative bucketing parameter (`hour`, `day`, `ledger`).
- `group_by`: Optional grouping (`event_name`) to split counts per event type.
- `from`: Minimum RFC3339 timestamp (inclusive).
- `to`: Maximum RFC3339 timestamp (inclusive).
- `from_ledger`: Minimum ledger sequence (inclusive).
- `to_ledger`: Maximum ledger sequence (inclusive).

Response:
```json
{
  "data": [
    {
      "bucket": "2026-07-15 12:00:00+00",
      "count": 142,
      "breakdown": {
        "transfer": 120,
        "mint": 22
      }
    }
  ],
  "total": 142
}
```

### `GET /events/:event_id`
Fetch a **single** event by its unique `event_id`. Returns the full event row
(raw XDR, decoded JSON, and enriched record); `404` if no event with that id is
indexed. Useful for re-fetching an event whose `event_id` was received in a
webhook delivery or other response.
```json
{
  "event_id": "0015250934946869248-0000000000",
  "contract_id": "CDLZFC3S...",
  "ledger": 3550885,
  "event_name": "transfer",
  "decoded_topics": ["transfer", "G...", "G...", "native"],
  "decoded_value": "100000000000",
  "enriched": { "event": "transfer", "params": { "from": { "type": "Address", "value": "G..." }, "to": { "type": "Address", "value": "G..." }, "amount": { "type": "i128", "value": "100000000000" } } },
  "tx_hash": "3664562a...",
  "in_successful_call": true
}
```

### `GET /transactions/:tx_hash/events`
All indexed events emitted by a transaction, in the order they were emitted
on-chain (`ledger ASC, event_id ASC`). Query: `limit` (1–1000, default 100).
Returns `{ "tx_hash": "...", "count": N, "data": [...] }`. Useful for debugging
"what did my transaction do?".
```json
{
  "tx_hash": "3664562a...",
  "count": 2,
  "data": [
    { "event_id": "...", "event_name": "transfer", "ledger": 3550885, "..." },
    { "event_id": "...", "event_name": "mint",     "ledger": 3550885, "..." }
  ]
}
```

### `GET /contracts/:id/transfers`
Materialized SEP-41 transfers. Query: `limit`, `offset`, `from`, `to`.
```json
[{ "from_addr": "G...", "to_addr": "G...", "amount": "100000000000",
   "ledger": 3550885, "event_id": "..." }]
```

### `GET /contracts/:id/swaps`
> **Experimental.** Populated by the indexer's projection path (#599), which
> recognises a fixed set of well-known swap event shapes (Soroswap, Aquarius).
> Contracts emitting other shapes will not produce rows. The response shape may
> change until the writers are validated in production.

Materialized AMM swap events, newest first. Query: `limit` (1–1000, default 50),
`offset`, `after` (cursor), `sender`, `sell_token`, `buy_token`.
```json
{
  "data": [
    { "event_id": "...", "contract_id": "CB...", "sender": "G...",
      "sell_token": "C...", "buy_token": "C...",
      "sell_amount": "1000000000", "buy_amount": "987654321",
      "ledger": 3550885, "ledger_closed_at": "2026-07-15T..." }
  ],
  "has_more": false,
  "next_cursor": null
}
```

### `GET /contracts/:id/nfts`
> **Experimental.** Populated by the indexer's projection path (#599), which
> recognises OpenZeppelin/SEP-50 `mint`/`transfer`/`burn` event shapes. Contracts
> emitting other shapes will not produce rows. The response shape may change
> until the writers are validated in production.

Materialized NFT events (mint/transfer/burn), newest first. Query: `limit`
(1–1000, default 50), `offset`, `after` (cursor), `kind` (`mint`|`transfer`|`burn`),
`from`, `to`, `token_id`.
```json
{
  "data": [
    { "event_id": "...", "contract_id": "CB...", "event_kind": "transfer",
      "from_addr": "G...", "to_addr": "G...", "token_id": "42",
      "ledger": 3550885, "ledger_closed_at": "2026-07-15T..." }
  ],
  "has_more": false,
  "next_cursor": null
}
```

### `GET /contracts/:id/liquidity`
> **Experimental.** Populated by the indexer's projection path (#599), which
> recognises `deposit`/`withdraw` event shapes. Contracts emitting other shapes
> will not produce rows. The response shape may change until the writers are
> validated in production.

Materialized liquidity events (add/remove), newest first. Query: `limit`
(1–1000, default 50), `offset`, `after` (cursor), `kind` (`add`|`remove`),
`provider`.
```json
{
  "data": [
    { "event_id": "...", "contract_id": "CB...", "event_kind": "add",
      "provider": "G...", "amount_a": "500000000", "amount_b": "500000000",
      "shares": "999999", "ledger": 3550885, "ledger_closed_at": "2026-07-15T..." }
  ],
  "has_more": false,
  "next_cursor": null
}
```

### `GET /contracts/:id/interface`
The decoded on-chain interface: `functions`, `events`, `structs`, `unions`,
`enums`. Query: `version` (a historical version; default is the current one).
```json
{ "contract_id": "CB...", "has_events": true,
  "interface": { "functions": [...], "events": [...], "structs": [], "unions": [], "enums": [] },
  "fetched_at": "2026-07-15T..." }
```

### `GET /contracts/:id/interface/history`
Every interface version observed, newest first. Query: `limit` (1–1000, default
50), `after` (cursor for keyset pagination). Requires the indexer's
`UPGRADE_WATCH`.

**Pagination:** For contracts with many interface upgrades, use the `after`
parameter to page through the full history. Pass the `next_cursor` value from
a previous response as `after` to retrieve the next page. When `has_more` is
`false` and `next_cursor` is `null`, all versions have been returned.

Cursors are encoded as `version:<N>` (e.g. `version:42`) and are stable across
requests — the history is append-only from the top so pages do not shift.

```json
{ "contract_id": "CB...", "count": 2, "has_more": false, "next_cursor": null,
  "versions": [
  { "version": 2, "wasm_hash": "...", "previous_wasm_hash": "...",
    "breaking": true, "observed_at": "2026-07-15T...Z",
    "diff": { "breaking": true, "summary": ["removed function withdraw() -> void"],
              "functions": { "added": [], "removed": ["withdraw() -> void"], "changed": [] },
              "events": { "added": [], "removed": [], "changed": [] },
              "types":  { "added": [], "removed": [], "changed": [] } } },
  { "version": 1, "previous_wasm_hash": null, "breaking": false, "diff": null }
] }
```

### `GET /contracts/:id/interface/diff`
Diff any two versions. Query: `from`, `to` (default: the latest upgrade, i.e.
`to` = newest, `from` = the one before). `400` if the contract has only a
baseline version, or if `from` == `to`; `404` for an unknown version.
```json
{ "contract_id": "CB...", "from": 1, "to": 2,
  "diff": { "breaking": true,
    "summary": ["removed function withdraw(amount: i128) -> void"],
    "functions": { "added": [], "removed": ["withdraw(amount: i128) -> void"], "changed": [] },
    "events": { "added": [], "removed": [], "changed": [] },
    "types": { "added": [], "removed": [], "changed": [] } } }
```

`breaking` is true when anything was removed or changed — an integration built
against the old interface may no longer work. Additions alone are not breaking.

### `POST /contracts/:id/refresh`
Trigger an immediate manual re-fetch of a contract's on-chain interface from
Soroban RPC, clearing the cached spec and updating the contract's stored
interface and version history.

Useful when an initial spec fetch failed (e.g. due to a transient RPC error) or
when an operator needs to force a spec refresh for a specific contract without
restarting the indexer. Returns the refreshed interface on success or a
structured error on failure.
```json
{ "contract_id": "CB...", "has_events": true,
  "interface": { "functions": [...], "events": [...], "structs": [], "unions": [], "enums": [] },
  "fetched_at": "2026-07-15T..." }
```

### `GET /contracts/:id/state`
Versioned snapshots of the contract's **instance storage** (admin, config,
counters…), newest first. Query: `limit` (1–200, default 1 = current state).
Requires the indexer's `STATE_INDEXING`; `404` if there are no snapshots.
```json
{ "contract_id": "CB...", "count": 1, "versions": [
  { "ledger": 3550880, "storage": [
      { "key": "METADATA", "val": { "name": "Token", "symbol": "TKN" } },
      { "key": ["TotalSupply"], "val": "1000" }
    ], "captured_at": "2026-07-15T..." }] }
```

### `GET /contracts/:id/data`
The current value of every **per-key** entry snapshotted for this contract —
e.g. each tracked holder's `Balance(Address)`. One row per key (its latest
snapshot). Query: `label` (e.g. `balance`), `limit` (1–1000, default 100).
Requires the indexer's `KEY_INDEXING`.
```json
{ "contract_id": "CB...", "count": 2, "keys": [
  { "ledger_key_hash": "9f2c…", "key_hash": "9f2c…",
    "key": ["Balance", "G..."], "durability": "persistent",
    "ledger": 3550881, "value": "500", "label": "balance",
    "captured_at": "2026-07-15T..." }] }
```

### `GET /contracts/:id/data/:key_hash`
The version history of a single per-key entry (one holder's balance over time),
newest first. Query: `limit` (1–500, default 1).

The path parameter is the entry's `ledger_key_hash` (see below). `key_hash` is
accepted as a deprecated alias for one release.
```json
{ "contract_id": "CB...", "ledger_key_hash": "9f2c…", "key_hash": "9f2c…",
  "key": ["Balance", "G..."], "durability": "persistent", "label": "balance",
  "count": 3, "versions": [
    { "ledger": 3550881, "value": "500", "captured_at": "2026-07-15T..." },
    { "ledger": 3550870, "value": "450", "captured_at": "2026-07-15T..." },
    { "ledger": 3550850, "value": "400", "captured_at": "2026-07-15T..." }
  ] }
```

#### Contract-data identifier (`ledger_key_hash`)

A contract-data entry is identified by the SHA-256 of its XDR `LedgerKey`:

```
ledger_key_hash = hex(sha256(LedgerKey::ContractData {
    contract: <contract strkey>,
    key:      <ScVal>,
    durability: persistent | temporary,
}.to_xdr()))
```

This is the standard Stellar ledger-key hash, so clients can derive it for a
key they already know without reading Lumenqraph's source. Because the
**durability is part of the hash**, a persistent and a temporary entry with an
identical `ScVal` key are two distinct entries: they get separate rows, separate
change-detection series, and separate histories from
`/contracts/:id/data/:key_hash`.

`key_hash` is a **deprecated alias** for `ledger_key_hash` and will be removed
after one release. It is still returned in responses and accepted in the
`/contracts/:id/data/:key_hash` path, but it no longer hashes the base64 text of
the key alone — it carries the same value as `ledger_key_hash`.

TypeScript:

```ts
import { Address, Keypair, nativeToScVal, xdr } from "@stellar/stellar-sdk";
import { createHash } from "node:crypto";

function ledgerKeyHash(
  contractId: string,
  key: xdr.ScVal,
  durability: "persistent" | "temporary",
): string {
  const ledgerKey = xdr.LedgerKey.contractData(
    new xdr.LedgerKeyContractData({
      contract: Address.fromString(contractId).toScAddress(),
      key,
      durability:
        durability === "persistent"
          ? xdr.ContractDataDurability.persistent()
          : xdr.ContractDataDurability.temporary(),
    }),
  );
  return createHash("sha256").update(ledgerKey.toXDR()).digest("hex");
}

// e.g. Balance(G...) in persistent storage
const hash = ledgerKeyHash(
  "CB...",
  xdr.ScVal.scvVec([nativeToScVal("Balance", { type: "symbol" }), nativeToScVal("G...", { type: "address" })]),
  "persistent",
);
```

Python:

```python
import hashlib
from stellar_sdk import Address
from stellar_sdk.xdr import (
    ContractDataDurability,
    LedgerKey,
    LedgerKeyContractData,
    ScVal,
)

def ledger_key_hash(contract_id: str, key: ScVal, durability: str) -> str:
    ledger_key = LedgerKey(
        type=LedgerKey.LedgerKeyType.CONTRACT_DATA,
        contract_data=LedgerKeyContractData(
            contract=Address(contract_id).to_xdr_sc_address(),
            key=key,
            durability=(
                ContractDataDurability.PERSISTENT
                if durability == "persistent"
                else ContractDataDurability.TEMPORARY
            ),
        ),
    )
    return hashlib.sha256(ledger_key.to_xdr_bytes()).hexdigest()
```

## Read layer (authenticated)

Invoke contracts through RPC simulation. Arguments are type-checked against the
contract's on-chain spec *before* the network call, so mistakes come back as a
`400` with a precise message rather than an opaque simulation failure. Nothing
is ever signed or submitted.

### `GET /contracts/:id/functions`
The contract's callable functions with typed inputs/outputs.
```json
{ "contract_id": "CB...", "functions": [
  { "name": "balance", "inputs": [{ "name": "id", "type": "Address" }],
    "outputs": ["i128"], "is_view": true }] }
```
`is_view` is a **best-effort** heuristic, not a guarantee: Soroban's
`contractspecv0` carries no `view`/`mutable` keyword (unlike Solidity's ABI),
so it is inferred from the function's output type (`void` usually means a
state change) and its name (a known mutating prefix like `set_`, `transfer`,
`mint`, `withdraw`, `upgrade`, …). A function marked `is_view: true` is
probably safe via `/call`; when in doubt, or when `is_view` is `false`, prefer
`/simulate`.

### `POST /contracts/:id/call`
Invoke a **view** function read-only and return a typed result.
Body: `{ "function": "balance", "args": { "id": "G..." }, "source_account": null }`
— `args` takes an object keyed by parameter name, or a positional array.
`source_account` accepts both a plain Ed25519 public key (`G…` strkey) and a
muxed account (`M…` strkey) for sub-account routing.
```json
{ "contract_id": "CB...", "function": "balance",
  "result": "500", "simulated_at_ledger": 3550886 }
```

### `POST /contracts/:id/simulate`
Dry-run **any** call, including state-changing ones, and get the typed result,
the events it would emit (decoded + enriched), and its estimated resource fee.
Same body as `/call`.

**Trust boundary:** This endpoint relies on the Soroban RPC's simulateTransaction
endpoint to return without submitting to the network. Lumenqraph does not sign or
broadcast anything itself, but the safety guarantee ultimately depends on the RPC
endpoint's simulation semantics. If the RPC endpoint's behavior changes (e.g., a
future Soroban upgrade), state-changing simulation calls could have unintended effects.
```json
{ "contract_id": "CB...", "function": "transfer", "result": null,
  "events": [
    { "contract_id": "CB...", "type": "contract", "event": "transfer",
      "topics": ["transfer", "G...", "G..."], "data": "500",
      "enriched": { "event": "transfer", "params": { "amount": { "type": "i128", "value": "500" } } } }],
  "min_resource_fee": "34561", "simulated_at_ledger": 3550886 }
```
`fn_call`/`fn_return` diagnostic noise is dropped; `enriched` is non-null only
for events emitted by the contract being simulated, since that's the only spec
in hand.

Errors are client-facing: a wrong-typed argument gives
`400 {"error": "argument \"id\": invalid address strkey"}`, an unknown function
`400 {"error": "contract has no function named \"nope\""}`, and a contract whose
interface isn't indexed (or a Stellar Asset Contract, which has no spec) gives
`404`. A contract trap is the caller's mistake, not a server fault, so it comes
back as `400 {"error": "simulation failed: ..."}`.

## GraphQL

### `POST /graphql`
Executes GraphQL queries. Behind the same auth and rate limiting as the REST
data routes.

### `GET /graphql`
Serves the GraphiQL IDE in a browser. Returns `404` unless
`GRAPHQL_INTROSPECTION_ENABLED=true`; use `POST /graphql` for queries.

REST stays the primary, zero-dependency interface; GraphQL is for clients that
want to select fields and page with cursors. High-volume lists (`events`,
`transfers`) are Relay-style cursor connections; naturally bounded ones
(`contracts`, `contractState`, `contractData`) are plain lists.

```graphql
query {
  events(contractId: "CB...", first: 20) {
    edges { cursor node { ledger eventName enriched } }
    pageInfo { hasNextPage endCursor }
  }
}
```

## Contract interface & upgrades

A Soroban contract can be upgraded in place, so its interface is a time series.
Version 1 is the first interface the indexer ever saw (a baseline: `diff` is
`null` and it fires no webhook); each later version is an upgrade. Requires the
indexer's `UPGRADE_WATCH` (on by default when `CONTRACT_IDS` is set).

### `GET /contracts/:id/interface`
The decoded on-chain interface: `functions`, `events`, `structs`, `unions`,
`enums`. Query: `version` (a historical version; default is the current one).

### `GET /contracts/:id/interface/history`
Every version observed, newest first. Query: `limit` (1–1000, default 50),
`after` (cursor for keyset pagination; pass `next_cursor` from a previous
response). Response includes `has_more` and `next_cursor` for full traversal.
```

### `GET /contracts/:id/interface/diff`
Diff any two versions. Query: `from`, `to` (default: the latest upgrade, i.e.
`to` = newest, `from` = the one before). `400` if the contract has only a
baseline version, or if `from` == `to`; `404` for an unknown version.

`breaking` is true when anything was removed or changed — an integration built
against the old interface may no longer work. Additions alone are not breaking.

### `POST /contracts/:id/refresh`
Trigger an immediate manual re-fetch of a contract's on-chain interface from
Soroban RPC, clearing the cached spec and updating the contract's stored
interface and version history. Useful when an initial spec fetch failed due to a
transient RPC error or to force a spec refresh without restarting the indexer.

## Generated typed clients

### `GET /contracts/:id/sdk`
A ready-to-use, typed TypeScript client for the contract, generated on demand
from its on-chain interface — the codegen equivalent of everything above. Save
it and call the contract with full type safety and zero dependencies:

```bash
curl -o contract.ts "$BASE/contracts/CB.../sdk?lang=ts"
```
```ts
import { ContractClient } from "./contract";
const c = new ContractClient({ baseUrl: "https://lumenqraph.onrender.com" });
const pool = await c.get_pool_info(); // typed from the chain's own schema
```

Query parameters:
- `lang` (`ts`, the default and only target so far; anything else is a `400`)
- `version` (generate from a historical interface version — the client your
  integration was built against *before* an upgrade; default: current)

The generator maps contract types to TypeScript:
- Structs → interfaces
- Unit enums → case-name literal types
- Unions → `"Case" | { Case: [...] }` shapes

Because `/call` results are named with the same spec, what a call returns is
exactly what the next call accepts. Generation is deterministic: same interface
version, same output.

**Limitations:**
- Stellar Asset Contracts have no WASM spec and cannot be code-generated.
  Attempt to generate from them returns `404`.
- Only TypeScript targets are currently supported (`lang=ts`).
- Some advanced Soroban types may not have complete TypeScript mappings.

**Success response:** The generated TypeScript client source code (content-type:
`text/plain`). The client is self-contained and zero-dependency.

Requires the contract's interface to be indexed (the first time the indexer saw
an event from that contract, or when `STATE_INDEXING` is enabled). Stellar Asset
Contracts (no WASM spec) cannot be generated from.

## Admin API (ADMIN_TOKEN)

These key-management endpoints use the separate `ADMIN_TOKEN` operator
credential, not an ordinary API key. Send it as `Authorization: Bearer <token>`
or `x-api-key: <token>`. If `ADMIN_TOKEN` is unset or empty, the endpoints return
`404` and appear disabled. Once configured, a missing or incorrect token returns
`401`. See [Configuration](CONFIGURATION.md#admin_token) for secure setup.

### `GET /admin/keys`

Lists key metadata, newest first. The response omits plaintext keys and full
hashes; each item includes its 8-character `key_prefix`, name, tier, rate limit,
scopes, revoked state, creation time, and optional expiry/last-used times.

### `POST /admin/keys`

Creates an API key. JSON body requires `name` (1–100 characters); optional
`tier` defaults to `free`, `rate_limit_per_min` defaults to `60` (range 1–100,000),
`scopes` defaults to `["read"]` (allowed: `read`, `rpc`, `webhooks:write`,
`admin`), and `expires_at` may set a future expiry time. Returns `201` with key
metadata and a plaintext `key` shown only once; store it securely. Invalid input
returns `400`.

### `POST /admin/keys/:prefix/revoke`

Revokes a key immediately; revocation is idempotent. `prefix` is 8–64 lowercase
hex characters from the key's SHA-256 hash. Returns `200` with updated metadata;
malformed prefixes return `400`, no matching key returns `404`, and an ambiguous
prefix returns `409`.

### `POST /admin/keys/:prefix/rotate`

Issues a replacement key with the same settings. The optional JSON body is
`{"grace_seconds": 0}`; the default `0` revokes the old key immediately, while
values up to `604800` allow a grace period in seconds. Returns `200` with the
replacement plaintext `key` (shown only once), its metadata, and the previous
key's metadata. Malformed input returns `400`, no matching key returns `404`,
and an ambiguous prefix or already-revoked key returns `409`.

## Webhooks (authenticated)

Every webhook **management** route (everything under `/webhooks` except
creation) always requires a valid API key, regardless of `REQUIRE_API_KEY`;
anonymous callers get `401 unauthorized`. `GET` routes require the `read` scope
and mutating routes require `webhooks:write`. Subscriptions are owner-scoped:
a key can only see or change subscriptions it created, and another key's
subscription ID returns `404 not_found`. Management requests are rate-limited
against the key's normal per-minute limit in a separate `manage:` bucket (they
do not share the data-read bucket) and count toward the per-IP concurrency cap.
`POST /webhooks` creation uses its own webhook bucket.

### `POST /webhooks`
Body: `{ "url": "https://...", "kind": "event", "contract_id": null, "event_name": "transfer" }`
(all but `url` optional). Returns the subscription including a one-time `secret`
used to verify timestamped `X-Lumenqraph-Signature: t=<timestamp>,v1=<hmac>` headers.

`kind` is `event` (default: a contract emitted an event; the payload is the event
row) or `upgrade` (a contract's interface changed). `event_name` doesn't apply to
`upgrade` subscriptions — scope them with `contract_id`, or omit it for all
contracts. An `upgrade` delivery is signed identically, and carries:
```json
{ "type": "contract.upgraded", "contract_id": "CB...", "version": 2,
  "wasm_hash": "...", "previous_wasm_hash": "...", "breaking": true,
  "diff": { "...": "as in /interface/diff" }, "observed_at": "2026-07-15T...Z" }
```

### `GET /webhooks`
Lists the caller's subscriptions (secrets omitted).

### `GET /webhooks/:id`
Returns one subscription owned by the caller (secrets omitted): `id`, `url`,
`kind`, `contract_id`, `event_name`, `contract_ids`, `event_names`, `filter`,
`active`, `created_at`, `auto_disabled_at`, `auto_disabled_reason`. Returns
`404 not_found` for an unknown ID or a subscription owned by another key.

### `PATCH /webhooks/:id`
Pause/resume or update a subscription without losing its secret.
Body: `{ "active": false, "contract_id": null, "event_name": "transfer" }`
(all fields optional; omitted fields keep their current value).

Returns the updated subscription (secrets omitted). Allows:
- Toggling the `active` status (true = deliver, false = paused)
- Updating `contract_id` and `event_name` filters (same validation as creation)

### `GET /webhooks/:id/deliveries`
Delivery history and status for a subscription, most recent first.

Query parameters:
- `limit` — rows to return (1–500, default 50)
- `offset` — rows to skip for pagination (default 0)

Response includes `total_count` for computing total pages and `has_more` for
detecting whether another page exists.

```json
{
  "deliveries": [
    {
      "id": 1234,
      "status": "delivered",
      "attempts": 1,
      "last_error": null,
      "delivered_at": "2026-07-15T12:34:56Z",
      "created_at": "2026-07-15T12:34:55Z"
    }
  ],
  "total_count": 312,
  "limit": 50,
  "offset": 0,
  "has_more": true,
  "summary": {
    "delivered": 300,
    "failed": 12,
    "pending": 0
  }
}
```

### `DELETE /webhooks/:id`
Removes a subscription (and cascades its deliveries).

### `POST /webhooks/:id/rotate-secret`
Rotates the HMAC signing secret for a subscription. Returns the new secret
**once only** — store it immediately. Optional body: `{ "grace_seconds": 86400 }`
(0–604800, default `86400` = 24 hours). During the grace window the dispatcher
signs each delivery with both the new and previous secrets, so consumers can
roll out the new secret without a verification gap. A second rotation while a
grace window is still open returns `409 conflict`.

```json
{
  "id": "...",
  "secret": "<new-hex-secret>",
  "previous_secret_expires_at": "2025-01-24T12:05:00Z"
}
```

Delivery history and the subscription watermark are fully preserved — no
deliveries are replayed and no events are missed. Requires a key that owns the
subscription; unknown or foreign IDs return `404 not_found`.

### `POST /webhooks/:id/redrive`
Requeues **failed** deliveries for a subscription so the dispatcher retries
them. Only the owning key may call it, and the subscription must be active and
not auto-disabled — otherwise the call returns `409 conflict` (`re-enable it
before redriving`).

Query parameters:
- `since` (optional RFC 3339 timestamp) — only failed deliveries with
  `created_at >= since` are requeued. With `since`, redrive can target deliveries
  left over from an outage without replaying older failures.
- `max` (optional, default `1000`, range 1–10000) — maximum number of deliveries
  to reset in this call. When `has_more` is `true`, call again to continue. An
  out-of-range value returns `400 bad_request`.

Each redriven delivery is reset to `pending` with `attempts = 0`, its error and
last response fields cleared, and `next_attempt_at` spread over the next 0–300
seconds so a recovered endpoint is not hit by every delivery at once. The call
is idempotent in the sense that already-delivered, pending and non-matching rows
are untouched; calling again after `has_more` is `false` returns
`{ "redriven": 0, "has_more": false }`.

Response:
```json
{ "redriven": 120, "has_more": true }
```

Errors: `400 bad_request` (`max` out of range), `401 unauthorized`,
`404 not_found` (unknown or not owned), `409 conflict` (inactive or
auto-disabled subscription), `429 rate_limited`.

### `POST /webhooks/:id/reenable`
Clears an auto-disable and reactivates a subscription: sets `active = true`,
clears `auto_disabled_at` and `auto_disabled_reason`, and resets
`consecutive_failures` to 0. No request body. Only the owning key may call it.

Response:
```json
{ "reenabled": true }
```

If the subscription is not currently auto-disabled (for example it is already
active or was paused manually), the call is a no-op and returns
`{ "reenabled": false }` with `200 OK`. It is therefore safe to retry.

Errors: `401 unauthorized`, `404 not_found` (unknown or not owned),
`429 rate_limited`.

### `POST /webhooks/:id/test`
Sends a signed `ping` to the subscription's URL immediately and reports what the
endpoint answered. No request body. Only the owning key may call it.

The ping is sent directly, not queued: it does not create a
`webhook_deliveries` row, does not change delivery retry state, and is not
retried. The body is `{ "type": "ping", "subscription_id": "<uuid>",
"delivery_id": "<uuid>", "sent_at": "<RFC 3339>" }`. Headers: `Content-Type:
application/json`, `X-Lumenqraph-Signature: t=<unix>,v1=<hmac>` (signed with the
subscription's current secret using `HMAC-SHA256(secret, "<t>.<body>")`),
`X-Lumenqraph-Delivery-Id` and `X-Lumenqraph-Timestamp`. The destination is
validated at delivery time and pinned; redirects are not followed; connect
timeout is 5 seconds and total timeout is 10 seconds.

Response when the request reaches an endpoint:
```json
{ "delivery_id": "...", "delivered": true, "status_code": 200 }
```
`delivered` is `true` only for a 2xx response; a non-2xx response returns
`delivered: false` with its `status_code`. On a network error the response has
no `status_code` and reports a coarse error class:
```json
{ "delivery_id": "...", "delivered": false, "error": "timeout" }
```
`error` is `timeout`, `connect_failed` or `request_failed` (raw transport text
is never reflected).

Errors: `400 bad_request` (the stored URL is not deliverable), `401
unauthorized`, `404 not_found` (unknown or not owned), `429 rate_limited`,
`500 internal_error`.

### Verifying a delivery
The `v1` value is the hex-encoded `HMAC-SHA256(secret, "{timestamp}.{raw_request_body}")`.
Validate the timestamp against a short tolerance window to prevent replay attacks;
the Python and TypeScript SDK verifiers reject signatures more than five minutes old
by default.

## Admin API (`ADMIN_TOKEN`)

The `/admin/keys` routes manage API keys for operators. They use a **separate**
credential from API keys: set `ADMIN_TOKEN` to a strong random value and send it
as `Authorization: Bearer <ADMIN_TOKEN>` (or `x-api-key: <ADMIN_TOKEN>`). Regular
API keys, including keys with the `admin` scope, are not accepted on these
routes.

The admin API is disabled by default. When `ADMIN_TOKEN` is unset or empty, each
`/admin/keys` route returns `404 not_found`, as if the routes did not exist. A
missing or wrong token returns `401 unauthorized`. Responses use the standard
error envelope (`{ "code": "...", "error": "..." }`). Keys are addressed by
`key_prefix`, the first 8 lowercase hex characters of the SHA-256 hash of the
key. Plaintext keys are returned only by create and rotate. Every create, revoke
and rotate writes an `audit_log` row in the same transaction as the change.

### `GET /admin/keys`
Lists metadata for every API key, newest first. Never returns plaintext keys or
full hashes.
```json
[
  {
    "key_prefix": "3f9a1c2b",
    "name": "ci-reader",
    "tier": "free",
    "rate_limit_per_min": 120,
    "scopes": ["read"],
    "revoked": false,
    "expires_at": null,
    "last_used_at": null,
    "created_at": "2026-07-15T12:00:00Z"
  }
]
```

### `POST /admin/keys`
Creates an API key. Body fields:
- `name` (required): 1–100 characters after trimming.
- `tier` (optional, default `free`): 1–32 characters, `a-z`, `0-9`, `-` or `_`.
- `rate_limit_per_min` (optional, default `60`): integer 1–100000.
- `scopes` (optional, default `["read"]`): one or more of `read`, `rpc`,
  `webhooks:write`, `admin`.
- `expires_at` (optional): RFC 3339 timestamp in the future; omit for a key that
  never expires.

Returns `201 Created` with the plaintext `key` (`lqk_` prefix) plus the metadata
fields shown above. The plaintext is shown only in this response.
```json
{ "key": "lqk_...", "key_prefix": "3f9a1c2b", "name": "ci-reader",
  "tier": "free", "rate_limit_per_min": 120, "scopes": ["read"],
  "revoked": false, "expires_at": null, "last_used_at": null,
  "created_at": "2026-07-15T12:00:00Z" }
```

### `POST /admin/keys/:prefix/revoke`
Revokes a key immediately. `:prefix` must be 8–64 lowercase hex characters of
the key's SHA-256 hash. Idempotent: revoking an already-revoked key returns the
same metadata. Returns `200 OK` with the key metadata. `400 bad_request` for a
malformed prefix, `404 not_found` if no key matches, and `409 conflict` if the
prefix matches more than one key (use a longer prefix). Revocation evicts the
key from this API instance's cache immediately; other replicas converge within
`API_KEY_CACHE_TTL_SECS`.

### `POST /admin/keys/:prefix/rotate`
Issues a replacement key with the same name, tier, rate limit, scopes and expiry
as the key addressed by `:prefix`. Optional body: `{ "grace_seconds": 0 }`
(0–604800, default `0`). With `0` the old key is revoked immediately; with a
positive value its expiry is capped at `now + grace_seconds` so existing callers
can migrate. Returns `200 OK` with the new plaintext `key`, its metadata, and a
`previous` object with the old key's metadata. The old key's hash must not
already be revoked; `400 bad_request` for a malformed prefix or out-of-range
grace, `404 not_found` if no key matches, and `409 conflict` if the prefix is
ambiguous or the key is already revoked.
```json
{ "key": "lqk_...", "key_prefix": "7d2e4f10", "name": "ci-reader",
  "tier": "free", "rate_limit_per_min": 120, "scopes": ["read"],
  "revoked": false, "expires_at": null, "last_used_at": null,
  "created_at": "2026-07-15T12:05:00Z",
  "previous": { "key_prefix": "3f9a1c2b", "revoked": true, "...": "..." } }
```
