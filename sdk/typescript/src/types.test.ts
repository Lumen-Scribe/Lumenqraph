/**
 * Type-level checks that the SDK's exported response types are the generated
 * OpenAPI types (#854).
 *
 * The assertions are compile-time: `npm run typecheck` (and the vitest run,
 * which type-strips but still loads this file) fails if `generated/api.d.ts`
 * changes in a way the SDK's types no longer follow. A plain re-export must be
 * *identical* to its schema; a hand extension (`Schema & { ... }`) must stay
 * assignable to its schema so callers can pass it wherever the generated type
 * is expected.
 */
import { describe, expect, it } from "vitest";
import type { components } from "../generated/api.js";
import type {
  CallResult,
  Contract,
  ContractData,
  ContractState,
  DataKey,
  DataKeyHistory,
  DeliveriesPage,
  DeliverySummary,
  EventRecord,
  EventsResponse,
  ListPage,
  StateVersion,
  Transfer,
  WebhookCreated,
  WebhookDelivery,
  WebhookKind,
  WebhookSubscription,
} from "./index.js";

type Schemas = components["schemas"];

type Assert<T extends true> = T;
type Equals<A, B> =
  (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
type Extends<A, B> = [A] extends [B] ? true : false;

// Plain re-exports: identical to the generated schema.
export type TypeChecks = [
  Assert<Equals<Contract, Schemas["Contract"]>>,
  Assert<Equals<EventRecord, Schemas["EventRecord"]>>,
  Assert<Equals<Transfer, Schemas["Transfer"]>>,
  Assert<Equals<StateVersion, Schemas["StateVersion"]>>,
  Assert<Equals<ContractState, Schemas["ContractState"]>>,
  Assert<Equals<CallResult, Schemas["CallResult"]>>,
  Assert<Equals<WebhookKind, Schemas["WebhookKind"]>>,
  Assert<Equals<WebhookDelivery, Schemas["WebhookDelivery"]>>,
  Assert<Equals<DeliverySummary, Schemas["DeliverySummary"]>>,
  Assert<Equals<DeliveriesPage, Schemas["DeliveriesPage"]>>,
  Assert<Equals<EventsResponse, Schemas["EventsPage"]>>,

  // Hand extensions for fields the spec does not list yet: still assignable
  // to the generated schema, so a removed or retyped field breaks the build.
  Assert<Extends<DataKey, Schemas["DataKey"]>>,
  Assert<Extends<ContractData, Schemas["ContractData"]>>,
  Assert<Extends<DataKeyHistory, Schemas["DataKeyHistory"]>>,
  Assert<Extends<WebhookSubscription, Schemas["WebhookSubscription"]>>,
  Assert<Extends<WebhookCreated, Schemas["WebhookCreated"]>>,
  Assert<Extends<ListPage<Transfer>, Schemas["TransfersPage"]>>,
];

describe("generated type re-exports (#854)", () => {
  it("compiles (assertions above are checked by tsc)", () => {
    const sample: Contract = { contract_id: "C1", event_count: 0 };
    expect(sample.contract_id).toBe("C1");
  });
});
