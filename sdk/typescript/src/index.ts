import type { components } from "../generated/api.js";
import { SDK_VERSION } from "./version.js";

export { SDK_VERSION };

/**
 * Lumenqraph TypeScript SDK — a typed client over the Lumenqraph REST + GraphQL
 * API. Zero runtime dependencies: it uses the platform `fetch` (Node 18+ or the
 * browser).
 *
 * ```ts
 * import { LumenqraphClient } from "@lumenqraph/sdk";
 *
 * const lq = new LumenqraphClient({ baseUrl: "http://localhost:8080" });
 * const contracts = await lq.listContracts();
 * for await (const ev of lq.paginateEvents(contracts[0].contract_id)) {
 *   console.log(ev.event_name, ev.enriched ?? ev.decoded_value);
 * }
 * ```
 */

// ---- Types ----
//
// Response types come from `generated/api.d.ts`, which `npm run codegen`
// produces from the repository's `openapi.yaml` (see CODEGEN.md). They are
// re-exported here under their schema names, so a change to the spec that is
// regenerated shows up as a compile error wherever the SDK (or a caller) uses
// the changed field.
//
// The only response types still written by hand are ones the spec has no
// schema for (materialized rows, stats, the small webhook-management bodies),
// plus `& { ... }` extensions for fields the server returns but the spec does
// not describe yet. Every hand extension is asserted to stay assignable to its
// generated base in `src/types.test.ts`.

type Schemas = components["schemas"];

export type Json = unknown;

export type Contract = Schemas["Contract"];

export type EventRecord = Schemas["EventRecord"];

export type Transfer = Schemas["Transfer"];

export type StateVersion = Schemas["StateVersion"];

export type ContractState = Schemas["ContractState"];

/**
 * A per-key contract-data entry. Extends the generated `DataKey` schema with
 * `ledger_key_hash`, which the server returns but `openapi.yaml` does not list
 * yet.
 */
export type DataKey = Schemas["DataKey"] & {
  /**
   * hex(sha256(XDR LedgerKey)) — the standard Stellar ledger-key hash, which
   * includes the entry's durability. Use {@link ledgerKeyHash} to compute it
   * client-side from a contract id, key ScVal and durability.
   */
  ledger_key_hash: string;
};

export type ContractData = Omit<Schemas["ContractData"], "keys"> & {
  keys: DataKey[];
};

export type DataKeyVersionEntry = Schemas["DataKeyVersionEntry"];

/**
 * The version history of one per-key entry. Extends the generated schema with
 * `ledger_key_hash` (see {@link DataKey}).
 */
export type DataKeyHistory = Schemas["DataKeyHistory"] & {
  /** hex(sha256(XDR LedgerKey)); see {@link ledgerKeyHash}. */
  ledger_key_hash: string;
};

/**
 * Uniform keyset-paginated envelope returned by every REST list endpoint.
 * Pass `next_cursor` as `after` to fetch the next page.
 */
export type ListPage<T> = Schemas["PageMeta"] & { data: T[] };

export type ContractsResponse = ListPage<Contract>;

export type EventsResponse = Schemas["EventsPage"];

/**
 * Materialized AMM swap row (`/contracts/:id/swaps`). The spec describes these
 * rows only as `MaterializedPage` (untyped objects), so the row shape is
 * defined here.
 */
export interface Swap {
  event_id: string;
  contract_id: string;
  sender: string | null;
  sell_token: string | null;
  buy_token: string | null;
  sell_amount: string | null;
  buy_amount: string | null;
  raw_event_name: string;
  ledger: number;
  ledger_closed_at: string;
}

/** Materialized NFT event row (`/contracts/:id/nfts`); see {@link Swap}. */
export interface NftEvent {
  event_id: string;
  contract_id: string;
  event_kind: "mint" | "transfer" | "burn";
  from_addr: string | null;
  to_addr: string | null;
  token_id: string | null;
  ledger: number;
  ledger_closed_at: string;
}

/** Materialized liquidity event row (`/contracts/:id/liquidity`); see {@link Swap}. */
export interface LiquidityEvent {
  event_id: string;
  contract_id: string;
  event_kind: "add" | "remove";
  provider: string | null;
  amount_a: string | null;
  amount_b: string | null;
  shares: string | null;
  raw_event_name: string;
  extra_amounts: Json;
  ledger: number;
  ledger_closed_at: string;
}

export interface StatsBucket {
  bucket: string;
  count: number;
  breakdown?: Record<string, number>;
}

export interface StatsResponse {
  data: StatsBucket[];
  total: number;
}

export interface GetStatsOptions extends RequestOptions {
  resolution?: "1m" | "1h" | "1d" | "1w" | "1M" | "hour" | "day" | string;
  window?: string;
  bucket?: "hour" | "day" | "ledger" | string;
  groupBy?: "event_name" | string;
  from?: string;
  to?: string;
  fromLedger?: number;
  toLedger?: number;
}

export type CallResult = Schemas["CallResult"];

export interface CallOptions {
  function: string;
  /** Arguments: an object keyed by parameter name, or a positional array. */
  args?: Json;
  /** Optional `G…` source account for the simulation. */
  sourceAccount?: string;
}

export type WebhookKind = Schemas["WebhookKind"];

/**
 * A webhook subscription as returned by list, get and update (no secret).
 * Extends the generated schema with the multi-value filters and auto-disable
 * fields the server returns but `openapi.yaml` does not list yet.
 */
export type WebhookSubscription = Schemas["WebhookSubscription"] & {
  contract_ids?: string[] | null;
  event_names?: string[] | null;
  filter?: Json | null;
  auto_disabled_at?: string | null;
  auto_disabled_reason?: string | null;
};

/** The create response: the subscription plus its one-time signing `secret`. */
export type WebhookCreated = WebhookSubscription & Pick<Schemas["WebhookCreated"], "secret">;

/** @deprecated Use {@link WebhookSubscription} (or {@link WebhookCreated} for `createWebhook`). */
export type Webhook = WebhookSubscription;

/**
 * Result of `POST /webhooks/:id/test`: the signed `ping` was sent directly to
 * the subscription URL. `status_code` is present when the endpoint answered;
 * `error` is a coarse failure class when it did not.
 */
export interface WebhookTestResult {
  /** The ping's id, also sent as `X-Lumenqraph-Delivery-Id`. */
  delivery_id: string;
  /** Whether the endpoint answered with a 2xx status. */
  delivered: boolean;
  status_code?: number;
  error?: "timeout" | "connect_failed" | "request_failed";
}

export type WebhookDelivery = Schemas["WebhookDelivery"];

/** Per-status counts, present only when `includeSummary` is requested. */
export type DeliverySummary = Schemas["DeliverySummary"];

export type DeliveriesPage = Schemas["DeliveriesPage"];

/** Common keyset pagination options. `offset` is deprecated server-side. */
export interface PageOptions {
  limit?: number;
  /** `next_cursor` from the previous page. */
  after?: string;
  /** @deprecated Capped at 10,000 by the server; use `after`. */
  offset?: number;
  signal?: AbortSignal;
}

export interface CreateWebhookOptions {
  url: string;
  kind?: WebhookKind;
  contract_id?: string | null;
  event_name?: string | null;
  contract_ids?: string[] | null;
  event_names?: string[] | null;
  filter?: Json | null;
  active?: boolean;
}

export interface UpdateWebhookOptions {
  url?: string;
  kind?: WebhookKind;
  contract_id?: string | null;
  event_name?: string | null;
  contract_ids?: string[] | null;
  event_names?: string[] | null;
  filter?: Json | null;
  active?: boolean;
}

export interface RedriveWebhookOptions extends RequestOptions {
  since?: string;
}

export interface RotateWebhookSecretOptions extends RequestOptions {
  graceSeconds?: number;
}

export interface RedriveWebhookResponse {
  redriven: number;
}

export interface ReenableWebhookResponse {
  reenabled: true;
}

export interface RotatedWebhookSecret {
  id: string;
  secret: string;
  previous_secret_expires_at: string;
}

/** A Relay-style page returned by the GraphQL cursor connections. */
export interface Page<T> {
  nodes: T[];
  endCursor: string | null;
  hasNextPage: boolean;
}

// ---- Retry / timeout options (#81) ----

/**
 * Retry policy applied to every request made by the client.
 * All fields are optional; the client merges them with sensible defaults.
 */
export interface RetryOptions {
  /**
   * Maximum number of retry attempts after the first failure.
   * Default: 3.
   */
  maxRetries?: number;
  /**
   * Base delay in milliseconds for the first retry.
   * Subsequent delays grow exponentially (base * 2^attempt).
   * Default: 250 ms.
   */
  baseDelayMs?: number;
  /**
   * Hard cap on the computed delay before jitter, in milliseconds.
   * Default: 30 000 ms (30 s).
   */
  maxDelayMs?: number;
  /**
   * Per-request wall-clock timeout in milliseconds. The SDK cancels the
   * underlying `fetch` after this many milliseconds via `AbortController`.
   * Each retry gets a fresh timeout window.
   * Default: 10 000 ms (10 s).
   */
  timeoutMs?: number;
}

export interface ClientOptions {
  /** Base URL of the Lumenqraph API, e.g. `http://localhost:8080`. */
  baseUrl: string;
  /** API key, sent as `x-api-key` when `REQUIRE_API_KEY` is enabled. */
  apiKey?: string;
  /** Override the fetch implementation (defaults to global `fetch`). */
  fetch?: typeof fetch;
  /**
   * Retry / timeout policy.
   * Retries are attempted for network errors and HTTP 429 / 502 / 503 / 504.
   * Pass `{ maxRetries: 0 }` to disable retries entirely.
   */
  retry?: RetryOptions;
  /**
   * Optional application identifier appended to the SDK's `User-Agent`, e.g.
   * `"my-indexer/1.4.0"` gives `lumenqraph-sdk-js/0.1.0 my-indexer/1.4.0`.
   * Lets operators tell your traffic apart from other SDK users.
   */
  userAgent?: string;
}

/**
 * Build the `User-Agent` value the SDK sends on every request:
 * `lumenqraph-sdk-js/<version>`, followed by the caller's `appInfo` if given.
 *
 * Browsers may drop `User-Agent` from `fetch` requests; Node, Deno, Bun and
 * edge runtimes send it.
 */
export function sdkUserAgent(appInfo?: string): string {
  const base = `lumenqraph-sdk-js/${SDK_VERSION}`;
  const extra = appInfo?.trim();
  return extra ? `${base} ${extra}` : base;
}

export interface RequestOptions {
  /** Optional AbortSignal to cancel the request. */
  signal?: AbortSignal;
}

/**
 * Known machine-readable error codes returned by the API. Kept as a union with
 * a `string` fallback so newly introduced server codes do not break builds.
 */
export type KnownErrorCode =
  | "bad_request"
  | "unauthorized"
  | "forbidden"
  | "not_found"
  | "invalid_contract_id"
  | "invalid_request"
  | "rate_limited"
  | "simulation_failed"
  | "internal_error";

export type ErrorCode = KnownErrorCode | (string & {});

/** Error thrown for any non-2xx API response. */
export class LumenqraphError extends Error {
  /** Machine-readable error code from the response body, when present. */
  readonly code?: ErrorCode;
  /** Seconds to wait before retrying, parsed from `Retry-After`, when present. */
  readonly retryAfterSeconds?: number;
  /** Server-assigned request id from `X-Request-Id`, when present. */
  readonly requestId?: string;
  /** Response headers, for access to any other server metadata. */
  readonly headers: Headers;

  constructor(
    message: string,
    readonly status: number,
    readonly body: unknown,
    headers: Headers = new Headers(),
  ) {
    const code =
      typeof body === "object" && body !== null && typeof (body as { code?: unknown }).code === "string"
        ? ((body as { code: string }).code as ErrorCode)
        : undefined;
    const retryAfterSeconds = parseRetryAfterSeconds(headers.get("retry-after"));
    const requestId = headers.get("x-request-id") ?? undefined;
    const fullMessage = requestId ? `${message} (request id: ${requestId})` : message;
    super(fullMessage);
    this.name = "LumenqraphError";
    this.code = code;
    this.retryAfterSeconds = retryAfterSeconds;
    this.requestId = requestId;
    this.headers = headers;
  }
}

/** Parse a `Retry-After` header (delta-seconds or HTTP-date) into seconds. */
function parseRetryAfterSeconds(header: string | null): number | undefined {
  if (!header) return undefined;
  const trimmed = header.trim();
  const seconds = Number(trimmed);
  if (!Number.isNaN(seconds) && seconds >= 0) return seconds;
  const date = new Date(trimmed).getTime();
  if (!Number.isNaN(date)) {
    const delta = date - Date.now();
    return delta > 0 ? Math.ceil(delta / 1000) : 0;
  }
  return undefined;
}

// ---- Internal constants ----

const DEFAULT_MAX_RETRIES = 3;
const DEFAULT_BASE_DELAY_MS = 250;
const DEFAULT_MAX_DELAY_MS = 30_000;
const DEFAULT_TIMEOUT_MS = 10_000;

/** HTTP status codes that merit a retry. */
const RETRYABLE_STATUSES = new Set([429, 502, 503, 504]);

/** Generate a random UUID v4. */
function generateIdempotencyKey(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  // Fallback for older environments
  return "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    const v = c === "x" ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}

function isIdempotentMethod(method: string): boolean {
  return method === "GET" || method === "HEAD" || method === "PUT" || method === "DELETE";
}

function isIdempotentUrl(method: string, url: string): boolean {
  if (isIdempotentMethod(method)) return true;
  // Allow explicit safe POSTs
  try {
    const u = new URL(url, "http://localhost");
    const path = u.pathname;
    // Safe endpoints
    if (path === "/call" || path === "/simulate") return true;
    if (path.endsWith("/call") || path.endsWith("/simulate")) return true;
    return false;
  } catch {
    return false;
  }
}

// ---- Client ----

export class LumenqraphClient {
  private readonly baseUrl: string;
  private readonly apiKey?: string;
  private readonly doFetch: typeof fetch;
  private readonly retry: Required<RetryOptions>;
  private readonly userAgent: string;

  constructor(opts: ClientOptions) {
    this.baseUrl = opts.baseUrl.replace(/\/+$/, "");
    this.apiKey = opts.apiKey;
    this.userAgent = sdkUserAgent(opts.userAgent);
    const f = opts.fetch ?? globalThis.fetch;
    if (!f) {
      throw new Error(
        "no fetch implementation available; pass one via ClientOptions.fetch",
      );
    }
    this.doFetch = f.bind(globalThis);
    this.retry = {
      maxRetries:   opts.retry?.maxRetries   ?? DEFAULT_MAX_RETRIES,
      baseDelayMs:  opts.retry?.baseDelayMs  ?? DEFAULT_BASE_DELAY_MS,
      maxDelayMs:   opts.retry?.maxDelayMs   ?? DEFAULT_MAX_DELAY_MS,
      timeoutMs:    opts.retry?.timeoutMs    ?? DEFAULT_TIMEOUT_MS,
    };
  }

  // ---- REST ----

  /** Liveness + indexing-lag report. */
  health(opts: RequestOptions = {}): Promise<Json> {
    return this.get("/health", {}, opts.signal);
  }

  /** Liveness probe: the process is up. */
  livez(opts: RequestOptions = {}): Promise<Json> {
    return this.get("/livez", {}, opts.signal);
  }

  /** Readiness probe: the API can reach Postgres. */
  readyz(opts: RequestOptions = {}): Promise<Json> {
    return this.get("/readyz", {}, opts.signal);
  }

  /**
   * Contracts the indexer has seen, with per-contract event counts.
   * Supports cursor-based pagination: pass the `next_cursor` from a previous
   * response as `after` to fetch the next page.
   */
  listContracts(
    opts: { limit?: number; after?: string; signal?: AbortSignal } = {},
  ): Promise<ContractsResponse> {
    return this.get("/contracts", { limit: opts.limit, after: opts.after }, opts.signal);
  }

  /** A contract's decoded on-chain interface (functions, events, types). */
  getInterface(contractId: string, opts: RequestOptions = {}): Promise<Json> {
    return this.get(`/contracts/${enc(contractId)}/interface`, {}, opts.signal);
  }

  /** Re-read a contract's on-chain interface now instead of waiting for the indexer. */
  refreshContract(contractId: string, opts: RequestOptions = {}): Promise<Json> {
    return this.post(`/contracts/${enc(contractId)}/refresh`, undefined, opts.signal);
  }

  /** The version history of a contract's interface with semantic diffs. */
  getInterfaceHistory(
    contractId: string,
    opts: { limit?: number; signal?: AbortSignal } = {},
  ): Promise<Json> {
    return this.get(`/contracts/${enc(contractId)}/interface/history`, {
      limit: opts.limit,
    }, opts.signal);
  }

  /** The semantic diff between any two interface versions of a contract. */
  getInterfaceDiff(
    contractId: string,
    opts: { from?: number; to?: number; signal?: AbortSignal } = {},
  ): Promise<Json> {
    return this.get(`/contracts/${enc(contractId)}/interface/diff`, {
      from: opts.from,
      to: opts.to,
    }, opts.signal);
  }

  /** A historical version of a contract's interface. */
  getInterfaceAtVersion(
    contractId: string,
    version: number,
    opts: RequestOptions = {},
  ): Promise<Json> {
    return this.get(`/contracts/${enc(contractId)}/interface`, {
      version,
    }, opts.signal);
  }

  /**
   * Retrieve a generated SDK client for a contract.
   * Returns the generated source code as a string.
   */
  generateSdk(
    contractId: string,
    opts?: { lang?: "ts"; version?: number } & RequestOptions,
  ): Promise<string> {
    return this.get<string>(
      `/contracts/${enc(contractId)}/sdk`,
      {
        lang: opts?.lang,
        version: opts?.version,
      },
      opts?.signal,
    );
  }

  /**
   * Retrieve time-bucketed event statistics for a contract.
   */
  getStats(
    contractId: string,
    opts: GetStatsOptions = {},
  ): Promise<StatsResponse> {
    return this.get<StatsResponse>(
      `/contracts/${enc(contractId)}/stats`,
      {
        resolution: opts.resolution,
        window: opts.window,
        bucket: opts.bucket,
        group_by: opts.groupBy,
        from: opts.from,
        to: opts.to,
        from_ledger: opts.fromLedger,
        to_ledger: opts.toLedger,
      },
      opts.signal,
    );
  }

  /** Versioned instance-storage snapshots, newest first (`limit=1` = current). */
  getState(contractId: string, opts: { limit?: number; signal?: AbortSignal } = {}): Promise<ContractState> {
    return this.get(`/contracts/${enc(contractId)}/state`, { limit: opts.limit }, opts.signal);
  }

  /** Latest value of every per-key entry (e.g. holder balances). */
  getData(
    contractId: string,
    opts: { label?: string; limit?: number; signal?: AbortSignal } = {},
  ): Promise<ContractData> {
    return this.get(`/contracts/${enc(contractId)}/data`, {
      label: opts.label,
      limit: opts.limit,
    }, opts.signal);
  }

  /**
   * The version history of a single per-key entry (e.g. one balance).
   *
   * `keyHash` is the `ledger_key_hash` of the entry: hex(sha256(XDR LedgerKey)),
   * which includes the entry's durability. Compute it with {@link ledgerKeyHash}
   * from the contract id, key ScVal and durability.
   */
  getDataKey(
    contractId: string,
    keyHash: string,
    opts: { limit?: number; signal?: AbortSignal } = {},
  ): Promise<DataKeyHistory> {
    return this.get(`/contracts/${enc(contractId)}/data/${enc(keyHash)}`, {
      limit: opts.limit,
    }, opts.signal);
  }

  /** Recent events for a contract, newest first (cursor via `after`). */
  listEvents(
    contractId: string,
    opts: PageOptions & { eventName?: string } = {},
  ): Promise<EventsResponse> {
    return this.get(`/contracts/${enc(contractId)}/events`, {
      limit: opts.limit,
      offset: opts.offset,
      after: opts.after,
      event_name: opts.eventName,
    }, opts.signal);
  }

  /** Stream new contract events, reconnecting from the last received event. */
  async *streamEvents(
    contractId: string,
    opts: { eventName?: string; cursor?: string | number; signal?: AbortSignal } = {},
  ): AsyncGenerator<EventRecord> {
    const params = new URLSearchParams();
    if (opts.eventName) params.set("event_name", opts.eventName);

    let lastEventId: string | undefined;
    if (opts.cursor !== undefined) {
      const cursor = String(opts.cursor);
      const compositeCursor = /^(\d+):(.*)$/.exec(cursor);
      if (compositeCursor) {
        params.set("cursor", compositeCursor[1]!);
        params.set("cursor_event_id", compositeCursor[2]!);
        lastEventId = cursor;
      } else {
        params.set("cursor", cursor);
      }
    }

    const query = params.toString();
    const url = `${this.baseUrl}/contracts/${enc(contractId)}/events/stream${query ? `?${query}` : ""}`;
    let attempt = 0;

    while (!opts.signal?.aborted) {
      try {
        const headers = new Headers({ accept: "text/event-stream" });
        headers.set("user-agent", this.userAgent);
        if (this.apiKey) headers.set("x-api-key", this.apiKey);
        if (lastEventId) headers.set("last-event-id", lastEventId);

        const response = await this.doFetch(url, {
          headers,
          signal: opts.signal,
        });

        if (!response.ok) {
          const text = await response.text();
          const body = text ? safeJson(text) : null;
          if (RETRYABLE_STATUSES.has(response.status)) {
            await sleepWithSignal(streamRetryDelay(attempt), opts.signal);
            attempt++;
            continue;
          }
          const message =
            (body as { error?: string } | null)?.error ??
            `${response.status} ${response.statusText}`;
          throw new LumenqraphError(message, response.status, body ?? text, response.headers);
        }

        if (!response.body) throw new Error("SSE response has no body");

        for await (const frame of parseSseFrames(response.body)) {
          if (frame.id !== undefined) lastEventId = frame.id || undefined;
          if (frame.data === undefined) continue;

          const payload = JSON.parse(frame.data) as { data?: EventRecord } | EventRecord;
          const event =
            typeof payload === "object" && payload !== null && "data" in payload
              ? payload.data
              : payload;
          if (event) {
            yield event as EventRecord;
          }
        }

        if (opts.signal?.aborted) throw abortError();
        await sleepWithSignal(streamRetryDelay(attempt), opts.signal);
        attempt++;
      } catch (error) {
        if (opts.signal?.aborted) throw abortError();
        if (error instanceof LumenqraphError) throw error;
        await sleepWithSignal(streamRetryDelay(attempt), opts.signal);
        attempt++;
      }
    }

    throw abortError();
  }

  /** Fetch a single event by its unique ID. */
  getEvent(eventId: string, opts: RequestOptions = {}): Promise<EventRecord> {
    return this.get(`/events/${enc(eventId)}`, {}, opts.signal);
  }

  /** All indexed events emitted by a transaction, in emission order. */
  getTransactionEvents(
    txHash: string,
    opts: { limit?: number; signal?: AbortSignal } = {},
  ): Promise<{ tx_hash: string; count: number; data: EventRecord[] }> {
    return this.get(`/transactions/${enc(txHash)}/events`, {
      limit: opts.limit,
    }, opts.signal);
  }

  /** Materialized SEP-41 transfers, newest first (cursor via `after`). */
  listTransfers(
    contractId: string,
    opts: PageOptions & { from?: string; to?: string } = {},
  ): Promise<ListPage<Transfer>> {
    return this.get(`/contracts/${enc(contractId)}/transfers`, {
      limit: opts.limit,
      offset: opts.offset,
      after: opts.after,
      from: opts.from,
      to: opts.to,
    }, opts.signal);
  }

  /** Materialized AMM swaps, newest first (cursor via `after`). */
  listSwaps(
    contractId: string,
    opts: PageOptions & { sender?: string; sellToken?: string; buyToken?: string } = {},
  ): Promise<ListPage<Swap>> {
    return this.get(`/contracts/${enc(contractId)}/swaps`, {
      limit: opts.limit,
      offset: opts.offset,
      after: opts.after,
      sender: opts.sender,
      sell_token: opts.sellToken,
      buy_token: opts.buyToken,
    }, opts.signal);
  }

  /** Materialized NFT events, newest first (cursor via `after`). */
  listNftEvents(
    contractId: string,
    opts: PageOptions & {
      kind?: "mint" | "transfer" | "burn";
      from?: string;
      to?: string;
      tokenId?: string;
    } = {},
  ): Promise<ListPage<NftEvent>> {
    return this.get(`/contracts/${enc(contractId)}/nfts`, {
      limit: opts.limit,
      offset: opts.offset,
      after: opts.after,
      kind: opts.kind,
      from: opts.from,
      to: opts.to,
      token_id: opts.tokenId,
    }, opts.signal);
  }

  /** Materialized liquidity events, newest first (cursor via `after`). */
  listLiquidityEvents(
    contractId: string,
    opts: PageOptions & { kind?: "add" | "remove"; provider?: string } = {},
  ): Promise<ListPage<LiquidityEvent>> {
    return this.get(`/contracts/${enc(contractId)}/liquidity`, {
      limit: opts.limit,
      offset: opts.offset,
      after: opts.after,
      kind: opts.kind,
      provider: opts.provider,
    }, opts.signal);
  }

  /** A contract's callable view functions and their typed signatures. */
  listFunctions(contractId: string, opts: RequestOptions = {}): Promise<Json> {
    return this.get(`/contracts/${enc(contractId)}/functions`, {}, opts.signal);
  }

  /** Invoke a view function read-only and get a typed result. */
  call(contractId: string, opts: CallOptions & RequestOptions): Promise<CallResult> {
    return this.post(`/contracts/${enc(contractId)}/call`, {
      function: opts.function,
      args: opts.args ?? null,
      source_account: opts.sourceAccount,
    }, opts.signal);
  }

  /** Dry-run any call and preview its result, emitted events, and cost. */
  simulate(contractId: string, opts: CallOptions & RequestOptions): Promise<CallResult> {
    return this.post(`/contracts/${enc(contractId)}/simulate`, {
      function: opts.function,
      args: opts.args ?? null,
      source_account: opts.sourceAccount,
    }, opts.signal);
  }

  // ---- Webhooks ----

  /** Create a new webhook subscription. Returns the webhook with its secret. */
  createWebhook(opts: CreateWebhookOptions & RequestOptions): Promise<WebhookCreated> {
    return this.post("/webhooks", {
      url: opts.url,
      kind: opts.kind,
      contract_id: opts.contract_id,
      event_name: opts.event_name,
      contract_ids: opts.contract_ids,
      event_names: opts.event_names,
      filter: opts.filter,
      active: opts.active,
    }, opts.signal);
  }

  /** List all webhooks for this instance. */
  listWebhooks(opts: RequestOptions = {}): Promise<WebhookSubscription[]> {
    return this.get("/webhooks", {}, opts.signal);
  }

  /** Fetch one webhook subscription by ID (the secret is never returned). */
  getWebhook(id: string, opts: RequestOptions = {}): Promise<WebhookSubscription> {
    return this.get(`/webhooks/${enc(id)}`, {}, opts.signal);
  }

  /**
   * Send a signed `ping` to the subscription's URL now and report what the
   * endpoint answered. The ping is signed like a real delivery
   * (`X-Lumenqraph-Signature`), so it exercises your receiver's
   * {@link verifyWebhook} check end to end.
   */
  testWebhook(id: string, opts: RequestOptions = {}): Promise<WebhookTestResult> {
    return this.post(`/webhooks/${enc(id)}/test`, undefined, opts.signal);
  }

  /** Delete a webhook by ID. */
  deleteWebhook(id: string, opts: RequestOptions = {}): Promise<void> {
    return this.delete(`/webhooks/${enc(id)}`, opts.signal);
  }

  /** Update a webhook's URL, filters, or active status. */
  updateWebhook(id: string, opts: UpdateWebhookOptions & RequestOptions): Promise<WebhookSubscription> {
    // The server routes updates as PATCH /webhooks/:id (there is no POST route).
    return this.patch(`/webhooks/${enc(id)}`, {
      url: opts.url,
      kind: opts.kind,
      contract_id: opts.contract_id,
      event_name: opts.event_name,
      contract_ids: opts.contract_ids,
      event_names: opts.event_names,
      filter: opts.filter,
      active: opts.active,
    }, opts.signal);
  }

  /** Reset failed webhook deliveries to pending, optionally from a timestamp. */
  redriveWebhook(
    id: string,
    opts: RedriveWebhookOptions = {},
  ): Promise<RedriveWebhookResponse> {
    return this.post(
      `/webhooks/${enc(id)}/redrive`,
      undefined,
      opts.signal,
      { since: opts.since },
    );
  }

  /** Clear an auto-disable and reactivate a webhook subscription. */
  reenableWebhook(id: string, opts: RequestOptions = {}): Promise<ReenableWebhookResponse> {
    return this.post(`/webhooks/${enc(id)}/reenable`, undefined, opts.signal);
  }

  /** Rotate a webhook signing secret, retaining the previous one for a grace period. */
  rotateWebhookSecret(
    id: string,
    opts: RotateWebhookSecretOptions = {},
  ): Promise<RotatedWebhookSecret> {
    return this.post(
      `/webhooks/${enc(id)}/rotate-secret`,
      opts.graceSeconds === undefined ? undefined : { grace_seconds: opts.graceSeconds },
      opts.signal,
    );
  }

  /** List delivery attempts for a webhook, newest first (cursor via `after`). */
  listDeliveries(
    id: string,
    opts: PageOptions & { includeSummary?: boolean } = {},
  ): Promise<DeliveriesPage> {
    return this.get(`/webhooks/${enc(id)}/deliveries`, {
      limit: opts.limit,
      offset: opts.offset,
      after: opts.after,
      include_summary: opts.includeSummary,
    }, opts.signal);
  }

  // ---- GraphQL ----

  /** Execute a raw GraphQL query against `/graphql`. */
  async graphql<T = Json>(
    query: string,
    variables: Record<string, unknown> = {},
    opts: RequestOptions = {},
  ): Promise<T> {
    const body = await this.post<{ data?: T; errors?: { message: string }[] }>(
      "/graphql",
      { query, variables },
      opts.signal,
    );
    if (body.errors?.length) {
      throw new LumenqraphError(
        `GraphQL error: ${body.errors.map((e) => e.message).join("; ")}`,
        200,
        body.errors,
        new Headers(),
      );
    }
    return body.data as T;
  }

  /** One cursor page of events via GraphQL. */
  async eventsPage(
    contractId: string,
    opts: { first?: number; after?: string; eventName?: string; signal?: AbortSignal } = {},
  ): Promise<Page<EventRecord>> {
    const query = `
      query Events($id: String!, $name: String, $first: Int, $after: String) {
        events(contractId: $id, eventName: $name, first: $first, after: $after) {
          edges { cursor node {
            eventId contractId ledger ledgerClosedAt eventType eventName
            decodedTopics decodedValue enriched txHash inSuccessfulCall
          } }
          pageInfo { hasNextPage endCursor }
        }
      }`;
    const data = await this.graphql<{
      events: {
        edges: { cursor: string; node: Record<string, unknown> }[];
        pageInfo: { hasNextPage: boolean; endCursor: string | null };
      };
    }>(query, {
      id: contractId,
      name: opts.eventName ?? null,
      first: opts.first ?? 50,
      after: opts.after ?? null,
    }, { signal: opts.signal });
    return {
      nodes: data.events.edges.map((e) => e.node as unknown as EventRecord),
      endCursor: data.events.pageInfo.endCursor,
      hasNextPage: data.events.pageInfo.hasNextPage,
    };
  }

  /**
   * Async iterator over *all* of a contract's events via GraphQL cursor
   * pagination — transparently fetching page after page.
   *
   * Cancellation (#279): pass `signal` to cancel from the caller. Independently,
   * breaking out of the `for await` loop early runs this generator's `finally`
   * cleanup, which aborts the signal handed to the page fetches — so an
   * in-flight `eventsPage` request is cancelled rather than left to run and have
   * its result discarded.
   */
  async *paginateEvents(
    contractId: string,
    opts: { pageSize?: number; eventName?: string; signal?: AbortSignal } = {},
  ): AsyncGenerator<EventRecord> {
    // An internal controller, chained to the caller's signal, is what the page
    // fetches actually see. Early termination (a `break` in the consumer's
    // `for await`, or a thrown error) triggers the `finally` below, which aborts
    // it and tears down any pending request.
    const pageAborter = new AbortController();
    const external = opts.signal;
    const onExternalAbort = () => pageAborter.abort(external?.reason);
    if (external) {
      if (external.aborted) pageAborter.abort(external.reason);
      else external.addEventListener("abort", onExternalAbort, { once: true });
    }

    try {
      let after: string | undefined;
      for (;;) {
        const page = await this.eventsPage(contractId, {
          first: opts.pageSize ?? 100,
          after,
          eventName: opts.eventName,
          signal: pageAborter.signal,
        });
        for (const node of page.nodes) yield node;
        if (!page.hasNextPage || !page.endCursor) return;
        after = page.endCursor;
      }
    } finally {
      external?.removeEventListener("abort", onExternalAbort);
      pageAborter.abort();
    }
  }

  /**
   * Async iterator over *all* of a contract's events via REST cursor pagination.
   * Supports richer filters (topic, param, ledger range, time range) compared to GraphQL.
   * Transparently fetches page after page until all events are consumed.
   */
  async *paginateEventsRest(
    contractId: string,
    opts: {
      limit?: number;
      eventName?: string;
      fromLedger?: number;
      toLedger?: number;
      since?: string;
      until?: string;
      topic0?: string;
      topic1?: string;
      topic2?: string;
      topic3?: string;
      param?: string;
      signal?: AbortSignal;
    } = {},
  ): AsyncGenerator<EventRecord> {
    yield* this.paginateRest<EventRecord>(
      `/contracts/${enc(contractId)}/events`,
      {
        limit: opts.limit ?? 100,
        event_name: opts.eventName,
        from_ledger: opts.fromLedger,
        to_ledger: opts.toLedger,
        since: opts.since,
        until: opts.until,
        topic0: opts.topic0,
        topic1: opts.topic1,
        topic2: opts.topic2,
        topic3: opts.topic3,
        param: opts.param,
      },
      opts.signal,
    );
  }

  /** Async iterator over *all* of a contract's transfers via cursor pagination. */
  paginateTransfers(
    contractId: string,
    opts: { limit?: number; from?: string; to?: string; signal?: AbortSignal } = {},
  ): AsyncGenerator<Transfer> {
    return this.paginateRest<Transfer>(
      `/contracts/${enc(contractId)}/transfers`,
      { limit: opts.limit ?? 100, from: opts.from, to: opts.to },
      opts.signal,
    );
  }

  /** Async iterator over *all* of a contract's AMM swaps via cursor pagination. */
  paginateSwaps(
    contractId: string,
    opts: { limit?: number; sender?: string; sellToken?: string; buyToken?: string; signal?: AbortSignal } = {},
  ): AsyncGenerator<Swap> {
    return this.paginateRest<Swap>(
      `/contracts/${enc(contractId)}/swaps`,
      {
        limit: opts.limit ?? 100,
        sender: opts.sender,
        sell_token: opts.sellToken,
        buy_token: opts.buyToken,
      },
      opts.signal,
    );
  }

  /** Async iterator over *all* of a contract's NFT events via cursor pagination. */
  paginateNftEvents(
    contractId: string,
    opts: {
      limit?: number;
      kind?: "mint" | "transfer" | "burn";
      from?: string;
      to?: string;
      tokenId?: string;
      signal?: AbortSignal;
    } = {},
  ): AsyncGenerator<NftEvent> {
    return this.paginateRest<NftEvent>(
      `/contracts/${enc(contractId)}/nfts`,
      {
        limit: opts.limit ?? 100,
        kind: opts.kind,
        from: opts.from,
        to: opts.to,
        token_id: opts.tokenId,
      },
      opts.signal,
    );
  }

  /** Async iterator over *all* of a contract's liquidity events via cursor pagination. */
  paginateLiquidityEvents(
    contractId: string,
    opts: { limit?: number; kind?: "add" | "remove"; provider?: string; signal?: AbortSignal } = {},
  ): AsyncGenerator<LiquidityEvent> {
    return this.paginateRest<LiquidityEvent>(
      `/contracts/${enc(contractId)}/liquidity`,
      { limit: opts.limit ?? 100, kind: opts.kind, provider: opts.provider },
      opts.signal,
    );
  }

  /** Async iterator over *all* delivery attempts of a webhook via cursor pagination. */
  paginateDeliveries(
    id: string,
    opts: { limit?: number; signal?: AbortSignal } = {},
  ): AsyncGenerator<WebhookDelivery> {
    return this.paginateRest<WebhookDelivery>(
      `/webhooks/${enc(id)}/deliveries`,
      { limit: opts.limit ?? 100 },
      opts.signal,
    );
  }

  /**
   * Shared keyset paginator: follows `next_cursor` (sent as `after`) until
   * `has_more` is false.
   */
  private async *paginateRest<T>(
    path: string,
    query: Record<string, unknown>,
    signal?: AbortSignal,
  ): AsyncGenerator<T> {
    let after: string | undefined;
    for (;;) {
      const page = await this.get<ListPage<T>>(path, { ...query, after }, signal);
      for (const item of page.data) yield item;
      if (!page.has_more || !page.next_cursor) return;
      after = page.next_cursor;
    }
  }

  // ---- Internals ----

  private async get<T = Json>(
    path: string,
    query: Record<string, unknown> = {},
    signal?: AbortSignal,
  ): Promise<T> {
    const url = new URL(this.baseUrl + path);
    for (const [k, v] of Object.entries(query)) {
      if (v !== undefined && v !== null) url.searchParams.set(k, String(v));
    }
    return this.request<T>(url.toString(), { method: "GET" }, signal);
  }

  private post<T = Json>(
    path: string,
    body: unknown,
    signal?: AbortSignal,
    query: Record<string, unknown> = {},
  ): Promise<T> {
    const url = new URL(this.baseUrl + path);
    for (const [key, value] of Object.entries(query)) {
      if (value !== undefined && value !== null) url.searchParams.set(key, String(value));
    }
    return this.request<T>(url.toString(), {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }, signal);
  }

  private patch<T = Json>(path: string, body: unknown, signal?: AbortSignal): Promise<T> {
    return this.request<T>(this.baseUrl + path, {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }, signal);
  }

  private async delete<T = Json>(path: string, signal?: AbortSignal): Promise<T> {
    return this.request<T>(this.baseUrl + path, {
      method: "DELETE",
    }, signal);
  }

  /**
   * Core fetch wrapper with retry + timeout (#81, #142).
   *
   * Retry policy:
   *  - Network errors are retried for idempotent requests (GET, HEAD, PUT, DELETE)
   *    and explicitly safe POSTs (/call, /simulate). Non-idempotent POSTs are not
   *    retried by default to avoid duplicate side effects.
   *  - HTTP 429: honored with Retry-After for idempotent/safe requests.
   *  - HTTP 502 / 503 / 504: retried with exponential backoff + full jitter for
   *    idempotent/safe requests only.
   *  - Idempotency-Key is attached to non-idempotent POSTs when not already set.
   *  - Any other non-2xx: thrown immediately as `LumenqraphError`.
   *
   * Each attempt gets its own `AbortController` so the timeout window resets
   * after every retry — a slow response on attempt 1 doesn't eat the budget
   * for attempt 2. An external AbortSignal is checked before attempting retries,
   * allowing cancellation from the caller.
   */
  private async request<T>(url: string, init: RequestInit, signal?: AbortSignal): Promise<T> {
    const { maxRetries, baseDelayMs, maxDelayMs, timeoutMs } = this.retry;
    let attempt = 0;
    const method = (init.method || "GET").toUpperCase();
    const shouldRetry = isIdempotentUrl(method, url);

    // Attach Idempotency-Key to non-idempotent POSTs for server-side deduplication
    if (!shouldRetry && method === "POST") {
      const headers = new Headers(init.headers);
      if (!headers.has("idempotency-key") && !headers.has("Idempotency-Key")) {
        headers.set("Idempotency-Key", generateIdempotencyKey());
        init = { ...init, headers };
      }
    }

    for (;;) {
      // Check if externally aborted before making the request.
      if (signal?.aborted) {
        const err = new Error("AbortError");
        err.name = "AbortError";
        throw err;
      }

      // Fresh AbortController each attempt so the timeout window resets.
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), timeoutMs);

      // Listen for external abort signal and propagate it.
      const abortListener = () => controller.abort();
      signal?.addEventListener("abort", abortListener);

      let res: Response;
      let text: string;
      try {
        const headers = new Headers(init.headers);
        headers.set("user-agent", this.userAgent);
        if (this.apiKey) headers.set("x-api-key", this.apiKey);
        res = await this.doFetch(url, {
          ...init,
          headers,
          signal: controller.signal,
        });
        text = await res.text();
      } catch (err) {
        // Network error or timeout (AbortError).
        if (shouldRetry && attempt < maxRetries) {
          await sleep(jitteredDelay(attempt, baseDelayMs, maxDelayMs));
          attempt++;
          continue;
        }
        throw err;
      } finally {
        clearTimeout(timer);
        signal?.removeEventListener("abort", abortListener);
      }

      const parsed = text ? safeJson(text) : null;

      if (!res.ok) {
        // Retryable status?
        if (shouldRetry && RETRYABLE_STATUSES.has(res.status) && attempt < maxRetries) {
          const wait = retryAfterMs(res) ?? jitteredDelay(attempt, baseDelayMs, maxDelayMs);
          await sleep(wait);
          attempt++;
          continue;
        }
        const message =
          (parsed as { error?: string } | null)?.error ??
          `${res.status} ${res.statusText}`;
        throw new LumenqraphError(message, res.status, parsed ?? text, res.headers);
      }

      return parsed as T;
    }
  }
}

// ---- Webhook signature verification (#83, #449) ----

/**
 * Verify a Lumenqraph webhook delivery using its HMAC-SHA256 signature.
 *
 * The server signs `"{timestamp}.{raw_body}"` with the subscription secret and sends
 * the result as `X-Lumenqraph-Signature: t=<timestamp>,v1=<hex>`. Pass that header value
 * as `signatureHeader` and the **raw** (un-parsed) request body as either a
 * `string` or `Uint8Array`.
 *
 * This function enforces timestamp freshness to prevent replay attacks. By default,
 * signatures older than 5 minutes are rejected. You can customize this via `toleranceSecs`.
 *
 * Comparison is performed in constant time via the Web Crypto API so this
 * helper is safe to use in security-sensitive contexts. It mirrors the
 * server-side `verify_hmac_signature()` in `lumenqraph-core/src/crypto.rs`.
 *
 * @param rawBody         Raw HTTP request body (string or bytes).
 * @param signatureHeader Value of the `X-Lumenqraph-Signature` header,
 *                        e.g. `"t=1727090000,v1=abcdef…"`.
 * @param secret          The subscription secret returned at creation time.
 * @param toleranceSecs   Maximum age of the timestamp in seconds (default: 300 = 5 minutes).
 *                        Set to 0 to disable timestamp validation (not recommended).
 * @returns               `true` if the signature is valid and fresh, `false` otherwise.
 *
 * @example
 * // Express.js / Node
 * import express from "express";
 * import { verifyWebhook } from "@lumenqraph/sdk";
 *
 * app.post("/hook", express.raw({ type: "*\/*" }), async (req, res) => {
 *   const valid = await verifyWebhook(
 *     req.body,
 *     req.headers["x-lumenqraph-signature"] as string,
 *     process.env.WEBHOOK_SECRET!,
 *   );
 *   if (!valid) return res.status(401).send("invalid signature");
 *   // process req.body ...
 *   res.sendStatus(200);
 * });
 */
export async function verifyWebhook(
  rawBody: string | Uint8Array,
  signatureHeader: string,
  secret: string,
  toleranceSecs: number = 300,
): Promise<boolean> {
  return verifyTimestampedSignature(rawBody, signatureHeader, secret, toleranceSecs);
}

async function verifyTimestampedSignature(
  rawBody: string | Uint8Array,
  signatureHeader: string,
  secret: string,
  toleranceSecs: number,
): Promise<boolean> {
  // Parse "t=<timestamp>,v1=<hex>" format
  const parts = signatureHeader.split(",");
  let timestamp: number | null = null;
  const signatures: string[] = [];

  for (const part of parts) {
    const [key, value] = part.split("=");
    if (key === "t") {
      timestamp = parseInt(value || "", 10);
    } else if (key === "v1") {
      signatures.push(value || "");
    }
  }

  if (timestamp === null || signatures.length === 0) {
    return false;
  }

  // Check timestamp freshness to prevent replay attacks
  if (toleranceSecs > 0) {
    const now = Math.floor(Date.now() / 1000);
    const age = Math.abs(now - timestamp);
    if (age > toleranceSecs) {
      return false;
    }
  }

  // Encode inputs
  const enc = new TextEncoder();
  const bodyBytes: ArrayBuffer =
    typeof rawBody === "string"
      ? (enc.encode(rawBody).buffer as ArrayBuffer)
      : (rawBody.buffer.slice(rawBody.byteOffset, rawBody.byteOffset + rawBody.byteLength) as ArrayBuffer);
  
  const bodyStr = typeof rawBody === "string" 
    ? rawBody 
    : new TextDecoder().decode(rawBody);

  // Construct signed payload: "{timestamp}.{body}"
  const signedPayload = `${timestamp}.${bodyStr}`;
  const signedPayloadBytes = enc.encode(signedPayload).buffer as ArrayBuffer;
  const keyBuffer = enc.encode(secret).buffer as ArrayBuffer;

  // Import the secret as an HMAC-SHA-256 key via Web Crypto
  const cryptoKey = await crypto.subtle.importKey(
    "raw",
    keyBuffer,
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );

  // Compute the expected signature
  const sigBuffer = await crypto.subtle.sign("HMAC", cryptoKey, signedPayloadBytes);
  const expectedHex = bufToHex(sigBuffer);

  // Check against all provided v1 signatures (supports secret rotation)
  for (const providedHex of signatures) {
    if (expectedHex.length !== providedHex.length) continue;

    const expectedBytes = enc.encode(expectedHex);
    const providedBytes = enc.encode(providedHex);

    // Constant-time comparison
    let diff = 0;
    for (let i = 0; i < expectedBytes.length; i++) {
      // biome-ignore lint: intentional constant-time compare
      diff |= (expectedBytes[i] ?? 0) ^ (providedBytes[i] ?? 0);
    }
    if (diff === 0) return true;
  }

  return false;
}


// ---- Retry helpers (#81) ----

/**
 * Exponential backoff with full jitter.
 *
 * Computes `random(0, min(maxDelayMs, baseDelayMs * 2^attempt))`.
 * Full jitter (vs. capped jitter) avoids thundering-herd when many clients
 * retry at the same time after a 503.
 */
function jitteredDelay(attempt: number, baseMs: number, maxMs: number): number {
  const cap = Math.min(maxMs, baseMs * Math.pow(2, attempt));
  return Math.random() * cap;
}

/**
 * Parse a `Retry-After` response header into milliseconds.
 *
 * The header may be:
 *  - A non-negative integer: number of seconds to wait.
 *  - An HTTP-date: an absolute point in time.
 *
 * Returns `undefined` when the header is absent or unparseable so the caller
 * can fall back to its own backoff strategy.
 */
function retryAfterMs(res: Response): number | undefined {
  const header = res.headers.get("retry-after");
  if (!header) return undefined;

  // Try integer seconds first.
  const seconds = Number(header.trim());
  if (!isNaN(seconds) && seconds >= 0) return seconds * 1000;

  // Try an HTTP-date.
  const date = new Date(header).getTime();
  if (!isNaN(date)) {
    const delta = date - Date.now();
    return delta > 0 ? delta : 0;
  }

  return undefined;
}

interface SseFrame {
  id?: string;
  data?: string;
}

async function* parseSseFrames(
  body: ReadableStream<Uint8Array>,
): AsyncGenerator<SseFrame> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let data: string[] = [];
  let eventId: string | undefined;
  let lastEventId: string | undefined;
  let complete = false;

  const processLine = (line: string): SseFrame | undefined => {
    if (!line) {
      if (eventId !== undefined) lastEventId = eventId;
      const frame = data.length > 0 || eventId !== undefined
        ? { id: lastEventId, data: data.length > 0 ? data.join("\n") : undefined }
        : undefined;
      data = [];
      eventId = undefined;
      return frame;
    }

    if (line.startsWith(":")) return undefined;
    const colon = line.indexOf(":");
    const field = colon < 0 ? line : line.slice(0, colon);
    let value = colon < 0 ? "" : line.slice(colon + 1);
    if (value.startsWith(" ")) value = value.slice(1);

    if (field === "data") data.push(value);
    if (field === "id" && !value.includes("\0")) eventId = value;
    return undefined;
  };

  try {
    for (;;) {
      const result = await reader.read();
      if (result.done) {
        complete = true;
        buffer += decoder.decode();
      } else {
        buffer += decoder.decode(result.value, { stream: true });
      }

      let start = 0;
      for (let index = 0; index < buffer.length; index++) {
        const character = buffer[index];
        if (character !== "\n" && character !== "\r") continue;
        if (character === "\r" && index === buffer.length - 1 && !complete) break;

        const frame = processLine(buffer.slice(start, index));
        if (frame) yield frame;
        if (character === "\r" && buffer[index + 1] === "\n") index++;
        start = index + 1;
      }
      buffer = buffer.slice(start);

      if (complete) {
        if (buffer) {
          const frame = processLine(buffer);
          if (frame) yield frame;
        }
        const frame = processLine("");
        if (frame) yield frame;
        return;
      }
    }
  } finally {
    if (!complete) await reader.cancel().catch(() => undefined);
    reader.releaseLock();
  }
}

function streamRetryDelay(attempt: number): number {
  return Math.min(DEFAULT_MAX_DELAY_MS, DEFAULT_BASE_DELAY_MS * 2 ** Math.min(attempt, 16));
}

function sleepWithSignal(ms: number, signal?: AbortSignal): Promise<void> {
  if (signal?.aborted) return Promise.reject(abortError());

  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    const onAbort = () => {
      clearTimeout(timer);
      signal?.removeEventListener("abort", onAbort);
      reject(abortError());
    };
    signal?.addEventListener("abort", onAbort, { once: true });
    if (signal?.aborted) onAbort();
  });
}

function abortError(): Error {
  const error = new Error("The operation was aborted");
  error.name = "AbortError";
  return error;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// ---- Ledger key hashing (#741) ----

/** Durability of a Soroban contract-data ledger entry. */
export type Durability = "persistent" | "temporary";

/**
 * Compute the standard Stellar ledger-key hash for a contract-data entry:
 * `hex(sha256(XDR LedgerKey::ContractData { contract, key, durability }))`.
 *
 * This matches the server's `ledger_key_hash` (and the value used by Stellar
 * tooling), and — unlike a hash of the key alone — includes the entry's
 * durability, so persistent and temporary entries with the same key do not
 * collide.
 *
 * `keyScVal` is the key as a base64 XDR `ScVal` string (as returned by the API
 * in `DataKey.key`), or the raw XDR bytes.
 *
 * @example
 * const hash = ledgerKeyHash(contractId, keyScVal, "persistent");
 * const history = await lq.getDataKey(contractId, hash);
 */
export function ledgerKeyHash(
  contractId: string,
  keyScVal: unknown,
  durability: Durability,
): string {
  const contract = decodeContractId(contractId);
  const key = toXdrBytes(keyScVal);
  const durabilityValue = durability === "temporary" ? 1 : 0;

  // LedgerKey::ContractData is union arm 2 of LedgerKey:
  //   LedgerKey::ContractData(ScContractData) where ScContractData is
  //   { contract: ScAddress, key: ScVal, durability: ContractDataDurability }.
  // ScAddress::Contract is arm 1 and wraps a Hash (32 bytes).
  const parts: Uint8Array[] = [
    u32(2), // LedgerKey::ContractData
    u32(1), // ScAddress::Contract
    u32(0), // Hash discriminant (opaque fixed-length 32 bytes)
    contract,
    key,
    u32(durabilityValue), // ContractDataDurability: 0 = temporary, 1 = persistent
  ];
  return sha256Hex(concatBytes(parts));
}

/** Decode a `C…` contract id (StrKey) into its 32-byte payload. */
function decodeContractId(contractId: string): Uint8Array {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  const trimmed = contractId.trim();
  if (!trimmed.startsWith("C")) {
    throw new Error(`invalid contract id: ${contractId}`);
  }
  const body = trimmed.slice(1);
  let bits = 0;
  let value = 0;
  const out: number[] = [];
  for (const ch of body) {
    const idx = alphabet.indexOf(ch);
    if (idx < 0) throw new Error(`invalid contract id: ${contractId}`);
    value = (value << 5) | idx;
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      out.push((value >> bits) & 0xff);
    }
  }
  // StrKey payload is 32 bytes followed by a 2-byte CRC16 checksum.
  if (out.length < 34) throw new Error(`invalid contract id: ${contractId}`);
  return new Uint8Array(out.slice(0, 32));
}

/** Coerce a base64 XDR string or raw bytes into a `Uint8Array`. */
function toXdrBytes(value: unknown): Uint8Array {
  if (value instanceof Uint8Array) return value;
  if (typeof value === "string") {
    const binary = atob(value);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    return bytes;
  }
  throw new Error("keyScVal must be a base64 XDR string or Uint8Array");
}

/** Encode a 32-bit unsigned integer as 4 big-endian bytes. */
function u32(n: number): Uint8Array {
  return new Uint8Array([(n >>> 24) & 0xff, (n >>> 16) & 0xff, (n >>> 8) & 0xff, n & 0xff]);
}

function concatBytes(parts: Uint8Array[]): Uint8Array {
  let total = 0;
  for (const p of parts) total += p.length;
  const out = new Uint8Array(total);
  let offset = 0;
  for (const p of parts) {
    out.set(p, offset);
    offset += p.length;
  }
  return out;
}

/** Synchronous SHA-256 over bytes, returning lowercase hex. */
function sha256Hex(bytes: Uint8Array): string {
  const K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
  ];
  const H = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ];

  const bitLen = bytes.length * 8;
  const paddedLen = (((bytes.length + 8) >> 6) + 1) << 6;
  const msg = new Uint8Array(paddedLen);
  msg.set(bytes);
  msg[bytes.length] = 0x80;
  // 64-bit big-endian length (high 32 bits are zero for our inputs).
  msg[paddedLen - 4] = (bitLen >>> 24) & 0xff;
  msg[paddedLen - 3] = (bitLen >>> 16) & 0xff;
  msg[paddedLen - 2] = (bitLen >>> 8) & 0xff;
  msg[paddedLen - 1] = bitLen & 0xff;

  const w = new Uint32Array(64);
  const rotr = (x: number, n: number) => (x >>> n) | (x << (32 - n));

  for (let offset = 0; offset < paddedLen; offset += 64) {
    for (let i = 0; i < 16; i++) {
      const j = offset + i * 4;
      w[i] = ((msg[j]! << 24) | (msg[j + 1]! << 16) | (msg[j + 2]! << 8) | msg[j + 3]!) >>> 0;
    }
    for (let i = 16; i < 64; i++) {
      const s0 = rotr(w[i - 15]!, 7) ^ rotr(w[i - 15]!, 18) ^ (w[i - 15]! >>> 3);
      const s1 = rotr(w[i - 2]!, 17) ^ rotr(w[i - 2]!, 19) ^ (w[i - 2]! >>> 10);
      w[i] = (w[i - 16]! + s0 + w[i - 7]! + s1) >>> 0;
    }

    let [a, b, c, d, e, f, g, h] = H as [
      number, number, number, number, number, number, number, number,
    ];
    for (let i = 0; i < 64; i++) {
      const S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      const ch = (e & f) ^ (~e & g);
      const t1 = (h + S1 + ch + K[i]! + w[i]!) >>> 0;
      const S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const t2 = (S0 + maj) >>> 0;
      h = g;
      g = f;
      f = e;
      e = (d + t1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (t1 + t2) >>> 0;
    }

    H[0] = (H[0]! + a) >>> 0;
    H[1] = (H[1]! + b) >>> 0;
    H[2] = (H[2]! + c) >>> 0;
    H[3] = (H[3]! + d) >>> 0;
    H[4] = (H[4]! + e) >>> 0;
    H[5] = (H[5]! + f) >>> 0;
    H[6] = (H[6]! + g) >>> 0;
    H[7] = (H[7]! + h) >>> 0;
  }

  return H.map((x) => x.toString(16).padStart(8, "0")).join("");
}

// ---- Helpers ----

function enc(segment: string): string {
  return encodeURIComponent(segment);
}

function safeJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

function bufToHex(buf: ArrayBuffer): string {
  return Array.from(new Uint8Array(buf))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}
