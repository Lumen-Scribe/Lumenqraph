//! Custom request extractors shared across route handlers.

use std::collections::HashMap;

use axum::async_trait;
use axum::extract::{FromRequestParts, Path};
use axum::http::request::Parts;

use crate::error::ApiError;

/// The `:contract_id` path parameter, guaranteed to be a well-formed `C…`
/// contract strkey (#440).
///
/// Every route with a `:contract_id` segment takes this instead of
/// `Path<String>`, so a malformed ID is rejected with
/// `400 invalid_contract_id` before it reaches the database, RPC, logs, or an
/// SSE polling loop — and the check can't be forgotten on a new route.
#[derive(Debug, Clone)]
pub struct ValidContractId(pub String);

#[async_trait]
impl<S> FromRequestParts<S> for ValidContractId
where
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        // A map rather than `Path<String>` so this works on routes with more
        // than one path parameter (e.g. `/contracts/:contract_id/data/:key_hash`).
        let Path(params) = Path::<HashMap<String, String>>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::invalid_contract_id())?;
        let contract_id = params
            .get("contract_id")
            .ok_or_else(ApiError::invalid_contract_id)?;
        if !lumenqraph_core::is_valid_contract_id(contract_id) {
            return Err(ApiError::invalid_contract_id());
        }
        Ok(ValidContractId(contract_id.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use axum::Router;
    use tower::ServiceExt;

    fn valid_id() -> String {
        stellar_strkey::Contract([7; 32]).to_string()
    }

    fn app() -> Router {
        async fn echo(ValidContractId(id): ValidContractId) -> String {
            id
        }
        async fn echo_with_key(
            ValidContractId(id): ValidContractId,
            Path(params): Path<HashMap<String, String>>,
        ) -> String {
            format!("{id}/{}", params["key_hash"])
        }
        Router::new()
            .route("/c/:contract_id", get(echo))
            .route("/c/:contract_id/data/:key_hash", get(echo_with_key))
            // A route that (wrongly) has no `:contract_id` segment.
            .route("/other/:id", get(echo))
    }

    /// Request `uri` and return the status and body.
    async fn call(uri: &str) -> (StatusCode, String) {
        let resp = app()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let body = axum::body::to_bytes(resp.into_body(), 1 << 16)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn assert_rejected(uri: &str) {
        let (status, body) = call(uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        let json: serde_json::Value = serde_json::from_str(&body).expect("JSON error body");
        assert_eq!(json["code"], "invalid_contract_id", "{uri}: {body}");
    }

    #[tokio::test]
    async fn accepts_a_valid_contract_id() {
        let id = valid_id();
        assert_eq!(id.len(), 56);
        let (status, body) = call(&format!("/c/{id}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, id);
    }

    #[tokio::test]
    async fn accepts_several_distinct_valid_ids() {
        for byte in [0u8, 1, 0x7f, 0xff] {
            let id = stellar_strkey::Contract([byte; 32]).to_string();
            let (status, body) = call(&format!("/c/{id}")).await;
            assert_eq!(status, StatusCode::OK, "{id}");
            assert_eq!(body, id);
        }
    }

    #[tokio::test]
    async fn works_on_routes_with_more_than_one_path_parameter() {
        let id = valid_id();
        let (status, body) = call(&format!("/c/{id}/data/abc123")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, format!("{id}/abc123"));
    }

    #[tokio::test]
    async fn rejects_an_invalid_id_on_a_multi_parameter_route() {
        assert_rejected("/c/not-a-contract/data/abc123").await;
    }

    #[tokio::test]
    async fn rejects_wrong_prefix() {
        // A valid strkey of the wrong kind (an account `G…` key).
        let account = stellar_strkey::ed25519::PublicKey([7; 32]).to_string();
        assert_eq!(account.len(), 56);
        assert_rejected(&format!("/c/{account}")).await;

        // Same payload with the version character swapped.
        let swapped = format!("G{}", &valid_id()[1..]);
        assert_rejected(&format!("/c/{swapped}")).await;
    }

    #[tokio::test]
    async fn rejects_wrong_length() {
        let id = valid_id();
        assert_rejected(&format!("/c/{}", &id[..55])).await;
        assert_rejected(&format!("/c/{id}A")).await;
        assert_rejected("/c/C").await;
    }

    #[tokio::test]
    async fn rejects_a_bad_checksum() {
        // 'C' + 55 base32 characters whose trailing CRC does not match: the
        // last character carries only checksum bits, so changing it breaks
        // the CRC without changing the length or alphabet.
        let id = valid_id();
        let last = id.chars().last().unwrap();
        let replacement = if last == 'A' { 'B' } else { 'A' };
        let bad = format!("{}{replacement}", &id[..55]);
        assert_eq!(bad.len(), 56);
        assert!(bad.starts_with('C'));
        assert_rejected(&format!("/c/{bad}")).await;
    }

    #[tokio::test]
    async fn rejects_lowercase() {
        assert_rejected(&format!("/c/{}", valid_id().to_lowercase())).await;
    }

    #[tokio::test]
    async fn rejects_surrounding_whitespace() {
        let id = valid_id();
        assert_rejected(&format!("/c/%20{id}")).await;
        assert_rejected(&format!("/c/{id}%20")).await;
        assert_rejected(&format!("/c/{id}%0A")).await;
        assert_rejected(&format!("/c/%09{id}")).await;
    }

    #[tokio::test]
    async fn url_encoding_is_decoded_before_validation() {
        // `%43` is 'C': the decoded value is the canonical ID and is accepted,
        // and the handler sees the decoded form.
        let id = valid_id();
        let (status, body) = call(&format!("/c/%43{}", &id[1..])).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, id);

        // Encoded characters outside the alphabet are rejected after decoding.
        assert_rejected(&format!("/c/{}%00", &id[..55])).await;
        assert_rejected(&format!("/c/{}%2F", &id[..55])).await;
    }

    #[tokio::test]
    async fn rejects_invalid_utf8_after_decoding() {
        assert_rejected("/c/%FF%FE").await;
    }

    #[tokio::test]
    async fn rejects_a_route_without_a_contract_id_segment() {
        assert_rejected(&format!("/other/{}", valid_id())).await;
    }
}
