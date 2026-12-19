# @lumenqraph/sdk

Typed TypeScript client for the [Lumenqraph](https://github.com/Lumen-Scribe/Lumenqraph)
Soroban event-indexer API — REST and GraphQL, zero runtime dependencies (uses
the platform `fetch`; Node 18+ or the browser).

## Install

```bash
npm install @lumenqraph/sdk
```

The package ships both ES module and CommonJS builds (#853), so it loads from
either module system on every supported Node version (18+):

```ts
// ESM / TypeScript
import { LumenqraphClient } from "@lumenqraph/sdk";
```

```js
// CommonJS (Jest, older NestJS, serverless handlers, scripts)
const { LumenqraphClient } = require("@lumenqraph/sdk");
```

Both builds expose the same API and ship their own type declarations. Load the
package one way per process: the ESM and CommonJS builds are separate module
instances, so a `LumenqraphError` thrown by one is not `instanceof` the class
from the other.

## Quick start

```ts
import { LumenqraphClient } from "@lumenqraph/sdk";

const lq = new LumenqraphClient({
  baseUrl: "http://localhost:8080",
  apiKey: process.env.LUMENQRAPH_API_KEY, // only if REQUIRE_API_KEY is on
});

// Which contracts are indexed?
const contracts = await lq.listContracts();

// Recent decoded + typed events (REST, limit/offset).
const events = await lq.listEvents(contracts[0].contract_id, { limit: 20 });

// Current on-chain state (instance storage) and per-holder balances.
const state = await lq.getState(contracts[0].contract_id);
const balances = await lq.getData(contracts[0].contract_id, { label: "balance" });

// A read-only view call, type-checked against the on-chain spec.
const dec = await lq.call(contracts[0].contract_id, { function: "decimals" });
console.log(dec.result);

// Dry-run any call and preview its result, events, and cost.
const preview = await lq.simulate(contracts[0].contract_id, {
  function: "transfer",
  args: { from: "G...", to: "G...", amount: "100" },
});

// Retrieve a generated typed client for a contract.
const sdkCode = await lq.generateSdk(contracts[0].contract_id, { lang: "ts" });
```

## Client identification (#856)

Every request, including `streamEvents`, carries
`User-Agent: lumenqraph-sdk-js/<version>` so operators can see which SDK
versions are calling the API. Add your own application name with the
`userAgent` option:

```ts
const lq = new LumenqraphClient({
  baseUrl: "http://localhost:8080",
  userAgent: "my-indexer/1.4.0", // → "lumenqraph-sdk-js/0.1.0 my-indexer/1.4.0"
});
```

The version is exported as `SDK_VERSION`. Browsers may drop `User-Agent`
from `fetch` requests; server-side runtimes send it.

## Retry, backoff, and timeout (#81)

The client retries transient failures automatically with **exponential backoff
+ full jitter** and honours the `Retry-After` header on `429` responses. Each
attempt gets its own timeout window via `AbortController`.

```ts
const lq = new LumenqraphClient({
  baseUrl: "http://localhost:8080",
  retry: {
    maxRetries:  3,       // default: 3  — set to 0 to disable
    baseDelayMs: 250,     // default: 250 ms
    maxDelayMs:  30_000,  // default: 30 s  cap on computed delay
    timeoutMs:   10_000,  // default: 10 s  per-request timeout
  },
});
```

Retried statuses: `429`, `502`, `503`, `504`, and any network/abort error.
All other non-2xx responses are thrown immediately as `LumenqraphError`.

## Webhook signature verification (#83)

Every webhook delivery carries an `X-Lumenqraph-Signature: t=<timestamp>,v1=<hmac>`
header. Use the `verifyWebhook` helper — it enforces timestamp freshness and uses
the Web Crypto API for a **constant-time comparison** safe against timing attacks.

```ts
import { verifyWebhook } from "@lumenqraph/sdk";

// Express / Node example:
app.post("/hook", express.raw({ type: "*/*" }), async (req, res) => {
  const valid = await verifyWebhook(
    req.body,                                           // raw Buffer or string
    req.headers["x-lumenqraph-signature"] as string,   // "t=…,v1=…"
    process.env.WEBHOOK_SECRET!,
  );
  if (!valid) return res.status(401).send("invalid signature");
  // process event …
  res.sendStatus(200);
});
```

### Testing your receiver

Once the receiver is deployed, ask the API to send it a signed `ping` and check
the answer, then read the subscription back to confirm its state:

```ts
const hook = await lq.createWebhook({ url: "https://example.com/hook" });
// store hook.secret — it is only returned here

const ping = await lq.testWebhook(hook.id);
if (!ping.delivered) {
  console.error("receiver rejected the ping:", ping.status_code ?? ping.error);
}

const current = await lq.getWebhook(hook.id); // active, filters, auto-disable state
```

The ping is signed with the subscription secret exactly like a real delivery,
so a receiver that uses `verifyWebhook` and answers `2xx` reports
`delivered: true`.

`verifyWebhook(rawBody, signatureHeader, secret): Promise<boolean>`

- `rawBody` — `string` or `Uint8Array` (the raw, un-parsed request body).
- `signatureHeader` — the full `X-Lumenqraph-Signature` header value, e.g. `"t=1727090000,v1=abc123…"`.
- `secret` — the subscription secret returned at webhook creation.

## Cursor pagination

The GraphQL endpoint exposes Relay-style cursor connections. The SDK wraps them
as an async iterator that fetches page after page for you:

```ts
for await (const ev of lq.paginateEvents(contractId, { pageSize: 100 })) {
  console.log(ev.ledger, ev.event_name, ev.enriched ?? ev.decoded_value);
}
```

Or drive it a page at a time:

```ts
let page = await lq.eventsPage(contractId, { first: 50 });
while (page.hasNextPage) {
  page = await lq.eventsPage(contractId, { first: 50, after: page.endCursor! });
}
```

## Raw GraphQL

```ts
const data = await lq.graphql<{ transfers: { edges: { node: unknown }[] } }>(`
  query($id: String!) {
    transfers(contractId: $id, first: 10) {
      edges { node { fromAddr toAddr amount ledger } }
      pageInfo { hasNextPage endCursor }
    }
  }`,
  { id: contractId },
);
```

## API surface

| Method | Endpoint |
| --- | --- |
| `health()` | `GET /health` |
| `livez()` / `readyz()` | `GET /livez` / `GET /readyz` |
| `listContracts()` | `GET /contracts` |
| `getInterface(id)` | `GET /contracts/:id/interface` |
| `refreshContract(id)` | `POST /contracts/:id/refresh` |
| `generateSdk(id, { lang, version })` | `GET /contracts/:id/sdk` |
| `getState(id, { limit })` | `GET /contracts/:id/state` |
| `getData(id, { label, limit })` | `GET /contracts/:id/data` |
| `getDataKey(id, keyHash, { limit })` | `GET /contracts/:id/data/:keyHash` |
| `listEvents(id, { limit, after, eventName })` | `GET /contracts/:id/events` |
| `getStats(id, { bucket, groupBy, from, to, fromLedger, toLedger, resolution, window })` | `GET /contracts/:id/stats` |
| `listTransfers(id, { limit, after, from, to })` | `GET /contracts/:id/transfers` |
| `listSwaps(id, { limit, after, sender, sellToken, buyToken })` | `GET /contracts/:id/swaps` |
| `listNftEvents(id, { limit, after, kind, from, to, tokenId })` | `GET /contracts/:id/nfts` |
| `listLiquidityEvents(id, { limit, after, kind, provider })` | `GET /contracts/:id/liquidity` |
| `createWebhook({ url, subscriptions })` | `POST /webhooks` |
| `listWebhooks()` | `GET /webhooks` |
| `getWebhook(id)` | `GET /webhooks/:id` |
| `updateWebhook(id, { url, subscriptions, active })` | `PATCH /webhooks/:id` |
| `deleteWebhook(id)` | `DELETE /webhooks/:id` |
| `testWebhook(id)` | `POST /webhooks/:id/test` |
| `listDeliveries(webhookId, { limit, after, includeSummary })` | `GET /webhooks/:id/deliveries` |
| `redriveWebhook(id, { since })` | `POST /webhooks/:id/redrive` |
| `reenableWebhook(id)` | `POST /webhooks/:id/reenable` |
| `rotateWebhookSecret(id, { graceSeconds })` | `POST /webhooks/:id/rotate-secret` |
| `paginateEventsRest` / `paginateTransfers` / `paginateSwaps` / `paginateNftEvents` / `paginateLiquidityEvents` / `paginateDeliveries` | REST keyset cursor (`after` / `next_cursor`) |
| `listFunctions(id)` | `GET /contracts/:id/functions` |
| `call(id, { function, args, sourceAccount })` | `POST /contracts/:id/call` |
| `simulate(id, { function, args, sourceAccount })` | `POST /contracts/:id/simulate` |
| `graphql(query, variables)` | `POST /graphql` |
| `eventsPage` / `paginateEvents` | `POST /graphql` (cursor) |
| `verifyWebhook(rawBody, sigHeader, secret)` *(standalone)* | — |

Every REST list endpoint returns the same envelope, `{ data, has_more, next_cursor }`.
Pass `next_cursor` as `after` to get the next page. `offset` still works but is
deprecated and capped at 10,000 rows.

Webhook secret rotation returns the new `secret` and
`previous_secret_expires_at`. The server keeps signing with the previous secret
until that grace-period expiry (24 hours by default).

Errors for non-2xx responses are thrown as `LumenqraphError` (`.status`, `.body`).

## Generated types (#82)

SDK response types are generated from the canonical OpenAPI schema at
`openapi.yaml` (repo root) via `openapi-typescript`. The generated file lives
at `generated/api.d.ts` and is committed. The exported types (`Contract`,
`EventRecord`, `WebhookDelivery`, …) are re-exports of
`components["schemas"][…]` rather than hand-written copies (#854), so a
regenerated spec change is a compile error wherever the changed field is used.
`src/types.test.ts` asserts that. See [CODEGEN.md](CODEGEN.md) for the full workflow.

```bash
# Regenerate after editing openapi.yaml:
cd sdk/typescript
npm run codegen

# Verify (run in CI):
npm run codegen:check
```

## Build from source

```bash
cd sdk/typescript
npm install
npm run build        # emits dist/ (ESM + .d.ts) and dist/cjs/ (CommonJS + .d.ts)
npm test             # runs vitest
npm run typecheck    # tsc --noEmit
npm run codegen:check # verify generated types are up to date
npm run smoke:pack   # pack the tarball, then import it from ESM and require() it from CJS
```

## License

MIT
