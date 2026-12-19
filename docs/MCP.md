# Lumenqraph MCP Server

**[Model Context Protocol](https://modelcontextprotocol.io)** (MCP) is a standard that lets AI agents like Claude discover and call tools. The Lumenqraph MCP server gives any MCP client **typed, self-describing access to Soroban contracts** — without hand-written schemas, because the types come from each contract's on-chain interface.

## Quick Start

### 1. Build the MCP server

```bash
# From the repo root
cargo build --release -p lumenqraph-mcp
```

The binary is at `./target/release/lumenqraph-mcp`.

### 2. Prepare the database

The MCP server is a **read-only** surface over the same Postgres that the indexer writes to. Make sure:
- The indexer has populated the database with contracts and events.
- You have a valid `DATABASE_URL` (e.g., `postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph`).

If you're just trying this out, run the indexer for a few minutes so it has some contracts to query.

### 3. Test it locally (no MCP client needed)

Pipe newline-delimited JSON-RPC messages to stdin and read responses from stdout:

#### stdio

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_contracts","arguments":{}}}' \
| DATABASE_URL='postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph' \
  RPC_URL='https://soroban-testnet.stellar.org' \
  ./target/release/lumenqraph-mcp
```

You should see three responses: an `initialize` result, the tool list, and your indexed contracts.

#### streamable HTTP

```bash
MCP_AUTH_TOKEN=secret \
DATABASE_URL='postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph' \
RPC_URL='https://soroban-testnet.stellar.org' \
MCP_HTTP_BIND='127.0.0.1:8090' \
./target/release/lumenqraph-mcp
```

Then connect to `http://127.0.0.1:8090/mcp` with an `Authorization: Bearer secret` header and JSON-RPC requests.

For remote (non-localhost) deployments, add `MCP_ALLOWED_ORIGINS` so only your front-end's origin is accepted:

## Transport & Environment

### Transport

The server supports two transports:

- **stdio**: newline-delimited JSON-RPC 2.0 over stdin/stdout for local agents and desktop clients.
- **streamable HTTP**: JSON-RPC over HTTPS for shared, remote deployments. The server listens on a bind address such as `0.0.0.0:8090` and exposes the MCP endpoint at `/mcp`.

For stdio mode, log messages go to stderr so stdout stays a clean protocol channel. For HTTP mode, send `Authorization: Bearer <token>` when `MCP_AUTH_TOKEN` is configured and use `Mcp-Session-Id` for session continuity.

### HTTP transport security

The Streamable HTTP transport is hardened against the DNS-rebinding and open-proxy attacks described in the [MCP spec](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports):

1. **Authentication is required by default.** The HTTP transport refuses to start when `MCP_HTTP_BIND` is set and `MCP_AUTH_TOKEN` is unset, because anyone who can reach the port can call `call_contract` / `simulate_call` (spending upstream RPC quota) and read the whole index. Set `MCP_AUTH_TOKEN`, or explicitly opt into anonymous access with `MCP_HTTP_ALLOW_ANONYMOUS=true` if you accept that risk (e.g. behind an authenticating reverse proxy).

2. **Binds to `127.0.0.1` by default.** A bare port (`MCP_HTTP_BIND=:8090` or `MCP_HTTP_BIND=8090`) is rewritten to `127.0.0.1:8090` so a misconfigured bind cannot expose the server to the network. Pass an explicit `0.0.0.0:8090` only if you intend to expose it and have set `MCP_AUTH_TOKEN` plus a network firewall.

3. **Origin header validation (DNS-rebinding protection).** Browsers send an `Origin` header on cross-origin requests; the server rejects any `Origin` that is not in `MCP_ALLOWED_ORIGINS` with HTTP 403 before the request reaches the JSON-RPC handler. Requests with no `Origin` header (CLI clients like `curl` and most MCP clients) are always allowed. Set `MCP_ALLOWED_ORIGINS=https://app.example.com,https://staging.example.com` (comma-separated). If unset, every browser Origin is rejected. `MCP_ALLOW_ANY_ORIGIN=true` disables the check entirely — only do this behind an authenticating reverse proxy that strips Origin.

4. **Session management.** A successful `initialize` issues an `Mcp-Session-Id` response header (a UUID). All subsequent requests from the client MUST include that `Mcp-Session-Id` header; the server rejects requests without it with `400 Bad Request` and requests with an unknown/expired id with `404 Not Found`. `DELETE /mcp` with the session id tears down the session.

5. **`MCP-Protocol-Version` header.** After `initialize`, requests should carry the negotiated `MCP-Protocol-Version` header. An unsupported version is rejected with `400 Bad Request`.

6. **`GET /mcp` returns `405 Method Not Allowed`.** This server does not implement a server-initiated SSE stream, so per the spec it returns 405 (with an `Allow: POST, DELETE` header) rather than opening a stream. Clients use POST for all JSON-RPC messages.

### Remote deployment model

For a shared, remote deployment (e.g. a team sharing one indexer's MCP endpoint):

```bash
MCP_AUTH_TOKEN=$(openssl rand -hex 32) \
MCP_ALLOWED_ORIGINS=https://your-app.example.com \
MCP_HTTP_BIND=0.0.0.0:8090 \
DATABASE_URL='postgres://...' RPC_URL='https://...' \
./target/release/lumenqraph-mcp
```

Put it behind TLS (a reverse proxy or a load balancer) — the transport itself is plain HTTP. The reverse proxy should forward `Authorization`, `Origin`, `Mcp-Session-Id`, and `MCP-Protocol-Version` headers unchanged. If the proxy authenticates callers itself and you want to skip Origin validation, set `MCP_ALLOW_ANY_ORIGIN=true` (do NOT unset `MCP_AUTH_TOKEN` — the proxy should inject it).

### Environment Variables

| Variable | Required | Default | Notes |
| --- | --- | --- | --- |
| `DATABASE_URL` | ✅ | — | Postgres connection string, e.g. `postgres://user:pass@host:5432/db` |
| `RPC_URL` | ❌ | Detected from the indexed network | Stellar RPC endpoint for `call_contract` and `simulate_call`; overrides automatic detection when set |
| `RPC_TIMEOUT_SECS` | ❌ | `30` | Timeout for RPC calls in seconds |
| `MCP_AUTH_TOKEN` | ❌ (stdio) / ✅ (HTTP) | — | Bearer token required in `Authorization` field during `initialize`. **Required to start the HTTP transport** unless `MCP_HTTP_ALLOW_ANONYMOUS=true`. |
| `MCP_HTTP_BIND` | ❌ | unset (stdio) | Address to bind the HTTP transport. Bare ports (`:8090` or `8090`) default to `127.0.0.1`. Use `0.0.0.0:8090` to expose on all interfaces (requires `MCP_AUTH_TOKEN`). |
| `MCP_HTTP_ALLOW_ANONYMOUS` | ❌ | `false` | Explicit opt-in to start the HTTP transport without `MCP_AUTH_TOKEN`. Use only behind an authenticating reverse proxy. |
| `MCP_ALLOWED_ORIGINS` | ❌ | unset (deny all browser Origins) | Comma-separated allowlist of `Origin` headers accepted by the HTTP transport (DNS-rebinding protection). Requests with no `Origin` header are always allowed. |
| `MCP_ALLOW_ANY_ORIGIN` | ❌ | `false` | Disable Origin validation entirely. Only safe behind an authenticating reverse proxy that strips `Origin`. |
| `MCP_RPC_RATE_LIMIT_PER_MIN` | ❌ | `60` | Requests/min allowed for MCP tools that call the RPC |

Example `.env` file for local testing:

```bash
DATABASE_URL=postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph
RPC_URL=https://soroban-testnet.stellar.org
RPC_TIMEOUT_SECS=30
MCP_AUTH_TOKEN=your-secret-token
# Optional: set a bind address for the HTTP transport (default: stdio)
# MCP_HTTP_BIND=127.0.0.1:8090
# Optional: restrict which browser Origins may call the HTTP transport
# MCP_ALLOWED_ORIGINS=https://your-app.example.com
```

When `RPC_URL` is unset or blank, the MCP server reads
`indexer_cursor.network_passphrase` and selects the matching public RPC endpoint
for Stellar mainnet, testnet, or futurenet. The indexer must have stored its
network passphrase before the MCP server starts. For custom networks or an
uninitialized indexer, set `RPC_URL` explicitly; startup fails rather than
silently sending RPC calls to the wrong network.

## Tools

The MCP server exposes 17 tools for agents to discover and query Soroban contracts. Every tool is listed by `tools/list` with its JSON input schema; the parameters below mirror those schemas.

### Overview

| Tool | Purpose |
| --- | --- |
| `list_contracts` | List all indexed contracts with event counts and ledger ranges |
| `get_contract_interface` | Get a contract's decoded on-chain interface (functions, events, types) |
| `list_contract_functions` | List just the functions of a contract's interface (names, inputs, outputs) |
| `get_contract_upgrades` | View a contract's interface history with semantic diffs and breaking-change detection |
| `diff_contract_interface` | Diff two versions of a contract's interface and flag breaking changes |
| `get_contract_stats` | Get aggregate statistics for a contract (event counts, ledger range, activity) |
| `get_contract_state` | Read a contract's current (and historical) instance storage |
| `get_contract_data` | Read a contract's per-key state — individual entries like token balances |
| `query_events` | Query recent indexed events for a contract, newest first |
| `get_event` | Fetch a single indexed event by its id |
| `get_transaction_events` | Fetch all indexed events emitted by a single transaction |
| `query_transfers` | Query indexed token transfer events |
| `query_swaps` | Query indexed swap events |
| `query_liquidity_events` | Query indexed liquidity (deposit/withdraw) events |
| `query_nft_events` | Query indexed NFT (mint/transfer/burn) events |
| `call_contract` | Invoke a contract's view function read-only via RPC simulation, with type-checking |
| `simulate_call` | Dry-run ANY contract call (including state-changing ones) without submitting it |

### Parameters

#### `list_contracts`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `limit` | integer | optional | Maximum number of contracts to return |
| `offset` | integer | optional | Number of contracts to skip (pagination) |

#### `get_contract_interface`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) to fetch the interface for |
| `version` | integer | optional | Specific interface version; defaults to the latest |

#### `list_contract_functions`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) whose functions to list |
| `version` | integer | optional | Specific interface version; defaults to the latest |

#### `get_contract_upgrades`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) whose upgrade history to return |

#### `diff_contract_interface`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) to diff |
| `from_version` | integer | required | Older interface version to diff from |
| `to_version` | integer | optional | Newer interface version to diff to; defaults to the latest |

#### `get_contract_stats`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) to compute statistics for |

#### `get_contract_state`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) whose instance storage to read |
| `ledger` | integer | optional | Ledger sequence to read historical state at; defaults to the latest |

#### `get_contract_data`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) whose per-key state to read |
| `key` | string | optional | Specific storage key to read; omit to list all keys |
| `ledger` | integer | optional | Ledger sequence to read historical state at; defaults to the latest |

#### `query_events`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | optional | Restrict results to events from this contract |
| `topic` | string | optional | Restrict results to events matching this topic |
| `limit` | integer | optional | Maximum number of events to return |
| `offset` | integer | optional | Number of events to skip (pagination) |

#### `get_event`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `event_id` | string | required | Identifier of the indexed event to fetch |

#### `get_transaction_events`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `transaction_hash` | string | required | Transaction hash whose emitted events to fetch |

#### `query_transfers`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | optional | Restrict results to transfers from this token contract |
| `from` | string | optional | Restrict results to transfers sent from this address |
| `to` | string | optional | Restrict results to transfers sent to this address |
| `limit` | integer | optional | Maximum number of transfers to return |
| `offset` | integer | optional | Number of transfers to skip (pagination) |

#### `query_swaps`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | optional | Restrict results to swaps from this contract |
| `limit` | integer | optional | Maximum number of swaps to return |
| `offset` | integer | optional | Number of swaps to skip (pagination) |

#### `query_liquidity_events`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | optional | Restrict results to liquidity events from this contract |
| `limit` | integer | optional | Maximum number of events to return |
| `offset` | integer | optional | Number of events to skip (pagination) |

#### `query_nft_events`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | optional | Restrict results to NFT events from this contract |
| `token_id` | string | optional | Restrict results to events for this token id |
| `limit` | integer | optional | Maximum number of events to return |
| `offset` | integer | optional | Number of events to skip (pagination) |

#### `call_contract`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) to call |
| `function` | string | required | Name of the view function to invoke |
| `args` | object | optional | Named arguments matching the function's input types |

#### `simulate_call`

| Parameter | Type | Required | Description |
| --- | --- | --- | --- |
| `contract_id` | string | required | Contract ID (`C...`) to simulate a call against |
| `function` | string | required | Name of the function to simulate |
| `args` | object | optional | Named arguments matching the function's input types |
| `source_account` | string | optional | Account (`G...`) used as the simulation source |
=======

## Connect to Claude Desktop

### Step 1: Get the server binary path

```bash
# From the repo root, after building
realpath ./target/release/lumenqraph-mcp
# Output: /path/to/lumenqraph-mcp
```

### Step 2: Edit Claude Desktop config

**macOS/Linux:** `~/.config/Claude/claude_desktop_config.json`

**Windows:** `%APPDATA%\Claude\claude_desktop_config.json`

Add the `lumenqraph` server to the `mcpServers` object. Replace `/path/to/lumenqraph-mcp` with the actual path from Step 1:

```json
{
  "mcpServers": {
    "lumenqraph": {
      "command": "/path/to/lumenqraph-mcp",
      "env": {
        "DATABASE_URL": "postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph",
        "RPC_URL": "https://soroban-testnet.stellar.org"
      }
    }
  }
}
```

### Step 3: Restart Claude Desktop

Close and reopen Claude Desktop. The MCP server will be available in new conversations.

### Step 4: Verify in Claude

In a chat, you should see a hammer icon 🔨 indicating connected tools. You can now ask Claude to list contracts, explore their interfaces, or call functions.

## Connect to Claude Code (CLI)

### One-time setup

```bash
claude mcp add lumenqraph /path/to/lumenqraph-mcp \
  --env DATABASE_URL='postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph' \
  --env RPC_URL='https://soroban-testnet.stellar.org'
```

Verify it was added:

```bash
claude mcp list
```

### In Claude Code

The MCP server is now available in all new `claude` sessions. Use it like any MCP tool:

```bash
claude "List the indexed contracts and tell me about the first one's interface"
```

## Example: Agent Session

Here's a walkthrough of what an agent (Claude) can do with the MCP server.

### Agent: "List the indexed contracts"

**Agent prompt:**
```
What contracts are indexed? List the first 5 with their event counts.
```

**Agent uses:** `list_contracts`

**Result:**
```json
{
  "contracts": [
    {
      "id": "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4",
      "events_count": 1543,
      "min_ledger": 521234,
      "max_ledger": 789456
    },
    {
      "id": "CBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBSC4",
      "events_count": 234,
      "min_ledger": 654321,
      "max_ledger": 789000
    }
    // ... more contracts
  ]
}
```

### Agent: "What can the first contract do?"

**Agent prompt:**
```
Contract CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4 — what functions does it expose? Show me the full interface.
```

**Agent uses:** `get_contract_interface` with `contract_id: "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4"`

**Result:**
```json
{
  "contract_id": "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4",
  "functions": [
    {
      "name": "transfer",
      "kind": "external",
      "input": [
        {
          "name": "from",
          "type": "Address"
        },
        {
          "name": "to",
          "type": "Address"
        },
        {
          "name": "amount",
          "type": "i128"
        }
      ],
      "output": "bool"
    },
    {
      "name": "balance_of",
      "kind": "readonly",
      "input": [
        {
          "name": "account",
          "type": "Address"
        }
      ],
      "output": "i128"
    }
    // ... more functions
  ],
  "events": [
    {
      "name": "transfer",
      "topics": ["from", "to"],
      "data": "amount"
    }
  ]
}
```

### Agent: "Call the `balance_of` function"

**Agent prompt:**
```
What's the balance of account GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ?
```

**Agent uses:** `call_contract` with:
- `contract_id: "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4"`
- `function: "balance_of"`
- `args: { "account": "GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ" }`

**Result:**
```json
{
  "result": "1000000",
  "type": "i128"
}
```

### Agent: "What changed in the latest upgrade?"

**Agent prompt:**
```
Contract CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4 was upgraded recently. What changed in its interface, and is the change breaking?
```

**Agent uses:** `diff_contract_interface` with:
- `contract_id: "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4"`
- `from_version: 1`
- `to_version: 2`

**Result:**
```json
{
  "contract_id": "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4",
  "from_version": 1,
  "to_version": 2,
  "breaking": true,
  "added_functions": ["mint"],
  "removed_functions": [],
  "changed_functions": [
    {
      "name": "transfer",
      "change": "output_changed",
      "before": "bool",
      "after": "i128"
    }
  ],
  "added_events": [],
  "removed_events": []
}
```

### Agent: "Show recent transfer history"

**Agent prompt:**
```
Show the last 10 transfers involving GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ, and then show every event emitted by the most recent transaction.
```

**Agent uses:** `query_transfers` with:
- `to: "GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ"`
- `limit: 10`

**Result:**
```json
{
  "transfers": [
    {
      "contract_id": "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4",
      "from": "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF",
      "to": "GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ",
      "amount": "500000",
      "ledger": 789456,
      "transaction_hash": "9f2c1e7b4a5d6c8e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f70"
    }
    // ... more transfers
  ]
}
```

**Agent uses:** `get_transaction_events` with:
- `transaction_hash: "9f2c1e7b4a5d6c8e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f70"`

**Result:**
```json
{
  "transaction_hash": "9f2c1e7b4a5d6c8e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f70",
  "events": [
    {
      "id": "evt_0001",
      "contract_id": "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4",
      "topics": ["transfer", "GAAAA...WHF", "GBRPY...XBQZ"],
      "data": { "amount": "500000" },
      "ledger": 789456
    }
  ]
}
```

### Agent: "Simulate a transfer"

**Agent prompt:**
```
What would happen if I transferred 500000 from my account (GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ) to GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF? Show me the events it would emit.
```

**Agent uses:** `simulate_call` with:
- `contract_id: "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4"`
- `function: "transfer"`
- `args: { "from": "GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ", "to": "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF", "amount": "500000" }`

**Result:**
```json
{
  "result": "true",
  "result_type": "bool",
  "events": [
    {
      "type": "transfer",
      "from": "GBRPYHIL2CI3WHZDTOOQFC6EB4KJJGUJEEN4S7JJLR42CPWX2BKXBQZ",
      "to": "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF",
      "amount": "500000"
    }
  ],
  "cost": {
    "cpu_insn": 1234,
    "mem_bytes": 5678
  }
}
```

## Troubleshooting

### "Server did not respond" or "Tool not found"

**Problem:** Claude Desktop or Claude Code can't connect to the MCP server.

**Checklist:**
- [ ] The binary path in the config is correct and the file exists
- [ ] The database is running and `DATABASE_URL` is valid
- [ ] The indexer has populated at least one contract
- [ ] Logs: check Claude Desktop's logs (`~/.config/Claude/logs`) or Claude Code's terminal output

### "Contract not found" or "No such contract"

**Problem:** You're trying to query a contract that isn't in the database yet.

**Solution:** Make sure the indexer is running and has seen events from that contract. The MCP server only knows about contracts the indexer has indexed.

### RPC call timeouts

**Problem:** `call_contract` or `simulate_call` times out.

**Solution:** Increase `RPC_TIMEOUT_SECS` (default 30) in the config or `.env`:

```json
{
  "mcpServers": {
    "lumenqraph": {
      "env": {
        "RPC_TIMEOUT_SECS": "60"
      }
    }
  }
}
```

### Slow tool responses

**Problem:** `list_contracts`, `get_contract_interface`, etc. are slow.

**Cause:** Large database or slow Postgres connection.

**Solutions:**
- Ensure Postgres has indexes on `contracts`, `contract_versions`, and `events` (the indexer creates these).
- Check Postgres disk space and memory.
- Verify network latency to the Postgres host.
- Increase the connection pool size in `main.rs` if needed (`max_connections`).

## Architecture

The MCP server is a single binary (`crates/lumenqraph-mcp`) that:
1. **Reads from the same Postgres the indexer writes to** — zero extra data pipeline.
2. **Reuses the same XDR decoder/encoder the REST API uses** — consistent decoding across all access methods.
3. **Runs as a subprocess under the MCP client** — no separate daemon or network endpoint needed.

### JSON-RPC Handshake

When a client connects:

1. Client sends `initialize` with its protocol version.
2. Server responds with its capabilities and server info.
3. Client sends `tools/list` to discover available tools.
4. Client sends `tools/call` to invoke a tool, passing the tool name and arguments.

The server runs a loop on stdin/stdout, handling one message per line.

## Development

### Building from source

```bash
cargo build --release -p lumenqraph-mcp
```

### Environment for testing

```bash
# Set up for local testing
export DATABASE_URL='postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph'
export RPC_URL='https://soroban-testnet.stellar.org'

# Run the server
./target/release/lumenqraph-mcp
```

### Running tests

```bash
# Unit tests (no DB required)
cargo test -p lumenqraph-mcp

# Integration tests (requires TEST_DATABASE_URL)
export TEST_DATABASE_URL='postgres://lumenqraph:lumenqraph@localhost:5432/test'
cargo test -p lumenqraph-mcp --test '*' -- --ignored
```

## See Also

- [Model Context Protocol](https://modelcontextprotocol.io) — the specification
- [Lumenqraph README](../README.md#ai-agent-access--the-mcp-server) — quick reference
- [Architecture](ARCHITECTURE.md) — how the indexer, API, and MCP layers fit together
