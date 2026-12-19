//! `GET /metrics` — Prometheus text exposition for the API service.

use std::sync::atomic::Ordering;

use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;
use sqlx::PgPool;

use crate::error::ApiResult;
use crate::metrics_middleware::{escape_label_value, MetricsCollector};
use crate::state::AppState;

/// The values rendered into one exposition. Gathering these is the handler's
/// job (it owns the pool and counters); rendering is pure so the exposition
/// format can be validated in tests without a database (#865).
struct MetricsSnapshot {
    total_events: i64,
    requests: u64,
    audit_dropped: u64,
    rate_limit_backend_errors: u64,
    cache_hits: u64,
    cache_misses: u64,
    cache_evictions: u64,
    cache_size: usize,
    sse_active_streams: usize,
    sse_listener_up: u8,
    sse_receivers: usize,
    sse_lagged: u64,
}

pub async fn metrics(State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let mut conn = lumenqraph_core::db::acquire_conn(&state.pool).await?;
    let total_events: (i64,) = sqlx::query_as("SELECT count(*) FROM events")
        .fetch_one(&mut *conn)
        .await?;

    let snapshot = MetricsSnapshot {
        total_events: total_events.0,
        requests: state.http_requests.load(Ordering::Relaxed),
        audit_dropped: state.audit_dropped.load(Ordering::Relaxed),
        rate_limit_backend_errors: crate::rate_limit::backend_error_count(),
        cache_hits: state.call_cache.hits(),
        cache_misses: state.call_cache.misses(),
        cache_evictions: state.call_cache.evictions(),
        cache_size: state.call_cache.size(),
        sse_active_streams: crate::routes::stream::active_streams(),
        sse_listener_up: u8::from(state.event_fanout.listener_up()),
        sse_receivers: state.event_fanout.receivers(),
        sse_lagged: state.event_fanout.lagged_total(),
    };

    let body = render_metrics_body(&snapshot, &state.metrics, &state.pool);
    Ok(([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body))
}

/// Render the Prometheus text exposition for one scrape. Byte-for-byte the
/// format the handler has always served; extracted so tests can assert the
/// exposition parses and every family is complete (#865).
fn render_metrics_body(
    snapshot: &MetricsSnapshot,
    collector: &MetricsCollector,
    pool: &PgPool,
) -> String {
    let mut body = format!(
        "# HELP lumenqraph_api_events_stored Current number of stored events\n\
         # TYPE lumenqraph_api_events_stored gauge\n\
         lumenqraph_api_events_stored {events}\n\
         # HELP lumenqraph_api_rate_limit_backend_errors_total Redis rate-limit backend errors (each applies the configured fail mode)\n\
         # TYPE lumenqraph_api_rate_limit_backend_errors_total counter\n\
         lumenqraph_api_rate_limit_backend_errors_total {rate_limit_backend_errors}\n\
         # HELP lumenqraph_api_requests_total API requests served\n\
         # TYPE lumenqraph_api_requests_total counter\n\
         lumenqraph_api_requests_total {requests}\n\
         # HELP lumenqraph_api_audit_dropped_total Audit events dropped because the writer queue was full\n\
         # TYPE lumenqraph_api_audit_dropped_total counter\n\
         lumenqraph_api_audit_dropped_total {audit_dropped}\n\
         # HELP lumenqraph_api_call_cache_hits_total Total cache hits for /call results\n\
         # TYPE lumenqraph_api_call_cache_hits_total counter\n\
         lumenqraph_api_call_cache_hits_total {cache_hits}\n\
         # HELP lumenqraph_api_call_cache_misses_total Total cache misses for /call results\n\
         # TYPE lumenqraph_api_call_cache_misses_total counter\n\
         lumenqraph_api_call_cache_misses_total {cache_misses}\n\
         # HELP lumenqraph_api_call_cache_evictions_total Total entries evicted from /call cache\n\
         # TYPE lumenqraph_api_call_cache_evictions_total counter\n\
         lumenqraph_api_call_cache_evictions_total {cache_evictions}\n\
         # HELP lumenqraph_api_call_cache_size Current number of entries in /call cache\n\
         # TYPE lumenqraph_api_call_cache_size gauge\n\
         lumenqraph_api_call_cache_size {cache_size}\n\
         # HELP lumenqraph_api_sse_active_streams Currently open SSE streams\n\
         # TYPE lumenqraph_api_sse_active_streams gauge\n\
         lumenqraph_api_sse_active_streams {sse_active_streams}\n\
         # HELP lumenqraph_api_sse_listener_up 1 while the shared LISTEN connection is connected\n\
         # TYPE lumenqraph_api_sse_listener_up gauge\n\
         lumenqraph_api_sse_listener_up {sse_listener_up}\n\
         # HELP lumenqraph_api_sse_broadcast_receivers SSE connections subscribed to the fan-out\n\
         # TYPE lumenqraph_api_sse_broadcast_receivers gauge\n\
         lumenqraph_api_sse_broadcast_receivers {sse_receivers}\n\
         # HELP lumenqraph_api_sse_broadcast_lagged_total Events dropped by SSE subscribers that fell behind\n\
         # TYPE lumenqraph_api_sse_broadcast_lagged_total counter\n\
         lumenqraph_api_sse_broadcast_lagged_total {sse_lagged}\n",
        events = snapshot.total_events,
        requests = snapshot.requests,
        cache_hits = snapshot.cache_hits,
        cache_misses = snapshot.cache_misses,
        cache_evictions = snapshot.cache_evictions,
        cache_size = snapshot.cache_size,
        sse_active_streams = snapshot.sse_active_streams,
        sse_listener_up = snapshot.sse_listener_up,
        sse_receivers = snapshot.sse_receivers,
        sse_lagged = snapshot.sse_lagged,
        audit_dropped = snapshot.audit_dropped,
        rate_limit_backend_errors = snapshot.rate_limit_backend_errors,
    );

    body.push_str(
        "# HELP lumenqraph_http_request_duration_seconds Per-route HTTP request latency\n",
    );
    body.push_str("# TYPE lumenqraph_http_request_duration_seconds histogram\n");
    {
        let series = collector.series.read();
        for (route, by_method) in series.iter() {
            for (method, metrics) in by_method.iter() {
                let hist = metrics.latency.snapshot();
                let labels = format!(
                    "route=\"{}\",method=\"{}\"",
                    escape_label_value(route),
                    escape_label_value(method)
                );
                for (bound, cumulative) in hist.cumulative() {
                    body.push_str(&format!(
                        "lumenqraph_http_request_duration_seconds_bucket{{{labels},le=\"{bound}\"}} {cumulative}\n"
                    ));
                }
                body.push_str(&format!(
                    "lumenqraph_http_request_duration_seconds_bucket{{{labels},le=\"+Inf\"}} {}\n",
                    hist.count
                ));
                body.push_str(&format!(
                    "lumenqraph_http_request_duration_seconds_sum{{{labels}}} {}\n",
                    hist.sum_seconds
                ));
                body.push_str(&format!(
                    "lumenqraph_http_request_duration_seconds_count{{{labels}}} {}\n",
                    hist.count
                ));
            }
        }
    }

    // Exports lumenqraph_db_pool_connections, lumenqraph_db_pool_acquire_timeouts_total,
    // and lumenqraph_db_pool_acquire_duration_seconds.
    lumenqraph_core::db::render_pool_metrics(&mut body, pool);

    body
}

#[cfg(test)]
mod tests {
    //! Exposition-format tests (#865): render `/metrics` and prove a strict
    //! Prometheus parser would accept it — every `# HELP` has a matching
    //! `# TYPE`, names match `[a-zA-Z_:][a-zA-Z0-9_:]*`, and every sample
    //! line parses. A malformed line makes Prometheus reject the whole
    //! scrape, so the validator fails on the first one it cannot parse.
    use super::*;
    use axum::http::Method;
    use std::collections::{BTreeMap, BTreeSet};

    fn snapshot() -> MetricsSnapshot {
        MetricsSnapshot {
            total_events: 7,
            requests: 11,
            audit_dropped: 2,
            rate_limit_backend_errors: 3,
            cache_hits: 13,
            cache_misses: 17,
            cache_evictions: 19,
            cache_size: 23,
            sse_active_streams: 29,
            sse_listener_up: 1,
            sse_receivers: 31,
            sse_lagged: 37,
        }
    }

    fn lazy_pool() -> PgPool {
        sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://test:test@localhost:5432/test")
            .unwrap()
    }

    fn collector_with_one_request() -> MetricsCollector {
        let collector = MetricsCollector::new();
        collector.record("/health", &Method::GET, axum::http::StatusCode::OK, 0.005);
        collector
    }

    fn valid_metric_name(name: &str) -> bool {
        let mut chars = name.chars();
        match chars.next() {
            Some(c) if c.is_ascii_alphabetic() || c == '_' || c == ':' => {}
            _ => return false,
        }
        !name.is_empty()
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
    }

    /// Validate one exposition and return its metric-family names. Rejects
    /// malformed lines, invalid names, non-numeric sample values, HELP/TYPE
    /// mismatches and (outside histograms, which legitimately have no
    /// samples before the first request) families with no samples.
    fn validate_exposition(body: &str) -> Result<BTreeSet<String>, String> {
        let mut help: BTreeSet<String> = BTreeSet::new();
        let mut types: BTreeMap<String, String> = BTreeMap::new();
        let mut samples: BTreeSet<String> = BTreeSet::new();

        for (lineno, line) in body.lines().enumerate() {
            let whereabouts = format!("line {}: {line:?}", lineno + 1);
            if let Some(rest) = line.strip_prefix("# HELP ") {
                let name = rest
                    .split_once(' ')
                    .map(|(name, _)| name)
                    .ok_or_else(|| format!("HELP without text at {whereabouts}"))?;
                if !valid_metric_name(name) {
                    return Err(format!("invalid metric name {name:?} at {whereabouts}"));
                }
                if !help.insert(name.to_string()) {
                    return Err(format!("duplicate HELP for {name} at {whereabouts}"));
                }
            } else if let Some(rest) = line.strip_prefix("# TYPE ") {
                let (name, ty) = rest
                    .split_once(' ')
                    .ok_or_else(|| format!("TYPE without a type at {whereabouts}"))?;
                if !valid_metric_name(name) {
                    return Err(format!("invalid metric name {name:?} at {whereabouts}"));
                }
                if !matches!(ty, "counter" | "gauge" | "histogram" | "summary" | "untyped") {
                    return Err(format!("unknown TYPE {ty:?} at {whereabouts}"));
                }
                if types.insert(name.to_string(), ty.to_string()).is_some() {
                    return Err(format!("duplicate TYPE for {name} at {whereabouts}"));
                }
            } else if line.starts_with('#') {
                return Err(format!("unexpected comment at {whereabouts}"));
            } else if line.is_empty() {
                return Err(format!("empty line at {whereabouts}"));
            } else {
                let sample_name = line.split(['{', ' ']).next().unwrap_or("");
                if !valid_metric_name(sample_name) {
                    return Err(format!(
                        "invalid sample name {sample_name:?} at {whereabouts}"
                    ));
                }
                if line.contains('{') && !line.split(' ').next().unwrap_or("").ends_with('}') {
                    return Err(format!("unterminated labels at {whereabouts}"));
                }
                let value = line
                    .rsplit_once(' ')
                    .map(|(_, value)| value)
                    .ok_or_else(|| format!("sample without a value at {whereabouts}"))?;
                if value.parse::<f64>().is_err() {
                    return Err(format!(
                        "sample value {value:?} is not numeric at {whereabouts}"
                    ));
                }
                samples.insert(sample_name.to_string());
            }
        }

        for name in &help {
            let ty = types
                .get(name)
                .ok_or_else(|| format!("{name} has HELP but no TYPE"))?;
            let has_sample = samples.contains(name)
                || (ty == "histogram"
                    && samples.iter().any(|s| s.starts_with(&format!("{name}_"))));
            if !has_sample && ty != "histogram" {
                return Err(format!("{name} has HELP/TYPE but no samples"));
            }
        }
        for name in types.keys() {
            if !help.contains(name) {
                return Err(format!("{name} has TYPE but no HELP"));
            }
        }
        Ok(help)
    }

    /// The checked-in family list: adding, removing or renaming a metric
    /// fails here until this list is updated deliberately.
    fn expected_families() -> BTreeSet<String> {
        [
            "lumenqraph_api_events_stored",
            "lumenqraph_api_rate_limit_backend_errors_total",
            "lumenqraph_api_requests_total",
            "lumenqraph_api_audit_dropped_total",
            "lumenqraph_api_call_cache_hits_total",
            "lumenqraph_api_call_cache_misses_total",
            "lumenqraph_api_call_cache_evictions_total",
            "lumenqraph_api_call_cache_size",
            "lumenqraph_api_sse_active_streams",
            "lumenqraph_api_sse_listener_up",
            "lumenqraph_api_sse_broadcast_receivers",
            "lumenqraph_api_sse_broadcast_lagged_total",
            "lumenqraph_http_request_duration_seconds",
            "lumenqraph_db_pool_connections",
            "lumenqraph_db_pool_acquire_timeouts_total",
            "lumenqraph_db_pool_acquire_duration_seconds",
        ]
        .into_iter()
        .map(str::to_string)
        .collect()
    }

    #[test]
    fn exposition_is_well_formed_complete_and_matches_snapshot() {
        let body = render_metrics_body(&snapshot(), &collector_with_one_request(), &lazy_pool());

        let families = validate_exposition(&body).expect("exposition must parse");
        assert_eq!(families, expected_families());

        // The scrape-time values land on their sample lines verbatim.
        for line in [
            "lumenqraph_api_events_stored 7\n",
            "lumenqraph_api_requests_total 11\n",
            "lumenqraph_api_audit_dropped_total 2\n",
            "lumenqraph_api_rate_limit_backend_errors_total 3\n",
            "lumenqraph_api_call_cache_hits_total 13\n",
            "lumenqraph_api_call_cache_misses_total 17\n",
            "lumenqraph_api_call_cache_evictions_total 19\n",
            "lumenqraph_api_call_cache_size 23\n",
            "lumenqraph_api_sse_active_streams 29\n",
            "lumenqraph_api_sse_listener_up 1\n",
            "lumenqraph_api_sse_broadcast_receivers 31\n",
            "lumenqraph_api_sse_broadcast_lagged_total 37\n",
        ] {
            assert!(body.contains(line), "missing sample {line:?}");
        }

        // With a recorded request the histogram carries bucket/+Inf/sum/count.
        assert!(body.contains(
            "lumenqraph_http_request_duration_seconds_bucket{route=\"/health\",method=\"GET\",le=\"+Inf\"} 1\n"
        ));
        assert!(body.contains(
            "lumenqraph_http_request_duration_seconds_sum{route=\"/health\",method=\"GET\"}"
        ));
        assert!(body.contains(
            "lumenqraph_http_request_duration_seconds_count{route=\"/health\",method=\"GET\"} 1\n"
        ));
    }

    #[test]
    fn exposition_without_any_request_traffic_still_parses() {
        // Before the first request the histogram family has HELP/TYPE and
        // no series yet; Prometheus accepts that scrape.
        let body = render_metrics_body(&snapshot(), &MetricsCollector::new(), &lazy_pool());
        assert_eq!(
            validate_exposition(&body).expect("empty-scrape exposition parses"),
            expected_families()
        );
    }

    #[test]
    fn validator_rejects_a_lost_type_line() {
        let body = render_metrics_body(&snapshot(), &collector_with_one_request(), &lazy_pool());
        let broken: String = body
            .lines()
            .filter(|line| *line != "# TYPE lumenqraph_api_events_stored gauge")
            .collect::<Vec<_>>()
            .join("\n");
        let err = validate_exposition(&broken).unwrap_err();
        assert!(err.contains("no TYPE"), "{err}");
    }

    #[test]
    fn validator_rejects_malformed_sample_lines() {
        let body = render_metrics_body(&snapshot(), &collector_with_one_request(), &lazy_pool());

        let bad_value = body.replace("lumenqraph_api_events_stored 7", "lumenqraph_api_events_stored seven");
        let err = validate_exposition(&bad_value).unwrap_err();
        assert!(err.contains("not numeric"), "{err}");

        let bad_name = body.replace("lumenqraph_api_events_stored 7", "9lumenqraph_events 7");
        let err = validate_exposition(&bad_name).unwrap_err();
        assert!(err.contains("invalid sample name"), "{err}");
    }

    #[test]
    fn label_values_are_escaped_in_the_exposition() {
        let collector = MetricsCollector::new();
        collector.record(
            "/x\"y\\z",
            &Method::GET,
            axum::http::StatusCode::OK,
            0.001,
        );
        let body = render_metrics_body(&snapshot(), &collector, &lazy_pool());
        assert!(
            body.contains("route=\"/x\\\"y\\\\z\""),
            "route label must be escaped: {body}"
        );
        validate_exposition(&body).expect("escaped exposition still parses");
    }
}
