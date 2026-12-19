import { describe, it, expect, vi } from "vitest";
import { LumenqraphClient, LumenqraphError, SDK_VERSION, sdkUserAgent } from "./index.js";

type Assert<T extends true> = T;
type TransferContractIdIsRequired = Assert<
  undefined extends Parameters<LumenqraphClient["listTransfers"]>[0]
    ? false
    : true
>;

// ---- helpers ----

/** Build a minimal event-shaped node for GraphQL page mocks. */
const eventNode = (id: string) => ({
  eventId: id,
  contractId: "C1",
  ledger: 1,
  ledgerClosedAt: "2024-01-01T00:00:00Z",
  eventType: "contract",
  eventName: "transfer",
  decodedTopics: null,
  decodedValue: null,
  enriched: null,
  txHash: "0xabc",
  inSuccessfulCall: true,
});

/** Build a well-formed GraphQL eventsPage response body. */
function gqlPage(
  ids: string[],
  hasNextPage: boolean,
  endCursor: string | null,
) {
  return {
    data: {
      events: {
        edges: ids.map((id) => ({ cursor: id, node: eventNode(id) })),
        pageInfo: { hasNextPage, endCursor },
      },
    },
  };
}

/** A vi.fn() that returns the given responses in order for each fetch call. */
function mockFetch(
  responses: Array<{
    status: number;
    body: unknown;
    headers?: Record<string, string>;
  }>,
) {
  let idx = 0;
  return vi.fn().mockImplementation(() => {
    const r = responses[idx++] ?? { status: 200, body: null };
    const text = JSON.stringify(r.body);
    const responseHeaders = r.headers ?? {};
    return Promise.resolve({
      ok: r.status >= 200 && r.status < 300,
      status: r.status,
      statusText: r.status === 200 ? "OK" : "Error",
      headers: {
        get: (name: string) => {
          const key = Object.keys(responseHeaders).find(
            (k) => k.toLowerCase() === name.toLowerCase(),
          );
          return key === undefined ? null : responseHeaders[key] ?? null;
        },
      },
      text: () => Promise.resolve(text),
    });
  });
}

function client(fetch: typeof globalThis.fetch, apiKey?: string) {
  return new LumenqraphClient({
    baseUrl: "http://api.example.com/",
    apiKey,
    fetch,
  });
}

// ---- URL / query construction ----

describe("URL construction", () => {
  it("listContracts hits /contracts", async () => {
    const f = mockFetch([{ status: 200, body: [] }]);
    await client(f).listContracts();
    expect(f.mock.calls[0]?.[0]).toBe("http://api.example.com/contracts");
  });

  it("trailing slash in baseUrl is stripped (no double slash in path)", async () => {
    const f = mockFetch([{ status: 200, body: [] }]);
    await client(f).listContracts();
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts");
  });

  it("getState appends limit param", async () => {
    const body = { contract_id: "C1", count: 0, versions: [] };
    const f = mockFetch([{ status: 200, body }]);
    await client(f).getState("C1", { limit: 5 });
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts/C1/state");
    expect(url.searchParams.get("limit")).toBe("5");
  });

  it("listEvents appends limit, offset, and event_name", async () => {
    const f = mockFetch([{ status: 200, body: { data: [], has_more: false, next_cursor: null } }]);
    await client(f).listEvents("C1", {
      limit: 10,
      offset: 20,
      eventName: "transfer",
    });
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts/C1/events");
    expect(url.searchParams.get("limit")).toBe("10");
    expect(url.searchParams.get("offset")).toBe("20");
    expect(url.searchParams.get("event_name")).toBe("transfer");
  });

  it("listTransfers with contractId hits /contracts/:id/transfers", async () => {
    const f = mockFetch([{ status: 200, body: [] }]);
    await client(f).listTransfers("C1");
    expect(new URL(f.mock.calls[0]?.[0] as string).pathname).toBe(
      "/contracts/C1/transfers",
    );
  });

  it("contract ID with special chars is URL-encoded", async () => {
    const f = mockFetch([{ status: 200, body: [] }]);
    await client(f).listEvents("C1/slash&amp");
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts/C1%2Fslash%26amp/events");
  });

  it("call POSTs to /contracts/:id/call", async () => {
    const body = {
      contract_id: "C1",
      function: "balance",
      result: 0,
      simulated_at_ledger: 1,
    };
    const f = mockFetch([{ status: 200, body }]);
    await client(f).call("C1", { function: "balance" });
    const [url, init] = f.mock.calls[0] as [string, RequestInit];
    expect(new URL(url).pathname).toBe("/contracts/C1/call");
    expect(init.method).toBe("POST");
  });

  it("getData appends label param when provided", async () => {
    const body = { contract_id: "C1", count: 0, keys: [] };
    const f = mockFetch([{ status: 200, body }]);
    await client(f).getData("C1", { label: "balance", limit: 10 });
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.searchParams.get("label")).toBe("balance");
    expect(url.searchParams.get("limit")).toBe("10");
  });

  it("undefined query params are omitted", async () => {
    const body = { contract_id: "C1", count: 0, versions: [] };
    const f = mockFetch([{ status: 200, body }]);
    await client(f).getState("C1");
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.searchParams.has("limit")).toBe(false);
  });

  it("getInterfaceHistory hits /contracts/:id/interface/history with limit", async () => {
    const f = mockFetch([{ status: 200, body: [] }]);
    await client(f).getInterfaceHistory("C1", { limit: 5 });
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts/C1/interface/history");
    expect(url.searchParams.get("limit")).toBe("5");
  });

  it("getInterfaceDiff hits /contracts/:id/interface/diff with from and to params", async () => {
    const f = mockFetch([{ status: 200, body: {} }]);
    await client(f).getInterfaceDiff("C1", { from: 1, to: 2 });
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts/C1/interface/diff");
    expect(url.searchParams.get("from")).toBe("1");
    expect(url.searchParams.get("to")).toBe("2");
  });

  it("getInterfaceAtVersion hits /contracts/:id/interface with version param", async () => {
    const f = mockFetch([{ status: 200, body: {} }]);
    await client(f).getInterfaceAtVersion("C1", 3);
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts/C1/interface");
    expect(url.searchParams.get("version")).toBe("3");
  });

  it("getStats sends bucket, grouping, time, and ledger filters", async () => {
    const f = mockFetch([{ status: 200, body: { data: [], total: 0 } }]);
    await client(f).getStats("C1", {
      bucket: "ledger",
      groupBy: "event_name",
      from: "2026-01-01T00:00:00Z",
      to: "2026-01-02T00:00:00Z",
      fromLedger: 10,
      toLedger: 20,
    });
    const url = new URL(f.mock.calls[0]?.[0] as string);
    expect(url.pathname).toBe("/contracts/C1/stats");
    expect(url.searchParams.get("bucket")).toBe("ledger");
    expect(url.searchParams.get("group_by")).toBe("event_name");
    expect(url.searchParams.get("from_ledger")).toBe("10");
    expect(url.searchParams.get("to_ledger")).toBe("20");
  });

  it("materialized list methods map typed filters to REST query names", async () => {
    const f = mockFetch([
      { status: 200, body: { data: [], has_more: false, next_cursor: null } },
      { status: 200, body: { data: [], has_more: false, next_cursor: null } },
      { status: 200, body: { data: [], has_more: false, next_cursor: null } },
    ]);
    const lq = client(f);
    await lq.listSwaps("C1", { sender: "G1", sellToken: "A", buyToken: "B" });
    await lq.listNftEvents("C1", { kind: "mint", tokenId: "7" });
    await lq.listLiquidityEvents("C1", { kind: "add", provider: "G2" });
    const urls = f.mock.calls.map(([url]) => new URL(url as string));
    expect(urls[0]?.searchParams.get("sell_token")).toBe("A");
    expect(urls[1]?.searchParams.get("token_id")).toBe("7");
    expect(urls[2]?.searchParams.get("provider")).toBe("G2");
  });

  it("webhook lifecycle methods use the expected endpoints and payloads", async () => {
    const f = mockFetch([
      { status: 200, body: { redriven: 3 } },
      { status: 200, body: { reenabled: true } },
      {
        status: 200,
        body: { id: "wh-1", secret: "new-secret", previous_secret_expires_at: "2026-01-02T00:00:00Z" },
      },
    ]);
    const lq = client(f);
    expect(await lq.redriveWebhook("wh-1", { since: "2026-01-01T00:00:00Z" })).toEqual({ redriven: 3 });
    expect(await lq.reenableWebhook("wh-1")).toEqual({ reenabled: true });
    expect((await lq.rotateWebhookSecret("wh-1", { graceSeconds: 60 })).secret).toBe("new-secret");

    const [redriveUrl, redriveInit] = f.mock.calls[0] as [string, RequestInit];
    expect(new URL(redriveUrl).searchParams.get("since")).toBe("2026-01-01T00:00:00Z");
    expect(redriveInit.method).toBe("POST");
    expect(new URL(f.mock.calls[1]?.[0] as string).pathname).toBe("/webhooks/wh-1/reenable");
    const rotateInit = f.mock.calls[2]?.[1] as RequestInit;
    expect(JSON.parse(rotateInit.body as string)).toEqual({ grace_seconds: 60 });
  });
});

describe("single-webhook endpoints (#855)", () => {
  it("getWebhook GETs /webhooks/:id and returns the subscription", async () => {
    const sub = {
      id: "wh-1",
      url: "https://example.com/hook",
      kind: "event",
      active: true,
      created_at: "2026-01-01T00:00:00Z",
    };
    const f = mockFetch([{ status: 200, body: sub }]);
    const got = await client(f).getWebhook("wh/1");
    expect(got).toEqual(sub);
    const [url, init] = f.mock.calls[0] as [string, RequestInit];
    expect(new URL(url).pathname).toBe("/webhooks/wh%2F1");
    expect(init.method).toBe("GET");
  });

  it("testWebhook POSTs /webhooks/:id/test and returns the ping result", async () => {
    const result = { delivery_id: "d-1", delivered: true, status_code: 204 };
    const f = mockFetch([{ status: 200, body: result }]);
    const got = await client(f).testWebhook("wh-1");
    expect(got).toEqual(result);
    expect(got.delivered).toBe(true);
    const [url, init] = f.mock.calls[0] as [string, RequestInit];
    expect(new URL(url).pathname).toBe("/webhooks/wh-1/test");
    expect(init.method).toBe("POST");
  });

  it("testWebhook surfaces a 404 for an unknown subscription", async () => {
    const f = mockFetch([{ status: 404, body: { error: "webhook subscription not found" } }]);
    await expect(client(f).testWebhook("missing")).rejects.toMatchObject({
      status: 404,
      message: "webhook subscription not found",
    });
  });

  it("updateWebhook PATCHes /webhooks/:id (the only update route)", async () => {
    const f = mockFetch([{ status: 200, body: { id: "wh-1", active: false } }]);
    await client(f).updateWebhook("wh-1", { active: false });
    const [url, init] = f.mock.calls[0] as [string, RequestInit];
    expect(new URL(url).pathname).toBe("/webhooks/wh-1");
    expect(init.method).toBe("PATCH");
    expect(JSON.parse(init.body as string)).toEqual({ active: false });
  });

  it("livez, readyz and refreshContract hit their endpoints", async () => {
    const f = mockFetch([
      { status: 200, body: "ok" },
      { status: 200, body: "ok" },
      { status: 200, body: { refreshed: true } },
    ]);
    const lq = client(f);
    await lq.livez();
    await lq.readyz();
    await lq.refreshContract("C1");
    const calls = f.mock.calls as [string, RequestInit][];
    expect(calls.map(([u, i]) => [i.method, new URL(u).pathname])).toEqual([
      ["GET", "/livez"],
      ["GET", "/readyz"],
      ["POST", "/contracts/C1/refresh"],
    ]);
  });
});

// ---- User-Agent (#856) ----

describe("User-Agent", () => {
  it("SDK_VERSION matches package.json", async () => {
    // The SDK has no @types/node, so load node:fs through an untyped specifier.
    const fsModule: string = "node:fs";
    const fs = (await import(fsModule)) as {
      readFileSync(path: URL, encoding: "utf8"): string;
    };
    const pkg = JSON.parse(
      fs.readFileSync(new URL("../package.json", import.meta.url), "utf8"),
    ) as { version: string };
    expect(SDK_VERSION).toBe(pkg.version);
  });

  it("sends lumenqraph-sdk-js/<version> on every request", async () => {
    const f = mockFetch([
      { status: 200, body: { data: [], has_more: false, next_cursor: null } },
      { status: 200, body: { contract_id: "C1", function: "f", result: null, simulated_at_ledger: 1 } },
    ]);
    const lq = client(f);
    await lq.listContracts();
    await lq.call("C1", { function: "f" });
    for (const [, init] of f.mock.calls as [string, RequestInit][]) {
      expect((init.headers as Headers).get("user-agent")).toBe(`lumenqraph-sdk-js/${SDK_VERSION}`);
    }
  });

  it("appends the userAgent client option", async () => {
    const f = mockFetch([{ status: 200, body: {} }]);
    const lq = new LumenqraphClient({
      baseUrl: "http://api.example.com",
      fetch: f,
      userAgent: "my-app/2.0",
    });
    await lq.health();
    const headers = (f.mock.calls[0]?.[1] as RequestInit).headers as Headers;
    expect(headers.get("user-agent")).toBe(`lumenqraph-sdk-js/${SDK_VERSION} my-app/2.0`);
    expect(sdkUserAgent("  ")).toBe(`lumenqraph-sdk-js/${SDK_VERSION}`);
  });

  it("sends the User-Agent on streaming requests too", async () => {
    const frame = new TextEncoder().encode('id: 1\ndata: {"event_id":"e1"}\n\n');
    const f = vi.fn().mockImplementation(() =>
      Promise.resolve({
        ok: true,
        status: 200,
        statusText: "OK",
        headers: { get: () => null },
        body: new ReadableStream<Uint8Array>({
          start(controller) {
            controller.enqueue(frame);
            controller.close();
          },
        }),
        text: () => Promise.resolve(""),
      }),
    );
    const lq = new LumenqraphClient({
      baseUrl: "http://api.example.com",
      fetch: f,
      userAgent: "streamer/1",
    });
    for await (const ev of lq.streamEvents("C1")) {
      expect(ev.event_id).toBe("e1");
      break;
    }
    const headers = (f.mock.calls[0]?.[1] as RequestInit).headers as Headers;
    expect(headers.get("user-agent")).toBe(`lumenqraph-sdk-js/${SDK_VERSION} streamer/1`);
    expect(headers.get("accept")).toBe("text/event-stream");
  });
});

// ---- Auth header injection ----

describe("auth headers", () => {
  it("sends x-api-key when apiKey is provided", async () => {
    const f = mockFetch([{ status: 200, body: [] }]);
    await client(f, "my-secret-key").listContracts();
    const headers = (f.mock.calls[0]?.[1] as RequestInit).headers as Headers;
    expect(headers.get("x-api-key")).toBe("my-secret-key");
  });

  it("does not send x-api-key when apiKey is absent", async () => {
    const f = mockFetch([{ status: 200, body: [] }]);
    await client(f).listContracts();
    const headers = (f.mock.calls[0]?.[1] as RequestInit).headers as Headers;
    expect(headers.get("x-api-key")).toBeNull();
  });

  it("sends x-api-key on POST requests too", async () => {
    const body = {
      contract_id: "C1",
      function: "f",
      result: null,
      simulated_at_ledger: 1,
    };
    const f = mockFetch([{ status: 200, body }]);
    await client(f, "k").call("C1", { function: "f" });
    const headers = (f.mock.calls[0]?.[1] as RequestInit).headers as Headers;
    expect(headers.get("x-api-key")).toBe("k");
  });
});

// ---- Error handling ----

describe("error handling", () => {
  it("throws LumenqraphError on 401", async () => {
    const f = mockFetch([{ status: 401, body: { error: "invalid API key" } }]);
    await expect(client(f).listContracts()).rejects.toThrow(LumenqraphError);
  });

  it("throws LumenqraphError on 500", async () => {
    const f = mockFetch([{ status: 500, body: { error: "internal error" } }]);
    await expect(client(f).listContracts()).rejects.toThrow(LumenqraphError);
  });

  it("error.status matches the HTTP status code", async () => {
    const f = mockFetch([{ status: 404, body: { error: "not found" } }]);
    await expect(client(f).listContracts()).rejects.toMatchObject({
      status: 404,
      name: "LumenqraphError",
    });
  });

  it("uses the error.error field from the response body", async () => {
    const f = mockFetch([
      { status: 401, body: { error: "invalid API key" } },
    ]);
    await expect(client(f).listContracts()).rejects.toMatchObject({
      message: "invalid API key",
    });
  });

  it("falls back to status text when body has no error field", async () => {
    const f = mockFetch([
      { status: 503, body: "Service Unavailable" },
      { status: 503, body: "Service Unavailable" },
      { status: 503, body: "Service Unavailable" },
      { status: 503, body: "Service Unavailable" },
    ]);
    await expect(client(f).listContracts()).rejects.toThrow(LumenqraphError);
  });

  it("throws LumenqraphError (status 200) for a GraphQL errors array", async () => {
    const f = mockFetch([
      {
        status: 200,
        body: { data: null, errors: [{ message: "field not found" }] },
      },
    ]);
    await expect(client(f).graphql("{ bad }")).rejects.toMatchObject({
      name: "LumenqraphError",
      status: 200,
    });
  });

  it("includes all GraphQL error messages in the thrown error", async () => {
    const f = mockFetch([
      {
        status: 200,
        body: {
          errors: [{ message: "err1" }, { message: "err2" }],
        },
      },
    ]);
    await expect(client(f).graphql("{ bad }")).rejects.toMatchObject({
      message: expect.stringContaining("err1"),
    });
  });
});

// ---- Structured error fields (#894) ----

describe("structured error fields (#894)", () => {
  it("maps a 400 invalid_contract_id response", async () => {
    const f = mockFetch([
      {
        status: 400,
        body: { error: "invalid contract id", code: "invalid_contract_id" },
        headers: { "X-Request-Id": "req-400" },
      },
    ]);
    const err = await client(f)
      .listContracts()
      .catch((e: unknown) => e as LumenqraphError);
    expect(err).toBeInstanceOf(LumenqraphError);
    expect(err.status).toBe(400);
    expect(err.code).toBe("invalid_contract_id");
    expect(err.requestId).toBe("req-400");
    expect(err.headers).toBeDefined();
    expect(err.message).toContain("req-400");
  });

  it("maps a 401 unauthorized response", async () => {
    const f = mockFetch([
      {
        status: 401,
        body: { error: "invalid API key", code: "unauthorized" },
        headers: { "X-Request-Id": "req-401" },
      },
    ]);
    const err = await client(f)
      .listContracts()
      .catch((e: unknown) => e as LumenqraphError);
    expect(err.status).toBe(401);
    expect(err.code).toBe("unauthorized");
    expect(err.requestId).toBe("req-401");
    expect(err.message).toContain("req-401");
  });

  it("maps a 429 rate_limited response with Retry-After", async () => {
    const f = mockFetch([
      {
        status: 429,
        body: { error: "rate limited", code: "rate_limited" },
        headers: { "Retry-After": "12", "X-Request-Id": "req-429" },
      },
    ]);
    const err = await client(f)
      .listContracts()
      .catch((e: unknown) => e as LumenqraphError);
    expect(err.status).toBe(429);
    expect(err.code).toBe("rate_limited");
    expect(err.retryAfterSeconds).toBe(12);
    expect(err.requestId).toBe("req-429");
    expect(err.headers).toBeDefined();
    expect(err.message).toContain("req-429");
  });

  it("maps a 5xx response", async () => {
    const f = mockFetch([
      {
        status: 503,
        body: { error: "service unavailable", code: "service_unavailable" },
        headers: { "X-Request-Id": "req-503" },
      },
    ]);
    const err = await client(f)
      .listContracts()
      .catch((e: unknown) => e as LumenqraphError);
    expect(err.status).toBe(503);
    expect(err.code).toBe("service_unavailable");
    expect(err.requestId).toBe("req-503");
    expect(err.message).toContain("req-503");
  });
});

// ---- Webhook subscription shape (#893) ----

describe("webhook subscription shape (#893)", () => {
  it("listWebhooks exposes server fields and not removed ones", async () => {
    const sub = {
      id: "wh-1",
      url: "https://example.com/hook",
      kind: "event",
      contract_id: "C1",
      event_name: "transfer",
      contract_ids: ["C1", "C2"],
      event_names: ["transfer", "swap"],
      filter: { contract_ids: ["C1", "C2"] },
      active: true,
      created_at: "2026-01-01T00:00:00Z",
    };
    const f = mockFetch([{ status: 200, body: [sub] }]);
    const hooks = await client(f).listWebhooks();
    expect(hooks).toHaveLength(1);
    const hook = hooks[0] as unknown as Record<string, unknown>;
    expect(hook.kind).toBe("event");
    expect(hook.contract_ids).toEqual(["C1", "C2"]);
    expect(hook.event_names).toEqual(["transfer", "swap"]);
    expect(hook.filter).toEqual({ contract_ids: ["C1", "C2"] });
    expect(hook.subscriptions).toBeUndefined();
    expect(hook.secret).toBeUndefined();
    expect(hook.updated_at).toBeUndefined();
  });
});

// ---- paginateEvents ----

describe("paginateEvents", () => {
  async function collect(gen: AsyncGenerator<unknown>) {
    const items: unknown[] = [];
    for await (const item of gen) items.push(item);
    return items;
  }

  it("yields nothing on an empty first page", async () => {
    const f = mockFetch([{ status: 200, body: gqlPage([], false, null) }]);
    const items = await collect(client(f).paginateEvents("C1"));
    expect(items).toHaveLength(0);
    expect(f).toHaveBeenCalledTimes(1);
  });

  it("yields all events on a single page", async () => {
    const f = mockFetch([
      { status: 200, body: gqlPage(["e1", "e2", "e3"], false, null) },
    ]);
    const items = await collect(client(f).paginateEvents("C1"));
    expect(items).toHaveLength(3);
  });

  it("fetches multiple pages until hasNextPage is false", async () => {
    const f = mockFetch([
      { status: 200, body: gqlPage(["e1", "e2"], true, "cur-1") },
      { status: 200, body: gqlPage(["e3", "e4"], true, "cur-2") },
      { status: 200, body: gqlPage(["e5"], false, null) },
    ]);
    const items = await collect(client(f).paginateEvents("C1"));
    expect(items).toHaveLength(5);
    expect(f).toHaveBeenCalledTimes(3);
  });

  it("terminates when hasNextPage is false even if endCursor is set", async () => {
    const f = mockFetch([
      { status: 200, body: gqlPage(["e1"], false, "ignored-cursor") },
    ]);
    const items = await collect(client(f).paginateEvents("C1"));
    expect(items).toHaveLength(1);
    expect(f).toHaveBeenCalledTimes(1);
  });

  it("passes the previous endCursor as after on subsequent page requests", async () => {
    const f = mockFetch([
      { status: 200, body: gqlPage(["e1"], true, "my-cursor") },
      { status: 200, body: gqlPage(["e2"], false, null) },
    ]);
    await collect(client(f).paginateEvents("C1"));
    const secondBody = JSON.parse(
      (f.mock.calls[1]?.[1] as RequestInit).body as string,
    ) as { variables: { after: string } };
    expect(secondBody.variables.after).toBe("my-cursor");
  });

  it("uses pageSize option as first variable", async () => {
    const f = mockFetch([{ status: 200, body: gqlPage([], false, null) }]);
    await collect(client(f).paginateEvents("C1", { pageSize: 25 }));
    const body = JSON.parse(
      (f.mock.calls[0]?.[1] as RequestInit).body as string,
    ) as { variables: { first: number } };
    expect(body.variables.first).toBe(25);
  });

  it("aborts the in-flight page request when the consumer breaks early (#279)", async () => {
    // Every page reports hasNextPage:true, so the only way iteration ends is the
    // consumer bailing out — which must not leave a page fetch running.
    const f = mockFetch([
      { status: 200, body: gqlPage(["e1", "e2"], true, "cur-1") },
      { status: 200, body: gqlPage(["e3", "e4"], true, "cur-2") },
    ]);
    const c = client(f);
    const spy = vi.spyOn(c, "eventsPage");

    for await (const _ev of c.paginateEvents("C1")) {
      break; // stop after the very first event
    }

    // The generator's finally cleanup aborts the signal it handed to eventsPage.
    const passedSignal = (spy.mock.calls[0]?.[1] as { signal?: AbortSignal })
      .signal;
    expect(passedSignal).toBeInstanceOf(AbortSignal);
    expect(passedSignal?.aborted).toBe(true);
    // And no further page was requested after the early break.
    expect(f).toHaveBeenCalledTimes(1);
  });

  it("stops pagination when the caller's AbortSignal fires (#279)", async () => {
    const ac = new AbortController();
    const f = mockFetch([
      { status: 200, body: gqlPage(["e1"], true, "cur-1") },
      { status: 200, body: gqlPage(["e2"], true, "cur-2") },
    ]);
    const gen = client(f).paginateEvents("C1", { signal: ac.signal });

    const first = await gen.next();
    expect(first.done).toBe(false);

    ac.abort();
    await expect(gen.next()).rejects.toThrow(/abort/i);
    expect(f).toHaveBeenCalledTimes(1);
  });

  it("does not start any request when given an already-aborted signal (#279)", async () => {
    const f = mockFetch([
      { status: 200, body: gqlPage(["e1"], true, "cur-1") },
    ]);
    const gen = client(f).paginateEvents("C1", {
      signal: AbortSignal.abort(),
    });
    await expect(gen.next()).rejects.toThrow(/abort/i);
    expect(f).not.toHaveBeenCalled();
  });
});

describe("materialized cursor pagination", () => {
  it("follows next_cursor until has_more is false", async () => {
    const f = mockFetch([
      { status: 200, body: { data: [{ event_id: "s1" }], has_more: true, next_cursor: "cursor-1" } },
      { status: 200, body: { data: [{ event_id: "s2" }], has_more: false, next_cursor: null } },
    ]);
    const events = [];
    for await (const event of client(f).paginateSwaps("C1", { limit: 1 })) events.push(event);
    expect(events.map((event) => event.event_id)).toEqual(["s1", "s2"]);
    expect(new URL(f.mock.calls[1]?.[0] as string).searchParams.get("after")).toBe("cursor-1");
  });
});
