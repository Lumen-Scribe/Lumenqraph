//! HTTP error type so handlers and middleware can use `?` and return typed
//! status codes.
//!
//! Every error response carries a stable `code` field alongside the
//! human-readable `error` message:
//!
//! ```json
//! { "code": "not_found", "error": "no events found for that event_id" }
//! ```
//!
//! The `code` values are stable identifiers that SDKs and integrations can
//! branch on without string-matching the prose message. The prose message is
//! intended for humans and may change; the `code` will not.
//!
//! ## Stable error codes
//!
//! | Code                  | HTTP status | When                                                    |
//! |-----------------------|-------------|---------------------------------------------------------|
//! | `bad_request`         | 400         | Malformed input, invalid parameter value, wrong type.  |
//! | `invalid_contract_id` | 400         | `:contract_id` path segment is not a valid `C…` strkey. |
//! | `unauthorized`        | 401         | Missing or revoked API key.                            |
//! | `key_expired`         | 401         | API key's `expires_at` has passed; re-authenticate.    |
//! | `insufficient_scope`  | 403         | API key is valid but lacks the scope the route requires. |
//! | `not_found`           | 404         | Requested resource does not exist.                     |
//! | `conflict`            | 409         | Request conflicts with the current state of the resource. |
//! | `rate_limited`        | 429         | Caller exceeded the request-per-minute limit. Carries a `Retry-After` header. |
//! | `simulation_failed`   | 400         | RPC simulation returned an error (contract trap, etc.). May carry a `contract_error` detail object. |
//! | `not_a_view_function` | 400         | `/call` refused a state-changing function; pass `allow_mutating=true` to opt in. |
//! | `spec_unavailable`    | 404         | Contract has not been indexed yet; retry later.        |
//! | `feature_disabled`    | 501         | The requested feature is disabled on this deployment.  |
//! | `internal_error`      | 500         | Unexpected server-side failure (details are logged).   |
//!
//! `contract_error` is not a `code` value: it is an optional object field on
//! `simulation_failed` responses carrying the decoded contract error
//! (`{ "code": 6, "name": "InsufficientAllowance", "doc": "…" }`).

use std::fmt;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

/// Stable, machine-readable error code included in every error response.
///
/// Use these codes — not the `error` message string — to branch in SDKs and
/// integrations. Codes are snake_case strings; the set is append-only (new
/// variants may be added, but existing ones will not be renamed or removed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    BadRequest,
    InvalidContractId,
    Unauthorized,
    KeyExpired,
    InsufficientScope,
    NotFound,
    Conflict,
    RateLimited,
    SimulationFailed,
    NotAViewFunction,
    SpecUnavailable,
    FeatureDisabled,
    InternalError,
}

impl ErrorCode {
    /// Every variant of [`ErrorCode`], in documentation order.
    ///
    /// Used by tests that assert each code is documented in `docs/API.md` and
    /// `openapi.yaml`; keep this in sync when adding a variant.
    pub const ALL: [ErrorCode; 13] = [
        ErrorCode::BadRequest,
        ErrorCode::InvalidContractId,
        ErrorCode::Unauthorized,
        ErrorCode::KeyExpired,
        ErrorCode::InsufficientScope,
        ErrorCode::NotFound,
        ErrorCode::Conflict,
        ErrorCode::RateLimited,
        ErrorCode::SimulationFailed,
        ErrorCode::NotAViewFunction,
        ErrorCode::SpecUnavailable,
        ErrorCode::FeatureDisabled,
        ErrorCode::InternalError,
    ];

    /// The HTTP status this code is returned with.
    pub fn http_status(self) -> StatusCode {
        match self {
            ErrorCode::BadRequest => StatusCode::BAD_REQUEST,
            ErrorCode::InvalidContractId => StatusCode::BAD_REQUEST,
            ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
            ErrorCode::KeyExpired => StatusCode::UNAUTHORIZED,
            ErrorCode::InsufficientScope => StatusCode::FORBIDDEN,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::Conflict => StatusCode::CONFLICT,
            ErrorCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::SimulationFailed => StatusCode::BAD_REQUEST,
            ErrorCode::NotAViewFunction => StatusCode::BAD_REQUEST,
            ErrorCode::SpecUnavailable => StatusCode::NOT_FOUND,
            ErrorCode::FeatureDisabled => StatusCode::NOT_IMPLEMENTED,
            ErrorCode::InternalError => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// The stable wire string sent to clients.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "bad_request",
            ErrorCode::InvalidContractId => "invalid_contract_id",
            ErrorCode::Unauthorized => "unauthorized",
            ErrorCode::KeyExpired => "key_expired",
            ErrorCode::InsufficientScope => "insufficient_scope",
            ErrorCode::NotFound => "not_found",
            ErrorCode::Conflict => "conflict",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::SimulationFailed => "simulation_failed",
            ErrorCode::NotAViewFunction => "not_a_view_function",
            ErrorCode::SpecUnavailable => "spec_unavailable",
            ErrorCode::FeatureDisabled => "feature_disabled",
            ErrorCode::InternalError => "internal_error",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug)]
pub enum ApiError {
    /// A client-facing status + code + message (4xx).
    Status(StatusCode, ErrorCode, String),
    /// A 429 carrying the number of seconds the caller should wait before
    /// retrying. Rendered with a `Retry-After` header so SDKs can back off
    /// precisely instead of guessing with exponential backoff.
    RateLimited {
        retry_after_secs: Option<u64>,
        message: String,
    },
    /// A simulation failure with a named contract error detail (issue #418).
    /// The `contract_error` field is included in the response body alongside
    /// the standard `code`/`error` fields.
    SimulationFailedWithContractError {
        message: String,
        contract_error: serde_json::Value,
    },
    /// An unexpected internal failure (500); details are logged, not exposed.
    Internal(anyhow::Error),
}

impl ApiError {
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        ApiError::Status(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unauthorized,
            msg.into(),
        )
    }
    /// The key's `expires_at` has passed (#559).
    pub fn key_expired() -> Self {
        ApiError::Status(
            StatusCode::UNAUTHORIZED,
            ErrorCode::KeyExpired,
            "API key expired".into(),
        )
    }
    /// The key is valid but lacks the scope this route group requires (#559).
    pub fn insufficient_scope(required: &str) -> Self {
        ApiError::Status(
            StatusCode::FORBIDDEN,
            ErrorCode::InsufficientScope,
            format!("API key lacks required scope `{required}`"),
        )
    }
    /// A 429 response. Pass the computed wait time from `RateLimitStatus` so the
    /// response carries a `Retry-After` header; `None` omits the header.
    pub fn too_many_requests(retry_after_secs: Option<u64>) -> Self {
        ApiError::RateLimited {
            retry_after_secs,
            message: "rate limit exceeded".into(),
        }
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        ApiError::Status(StatusCode::BAD_REQUEST, ErrorCode::BadRequest, msg.into())
    }
    /// A malformed `:contract_id` path segment (#440).
    pub fn invalid_contract_id() -> Self {
        ApiError::Status(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidContractId,
            "invalid contract id".into(),
        )
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        ApiError::Status(StatusCode::NOT_FOUND, ErrorCode::NotFound, msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        ApiError::Status(StatusCode::CONFLICT, ErrorCode::Conflict, msg.into())
    }

    /// A simulation failure with an optional named contract error detail (#418).
    ///
    /// When `contract_error` is `Some`, the response body includes a
    /// `contract_error` field alongside the standard `code`/`error` fields:
    /// ```json
    /// {
    ///   "code": "simulation_failed",
    ///   "error": "simulation failed: …",
    ///   "contract_error": { "code": 6, "name": "InsufficientAllowance", "doc": "…" }
    /// }
    /// ```
    /// When `contract_error` is `None`, the response is identical to
    /// [`Self::simulation_failed`].
    pub fn simulation_failed_with_contract_error(
        msg: impl Into<String>,
        contract_error: Option<serde_json::Value>,
    ) -> Self {
        match contract_error {
            None => ApiError::Status(
                StatusCode::BAD_REQUEST,
                ErrorCode::SimulationFailed,
                msg.into(),
            ),
            Some(detail) => ApiError::SimulationFailedWithContractError {
                message: msg.into(),
                contract_error: detail,
            },
        }
    }
    pub fn spec_unavailable(msg: impl Into<String>) -> Self {
        ApiError::Status(
            StatusCode::NOT_FOUND,
            ErrorCode::SpecUnavailable,
            msg.into(),
        )
    }
    /// `/call` refuses a function that looks state-changing unless the caller
    /// opts in with `allow_mutating=true` (#576).
    pub fn not_a_view_function(msg: impl Into<String>) -> Self {
        ApiError::Status(
            StatusCode::BAD_REQUEST,
            ErrorCode::NotAViewFunction,
            msg.into(),
        )
    }
    /// A Stellar Asset Contract (or other contract with no WASM interface) has
    /// nothing to call or simulate; token metadata endpoints serve it instead.
    pub fn sac_not_supported(msg: impl Into<String>) -> Self {
        ApiError::Status(
            StatusCode::NOT_FOUND,
            ErrorCode::SpecUnavailable,
            msg.into(),
        )
    }
    pub fn feature_disabled(msg: impl Into<String>) -> Self {
        ApiError::Status(
            StatusCode::NOT_IMPLEMENTED,
            ErrorCode::FeatureDisabled,
            msg.into(),
        )
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::Internal(e)
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        ApiError::Internal(e.into())
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        ApiError::Internal(e.into())
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Status(_, _, msg) => write!(f, "{}", msg),
            ApiError::RateLimited { message, .. } => write!(f, "{}", message),
            ApiError::SimulationFailedWithContractError { message, .. } => {
                write!(f, "{}", message)
            }
            ApiError::Internal(e) => write!(f, "{}", e),
        }
    }
}

impl std::error::Error for ApiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ApiError::Internal(e) => Some(e.as_ref()),
            ApiError::Status(_, _, _) => None,
            ApiError::RateLimited { .. } => None,
            ApiError::SimulationFailedWithContractError { .. } => None,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let ApiError::SimulationFailedWithContractError {
            message,
            contract_error,
        } = self
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "code": ErrorCode::SimulationFailed.as_str(),
                    "error": message,
                    "contract_error": contract_error,
                })),
            )
                .into_response();
        }

        let (status, code, message, retry_after_secs) = match self {
            ApiError::Status(s, c, m) => (s, c, m, None),
            ApiError::RateLimited {
                retry_after_secs,
                message,
            } => (
                StatusCode::TOO_MANY_REQUESTS,
                ErrorCode::RateLimited,
                message,
                retry_after_secs,
            ),
            ApiError::Internal(e) => {
                tracing::error!(error = %e, "request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorCode::InternalError,
                    "internal error".to_string(),
                    None,
                )
            }
            // handled above in the match
            ApiError::SimulationFailedWithContractError { .. } => unreachable!(),
        };
        let mut response = (
            status,
            Json(json!({ "code": code.as_str(), "error": message })),
        )
            .into_response();
        if let Some(secs) = retry_after_secs {
            if let Ok(value) = secs.to_string().parse() {
                response.headers_mut().insert("Retry-After", value);
            }
        }
        response
    }
}

pub fn rate_limit_error() -> Json<serde_json::Value> {
    Json(json!({ "code": ErrorCode::RateLimited.as_str(), "error": "rate limit exceeded" }))
}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limited_sets_retry_after_header() {
        let resp = ApiError::too_many_requests(Some(42)).into_response();
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            resp.headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok()),
            Some("42"),
            "429 responses must carry a Retry-After header with the computed wait"
        );
    }

    #[test]
    fn rate_limited_without_hint_omits_retry_after_header() {
        let resp = ApiError::too_many_requests(None).into_response();
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(resp.headers().get("Retry-After").is_none());
    }

    #[test]
    fn non_rate_limited_errors_have_no_retry_after_header() {
        let resp = ApiError::not_found("nope").into_response();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert!(resp.headers().get("Retry-After").is_none());
    }

    #[test]
    fn all_codes_have_unique_wire_strings() {
        let mut seen = std::collections::HashSet::new();
        for code in ErrorCode::ALL {
            assert!(
                seen.insert(code.as_str()),
                "duplicate wire string `{}` in ErrorCode::ALL",
                code.as_str()
            );
        }
    }

    #[test]
    fn every_error_code_is_documented() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("crate lives at <repo>/crates/lumenqraph-api");
        let docs = std::fs::read_to_string(root.join("docs/API.md"))
            .expect("docs/API.md must be readable");
        let spec = std::fs::read_to_string(root.join("openapi.yaml"))
            .expect("openapi.yaml must be readable");

        let missing: Vec<&str> = ErrorCode::ALL
            .iter()
            .map(|c| c.as_str())
            .filter(|s| !docs.contains(s) || !spec.contains(s))
            .collect();
        assert!(
            missing.is_empty(),
            "error codes missing from docs/API.md or openapi.yaml: {missing:?}"
        );
    }
}
