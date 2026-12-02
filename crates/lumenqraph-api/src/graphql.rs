//! GraphQL surface over the same Postgres the REST API reads.
//!
//! REST stays the primary, zero-dependency interface; GraphQL is offered
//! alongside it for clients that want to select fields and page through large
//! event/transfer histories with cursors. High-volume lists (`events`,
//! `transfers`, `contracts`) are exposed as Relay-style cursor connections;
//! naturally bounded lists (`contractState`, `contractData`) are plain lists.

use async_graphql::Json as GqlJson;
use async_graphql::{
    Context, EmptyMutation, EmptySubscription, ErrorExtensions, Object, Result, Schema,
    SimpleObject,
};
use chrono::{DateTime, Utc};
use lumenqraph_core::{Contract, EventRow, TokenTransfer};
use serde_json::Value;
use sqlx::types::Json as SqlxJson;
use sqlx::PgPool;

use crate::config::GraphqlConfig;
use crate::pagination::{self};

pub type AppSchema = Schema<QueryRoot, EmptyMutation, EmptySubscription>;

/// Build the schema, injecting the shared connection pool as context data.
pub fn build_schema(pool: PgPool, config: &GraphqlConfig) -> AppSchema {
    let mut schema_builder = Schema::build(QueryRoot, EmptyMutation, EmptySubscription)
        .data(pool)
        .limit_depth(config.max_depth)
        .limit_complexity(config.max_complexity);

    if !config.introspection_enabled {
        schema_builder = schema_builder.disable_introspection();
    }

    schema_builder.finish()
}

/// Map a database failure to a client-safe GraphQL error.
///
/// Logs the real `sqlx` / driver text server-side (request ID comes from the
/// surrounding HTTP tracing span) and returns a fixed message with a stable
/// `extensions.code`, matching REST's `ApiError::Internal` sanitisation.
fn internal(e: impl std::fmt::Display) -> async_graphql::Error {
    tracing::error!(error = %e, "graphql request failed");
    async_graphql::Error::new("internal error").extend_with(|_, ext| {
        ext.set("code", "INTERNAL");
    })
}

/// Map a bad cursor / client input to a stable `BAD_USER_INPUT` GraphQL error.
fn bad_user_input(msg: impl Into<String>) -> async_graphql::Error {
    async_graphql::Error::new(msg).extend_with(|_, ext| {
        ext.set("code", "BAD_USER_INPUT");
    })
}

// ---- Types ----

#[derive(SimpleObject)]
struct EnrichedParam {
    name: String,
    #[graphql(name = "type")]
    type_: String,
    value: GqlJson<Value>,
}

#[derive(SimpleObject)]
struct ContractStat {
    contract_id: String,
    event_count: i64,
    first_seen_ledger: Option<i64>,
    last_seen_ledger: Option<i64>,
}

impl From<Contract> for ContractStat {
    fn from(c: Contract) -> Self {
        Self {
            contract_id: c.contract_id,
            event_count: c.event_count,
            first_seen_ledger: c.first_seen_ledger,
            last_seen_ledger: c.last_seen_ledger,
        }
    }
}

struct Event {
    event_id: String,
    contract_id: String,
    ledger: i64,
    ledger_closed_at: DateTime<Utc>,
    event_type: String,
    event_name: Option<String>,
    decoded_topics: GqlJson<Value>,
    decoded_value: GqlJson<Value>,
    enriched: Option<GqlJson<Value>>,
    tx_hash: String,
    in_successful_call: bool,
}

impl From<EventRow> for Event {
    fn from(e: EventRow) -> Self {
        Self {
            event_id: e.event_id,
            contract_id: e.contract_id,
            ledger: e.ledger,
            ledger_closed_at: e.ledger_closed_at,
            event_type: e.event_type.as_str().to_string(),
            event_name: e.event_name,
            decoded_topics: GqlJson(e.decoded_topics.0),
            decoded_value: GqlJson(e.decoded_value.0),
            enriched: e.enriched.map(|j| GqlJson(j.0)),
            tx_hash: e.tx_hash,
            in_successful_call: e.in_successful_call,
        }
    }
}

#[Object]
impl Event {
    async fn event_id(&self) -> &str {
        &self.event_id
    }

    async fn contract_id(&self) -> &str {
        &self.contract_id
    }

    async fn ledger(&self) -> i64 {
        self.ledger
    }

    async fn ledger_closed_at(&self) -> DateTime<Utc> {
        self.ledger_closed_at
    }

    async fn event_type(&self) -> &str {
        &self.event_type
    }

    async fn event_name(&self) -> &Option<String> {
        &self.event_name
    }

    async fn decoded_topics(&self) -> &GqlJson<Value> {
        &self.decoded_topics
    }

    async fn decoded_value(&self) -> &GqlJson<Value> {
        &self.decoded_value
    }

    async fn enriched(&self) -> &Option<GqlJson<Value>> {
        &self.enriched
    }

    async fn params(&self) -> Result<Vec<EnrichedParam>> {
        match &self.enriched {
            Some(enriched) => {
                if let Some(params_obj) = enriched.0.get("params").and_then(|v| v.as_object()) {
                    let params: Vec<EnrichedParam> = params_obj
                        .iter()
                        .map(|(name, value)| {
                            let type_ = value
                                .get("type")
                                .and_then(|v| v.as_str())
                                .unwrap_or("unknown")
                                .to_string();
                            let param_value = value.get("value").cloned().unwrap_or(Value::Null);
                            EnrichedParam {
                                name: name.clone(),
                                type_,
                                value: GqlJson(param_value),
                            }
                        })
                        .collect();
                    Ok(params)
                } else {
                    Ok(Vec::new())
                }
            }
            None => Ok(Vec::new()),
        }
    }

    async fn tx_hash(&self) -> &str {
        &self.tx_hash
    }

    async fn in_successful_call(&self) -> bool {
        self.in_successful_call
    }
}

#[derive(SimpleObject)]
struct EventEdge {
    cursor: String,
    node: Event,
}

#[derive(SimpleObject)]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(SimpleObject)]
struct EventConnection {
    edges: Vec<EventEdge>,
    page_info: PageInfo,
}

#[derive(SimpleObject)]
struct ContractEdge {
    cursor: String,
    node: ContractStat,
}

#[derive(SimpleObject)]
struct ContractConnection {
    edges: Vec<ContractEdge>,
    page_info: PageInfo,
}

#[derive(SimpleObject)]
struct Transfer {
    event_id: String,
    contract_id: String,
    from_addr: Option<String>,
    to_addr: Option<String>,
    amount: String,
    ledger: i64,
    ledger_closed_at: DateTime<Utc>,
}

impl From<TokenTransfer> for Transfer {
    fn from(t: TokenTransfer) -> Self {
        Self {
            event_id: t.event_id,
            contract_id: t.contract_id,
            from_addr: t.from_addr,
            to_addr: t.to_addr,
            amount: t.amount,
            ledger: t.ledger,
            ledger_closed_at: t.ledger_closed_at,
        }
    }
}

#[derive(SimpleObject)]
struct TransferEdge {
    cursor: String,
    node: Transfer,
}

#[derive(SimpleObject)]
struct TransferConnection {
    edges: Vec<TransferEdge>,
    page_info: PageInfo,
}

#[derive(SimpleObject)]
struct StateVersion {
    ledger: i64,
    storage: GqlJson<Value>,
    captured_at: DateTime<Utc>,
}

#[derive(SimpleObject)]
struct DataKey {
    key_hash: String,
    key: GqlJson<Value>,
    durability: String,
    ledger: i64,
    value: GqlJson<Value>,
    label: Option<String>,
    captured_at: DateTime<Utc>,
}

// ---- Query root ----

pub struct QueryRoot;

/// Hard cap for the deprecated, unpaginated `contracts` field.
const CONTRACTS_DEPRECATED_CAP: i64 = 200;

#[Object]
impl QueryRoot {
    /// Cursor-paginated contracts the indexer has seen events for, newest first.
    /// Uses the contract_summaries table (maintained by a trigger) for constant-time performance.
    async fn contracts(
        &self,
        ctx: &Context<'_>,
        #[graphql(desc = "Page size (1-200, default 20)")] first: Option<i32>,
        #[graphql(desc = "Opaque cursor from a previous page's endCursor")] after: Option<String>,
    ) -> Result<ContractConnection> {
        let pool = ctx.data::<PgPool>()?;
        let limit = first.unwrap_or(20).clamp(1, 200) as i64;
        let cursor =
            pagination::decode_contract_cursor(after.as_deref()).map_err(bad_user_input)?;

        let (after_ledger, after_contract_id) = match &cursor {
            Some((ledger, id)) => (Some(*ledger), Some(id.as_str())),
            None => (None, None),
        };

        // Fetch one extra row to determine hasNextPage.
        let rows: Vec<Contract> = sqlx::query_as(
            "SELECT contract_id, event_count, first_seen_ledger, last_seen_ledger
             FROM contract_summaries
             WHERE event_count > 0
               AND ($1::bigint IS NULL OR (last_seen_ledger, contract_id) < ($1, $2))
             ORDER BY last_seen_ledger DESC, contract_id
             LIMIT $3",
        )
        .bind(after_ledger)
        .bind(after_contract_id)
        .bind(limit + 1)
        .fetch_all(pool)
        .await
        .map_err(internal)?;

        let has_next_page = rows.len() as i64 > limit;
        let mut edges: Vec<ContractEdge> = rows
            .into_iter()
            .take(limit as usize)
            .map(|c| {
                let cursor = pagination::encode_contract_cursor(
                    c.last_seen_ledger.unwrap_or(0),
                    &c.contract_id,
                );
                ContractEdge {
                    cursor,
                    node: ContractStat::from(c),
                }
            })
            .collect();

        let end_cursor = edges.last().map(|e| e.cursor.clone());
        if !has_next_page {
            edges.shrink_to_fit();
        }

        Ok(ContractConnection {
            edges,
            page_info: PageInfo {
                has_next_page,
                end_cursor,
            },
        })
    }

    /// Deprecated: unpaginated list of contracts. Capped at 200 rows; use the
    /// cursor-paginated `contracts` connection instead.
    #[graphql(deprecation = "Use the cursor-paginated `contracts` connection instead")]
    async fn contracts_all(&self, ctx: &Context<'_>) -> Result<Vec<ContractStat>> {
        let pool = ctx.data::<PgPool>()?;
        let rows: Vec<Contract> = sqlx::query_as(
            "SELECT contract_id, event_count, first_seen_ledger, last_seen_ledger
             FROM contract_summaries
             WHERE event_count > 0
             ORDER BY last_seen_ledger DESC, contract_id
             LIMIT $1",
        )
        .bind(CONTRACTS_DEPRECATED_CAP)
        .fetch_all(pool)
        .await
        .map_err(internal)?;
        Ok(rows.into_iter().map(ContractStat::from).collect())
    }

    /// Cursor-paginated events for a contract, newest first.
    async fn events(
        &self,
        ctx: &Context<'_>,
        contract_id: String,
        event_name: Option<String>,
        #[graphql(desc = "Page size (1-200, default 20)")] first: Option<i32>,
        #[graphql(desc = "Opaque cursor from a previous page's endCursor")] after: Option<String>,
    ) -> Result<EventConnection> {
        let pool = ctx.data::<PgPool>()?;
        let limit = first.unwrap_or(20).clamp(1, 200) as i64;
        let (after_ledger, after_id) =
            match pagination::decode_cursor(after.as_deref()).map_err(bad_user_input)? {
                Some((l, id)) => (Some(l), Some(id)),
                None => (None, None),
            };
        // Fetch one extra row to determine hasNextPage.
        let rows: Vec<EventRow> = sqlx::query_as(
            "SELECT event_id, contract_id, ledger, ledger_closed_at, event_type,
                    topics, decoded_topics, event_name, value, decoded_value,
                    enriched, tx_hash, in_successful_call, paging_token, created_at
             FROM events
             WHERE contract_id = $1
               AND ($2::text IS NULL OR event_name = $2)
               AND ($3::bigint IS NULL OR ledger < $3 OR (ledger = $3 AND event_id < $4))
             ORDER BY ledger DESC, event_id DESC
             LIMIT $5",
        )
        .bind(&contract_id)
        .bind(&event_name)
        .bind(after_ledger)
        .bind(after_id)
        .bind(limit + 1)
        .fetch_all(pool)
        .await
        .map_err(internal)?;

        Ok(build_event_connection(rows, limit))
    }

    /// Cursor-paginated token transfers, newest first. Optional filters by
    /// contract and by the `from` / `to` address — mirroring the REST
    /// `GET /contracts/:id/transfers` `?from=`/`?to=` query parameters.
    async fn transfers(
        &self,
        ctx: &Context<'_>,
        contract_id: Option<String>,
        #[graphql(desc = "Only transfers sent from this address (G… / C… strkey)")] from: Option<
            String,
        >,
        #[graphql(desc = "Only transfers received by this address (G… / C… strkey)")] to: Option<
            String,
        >,
        #[graphql(desc = "Page size (1-200, default 20)")] first: Option<i32>,
        after: Option<String>,
    ) -> Result<TransferConnection> {
        let pool = ctx.data::<PgPool>()?;
        let limit = first.unwrap_or(20).clamp(1, 200) as i64;
        let (after_ledger, after_id) =
            match pagination::decode_cursor(after.as_deref()).map_err(bad_user_input)? {
                Some((l, id)) => (Some(l), Some(id)),
                None => (None, None),
            };
        let rows: Vec<TokenTransfer> = sqlx::query_as(
            "SELECT event_id, contract_id, from_addr, to_addr, amount, ledger, ledger_closed_at
             FROM token_transfers
             WHERE ($1::text IS NULL OR contract_id = $1)
               AND ($2::text IS NULL OR from_addr = $2)
               AND ($3::text IS NULL OR to_addr = $3)
               AND ($4::bigint IS NULL OR ledger < $4 OR (ledger = $4 AND event_id < $5))
             ORDER BY ledger DESC, event_id DESC
             LIMIT $6",
        )
        .bind(&contract_id)
        .bind(&from)
        .bind(&to)
        .bind(after_ledger)
        .bind(after_id)
        .bind(limit + 1)
        .fetch_all(pool)
        .await
        .map_err(internal)?;

        Ok(build_transfer_connection(rows, limit))
    }

    /// Versioned instance-storage snapshots for a contract, newest first.
    async fn contract_state(
        &self,
        ctx: &Context<'_>,
        contract_id: String,
        #[graphql(desc = "How many versions (1-200, default 1)")] limit: Option<i32>,
    ) -> Result<Vec<StateVersion>> {
        let pool = ctx.data::<PgPool>()?;
        let limit = limit.unwrap_or(1).clamp(1, 200) as i64;
        let rows: Vec<(i64, SqlxJson<Value>, DateTime<Utc>)> = sqlx::query_as(
            "SELECT ledger, storage, captured_at FROM contract_state
             WHERE contract_id = $1 ORDER BY ledger DESC LIMIT $2",
        )
        .bind(&contract_id)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(internal)?;
        Ok(rows
            .into_iter()
            .map(|(ledger, storage, captured_at)| StateVersion {
                ledger,
                storage: GqlJson(storage.0),
                captured_at,
            })
            .collect())
    }

    /// Latest value of each per-key entry (e.g. holder balances) for a contract.
    async fn contract_data(
        &self,
        ctx: &Context<'_>,
        contract_id: String,
        label: Option<String>,
        #[graphql(desc = "Max keys (1-1000, default 100)")] limit: Option<i32>,
    ) -> Result<Vec<DataKey>> {
        let pool = ctx.data::<PgPool>()?;
        let limit = limit.unwrap_or(100).clamp(1, 1000) as i64;
        type Row = (
            String,
            SqlxJson<Value>,
            String,
            i64,
            SqlxJson<Value>,
            Option<String>,
            DateTime<Utc>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT key_hash, key, durability, ledger, value, label, captured_at FROM (
                 SELECT DISTINCT ON (key_hash)
                        key_hash, key, durability, ledger, value, label, captured_at
                 FROM contract_data
                 WHERE contract_id = $1 AND ($2::text IS NULL OR label = $2)
                 ORDER BY key_hash, ledger DESC
             ) latest
             ORDER BY ledger DESC LIMIT $3",
        )
        .bind(&contract_id)
        .bind(&label)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(internal)?;
        Ok(rows
            .into_iter()
            .map(
                |(key_hash, key, durability, ledger, value, label, captured_at)| DataKey {
                    key_hash,
                    key: GqlJson(key.0),
                    durability,
                    ledger,
                    value: GqlJson(value.0),
                    label,
                    captured_at,
                },
            )
            .collect())
    }
}

/// Turn `limit + 1` rows into a connection: the extra row (if present) means
/// there's a next page; the last kept row's position becomes `endCursor`.
fn build_event_connection(mut rows: Vec<EventRow>, limit: i64) -> EventConnection {
    let has_next_page = rows.len() as i64 > limit;
    if has_next_page {
        rows.truncate(limit as usize);
    }
    let end_cursor = rows
        .last()
        .map(|e| pagination::encode_cursor(e.ledger, &e.event_id));
    let edges = rows
        .into_iter()
        .map(|e| EventEdge {
            cursor: pagination::encode_cursor(e.ledger, &e.event_id),
            node: Event::from(e),
        })
        .collect();
    EventConnection {
        edges,
        page_info: PageInfo {
            has_next_page,
            end_cursor,
        },
    }
}

fn build_transfer_connection(mut rows: Vec<TokenTransfer>, limit: i64) -> TransferConnection {
    let has_next_page = rows.len() as i64 > limit;
    if has_next_page {
        rows.truncate(limit as usize);
    }
    let end_cursor = rows
        .last()
        .map(|t| pagination::encode_cursor(t.ledger, &t.event_id));
    let edges = rows
        .into_iter()
        .map(|t| TransferEdge {
            cursor: pagination::encode_cursor(t.ledger, &t.event_id),
            node: Transfer::from(t),
        })
        .collect();
    TransferConnection {
        edges,
        page_info: PageInfo {
            has_next_page,
            end_cursor,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pagination::decode_cursor;
    use base64::Engine as _;

    #[test]
    fn cursor_round_trips() {
        let c = pagination::encode_cursor(42, "abc");
        assert_eq!(
            pagination::decode_cursor(Some(&c)),
            Ok(Some((42, "abc".to_string())))
        );
    }

    #[test]
    fn absent_cursor_gives_none() {
        assert_eq!(pagination::decode_cursor(None), Ok(None));
    }

    #[test]
    fn bad_cursor_is_rejected() {
        assert_eq!(decode_cursor(None), Ok(None));
        assert!(decode_cursor(Some("!!!not-base64!!!")).is_err());
        // Valid base64 but wrong shape (no `|` separator).
        let junk = base64::engine::general_purpose::STANDARD.encode("no-separator");
        assert!(decode_cursor(Some(&junk)).is_err());
    }

    #[test]
    fn schema_exposes_the_expected_graph() {
        // Building the schema (without a pool) validates the whole type graph
        // and that every resolver is registered — a runtime check with no DB.
        let sdl = Schema::build(QueryRoot, EmptyMutation, EmptySubscription)
            .finish()
            .sdl();
        for expected in [
            "type Query",
            "events(",
            "transfers(",
            "contractState(",
            "contractData(",
            "type EventConnection",
            "type PageInfo",
            "hasNextPage",
            // The GraphQL `transfers` field must expose the same address filters
            // as the REST endpoint (#285): `from` and `to`, both optional. The
            // `Transfer` type's own fields are `fromAddr` / `toAddr`, so these
            // substrings are unambiguous argument signatures.
            "from: String",
            "to: String",
        ] {
            assert!(sdl.contains(expected), "SDL missing {expected:?}");
        }
    }

    #[test]
    fn bad_cursor_returns_stable_bad_user_input_code() {
        let err = bad_user_input("invalid cursor");
        assert_eq!(err.message, "invalid cursor");
        assert_eq!(
            err.extensions.as_ref().and_then(|ext| ext.get("code")),
            Some(&async_graphql::Value::from("BAD_USER_INPUT"))
        );
    }

    /// Behaviour proof for #821: a closed pool forces a `sqlx` failure through a
    /// real resolver; the GraphQL response must carry only the generic message
    /// and `INTERNAL` code — never the driver / pool Display text.
    #[tokio::test]
    async fn graphql_db_failure_does_not_leak_sqlx_text() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_lazy("postgres://lumenqraph:lumenqraph@127.0.0.1:5432/lumenqraph_test")
            .expect("lazy pool");
        pool.close().await;

        let raw_closed = sqlx::query("SELECT 1")
            .execute(&pool)
            .await
            .expect_err("closed pool must fail");
        let raw_text = raw_closed.to_string();
        assert!(
            !raw_text.is_empty(),
            "sqlx Display must be non-empty so we can detect a leak"
        );

        let schema = Schema::build(QueryRoot, EmptyMutation, EmptySubscription)
            .data(pool)
            .finish();
        let response = schema
            .execute("{ contracts(first: 1) { edges { cursor } pageInfo { hasNextPage } } }")
            .await;
        let body = serde_json::to_value(&response).expect("serialize graphql response");
        let body_str = body.to_string();

        assert!(
            body["errors"].as_array().is_some_and(|e| !e.is_empty()),
            "expected GraphQL errors, got {body_str}"
        );
        for err in body["errors"].as_array().unwrap() {
            assert_eq!(err["message"], "internal error");
            assert_eq!(err["extensions"]["code"], "INTERNAL");
        }
        // No sqlx / io Display fragments, table names, or connection details.
        assert!(
            !body_str.contains(&raw_text),
            "GraphQL response leaked sqlx Display {raw_text:?}: {body_str}"
        );
        for leak in [
            "pool closed",
            "PoolClosed",
            "relation \"",
            "contract_summaries",
            "does not exist",
            "timed out while waiting",
            "127.0.0.1",
            "postgres://",
        ] {
            assert!(
                !body_str.contains(leak),
                "GraphQL response leaked {leak:?}: {body_str}"
            );
        }
    }
}
