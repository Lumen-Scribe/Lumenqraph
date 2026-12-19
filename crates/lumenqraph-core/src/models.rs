//! The canonical data model, shared by every service so writer and readers can
//! never drift on schema.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::FromRow;
use uuid::Uuid;

/// The kind of a Soroban contract event, mirroring the `events.event_type`
/// CHECK constraint ("contract" | "system" | "diagnostic").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum EventType {
    Contract,
    System,
    Diagnostic,
}

impl EventType {
    /// The lowercase value stored in `events.event_type`.
    pub fn as_str(self) -> &'static str {
        match self {
            EventType::Contract => "contract",
            EventType::System => "system",
            EventType::Diagnostic => "diagnostic",
        }
    }
}

impl std::str::FromStr for EventType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "contract" => Ok(EventType::Contract),
            "system" => Ok(EventType::System),
            "diagnostic" => Ok(EventType::Diagnostic),
            other => Err(format!("unknown event type {other:?}")),
        }
    }
}

/// The kind of a materialized NFT event, mirroring the `nft_events.event_kind`
/// CHECK constraint ("mint" | "transfer" | "burn").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum NftEventKind {
    Mint,
    Transfer,
    Burn,
}

/// The kind of a materialized liquidity event, mirroring the
/// `liquidity_events.event_kind` CHECK constraint ("add" | "remove").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum LiquidityEventKind {
    Add,
    Remove,
}

/// The delivery status of a webhook, mirroring the
/// `webhook_deliveries.status` CHECK constraint
/// ("pending" | "delivered" | "failed").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum WebhookDeliveryStatus {
    Pending,
    Delivered,
    Failed,
}

/// What a webhook subscription fires on, mirroring the
/// `webhook_subscriptions.kind` CHECK constraint ("event" | "upgrade").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum WebhookSubscriptionKind {
    Event,
    Upgrade,
}

/// The durability of a contract data entry, mirroring the
/// `contract_data.durability` CHECK constraint
/// ("persistent" | "temporary").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ContractDataDurability {
    Persistent,
    Temporary,
}

/// The durability of a contract data entry, mirroring the
/// `contract_data.durability` CHECK constraint
/// ("persistent" | "temporary" | "instance").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ContractDurability {
    Persistent,
    Temporary,
    Instance,
}

/// A decoded Soroban contract event, ready to be inserted.
///
/// We keep both the raw base64 XDR (`topics`, `value` — lossless) and the
/// decoded JSON (`decoded_topics`, `decoded_value` — queryable/serveable).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewEvent {
    /// Unique event id from RPC (`id` field). Used as the dedupe key.
    pub event_id: String,
    pub contract_id: String,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
    /// "contract" | "system" | "diagnostic"
    pub event_type: EventType,
    /// Raw base64 XDR topics, in order.
    pub topics: Vec<String>,
    /// Decoded topics as JSON, in order.
    pub decoded_topics: Vec<Value>,
    /// Best-effort event name (topic[0] as a symbol).
    pub event_name: Option<String>,
    /// Raw base64 XDR of the event body.
    pub value: String,
    /// Decoded event body as JSON.
    pub decoded_value: Value,
    /// Named, typed record built from the contract's on-chain spec, when one is
    /// available for this event. `None` falls back to the decoded_* fields.
    pub enriched: Option<Value>,
    pub tx_hash: String,
    pub in_successful_call: bool,
    pub paging_token: String,
}

/// A stored event row as served by the api.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct EventRow {
    pub event_id: String,
    pub contract_id: String,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
    pub event_type: EventType,
    pub topics: Json<Vec<String>>,
    pub decoded_topics: Json<Value>,
    pub event_name: Option<String>,
    pub value: String,
    pub decoded_value: Json<Value>,
    /// Named, typed record from the contract spec; null when no spec matched.
    pub enriched: Option<Json<Value>>,
    pub tx_hash: String,
    pub in_successful_call: bool,
    pub paging_token: String,
    pub created_at: DateTime<Utc>,
}

/// A contract we've seen events for, with per-contract aggregate stats.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Contract {
    pub contract_id: String,
    pub event_count: i64,
    pub first_seen_ledger: Option<i64>,
    pub last_seen_ledger: Option<i64>,
}

/// The indexer's position and health, stored as a single row (id = 1).
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct IndexerStatus {
    pub last_processed_ledger: i64,
    pub chain_tip_ledger: i64,
    pub events_ingested_total: i64,
    pub errors_total: i64,
    pub updated_at: DateTime<Utc>,
}

/// A materialized token-transfer or balance delta, derived from SEP-41 events.
/// Amounts are stored as decimal strings since i128 exceeds SQL numeric-in-i64 range.
/// The kind field distinguishes the event type:
/// - 'transfer': peer-to-peer transfer (from/to addresses present)
/// - 'mint': new tokens created (to address only)
/// - 'burn': tokens destroyed (from address only)
/// - 'clawback': administrative token seizure (from address only)
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct TokenTransfer {
    pub event_id: String,
    pub contract_id: String,
    pub from_addr: Option<String>,
    pub to_addr: Option<String>,
    pub amount: String,
    pub kind: String,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
}

/// A materialized AMM swap, derived from normalized AMM swap events.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct AmmSwap {
    pub event_id: String,
    pub contract_id: String,
    pub sender: Option<String>,
    pub sell_token: Option<String>,
    pub buy_token: Option<String>,
    pub sell_amount: String,
    pub buy_amount: String,
    pub raw_event_name: Option<String>,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
}

/// A materialized NFT event, derived from mint/transfer/burn event shapes.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct NftEvent {
    pub event_id: String,
    pub contract_id: String,
    pub event_kind: NftEventKind,
    pub from_addr: Option<String>,
    pub to_addr: Option<String>,
    pub token_id: String,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
}

/// A materialized liquidity event, derived from deposit/withdraw event shapes.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct LiquidityEvent {
    pub event_id: String,
    pub contract_id: String,
    pub event_kind: LiquidityEventKind,
    pub provider: Option<String>,
    pub amount_a: Option<String>,
    pub amount_b: Option<String>,
    pub shares: Option<String>,
    pub raw_event_name: Option<String>,
    pub extra_amounts: Option<Value>,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
}

/// A registered webhook subscription.
///
/// The signing secret is stored only in encrypted form (`encrypted_secret`);
/// it is never carried on this shared model. Creation responses return the
/// one-time plaintext secret via [`CreatedWebhook`].
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct WebhookSubscription {
    pub id: Uuid,
    pub url: String,
    /// What this subscription fires on: `"event"` (an indexed contract event) or
    /// `"upgrade"` (the contract's on-chain interface changed).
    pub kind: WebhookSubscriptionKind,
    /// Legacy single-contract filter retained for compatibility.
    pub contract_id: Option<String>,
    /// Legacy single-event filter retained for compatibility.
    pub event_name: Option<String>,
    /// New multi-contract filter: empty means "all contracts".
    #[serde(default)]
    pub contract_ids: Option<Vec<String>>,
    /// New multi-event filter: empty means "all events".
    #[serde(default)]
    pub event_names: Option<Vec<String>>,
    /// Structured JSON filter applied against enriched payloads and decoded topics.
    #[serde(default)]
    pub filter: Option<Value>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
}

/// A newly created webhook subscription, returned only from the creation
/// endpoint. Carries the one-time plaintext `secret` so the caller can store it
/// for HMAC verification; it is never persisted in plaintext.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedWebhook {
    #[serde(flatten)]
    pub subscription: WebhookSubscription,
    /// One-time plaintext signing secret. Shown once, never retrievable again.
    pub secret: String,
}

/// An API key record. Only the SHA-256 hash of the key is stored.
#[derive(Debug, Clone, FromRow)]
pub struct ApiKey {
    pub key_hash: String,
    pub name: String,
    pub tier: String,
    pub rate_limit_per_min: i32,
    pub revoked: bool,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    //! Serialisation contract for the shared models (#866): enum wire names
    //! must stay lowercase (they mirror CHECK constraints), every model
    //! round-trips, and older payloads missing newer optional fields — or
    //! carrying unknown future fields — still parse.
    use super::*;
    use chrono::TimeZone;
    use std::str::FromStr;

    fn ts() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 1, 2, 3, 4, 5).unwrap()
    }

    #[test]
    fn event_type_round_trips_and_rejects_unknown_values() {
        for (ty, wire) in [
            (EventType::Contract, "contract"),
            (EventType::System, "system"),
            (EventType::Diagnostic, "diagnostic"),
        ] {
            assert_eq!(ty.as_str(), wire);
            assert_eq!(EventType::from_str(wire).unwrap(), ty);
            assert_eq!(serde_json::to_string(&ty).unwrap(), format!("\"{wire}\""));
            assert_eq!(
                serde_json::from_str::<EventType>(&format!("\"{wire}\"")).unwrap(),
                ty
            );
        }
        for unknown in ["Contract", "", "event", "other"] {
            let err = EventType::from_str(unknown).unwrap_err();
            assert!(err.contains("unknown event type"), "{unknown:?}: {err}");
        }
    }

    #[test]
    fn mirrored_enums_use_lowercase_wire_names() {
        use std::fmt::Debug;

        fn check<T>(pairs: &[(T, &str)])
        where
            T: Clone + PartialEq + Debug + serde::Serialize + serde::de::DeserializeOwned,
        {
            for (value, wire) in pairs {
                assert_eq!(
                    serde_json::to_string(value).unwrap(),
                    format!("\"{wire}\""),
                    "{value:?}"
                );
                assert_eq!(
                    serde_json::from_str::<T>(&format!("\"{wire}\"")).unwrap(),
                    *value
                );
            }
        }

        check(&[
            (NftEventKind::Mint, "mint"),
            (NftEventKind::Transfer, "transfer"),
            (NftEventKind::Burn, "burn"),
        ]);
        check(&[
            (LiquidityEventKind::Add, "add"),
            (LiquidityEventKind::Remove, "remove"),
        ]);
        check(&[
            (WebhookDeliveryStatus::Pending, "pending"),
            (WebhookDeliveryStatus::Delivered, "delivered"),
            (WebhookDeliveryStatus::Failed, "failed"),
        ]);
        check(&[
            (WebhookSubscriptionKind::Event, "event"),
            (WebhookSubscriptionKind::Upgrade, "upgrade"),
        ]);
        check(&[
            (ContractDataDurability::Persistent, "persistent"),
            (ContractDataDurability::Temporary, "temporary"),
        ]);
        check(&[
            (ContractDurability::Persistent, "persistent"),
            (ContractDurability::Temporary, "temporary"),
            (ContractDurability::Instance, "instance"),
        ]);
    }

    fn subscription_json() -> serde_json::Value {
        serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000001",
            "url": "https://example.com/hook",
            "kind": "event",
            "contract_id": null,
            "event_name": null,
            "active": true,
            "created_at": "2024-01-02T03:04:05Z",
        })
    }

    #[test]
    fn webhook_subscription_defaults_missing_optional_filters() {
        // Payloads written before contract_ids/event_names/filter existed
        // carry none of them; every one must default to `None`.
        let sub: WebhookSubscription =
            serde_json::from_value(subscription_json()).expect("legacy payload parses");
        assert_eq!(sub.contract_ids, None);
        assert_eq!(sub.event_names, None);
        assert_eq!(sub.filter, None);
        assert_eq!(sub.kind, WebhookSubscriptionKind::Event);
        assert!(sub.active);
    }

    #[test]
    fn webhook_subscription_tolerates_unknown_fields() {
        let mut wire = subscription_json();
        wire.as_object_mut()
            .unwrap()
            .insert("future_field".into(), serde_json::json!(42));
        let sub: WebhookSubscription =
            serde_json::from_value(wire).expect("unknown fields are ignored");
        assert_eq!(sub.url, "https://example.com/hook");
    }

    #[test]
    fn created_webhook_flattens_the_subscription_next_to_the_secret() {
        let sub: WebhookSubscription = serde_json::from_value(subscription_json()).unwrap();
        let created = CreatedWebhook {
            subscription: sub,
            secret: "whsec_one_time".to_string(),
        };
        let wire: serde_json::Value = serde_json::to_value(&created).unwrap();
        assert_eq!(wire["secret"], serde_json::json!("whsec_one_time"));
        assert_eq!(wire["url"], serde_json::json!("https://example.com/hook"));
        assert_eq!(wire["kind"], serde_json::json!("event"));
        assert!(
            wire.get("subscription").is_none(),
            "the subscription is flattened, not nested: {wire}"
        );

        let parsed: CreatedWebhook = serde_json::from_value(wire).unwrap();
        assert_eq!(parsed.secret, "whsec_one_time");
        assert_eq!(parsed.subscription.url, "https://example.com/hook");
    }

    #[test]
    fn new_event_round_trips() {
        let event = NewEvent {
            event_id: "evt-1".to_string(),
            contract_id: "C1".to_string(),
            ledger: 99,
            ledger_closed_at: ts(),
            event_type: EventType::Contract,
            topics: vec!["dHJhbnNmZXI=".to_string()],
            decoded_topics: vec![serde_json::json!("transfer")],
            event_name: Some("transfer".to_string()),
            value: "AAAB".to_string(),
            decoded_value: serde_json::json!({"amount": "5"}),
            enriched: None,
            tx_hash: "tx-1".to_string(),
            in_successful_call: true,
            paging_token: "tok-1".to_string(),
        };
        let parsed: NewEvent =
            serde_json::from_value(serde_json::to_value(&event).unwrap()).unwrap();
        assert_eq!(parsed.event_id, event.event_id);
        assert_eq!(parsed.ledger_closed_at, event.ledger_closed_at);
        assert_eq!(parsed.event_type, EventType::Contract);
        assert_eq!(parsed.topics, event.topics);
        assert_eq!(parsed.decoded_topics, event.decoded_topics);
        assert_eq!(parsed.decoded_value, event.decoded_value);
        assert_eq!(parsed.enriched, None);
        assert!(parsed.in_successful_call);
    }

    #[test]
    fn token_transfer_round_trips_and_tolerates_unknown_fields() {
        let mut wire = serde_json::json!({
            "event_id": "evt-1",
            "contract_id": "C1",
            "from_addr": null,
            "to_addr": "GTO",
            "amount": "1000",
            "kind": "mint",
            "ledger": 7,
            "ledger_closed_at": "2024-01-02T03:04:05Z",
        });
        let clean: TokenTransfer = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(clean.amount, "1000");
        assert_eq!(clean.from_addr, None);
        assert_eq!(clean.to_addr.as_deref(), Some("GTO"));

        wire.as_object_mut()
            .unwrap()
            .insert("future_field".into(), serde_json::json!(true));
        let with_future: TokenTransfer =
            serde_json::from_value(wire).expect("unknown fields are ignored");
        assert_eq!(with_future.kind, "mint");
        assert_eq!(with_future.ledger, 7);
    }
}
