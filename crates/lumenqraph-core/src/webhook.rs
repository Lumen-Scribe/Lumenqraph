//! Webhook payload envelope types.
//!
//! These structures define the versioned, documented payload shape sent to
//! webhook subscribers, decoupled from internal database schema.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The root envelope for all webhook payloads. Provides a stable, versioned
/// container that is independent of database schema changes.
///
/// All webhook deliveries share this structure regardless of event type.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookEnvelope {
    /// Unique delivery identifier.
    pub id: String,
    /// Discriminates the payload type: "contract.event" or "contract.upgraded".
    #[serde(rename = "type")]
    pub payload_type: String,
    /// Envelope version for backward-compatible evolution (currently 1).
    pub version: u32,
    /// When this delivery was created.
    pub created_at: DateTime<Utc>,
    /// The actual payload, shape determined by `type`.
    pub data: Value,
}

/// The `data` field for "contract.event" deliveries.
///
/// This is the public contract for event webhooks. Internal columns
/// (seq, xid, created_at) are excluded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractEventData {
    pub event_id: String,
    pub contract_id: String,
    pub ledger: i64,
    pub ledger_closed_at: DateTime<Utc>,
    pub event_name: Option<String>,
    pub topics: Vec<String>,
    pub value: String,
    pub decoded_topics: Value,
    pub decoded_value: Value,
    /// Named, typed record from the contract spec; null when no spec matched.
    pub enriched: Option<Value>,
    pub tx_hash: String,
    pub in_successful_call: bool,
}

/// The `data` field for "contract.upgraded" deliveries.
///
/// This is the public contract for upgrade webhooks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractUpgradeData {
    pub contract_id: String,
    pub version: i32,
    pub wasm_hash: String,
    pub previous_wasm_hash: Option<String>,
    pub breaking: bool,
    pub diff: Value,
    pub observed_at: DateTime<Utc>,
}

impl WebhookEnvelope {
    /// Construct an event envelope from raw database columns.
    pub fn for_event(
        delivery_id: i64,
        created_at: DateTime<Utc>,
        event: ContractEventData,
    ) -> Self {
        Self {
            id: delivery_id.to_string(),
            payload_type: "contract.event".to_string(),
            version: 1,
            created_at,
            data: serde_json::to_value(event).unwrap_or(Value::Null),
        }
    }

    /// Construct an upgrade envelope from raw database columns.
    pub fn for_upgrade(
        delivery_id: i64,
        created_at: DateTime<Utc>,
        upgrade: ContractUpgradeData,
    ) -> Self {
        Self {
            id: delivery_id.to_string(),
            payload_type: "contract.upgraded".to_string(),
            version: 1,
            created_at,
            data: serde_json::to_value(upgrade).unwrap_or(Value::Null),
        }
    }
}

#[cfg(test)]
mod tests {
    //! The wire format subscribers depend on (#866): envelope shape, serde
    //! round-trips with unknown-field tolerance, and the committed
    //! cross-language signature vector shared with the TypeScript and
    //! Python verifiers.
    use super::*;
    use chrono::TimeZone;
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    use std::collections::BTreeSet;
    use std::time::Duration;

    type HmacSha256 = Hmac<Sha256>;

    fn created_at() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2023, 11, 14, 22, 13, 20).unwrap()
    }

    fn event_data() -> ContractEventData {
        ContractEventData {
            event_id: "0000000000012345-0000000001".to_string(),
            contract_id: "CDOCVECTORCONTRACTIDEXAMPLEXXXXXXXXXXXXXXXXXXXXXXXXXXXX".to_string(),
            ledger: 12_345,
            ledger_closed_at: Utc.with_ymd_and_hms(2023, 11, 14, 22, 13, 18).unwrap(),
            event_name: Some("transfer".to_string()),
            topics: vec!["AAAADwAAAAd0cmFuc2Zlcg==".to_string()],
            value: "AAAADwAAAAQ=".to_string(),
            decoded_topics: serde_json::json!(["transfer"]),
            decoded_value: serde_json::json!({"amount": "1000000", "currency": "€"}),
            enriched: Some(serde_json::json!({"amount": 1000000})),
            tx_hash: "abc123".to_string(),
            in_successful_call: true,
        }
    }

    fn upgrade_data() -> ContractUpgradeData {
        ContractUpgradeData {
            contract_id: "CDOCVECTORCONTRACTIDEXAMPLEXXXXXXXXXXXXXXXXXXXXXXXXXXXX".to_string(),
            version: 2,
            wasm_hash: "new-wasm-hash".to_string(),
            previous_wasm_hash: Some("old-wasm-hash".to_string()),
            breaking: true,
            diff: serde_json::json!({"summary": ["removed function withdraw()"]}),
            observed_at: created_at(),
        }
    }

    /// Sign exactly as the dispatcher does: HMAC-SHA256 over `"{t}.{body}"`.
    fn sign(secret: &str, timestamp: i64, body: &[u8]) -> String {
        let signed_payload = format!("{timestamp}.{}", std::str::from_utf8(body).unwrap());
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(signed_payload.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    #[test]
    fn event_envelope_has_stable_wire_shape() {
        let envelope = WebhookEnvelope::for_event(42, created_at(), event_data());
        assert_eq!(envelope.id, "42");
        assert_eq!(envelope.payload_type, "contract.event");
        assert_eq!(envelope.version, 1);
        assert_eq!(envelope.created_at, created_at());

        let wire: Value = serde_json::to_value(&envelope).unwrap();
        let keys: BTreeSet<&str> = wire.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            BTreeSet::from(["created_at", "data", "id", "type", "version"]),
            "the envelope carries exactly the documented top-level fields"
        );
        assert_eq!(wire["type"], serde_json::json!("contract.event"));
        assert_eq!(
            wire["data"]["event_id"],
            serde_json::json!("0000000000012345-0000000001")
        );
        assert_eq!(wire["data"]["ledger"], serde_json::json!(12_345));
        assert_eq!(
            wire["data"]["decoded_value"]["currency"],
            serde_json::json!("€")
        );
        assert_eq!(
            wire["data"]["enriched"],
            serde_json::json!({"amount": 1000000})
        );
    }

    #[test]
    fn upgrade_envelope_has_stable_wire_shape() {
        let envelope = WebhookEnvelope::for_upgrade(7, created_at(), upgrade_data());
        let wire: Value = serde_json::to_value(&envelope).unwrap();
        assert_eq!(wire["id"], serde_json::json!("7"));
        assert_eq!(wire["type"], serde_json::json!("contract.upgraded"));
        assert_eq!(wire["version"], serde_json::json!(1));
        assert_eq!(wire["data"]["version"], serde_json::json!(2));
        assert_eq!(wire["data"]["breaking"], serde_json::json!(true));
        assert_eq!(
            wire["data"]["previous_wasm_hash"],
            serde_json::json!("old-wasm-hash")
        );
    }

    #[test]
    fn absent_optional_fields_serialise_as_null_not_missing() {
        let mut event = event_data();
        event.event_name = None;
        event.enriched = None;
        let wire: Value =
            serde_json::to_value(WebhookEnvelope::for_event(1, created_at(), event)).unwrap();
        assert_eq!(wire["data"]["event_name"], Value::Null);
        assert_eq!(wire["data"]["enriched"], Value::Null);
    }

    #[test]
    fn envelope_round_trips_and_tolerates_unknown_fields() {
        let envelope = WebhookEnvelope::for_event(42, created_at(), event_data());
        let mut wire: Value = serde_json::to_value(&envelope).unwrap();
        // A future producer adds fields; an older consumer must still parse.
        wire.as_object_mut()
            .unwrap()
            .insert("future_field".to_string(), serde_json::json!(true));
        wire["data"]
            .as_object_mut()
            .unwrap()
            .insert("future_data_field".to_string(), serde_json::json!([1, 2]));

        let parsed: WebhookEnvelope = serde_json::from_value(wire).unwrap();
        assert_eq!(parsed.id, envelope.id);
        assert_eq!(parsed.payload_type, envelope.payload_type);
        assert_eq!(parsed.version, envelope.version);
        assert_eq!(parsed.created_at, envelope.created_at);
        assert_eq!(parsed.data["event_id"], envelope.data["event_id"]);
    }

    /// The committed vector from `docs/examples/webhooks/test_vector.json`,
    /// shared with the TypeScript and Python SDK verifiers and the Rust
    /// `crypto::verify_webhook` tests. Changing the signature format fails
    /// here, there, and in the SDKs at once.
    #[test]
    fn signing_matches_the_committed_cross_language_vector() {
        let vector: Value = serde_json::from_str(include_str!(
            "../../../docs/examples/webhooks/test_vector.json"
        ))
        .unwrap();
        let secret = vector["secret"].as_str().unwrap();
        let timestamp = vector["timestamp"].as_i64().unwrap();
        let body = vector["body"].as_str().unwrap();

        assert_eq!(
            sign(secret, timestamp, body.as_bytes()),
            vector["expected_v1"].as_str().unwrap(),
            "HMAC-SHA256 over '{{t}}.{{body}}' must match the shared vector"
        );

        let header = format!("t={timestamp},v1={}", sign(secret, timestamp, body.as_bytes()));
        assert_eq!(
            crate::crypto::verify_webhook(
                secret,
                &header,
                body.as_bytes(),
                Duration::from_secs(u64::MAX),
            ),
            Ok(())
        );
    }

    #[test]
    fn vector_body_is_a_parseable_event_envelope() {
        let vector: Value = serde_json::from_str(include_str!(
            "../../../docs/examples/webhooks/test_vector.json"
        ))
        .unwrap();
        let envelope: WebhookEnvelope =
            serde_json::from_str(vector["body"].as_str().unwrap()).unwrap();
        assert_eq!(envelope.id, "42");
        assert_eq!(envelope.payload_type, "contract.event");
        assert_eq!(envelope.data["tx_hash"], serde_json::json!("abc123"));
        assert_eq!(
            envelope.data["decoded_value"]["currency"],
            serde_json::json!("€")
        );
    }

    #[test]
    fn signer_and_verifier_round_trip_an_event_envelope() {
        let envelope = WebhookEnvelope::for_event(42, created_at(), event_data());
        let body = serde_json::to_vec(&envelope).unwrap();
        let secret = "round-trip-secret-42";
        let timestamp = 1_700_000_000;
        let header = format!("t={timestamp},v1={}", sign(secret, timestamp, &body));
        let wide = Duration::from_secs(u64::MAX);

        assert_eq!(
            crate::crypto::verify_webhook(secret, &header, &body, wide),
            Ok(())
        );
        let mut tampered = body.clone();
        tampered.push(b' ');
        assert_eq!(
            crate::crypto::verify_webhook(secret, &header, &tampered, wide),
            Err(crate::crypto::VerifyError::Mismatch)
        );
        assert_eq!(
            crate::crypto::verify_webhook("wrong-secret", &header, &body, wide),
            Err(crate::crypto::VerifyError::Mismatch)
        );
    }
}
