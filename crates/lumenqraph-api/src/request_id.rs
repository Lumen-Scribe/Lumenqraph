//! Request ID / correlation ID middleware.
//! Generates or accepts X-Request-Id headers and attaches them to tracing spans.

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use std::sync::Arc;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

const MAX_REQUEST_ID_LENGTH: usize = 128;

/// Accept only short, printable request IDs so a hostile `X-Request-Id` cannot
/// bloat logs or inject control characters.
fn is_valid_request_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_REQUEST_ID_LENGTH
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
}

#[derive(Clone, Debug)]
pub struct RequestId(pub Arc<String>);

/// Build the HTTP request tracing span with `request_id` populated from the
/// outer `request_id_middleware` extension.
pub fn make_request_span<B>(req: &axum::http::Request<B>) -> tracing::Span {
    let request_id = req
        .extensions()
        .get::<RequestId>()
        .map(|id| id.0.as_str())
        .or_else(|| {
            req.headers()
                .get("x-request-id")
                .and_then(|h| h.to_str().ok())
                .filter(|id| !id.is_empty())
        })
        .unwrap_or("-");

    tracing::info_span!(
        "request",
        method = %req.method(),
        uri = %req.uri(),
        version = ?req.version(),
        request_id = %request_id,
    )
}

/// Apply `request_id_middleware` outside `TraceLayer` so the generated or
/// incoming `x-request-id` is present on the span before `TraceLayer` logs
/// the start of the request and for every log line emitted while handling it.
pub fn apply_request_tracing(router: Router) -> Router {
    router
        .layer(TraceLayer::new_for_http().make_span_with(make_request_span))
        .layer(middleware::from_fn(request_id_middleware))
}

/// Generate or extract request ID, store it in request extensions, and echo in response.
pub async fn request_id_middleware(mut req: Request, next: Next) -> Response {
    let request_id = req
        .headers()
        .get("x-request-id")
        .and_then(|h| h.to_str().ok())
        .filter(|id| is_valid_request_id(id))
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let request_id = RequestId(Arc::new(request_id));
    req.extensions_mut().insert(request_id.clone());

    let mut response = next.run(req).await;

    if let Ok(header_value) = HeaderValue::from_str(&request_id.0) {
        response.headers_mut().insert("x-request-id", header_value);
    }

    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::StatusCode;
    use axum::routing::get;
    use std::io;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;
    use tracing_subscriber::fmt;

    #[derive(Clone, Default)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    impl io::Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> fmt::MakeWriter<'a> for SharedBuf {
        type Writer = SharedBuf;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn log_has_request_id(entry: &serde_json::Value, expected_id: &str) -> bool {
        if entry["span"]["request_id"] == expected_id {
            return true;
        }
        entry["spans"]
            .as_array()
            .is_some_and(|spans| spans.iter().any(|s| s["request_id"] == expected_id))
    }

    #[tokio::test]
    async fn json_logs_carry_request_id_on_every_request_log_line() {
        let buf = SharedBuf::default();
        let subscriber = fmt()
            .json()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(buf.clone())
            .finish();
        let dispatch = tracing::Dispatch::new(subscriber);
        let _guard = tracing::dispatcher::set_default(&dispatch);

        let app = apply_request_tracing(Router::new().route(
            "/ping",
            get(|| async {
                tracing::info!("handling ping request");
                "pong"
            }),
        ));

        let req = axum::http::Request::builder()
            .uri("/ping")
            .header("x-request-id", "req-trace-test-123")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers().get("x-request-id").unwrap(),
            "req-trace-test-123"
        );

        let raw = String::from_utf8(buf.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()).unwrap();
        let entries: Vec<serde_json::Value> = raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("valid JSON log line"))
            .collect();

        assert!(
            !entries.is_empty(),
            "expected at least one JSON log line, got none"
        );
        assert!(
            entries
                .iter()
                .any(|e| e["fields"]["message"] == "handling ping request"),
            "missing handler log line in:\n{raw}"
        );
        for entry in &entries {
            assert!(
                log_has_request_id(entry, "req-trace-test-123"),
                "log line missing request_id in span: {entry}"
            );
        }
    }

    // ── middleware behaviour (#861) ────────────────────────────────────────

    /// Handler that returns the `RequestId` extension it observed.
    async fn echo_request_id(req: Request) -> String {
        match req.extensions().get::<RequestId>() {
            Some(id) => id.0.to_string(),
            None => String::new(),
        }
    }

    /// A router wrapped only in `request_id_middleware`.
    fn echo_app() -> Router {
        Router::new()
            .route("/", get(echo_request_id))
            .layer(middleware::from_fn(request_id_middleware))
    }

    /// Send one request (with `header` as `x-request-id`, if any) and return
    /// the echoed response header and the ID the handler saw.
    async fn send(header: Option<&[u8]>) -> (String, String) {
        let mut builder = axum::http::Request::builder().uri("/");
        if let Some(value) = header {
            builder = builder.header("x-request-id", HeaderValue::from_bytes(value).unwrap());
        }
        let resp = echo_app()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let echoed = resp
            .headers()
            .get("x-request-id")
            .expect("response always carries x-request-id")
            .to_str()
            .unwrap()
            .to_string();
        let body = axum::body::to_bytes(resp.into_body(), 1 << 16)
            .await
            .unwrap();
        (echoed, String::from_utf8(body.to_vec()).unwrap())
    }

    fn assert_generated_uuid(id: &str) {
        let parsed = Uuid::parse_str(id).unwrap_or_else(|_| panic!("not a UUID: {id:?}"));
        assert_eq!(parsed.get_version_num(), 4, "expected a v4 UUID: {id}");
    }

    #[tokio::test]
    async fn missing_header_gets_a_generated_uuid() {
        let (echoed, seen) = send(None).await;
        assert_generated_uuid(&echoed);
        assert_eq!(echoed, seen, "handler and response must agree");
    }

    #[tokio::test]
    async fn generated_ids_are_unique_per_request() {
        let (a, _) = send(None).await;
        let (b, _) = send(None).await;
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn valid_header_is_echoed_and_exposed_to_handlers() {
        let id = "client-req_01.trace:abc/42";
        let (echoed, seen) = send(Some(id.as_bytes())).await;
        assert_eq!(echoed, id);
        assert_eq!(seen, id);
    }

    #[tokio::test]
    async fn header_at_the_length_limit_is_accepted() {
        let id = "a".repeat(MAX_REQUEST_ID_LENGTH);
        let (echoed, _) = send(Some(id.as_bytes())).await;
        assert_eq!(echoed, id);
    }

    #[tokio::test]
    async fn over_long_header_is_replaced() {
        let id = "a".repeat(MAX_REQUEST_ID_LENGTH + 1);
        let (echoed, seen) = send(Some(id.as_bytes())).await;
        assert_generated_uuid(&echoed);
        assert_eq!(echoed, seen);
    }

    #[tokio::test]
    async fn empty_header_is_replaced() {
        let (echoed, _) = send(Some(&b""[..])).await;
        assert_generated_uuid(&echoed);
    }

    #[tokio::test]
    async fn header_with_disallowed_characters_is_replaced() {
        for bad in [
            &b"has space"[..],
            &b"tab\there"[..],
            &b"quote\"inject"[..],
            &b"semi;colon"[..],
            &b"<script>"[..],
            &b"json{\"a\":1}"[..],
        ] {
            let (echoed, seen) = send(Some(bad)).await;
            assert_generated_uuid(&echoed);
            assert_eq!(echoed, seen);
        }
    }

    #[tokio::test]
    async fn non_ascii_header_is_replaced() {
        // Valid as an opaque header value, but not valid UTF-8 text.
        let (echoed, _) = send(Some(&[0x80u8, 0xff, b'a'][..])).await;
        assert_generated_uuid(&echoed);
    }

    #[test]
    fn request_id_validation_rules() {
        assert!(is_valid_request_id("abc-123"));
        assert!(is_valid_request_id("A.b_c:d/e"));
        let at_limit = "x".repeat(MAX_REQUEST_ID_LENGTH);
        let too_long = "x".repeat(MAX_REQUEST_ID_LENGTH + 1);
        assert!(is_valid_request_id(&at_limit));
        assert!(!is_valid_request_id(&too_long));
        assert!(!is_valid_request_id(""));
        assert!(!is_valid_request_id("new\nline"));
        assert!(!is_valid_request_id("caf\u{e9}"));
        assert!(!is_valid_request_id("a b"));
    }
}
