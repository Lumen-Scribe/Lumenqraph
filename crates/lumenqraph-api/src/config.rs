//! API-service configuration (#441).
//!
//! Every setting is read from the environment exactly once, at startup, and
//! stored in `AppState`. Invalid values are a hard startup error naming the
//! variable — `ANON_RATE_LIMIT_PER_MIN=6O` must not silently become `60`. No
//! handler or middleware calls `std::env::var` at request time.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use anyhow::Context;
pub use lumenqraph_core::db::DbConfig;

use crate::rate_limit::RateLimitSettings;

/// GraphQL schema limits.
#[derive(Debug, Clone)]
pub struct GraphqlConfig {
    pub max_depth: usize,
    pub max_complexity: usize,
    /// Enables schema introspection and the GraphiQL IDE at `GET /graphql`.
    pub introspection_enabled: bool,
}

/// Sibling-instance proxy settings (see `routes::proxy`, #442).
#[derive(Debug, Clone)]
pub struct ProxyConfig {
    /// TCP connect timeout to a mounted upstream.
    pub connect_timeout_secs: u64,
    /// Total per-request timeout (connect + headers + body). A hung upstream
    /// yields `504` once this elapses.
    pub timeout_secs: u64,
    /// Max idle pooled connections kept per upstream host.
    pub pool_max_idle_per_host: usize,
    /// Max upstream response body size; larger responses yield `502`.
    pub max_response_bytes: usize,
    /// Per-client-IP requests/min across all mounted routes. `0` disables.
    pub rate_limit_per_min: i32,
}

impl ProxyConfig {
    pub fn connect_timeout(&self) -> Duration {
        Duration::from_secs(self.connect_timeout_secs)
    }

    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs)
    }
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            connect_timeout_secs: 5,
            timeout_secs: 30,
            pool_max_idle_per_host: 32,
            max_response_bytes: 10 * 1024 * 1024,
            rate_limit_per_min: 600,
        }
    }
}

#[derive(Clone)]
pub struct ApiConfig {
    pub database_url: String,
    pub db: DbConfig,
    pub bind_addr: String,
    pub rpc_url: String,
    pub rpc_urls: Vec<String>,
    pub rpc_headers: reqwest::header::HeaderMap,
    pub rpc_timeout_secs: u64,
    pub request_timeout_secs: u64,
    pub shutdown_timeout_secs: u64,
    pub max_body_bytes: u64,
    pub cors_allowed_origins: String,
    pub explorer_dir: String,

    pub require_auth: bool,
    pub anon_rate_limit: i32,
    /// Backend, Redis URL and failure mode for every limiter (#554).
    pub rate_limit: RateLimitSettings,
    pub rpc_require_auth: bool,
    pub rpc_anon_rate_limit: i32,
    pub metrics_require_auth: bool,
    pub max_concurrent_per_ip: usize,

    pub call_cache_max_entries: usize,
    pub call_cache_ttl_secs: u64,
    pub read_max_request_size: usize,
    pub read_max_args_size: usize,

    pub readyz_lag_threshold: i64,
    pub readyz_max_age_secs: i64,
    pub health_max_lag_ledgers: i64,
    pub health_max_stale_secs: i64,
    /// Require a fresh indexer for `/readyz` (default off, so an indexer stall
    /// does not take every API replica out of rotation; #579).
    pub readyz_require_fresh_index: bool,

    /// API key lookup cache (`key_cache.rs`): entry capacity, positive-entry
    /// TTL and negative-entry TTL. Lower the TTL for faster revocation.
    pub api_key_cache_capacity: usize,
    pub api_key_cache_ttl_secs: u64,
    pub api_key_cache_neg_ttl_secs: u64,

    pub graphql: GraphqlConfig,

    /// Required `pgp_sym_encrypt` key for webhook secrets. Read and validated
    /// once at startup; handlers never consult the environment directly.
    pub webhook_encryption_key: String,
    /// Retention for delivered/failed webhook deliveries. `0` disables pruning.
    pub webhook_delivery_retention_days: i64,
    /// Bearer credential for the admin API (`ADMIN_TOKEN`). `None` disables it.
    pub admin_token: Option<String>,

    /// Sibling instances mounted under a path prefix (`INSTANCE_MOUNTS`).
    pub mounts: Vec<(String, String)>,
    pub proxy: ProxyConfig,
}

impl ApiConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Pure configuration parser: every value comes from `lookup`, so tests can
    /// supply a map instead of mutating the process environment (#995).
    pub fn from_lookup<F>(lookup: F) -> anyhow::Result<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        // MAX_REQUEST_BODY_BYTES is the canonical name (#212); API_MAX_BODY_BYTES
        // is kept as a fallback alias for backward compatibility.
        let max_body_bytes = if is_set(&lookup, "MAX_REQUEST_BODY_BYTES") {
            env_parse(&lookup, "MAX_REQUEST_BODY_BYTES", 65536u64)?
        } else {
            env_parse(&lookup, "API_MAX_BODY_BYTES", 65536u64)?
        };

        let webhook_encryption_key =
            webhook_encryption_key_from_value(lookup("WEBHOOK_ENCRYPTION_KEY"))?;

        // Reject bad origins at startup, naming the entry, rather than letting
        // CORS silently never match a browser's Origin header (#581).
        let cors_allowed_origins = env_string(&lookup, "CORS_ALLOWED_ORIGINS", "");
        parse_cors_origins(&cors_allowed_origins)?;

        let rpc_url_env = lookup("RPC_URL");
        let rpc_urls = crate::rpc::parse_rpc_urls(rpc_url_env.as_deref());
        if rpc_urls.is_empty() {
            return Err(anyhow::anyhow!(
                "at least one RPC endpoint is required: set RPC_URL or RPC_URLS"
            ));
        }
        let rpc_url = rpc_urls[0].clone();
        let rpc_headers =
            crate::rpc::parse_rpc_headers(&lookup("RPC_HEADERS").unwrap_or_default())?;

        let proxy_defaults = ProxyConfig::default();

        Ok(Self {
            database_url: lookup("DATABASE_URL").context("missing DATABASE_URL")?,
            db: DbConfig {
                max_connections: env_range(&lookup, "DATABASE_MAX_CONNECTIONS", 10, 1, 10_000)?,
                min_connections: env_range(&lookup, "DATABASE_MIN_CONNECTIONS", 1, 0, 10_000)?,
                acquire_timeout_secs: env_range(
                    &lookup,
                    "DATABASE_ACQUIRE_TIMEOUT_SECS",
                    30,
                    1,
                    86_400,
                )?,
                idle_timeout_secs: env_range(
                    &lookup,
                    "DATABASE_IDLE_TIMEOUT_SECS",
                    600,
                    1,
                    86_400,
                )?,
                connect_retries: env_range(&lookup, "DATABASE_CONNECT_RETRIES", 30, 0, 10_000)?,
            },
            bind_addr: env_string(&lookup, "API_BIND_ADDR", "0.0.0.0:8080"),
            rpc_url: rpc_url.clone(),
            rpc_urls,
            rpc_headers,
            rpc_timeout_secs: env_range(&lookup, "RPC_TIMEOUT_SECS", 30, 1, 3_600)?,
            request_timeout_secs: env_range(&lookup, "API_REQUEST_TIMEOUT_SECS", 60, 1, 3_600)?,
            shutdown_timeout_secs: env_range(
                &lookup,
                "API_SHUTDOWN_TIMEOUT_SECS",
                30,
                1,
                3_600,
            )?,
            max_body_bytes,
            cors_allowed_origins,
            explorer_dir: env_string(&lookup, "EXPLORER_DIR", "explorer"),

            require_auth: env_bool(&lookup, "REQUIRE_API_KEY", false)?,
            anon_rate_limit: env_range(&lookup, "ANON_RATE_LIMIT_PER_MIN", 60, 0, 1_000_000)?,
            rate_limit: RateLimitSettings::parse(
                &env_string(&lookup, "RATE_LIMIT_BACKEND", "memory"),
                lookup("REDIS_URL").as_deref(),
                &env_string(&lookup, "RATE_LIMIT_FAIL_MODE", "open"),
            )?,
            rpc_require_auth: env_bool(&lookup, "RPC_REQUIRE_API_KEY", false)?,
            rpc_anon_rate_limit: env_range(
                &lookup,
                "RPC_ROUTE_RATE_LIMIT_PER_MIN",
                10,
                0,
                1_000_000,
            )?,
            metrics_require_auth: env_bool(&lookup, "METRICS_REQUIRE_API_KEY", false)?,
            max_concurrent_per_ip: env_range(&lookup, "MAX_CONCURRENT_PER_IP", 100, 1, 100_000)?,

            call_cache_max_entries: env_range(
                &lookup,
                "CALL_CACHE_MAX_ENTRIES",
                1000,
                1,
                10_000_000,
            )?,
            call_cache_ttl_secs: env_range(&lookup, "CALL_CACHE_TTL_SECS", 5, 1, 86_400)?,
            read_max_request_size: env_range(
                &lookup,
                "READ_MAX_REQUEST_SIZE",
                256 * 1024,
                1,
                64 * 1024 * 1024,
            )?,
            read_max_args_size: env_range(
                &lookup,
                "READ_MAX_ARGS_SIZE",
                128 * 1024,
                1,
                64 * 1024 * 1024,
            )?,

            readyz_lag_threshold: env_range(&lookup, "READYZ_LAG_THRESHOLD", 100, 0, 10_000_000)?,
            readyz_max_age_secs: env_range(&lookup, "READYZ_MAX_AGE_SECS", 120, 1, 86_400)?,
            health_max_lag_ledgers: env_range(
                &lookup,
                "HEALTH_MAX_LAG_LEDGERS",
                100,
                0,
                10_000_000,
            )?,
            health_max_stale_secs: env_range(&lookup, "HEALTH_MAX_STALE_SECS", 120, 1, 86_400)?,
            readyz_require_fresh_index: env_bool(&lookup, "READYZ_REQUIRE_FRESH_INDEX", false)?,

            api_key_cache_capacity: env_range(
                &lookup,
                "API_KEY_CACHE_CAPACITY",
                2000,
                1,
                10_000_000,
            )?,
            api_key_cache_ttl_secs: env_range(&lookup, "API_KEY_CACHE_TTL_SECS", 30, 1, 86_400)?,
            api_key_cache_neg_ttl_secs: env_range(
                &lookup,
                "API_KEY_CACHE_NEG_TTL_SECS",
                5,
                1,
                86_400,
            )?,

            graphql: GraphqlConfig {
                max_depth: env_range(&lookup, "GRAPHQL_MAX_DEPTH", 12, 1, 100)?,
                max_complexity: env_range(&lookup, "GRAPHQL_MAX_COMPLEXITY", 1000, 1, 1_000_000)?,
                introspection_enabled: env_bool(&lookup, "GRAPHQL_INTROSPECTION_ENABLED", false)?,
            },

            webhook_encryption_key,
            webhook_delivery_retention_days: env_range(
                &lookup,
                "WEBHOOK_DELIVERY_RETENTION_DAYS",
                14i64,
                0,
                3_650,
            )?,
            admin_token: lookup("ADMIN_TOKEN").filter(|t| !t.is_empty()),

            mounts: crate::routes::proxy::parse_mounts(&env_string(&lookup, "INSTANCE_MOUNTS", "")),
            proxy: ProxyConfig {
                connect_timeout_secs: env_range(
                    &lookup,
                    "PROXY_CONNECT_TIMEOUT_SECS",
                    proxy_defaults.connect_timeout_secs,
                    1,
                    3_600,
                )?,
                timeout_secs: env_range(
                    &lookup,
                    "PROXY_TIMEOUT_SECS",
                    proxy_defaults.timeout_secs,
                    1,
                    3_600,
                )?,
                pool_max_idle_per_host: env_range(
                    &lookup,
                    "PROXY_POOL_MAX_IDLE_PER_HOST",
                    proxy_defaults.pool_max_idle_per_host,
                    1,
                    10_000,
                )?,
                max_response_bytes: env_range(
                    &lookup,
                    "PROXY_MAX_RESPONSE_BYTES",
                    proxy_defaults.max_response_bytes,
                    1,
                    1024 * 1024 * 1024,
                )?,
                rate_limit_per_min: env_range(
                    &lookup,
                    "PROXY_RATE_LIMIT_PER_MIN",
                    proxy_defaults.rate_limit_per_min,
                    0,
                    1_000_000,
                )?,
            },
        })
    }
}

/// Read and validate `WEBHOOK_ENCRYPTION_KEY` (#644). The API must never
/// silently encrypt webhook secrets with a built-in fallback key, so a missing,
/// empty, placeholder or weak value is a startup error naming the variable. The
/// rules are shared with the webhooks service in `lumenqraph_core::crypto`.
fn webhook_encryption_key_from_value(value: Option<String>) -> anyhow::Result<String> {
    let key = value.ok_or_else(|| {
        anyhow::anyhow!(
            "WEBHOOK_ENCRYPTION_KEY is required; generate a strong value with `openssl rand -hex 32`"
        )
    })?;
    if key.trim().is_empty() {
        anyhow::bail!(
            "WEBHOOK_ENCRYPTION_KEY must not be empty; generate a strong value with `openssl rand -hex 32`"
        );
    }
    lumenqraph_core::crypto::validate_webhook_encryption_key(&key)
        .map_err(|e| anyhow::anyhow!("WEBHOOK_ENCRYPTION_KEY is invalid: {e}"))?;
    Ok(key)
}

#[cfg(test)]
impl ApiConfig {
    /// Built-in defaults with no environment lookups, for tests that need an
    /// `AppState`.
    pub fn test_default() -> Self {
        Self {
            database_url: String::new(),
            db: DbConfig {
                max_connections: 2,
                min_connections: 1,
                acquire_timeout_secs: 30,
                idle_timeout_secs: 600,
                connect_retries: 0,
            },
            bind_addr: "127.0.0.1:0".into(),
            rpc_url: "http://127.0.0.1:26657".into(),
            rpc_urls: vec!["http://127.0.0.1:26657".into()],
            rpc_headers: reqwest::header::HeaderMap::new(),
            rpc_timeout_secs: 30,
            request_timeout_secs: 60,
            shutdown_timeout_secs: 30,
            max_body_bytes: 65536,
            cors_allowed_origins: String::new(),
            explorer_dir: "explorer".into(),
            require_auth: false,
            anon_rate_limit: 60,
            rate_limit: RateLimitSettings::default(),
            rpc_require_auth: false,
            rpc_anon_rate_limit: 10,
            metrics_require_auth: false,
            max_concurrent_per_ip: 100,
            call_cache_max_entries: 100,
            call_cache_ttl_secs: 5,
            read_max_request_size: 256 * 1024,
            read_max_args_size: 128 * 1024,
            readyz_lag_threshold: 100,
            readyz_max_age_secs: 120,
            health_max_lag_ledgers: 100,
            health_max_stale_secs: 120,
            readyz_require_fresh_index: false,
            api_key_cache_capacity: 2000,
            api_key_cache_ttl_secs: 30,
            api_key_cache_neg_ttl_secs: 5,
            graphql: GraphqlConfig {
                max_depth: 12,
                max_complexity: 1000,
                introspection_enabled: false,
            },

            // Test-only value; production config always reads a required key
            // from the environment.
            admin_token: None,
            webhook_encryption_key: "test-only-webhook-key".into(),
            webhook_delivery_retention_days: 14,

            mounts: Vec::new(),
            proxy: ProxyConfig::default(),
        }
    }
}

/// Redacted view for the startup "effective configuration" log line: the
/// database password, any credentials embedded in the RPC URL, and the webhook
/// encryption key never reach the logs.
impl fmt::Debug for ApiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Exhaustive destructuring (no `..`): adding a field to `ApiConfig`
        // breaks compilation here until it is emitted in the startup log.
        let ApiConfig {
            database_url,
            db,
            bind_addr,
            rpc_url,
            rpc_urls,
            rpc_headers,
            rpc_timeout_secs,
            request_timeout_secs,
            shutdown_timeout_secs,
            max_body_bytes,
            cors_allowed_origins,
            explorer_dir,
            require_auth,
            anon_rate_limit,
            rate_limit,
            rpc_require_auth,
            rpc_anon_rate_limit,
            metrics_require_auth,
            max_concurrent_per_ip,
            call_cache_max_entries,
            call_cache_ttl_secs,
            read_max_request_size,
            read_max_args_size,
            readyz_lag_threshold,
            readyz_max_age_secs,
            health_max_lag_ledgers,
            health_max_stale_secs,
            readyz_require_fresh_index,
            api_key_cache_capacity,
            api_key_cache_ttl_secs,
            api_key_cache_neg_ttl_secs,
            graphql,
            webhook_encryption_key,
            webhook_delivery_retention_days,
            admin_token,
            mounts,
            proxy,
        } = self;

        f.debug_struct("ApiConfig")
            .field("database_url", &redact_url(database_url))
            .field("db", db)
            .field("bind_addr", bind_addr)
            .field("rpc_url", &redact_url(rpc_url))
            .field("rpc_urls", &rpc_urls.iter().map(|url| redact_url(url)).collect::<Vec<_>>())
            .field("rpc_headers", &rpc_headers.keys().collect::<Vec<_>>())
            .field("rpc_timeout_secs", rpc_timeout_secs)
            .field("request_timeout_secs", request_timeout_secs)
            .field("shutdown_timeout_secs", shutdown_timeout_secs)
            .field("max_body_bytes", max_body_bytes)
            .field("cors_allowed_origins", cors_allowed_origins)
            .field("explorer_dir", explorer_dir)
            .field("require_auth", require_auth)
            .field("anon_rate_limit", anon_rate_limit)
            .field("rate_limit_backend", &rate_limit.backend)
            .field("rate_limit_fail_mode", &rate_limit.fail_mode)
            .field("rpc_require_auth", rpc_require_auth)
            .field("rpc_anon_rate_limit", rpc_anon_rate_limit)
            .field("metrics_require_auth", metrics_require_auth)
            .field("max_concurrent_per_ip", max_concurrent_per_ip)
            .field("call_cache_max_entries", call_cache_max_entries)
            .field("call_cache_ttl_secs", call_cache_ttl_secs)
            .field("read_max_request_size", read_max_request_size)
            .field("read_max_args_size", read_max_args_size)
            .field("readyz_lag_threshold", readyz_lag_threshold)
            .field("readyz_max_age_secs", readyz_max_age_secs)
            .field("health_max_lag_ledgers", health_max_lag_ledgers)
            .field("health_max_stale_secs", health_max_stale_secs)
            .field("readyz_require_fresh_index", readyz_require_fresh_index)
            .field("api_key_cache_capacity", api_key_cache_capacity)
            .field("api_key_cache_ttl_secs", api_key_cache_ttl_secs)
            .field("api_key_cache_neg_ttl_secs", api_key_cache_neg_ttl_secs)
            .field("graphql", graphql)
            .field("webhook_encryption_key", &"[REDACTED]")
            .field(
                "webhook_delivery_retention_days",
                webhook_delivery_retention_days,
            )
            .field("admin_token", &admin_token.as_ref().map(|_| "[REDACTED]"))
            .field("mounts", mounts)
            .field("proxy", proxy)
            .finish()
    }
}

/// Mask the password in `scheme://user:pass@host/...`.
fn redact_url(url: &str) -> String {
    lumenqraph_core::redact_url(url)
}
/*
    if let Some(scheme_end) = url.find("://") {
        let after_scheme = &url[scheme_end + 3..];
        if let Some(at_idx) = after_scheme.find('@') {
            let user_pass = &after_scheme[..at_idx];
            let rest = &after_scheme[at_idx..];
            let user = user_pass.split(':').next().unwrap_or("");
            return format!("{}://{}:[REDACTED]{}", &url[..scheme_end], user, rest);
        }
    }
    url.to_string()
}

*/
fn is_set<F: Fn(&str) -> Option<String>>(lookup: &F, key: &str) -> bool {
    lookup(key)
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

fn env_string<F: Fn(&str) -> Option<String>>(lookup: &F, key: &str, default: &str) -> String {
    lookup(key)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// Parse `key`, or return `default` when unset/empty. A present but
/// unparseable value is an error naming the variable.
fn env_parse<F, T>(lookup: &F, key: &str, default: T) -> anyhow::Result<T>
where
    F: Fn(&str) -> Option<String>,
    T: FromStr,
    T::Err: fmt::Display,
{
    match lookup(key) {
        Some(v) if !v.trim().is_empty() => v
            .trim()
            .parse()
            .map_err(|e| anyhow::anyhow!("invalid {key}={v:?}: {e}")),
        _ => Ok(default),
    }
}

/// Parse `CORS_ALLOWED_ORIGINS` into the exact origins browsers send
/// (`scheme://host[:port]`). An empty value or `*` yields an empty list; the
/// caller decides what those mean. Any other entry must be a bare origin: no
/// wildcards, path, query, credentials or trailing slash.
pub fn parse_cors_origins(raw: &str) -> anyhow::Result<Vec<String>> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "*" {
        return Ok(Vec::new());
    }
    raw.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(parse_cors_origin)
        .collect()
}

fn parse_cors_origin(entry: &str) -> anyhow::Result<String> {
    let invalid =
        |why: &str| anyhow::anyhow!("invalid CORS_ALLOWED_ORIGINS entry {entry:?}: {why}");
    if entry.contains('*') {
        return Err(invalid(
            "wildcards are not supported; list each origin explicitly",
        ));
    }
    let url = url::Url::parse(entry)
        .map_err(|_| invalid("not an absolute URL (expected https://host)"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("scheme must be http or https"));
    }
    if url.host_str().is_none() {
        return Err(invalid("missing host"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("credentials are not allowed"));
    }
    if url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || entry.ends_with('/')
    {
        return Err(invalid(
            "must be an origin only: scheme://host[:port], with no path or trailing slash",
        ));
    }
    Ok(url.origin().ascii_serialization())
}

/// Like `env_parse`, but rejects zero (used for sizes that must be non-empty).
#[allow(dead_code)]
fn env_positive<F: Fn(&str) -> Option<String>>(
    lookup: &F,
    key: &str,
    default: usize,
) -> anyhow::Result<usize> {
    let value: usize = env_parse(lookup, key, default)?;
    anyhow::ensure!(value > 0, "invalid {key}=0: must be at least 1");
    Ok(value)
}

/// Parse `key` as a number in the inclusive range `[min, max]`, or return
/// `default` when unset/empty. Out-of-range values are a startup error naming
/// the variable and the accepted range (#881).
fn env_range<F, T>(lookup: &F, key: &str, default: T, min: T, max: T) -> anyhow::Result<T>
where
    F: Fn(&str) -> Option<String>,
    T: FromStr + PartialOrd + fmt::Display + Copy,
    T::Err: fmt::Display,
{
    let value: T = env_parse(lookup, key, default)?;
    if value < min || value > max {
        anyhow::bail!(
            "invalid {key}={value}: must be between {min} and {max} (inclusive)"
        );
    }
    Ok(value)
}

/// Parse a boolean `key`, or return `default` when unset/empty. Anything other
/// than `1/true/yes/on` or `0/false/no/off` (case-insensitive) is an error.
fn env_bool<F: Fn(&str) -> Option<String>>(
    lookup: &F,
    key: &str,
    default: bool,
) -> anyhow::Result<bool> {
    match lookup(key) {
        Some(v) if !v.trim().is_empty() => parse_bool(&v)
            .ok_or_else(|| anyhow::anyhow!("invalid {key}={v:?}: expected true/false")),
        _ => Ok(default),
    }
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// Build a lookup closure over an in-memory map, so tests never touch the
    /// process environment (#995).
    fn lookup_from(
        entries: &[(&str, &str)],
    ) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |key: &str| map.get(key).cloned()
    }

    #[test]
    fn webhook_encryption_key_rejects_missing_empty_placeholder_and_weak_values() {
        for value in [
            None,
            Some(String::new()),
            Some(" \t\n".to_string()),
            Some("GENERATE_ME_WITH_openssl_rand_hex_32".to_string()),
            Some("secret".to_string()),
        ] {
            let err = webhook_encryption_key_from_value(value.clone())
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("WEBHOOK_ENCRYPTION_KEY"),
                "{value:?} should be rejected naming the variable: {err}"
            );
        }
    }

    #[test]
    fn webhook_encryption_key_accepts_a_generated_key_unchanged() {
        let key = "9f3a6c1e0b7d4a2f8e5c91b3d6a04f7e2c8b5d1a9e6f3c0b7a4d2e8f1c5b9a36";
        assert_eq!(
            webhook_encryption_key_from_value(Some(key.to_string())).unwrap(),
            key
        );
    }

    #[test]
    fn parse_bool_accepts_common_spellings() {
        for v in ["1", "true", "TRUE", "yes", "on", " True "] {
            assert_eq!(parse_bool(v), Some(true), "{v:?}");
        }
        for v in ["0", "false", "no", "OFF"] {
            assert_eq!(parse_bool(v), Some(false), "{v:?}");
        }
        for v in ["ture", "2", "enabled"] {
            assert_eq!(parse_bool(v), None, "{v:?}");
        }
    }

    #[test]
    fn env_parse_rejects_garbage_and_names_the_variable() {
        let key = "LUMENQRAPH_TEST_CONFIG_PARSE";
        let lookup = lookup_from(&[(key, "6O")]);
        let err = env_parse::<_, i32>(&lookup, key, 60).unwrap_err().to_string();
        assert!(err.contains(key), "error should name the variable: {err}");
    }

    #[test]
    fn env_parse_uses_default_when_unset() {
        let key = "LUMENQRAPH_TEST_CONFIG_UNSET";
        let lookup = lookup_from(&[]);
        assert_eq!(env_parse::<_, u64>(&lookup, key, 42).unwrap(), 42);
    }

    #[test]
    fn env_range_rejects_out_of_range_values_naming_variable_and_range() {
        // (key, min, max, invalid values)
        let cases: &[(&str, i64, i64, &[&str])] = &[
            ("RPC_TIMEOUT_SECS", 1, 3_600, &["0", "-1", "999999999"]),
            ("API_REQUEST_TIMEOUT_SECS", 1, 3_600, &["0", "-5", "999999999"]),
            ("API_SHUTDOWN_TIMEOUT_SECS", 1, 3_600, &["0", "-1", "999999999"]),
            ("MAX_CONCURRENT_PER_IP", 1, 100_000, &["0", "-1", "999999999"]),
            ("CALL_CACHE_MAX_ENTRIES", 1, 10_000_000, &["0", "-1", "999999999"]),
            ("CALL_CACHE_TTL_SECS", 1, 86_400, &["0", "-1", "999999999"]),
            ("READYZ_LAG_THRESHOLD", 0, 10_000_000, &["-1", "999999999"]),
            ("READYZ_MAX_AGE_SECS", 1, 86_400, &["0", "-1", "999999999"]),
            ("HEALTH_MAX_LAG_LEDGERS", 0, 10_000_000, &["-1", "999999999"]),
            ("HEALTH_MAX_STALE_SECS", 1, 86_400, &["0", "-1", "999999999"]),
            ("DATABASE_MAX_CONNECTIONS", 1, 10_000, &["0", "-1", "999999999"]),
            ("DATABASE_MIN_CONNECTIONS", 0, 10_000, &["-1", "999999999"]),
            ("DATABASE_ACQUIRE_TIMEOUT_SECS", 1, 86_400, &["0", "-1", "999999999"]),
            ("DATABASE_IDLE_TIMEOUT_SECS", 1, 86_400, &["0", "-1", "999999999"]),
            ("DATABASE_CONNECT_RETRIES", 0, 10_000, &["-1", "999999999"]),
            ("PROXY_CONNECT_TIMEOUT_SECS", 1, 3_600, &["0", "-1", "999999999"]),
            ("PROXY_TIMEOUT_SECS", 1, 3_600, &["0", "-1", "999999999"]),
            ("PROXY_POOL_MAX_IDLE_PER_HOST", 1, 10_000, &["0", "-1", "999999999"]),
            ("PROXY_MAX_RESPONSE_BYTES", 1, 1024 * 1024 * 1024, &["0", "-1", "999999999999"]),
            ("API_KEY_CACHE_CAPACITY", 1, 10_000_000, &["0", "-1", "999999999"]),
            ("API_KEY_CACHE_TTL_SECS", 1, 86_400, &["0", "-1", "999999999"]),
            ("API_KEY_CACHE_NEG_TTL_SECS", 1, 86_400, &["0", "-1", "999999999"]),
        ];

        for (key, min, max, invalid_values) in cases {
            for raw in *invalid_values {
                let lookup = lookup_from(&[(key, raw)]);
                let err = env_range::<_, i64>(&lookup, key, *min, *min, *max)
                    .unwrap_err()
                    .to_string();
                assert!(
                    err.contains(key),
                    "{key}={raw}: error should name the variable: {err}"
                );
                assert!(
                    err.contains(&min.to_string()) && err.contains(&max.to_string()),
                    "{key}={raw}: error should state the range [{min}, {max}]: {err}"
                );
            }
        }
    }

    #[test]
    fn env_range_accepts_bounds_and_default() {
        let key = "LUMENQRAPH_TEST_CONFIG_RANGE";
        let unset = lookup_from(&[]);
        assert_eq!(env_range::<_, i64>(&unset, key, 5, 1, 10).unwrap(), 5);

        let at_min = lookup_from(&[(key, "1")]);
        assert_eq!(env_range::<_, i64>(&at_min, key, 5, 1, 10).unwrap(), 1);
        let at_max = lookup_from(&[(key, "10")]);
        assert_eq!(env_range::<_, i64>(&at_max, key, 5, 1, 10).unwrap(), 10);
    }

    #[test]
    fn debug_output_redacts_secrets() {
        assert_eq!(
            redact_url("postgres://user:hunter2@db:5432/x"),
            "postgres://db:5432"
        );
        assert_eq!(redact_url("https://rpc.example"), "https://rpc.example");

        let mut config = ApiConfig::test_default();
        config.webhook_encryption_key = "super-secret-webhook-key".into();
        let debug = format!("{config:?}");
        assert!(debug.contains("[REDACTED]"));
        assert!(!debug.contains("super-secret-webhook-key"));
    }

    #[test]
    fn debug_output_contains_every_field_and_redacts_secrets() {
        let mut config = ApiConfig::test_default();
        config.database_url = "postgres://user:hunter2@db:5432/x".into();
        config.rpc_url = "https://user:rpcpass@rpc.example".into();
        config.webhook_encryption_key = "super-secret-webhook-key".into();
        config.admin_token = Some("super-secret-admin-token".into());

        let debug = format!("{config:?}");
        for field in [
            "database_url",
            "db",
            "bind_addr",
            "rpc_url",
            "rpc_timeout_secs",
            "request_timeout_secs",
            "shutdown_timeout_secs",
            "max_body_bytes",
            "cors_allowed_origins",
            "explorer_dir",
            "require_auth",
            "anon_rate_limit",
            "rate_limit_backend",
            "rate_limit_fail_mode",
            "rpc_require_auth",
            "rpc_anon_rate_limit",
            "metrics_require_auth",
            "max_concurrent_per_ip",
            "call_cache_max_entries",
            "call_cache_ttl_secs",
            "read_max_request_size",
            "read_max_args_size",
            "readyz_lag_threshold",
            "readyz_max_age_secs",
            "health_max_lag_ledgers",
            "health_max_stale_secs",
            "readyz_require_fresh_index",
            "api_key_cache_capacity",
            "api_key_cache_ttl_secs",
            "api_key_cache_neg_ttl_secs",
            "graphql",
            "webhook_encryption_key",
            "webhook_delivery_retention_days",
            "admin_token",
            "mounts",
            "proxy",
        ] {
            assert!(debug.contains(field), "Debug output missing {field}: {debug}");
        }
        assert!(!debug.contains("hunter2"));
        assert!(!debug.contains("rpcpass"));
        assert!(!debug.contains("super-secret-webhook-key"));
        assert!(!debug.contains("super-secret-admin-token"));
    }
}

#[cfg(test)]
mod cors_origin_tests {
    use super::parse_cors_origins;

    #[test]
    fn accepts_bare_origins_and_drops_default_port() {
        assert_eq!(
            parse_cors_origins("https://a.com:443, http://localhost:3000").unwrap(),
            vec!["https://a.com", "http://localhost:3000"]
        );
    }

    #[test]
    fn unset_and_wildcard_yield_no_list() {
        assert!(parse_cors_origins("").unwrap().is_empty());
        assert!(parse_cors_origins("*").unwrap().is_empty());
    }

    #[test]
    fn trailing_slash_fails_and_names_the_entry() {
        let err = parse_cors_origins("https://a.com/,foo")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("https://a.com/"),
            "error must name the entry: {err}"
        );
    }

    #[test]
    fn missing_scheme_is_rejected() {
        assert!(parse_cors_origins("app.example.com").is_err());
    }

    #[test]
    fn wildcard_subdomains_are_rejected() {
        assert!(parse_cors_origins("https://*.example.com").is_err());
    }

    #[test]
    fn paths_queries_and_credentials_are_rejected() {
        assert!(parse_cors_origins("https://a.com/app").is_err());
        assert!(parse_cors_origins("https://a.com?x=1").is_err());
        assert!(parse_cors_origins("https://user:pw@a.com").is_err());
        assert!(parse_cors_origins("ftp://a.com").is_err());
    }
}
