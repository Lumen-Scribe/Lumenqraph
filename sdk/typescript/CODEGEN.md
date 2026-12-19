# SDK type generation (#82)

The TypeScript SDK's response types are **generated from the canonical OpenAPI
schema** at `openapi.yaml` (repo root) using
[openapi-typescript](https://github.com/drwpow/openapi-typescript). This keeps
client and server in lockstep: adding or changing an API field requires
updating the schema, which immediately flows into the SDK's types.

## Workflow

```
openapi.yaml  ──codegen──▶  generated/api.d.ts  ──imported by──▶  src/index.ts
(source of truth)            (committed, generated)               (ergonomic client)
```

The generated types in `generated/api.d.ts` are **committed**. `src/index.ts`
re-exports them under their schema names
(`export type Contract = components["schemas"]["Contract"]`) instead of
keeping hand-written copies (#854). Hand-written types remain only for:

- client-side options (`ClientOptions`, `PageOptions`, `CreateWebhookOptions`, …);
- responses the spec has no schema for yet (materialized swap/NFT/liquidity
  rows, stats, the small webhook-management bodies, `WebhookTestResult`);
- `Schema & { … }` extensions for fields the server already returns but
  `openapi.yaml` does not list (`ledger_key_hash`, the multi-value webhook
  filters).

`src/types.test.ts` asserts that every re-export is identical to its schema
and every extension is still assignable to it, so regenerating after a spec
change fails `npm run typecheck` wherever the SDK's types no longer match.
When the spec gains a field that an extension adds by hand, delete it from
the extension.

## Commands

```bash
# Re-generate from the current openapi.yaml (run after editing the schema):
cd sdk/typescript
npm run codegen

# Verify the committed types match the schema (run in CI):
npm run codegen:check
```

## CI drift check

The CI workflow runs `npm run codegen:check` as part of the TypeScript SDK job.
It regenerates the types into a temporary file and diffs them against the
committed `generated/api.d.ts`. If they differ the job fails with:

```
❌ Generated types are stale!
   Run `npm run codegen` in sdk/typescript/ and commit the result.
```

This ensures that every PR that changes `openapi.yaml` must also commit the
regenerated types.

## Adding or changing API fields

1. Update `openapi.yaml` at the repo root.
2. Run `npm run codegen` in `sdk/typescript/`.
3. Run `npm run typecheck`. Re-exported types pick up the change
   automatically; fix any compile errors it reveals in the client.
4. Commit both `openapi.yaml` and `generated/api.d.ts`.
