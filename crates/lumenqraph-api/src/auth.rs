//! API-key auth + per-key rate limiting, as one middleware layer over the data
//! routes. Keys are presented as `Authorization: Bearer <key>` or `x-api-key`,
//! and only their SHA-256 hash is ever compared against the database.
//! Anonymous requests are rate limited per client IP address.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::mpsc;
use tracing::warn;

use crate::error::{ApiError, ApiResult};
use crate::key_cache::{is_plausible_key, CachedKey};
use crate::state::{AppState, AuditEvent};

/// SHA-256 hex of an API key. Used both here and by the key-generation script.
pub fn hash_key(key: &str) -> String {
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    hex::encode(h.finalize())
}

fn extract_key(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        let v = v.trim();
        if !v.is_empty() {
            return Some(v.to_string());
        }
    }
    // RFC 7235 §2.1: the auth-scheme is case-insensitive. Split on the first
    // space so any extra spaces in the token are preserved, then trim both ends.
    let raw = headers.get("authorization").and_then(|v| v.to_str().ok())?;
    let raw = raw.trim();
    let (scheme, rest) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    if token.is_empty() {
        return None;
    }
    Some(token.to_string())
}

/// Configuration for IP extraction, built once at startup (via
/// `IpConfig::from_env`) and stored in `AppState` — or constructed inline for
/// the few places that still read env directly.
///
/// Separating config from request handling lets unit tests pass explicit values
/// without touching the environment and avoids an `env::var` call per request.
#[derive(Clone, Debug)]
pub struct IpConfig {
    /// Number of trusted reverse-proxy hops sitting in front of the API
    /// (controlled by `TRUSTED_PROXY_HOPS`, default 0).
    ///
    /// With `hops = 1`, the rightmost entry in `X-Forwarded-For` that was
    /// **not** added by the trusted proxy is the client IP. Proxies append on
    /// the right, so the rightmost address is the one the trusted proxy saw.
    ///
    /// With `hops = 0`, `X-Forwarded-For` is not trusted at all and the
    /// TCP-level peer address is used instead.
    pub trusted_proxy_hops: usize,
    /// Platform-specific single-value header that already contains the real
    /// client IP (e.g. `Fly-Client-IP`, `CF-Connecting-IP`, `X-Real-IP`).
    /// When set, this header is preferred over XFF.
    pub platform_header: Option<String>,
}

/// Parse the canonical proxy-hop count, falling back to the deprecated boolean
/// alias only when `TRUSTED_PROXY_HOPS` is unset. Unparseable values mean zero.
fn parse_trusted_proxy_hops(raw: Option<&str>, legacy_trust_xff: Option<&str>) -> usize {
    if let Some(raw) = raw {
        return raw.trim().parse::<usize>().unwrap_or(0);
    }

    match legacy_trust_xff.map(str::trim) {
        Some(value) if value.eq_ignore_ascii_case("true") => 1,
        _ => 0,
    }
}

impl IpConfig {
    /// Read configuration from the environment. Called once at startup.
    pub fn from_env() -> Self {
        let configured_hops = std::env::var("TRUSTED_PROXY_HOPS").ok();
        let legacy_trust_xff = std::env::var("RATE_LIMIT_TRUST_XFF").ok();
        if configured_hops.is_none() && legacy_trust_xff.is_some() {
            tracing::warn!(
                "RATE_LIMIT_TRUST_XFF is deprecated; use TRUSTED_PROXY_HOPS (true maps to 1 hop)"
            );
        }
        let trusted_proxy_hops =
            parse_trusted_proxy_hops(configured_hops.as_deref(), legacy_trust_xff.as_deref());

        let platform_header = std::env::var("CLIENT_IP_HEADER").ok().and_then(|v| {
            let v = v.trim().to_lowercase();
            if v.is_empty() {
                None
            } else {
                Some(v)
            }
        });

        tracing::info!(
            trusted_proxy_hops,
            platform_header = platform_header.as_deref().unwrap_or("none"),
            "client IP resolution configured"
        );

        IpConfig {
            trusted_proxy_hops,
            platform_header,
        }
    }
}

/// Parse a client-supplied IP candidate into its canonical text form.
///
/// Accepts a bare IPv4 or IPv6 address, an IPv4 address with a port, or a
/// bracketed IPv6 address with an optional port. Anything else, including
/// over-long strings, returns `None`.
fn parse_client_ip(raw: &str) -> Option<String> {
    let s = raw.trim();
    let addr = if let Some(rest) = s.strip_prefix('[') {
        let (inner, after) = rest.split_once(']')?;
        if !after.is_empty() {
            after.strip_prefix(':')?.parse::<u16>().ok()?;
        }
        inner.parse::<IpAddr>().ok()?
    } else if let Ok(ip) = s.parse::<IpAddr>() {
        ip
    } else {
        let (host, port) = s.rsplit_once(':')?;
        port.parse::<u16>().ok()?;
        host.parse::<IpAddr>().ok()?
    };
    Some(addr.to_string())
}

/// Extract the real client IP address from an incoming request (#428).
///
/// Resolution order:
///
/// 1. **Platform header** (`CLIENT_IP_HEADER` env var, e.g. `fly-client-ip`,
///    `cf-connecting-ip`, `x-real-ip`). These single-value headers are set by
///    the platform and cannot be spoofed by a browser/client because the proxy
///    strips/overwrites them. Use this when your platform guarantees it.
///
/// 2. **`X-Forwarded-For` — rightmost-trusted-hop strategy** (#428).
///    Proxies *append* the peer address to XFF, so the rightmost entry is the
///    one the outermost trusted proxy actually saw. We skip `hops` entries from
///    the right (one per trusted proxy layer) to land on the real client IP.
///    With `hops = 1`: `X-Forwarded-For: 1.2.3.4, 5.6.7.8` yields
///    `5.6.7.8` — the attacker's leftmost spoofed entries are ignored.
///    With `hops = 0`: XFF is not consulted.
///
/// 3. **TCP peer address** — used when no proxy configuration is trusted.
///
/// A candidate from either header is used only if it parses as an IP address.
/// Otherwise the next source is tried, so arbitrary strings never become
/// rate-limit, concurrency or log keys.
pub fn extract_client_ip(
    headers: &HeaderMap,
    socket_addr: Option<SocketAddr>,
    cfg: &IpConfig,
) -> String {
    // 1. Platform-specific single-value header (Fly, Cloudflare, nginx real_ip…).
    if let Some(ref header_name) = cfg.platform_header {
        if let Some(ip) = headers
            .get(header_name.as_str())
            .and_then(|v| v.to_str().ok())
            .and_then(parse_client_ip)
        {
            return ip;
        }
    }

    // 2. X-Forwarded-For with rightmost-hop strategy (#428).
    if cfg.trusted_proxy_hops > 0 {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            let parts: Vec<&str> = xff.split(',').map(|s| s.trim()).collect();
            // `parts.len() - hops` gives the index of the real client entry.
            // Fewer entries than trusted hops means the header did not pass
            // through the proxies we expect, so its leftmost entry is entirely
            // client-controlled. Ignore it and use the socket address instead.
            if parts.len() >= cfg.trusted_proxy_hops {
                if let Some(ip) = parse_client_ip(parts[parts.len() - cfg.trusted_proxy_hops]) {
                    return ip;
                }
            }
        }
    }

    // 3. TCP peer address.
    socket_addr
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Scope granting read access to the data routes (#559).
pub const SCOPE_READ: &str = "read";
/// Scope granting access to the RPC-backed routes (`/call`, `/simulate`) (#559).
pub const SCOPE_RPC: &str = "rpc";
/// Scope granting webhook create, update, delete, rotate and redrive (#559).
pub const SCOPE_WEBHOOKS_WRITE: &str = "webhooks:write";
/// Scope satisfying every other scope check (#559).
pub const SCOPE_ADMIN: &str = "admin";

/// A key that passed revocation and expiry checks.
struct ResolvedKey {
    hash: String,
    rate_limit_per_min: i32,
    scopes: Vec<String>,
}

/// Resolve `key` and require `required` (or `admin`) in its scopes.
///
/// Returns `(identity, limit, is_authenticated, key_hash)`, the same shape the
/// middlewares use for anonymous and authenticated callers alike. Handlers
/// read the key hash to scope their queries to the owning key (#421, #561).
async fn authenticate(
    state: &AppState,
    key: &str,
    route: &str,
    method: &str,
    required: &str,
) -> Result<(String, i32, bool, Option<String>), ApiError> {
    let resolved = resolve_key(state, key, route, method).await?;
    if !resolved
        .scopes
        .iter()
        .any(|s| s == required || s == SCOPE_ADMIN)
    {
        return Err(ApiError::insufficient_scope(required));
    }
    Ok((
        format!("key:{}", resolved.hash),
        resolved.rate_limit_per_min,
        true,
        Some(resolved.hash),
    ))
}

/// Perform a key lookup, consulting the in-process LRU cache first (#430).
///
/// Rejects revoked, unknown and expired keys (#559). Every route group goes
/// through here, so the cache and revocation handling live in one place (#560).
async fn resolve_key(
    state: &AppState,
    key: &str,
    route: &str,
    method: &str,
) -> Result<ResolvedKey, ApiError> {
    // --- Shape check (#649) ---
    // A key we never issue can't match a row, so refuse it before hashing, the
    // cache or the database. Random-key floods then cost no DB work at all.
    if !is_plausible_key(key) {
        return Err(ApiError::unauthorized("invalid API key"));
    }
    let hash = hash_key(key);

    // --- Cache look-up (#430) ---
    if let Some(cached) = state.key_cache.get(&hash) {
        return match cached {
            CachedKey::Valid {
                rate_limit_per_min,
                scopes,
                expires_at,
            } => {
                accept_key(
                    state,
                    hash,
                    rate_limit_per_min,
                    scopes,
                    expires_at,
                    route,
                    method,
                )
                .await
            }
            CachedKey::Revoked => {
                log_audit_event(state, &hash, route, method, 401);
                Err(ApiError::unauthorized("API key revoked"))
            }
            CachedKey::NotFound => {
                log_audit_event(state, &hash, route, method, 401);
                Err(ApiError::unauthorized("invalid API key"))
            }
        };
    }

    // --- DB look-up on cache miss (#430) ---
    // (revoked, rate_limit_per_min, scopes, expires_at)
    type KeyRow = (bool, i32, Vec<String>, Option<DateTime<Utc>>);
    let row: Option<KeyRow> = sqlx::query_as(
        "SELECT revoked, rate_limit_per_min, scopes, expires_at FROM api_keys WHERE key_hash = $1",
    )
    .bind(&hash)
    .fetch_optional(&state.pool)
    .await?;

    match row {
        Some((false, limit, scopes, expires_at)) => {
            state
                .key_cache
                .insert_valid(&hash, limit, scopes.clone(), expires_at);
            accept_key(state, hash, limit, scopes, expires_at, route, method).await
        }
        Some((true, _, _, _)) => {
            state.key_cache.insert_revoked(&hash);
            log_audit_event(state, &hash, route, method, 401);
            Err(ApiError::unauthorized("API key revoked"))
        }
        None => {
            state.key_cache.insert_not_found(&hash);
            log_audit_event(state, &hash, route, method, 401);
            Err(ApiError::unauthorized("invalid API key"))
        }
    }
}

/// Final checks for a non-revoked key: expiry (#559), then `last_used_at`.
async fn accept_key(
    state: &AppState,
    hash: String,
    rate_limit_per_min: i32,
    scopes: Vec<String>,
    expires_at: Option<DateTime<Utc>>,
    route: &str,
    method: &str,
) -> Result<ResolvedKey, ApiError> {
    if expires_at.is_some_and(|at| at <= Utc::now()) {
        log_audit_event(state, &hash, route, method, 401);
        return Err(ApiError::key_expired());
    }
    if state.key_cache.should_touch_last_used(&hash) {
        touch_last_used(state.pool.clone(), hash.clone());
    }
    Ok(ResolvedKey {
        hash,
        rate_limit_per_min,
        scopes,
    })
}

/// Write `api_keys.last_used_at` off the request path (#559). Callers gate this
/// through `KeyCache::should_touch_last_used`, so it runs at most once a minute
/// per key.
fn touch_last_used(pool: PgPool, hash: String) {
    tokio::spawn(async move {
        if let Err(e) = sqlx::query("UPDATE api_keys SET last_used_at = now() WHERE key_hash = $1")
            .bind(&hash)
            .execute(&pool)
            .await
        {
            warn!(error = %e, "failed to update api_keys.last_used_at");
        }
    });
}

/// Queue an audit event for the batching writer (#558). Never awaits: the
/// request path must not pay a Postgres round-trip for bookkeeping. When the
/// queue is full the event is dropped and `audit_dropped` is incremented.
fn log_audit_event(
    state: &AppState,
    key_hash_prefix: &str,
    route: &str,
    method: &str,
    status_code: u16,
) {
    let Some(tx) = &state.audit_tx else {
        return;
    };
    let event = AuditEvent {
        key_hash_prefix: key_hash_prefix.chars().take(8).collect(),
        route: route.to_string(),
        http_method: method.to_string(),
        status_code,
    };
    if tx.try_send(event).is_err() {
        state.audit_dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// Maximum audit events waiting for the writer before new ones are dropped.
const AUDIT_QUEUE_CAPACITY: usize = 10_000;
/// Rows per multi-row INSERT.
const AUDIT_BATCH_ROWS: usize = 500;
/// Longest a queued audit event waits before it is written.
const AUDIT_FLUSH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);

/// Start the background task that drains audit events into `audit_log` in
/// batches (#558). Returns the sender to store in `AppState::audit_tx`.
pub fn spawn_audit_writer(pool: PgPool) -> mpsc::Sender<AuditEvent> {
    let (tx, mut rx) = mpsc::channel(AUDIT_QUEUE_CAPACITY);
    tokio::spawn(async move {
        let mut batch: Vec<AuditEvent> = Vec::with_capacity(AUDIT_BATCH_ROWS);
        let mut ticker = tokio::time::interval(AUDIT_FLUSH_INTERVAL);
        loop {
            tokio::select! {
                event = rx.recv() => match event {
                    Some(event) => {
                        batch.push(event);
                        if batch.len() >= AUDIT_BATCH_ROWS {
                            flush_audit_batch(&pool, &mut batch).await;
                        }
                    }
                    None => {
                        flush_audit_batch(&pool, &mut batch).await;
                        break;
                    }
                },
                _ = ticker.tick() => flush_audit_batch(&pool, &mut batch).await,
            }
        }
    });
    tx
}

async fn flush_audit_batch(pool: &PgPool, batch: &mut Vec<AuditEvent>) {
    if batch.is_empty() {
        return;
    }
    let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(
        "INSERT INTO audit_log (key_hash_prefix, route, http_method, status_code) ",
    );
    query.push_values(batch.iter(), |mut row, event| {
        row.push_bind(&event.key_hash_prefix)
            .push_bind(&event.route)
            .push_bind(&event.http_method)
            .push_bind(event.status_code as i32);
    });
    if let Err(e) = query.build().execute(pool).await {
        warn!(error = %e, rows = batch.len(), "failed to write audit events");
    }
    batch.clear();
}

/// Build a `429 Too Many Requests` response with the standard rate-limit
/// headers (`Retry-After`, `X-RateLimit-Limit`, `X-RateLimit-Remaining`).
///
/// This is the single shared helper for all three middlewares (#429), so the
/// header set is consistent across every rate-limited path.
fn rate_limited_response(
    limit: i32,
    retry_after_secs: Option<u64>,
    tokens_remaining: i32,
) -> Response {
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        crate::error::rate_limit_error(),
    )
        .into_response();

    if let Some(secs) = retry_after_secs {
        if let Ok(val) = secs.to_string().parse() {
            response.headers_mut().insert("Retry-After", val);
        }
    }
    if let Ok(val) = limit.to_string().parse() {
        response.headers_mut().insert("X-RateLimit-Limit", val);
    }
    if let Ok(val) = tokens_remaining.to_string().parse() {
        response.headers_mut().insert("X-RateLimit-Remaining", val);
    }

    response
}

/// Response for a request over the per-IP concurrency limit. This is a client-side
/// limit, so it is a 429 with a retry hint, not a 503, which clients and load
/// balancers read as the server being unhealthy.
fn concurrency_limited_response(limit: usize) -> Response {
    let limit = i32::try_from(limit).unwrap_or(i32::MAX);
    let mut response = rate_limited_response(limit, Some(1), 0);
    if let Ok(val) = limit.to_string().parse() {
        response.headers_mut().insert("X-Concurrency-Limit", val);
    }
    response
}

/// `/metrics` auth when `METRICS_REQUIRE_API_KEY=true`: always requires a key,
/// regardless of `REQUIRE_API_KEY`, then applies the normal auth/rate-limit path (#767).
pub async fn metrics_auth(
    state: State<AppState>,
    connect_info: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    req: Request,
    next: Next,
) -> ApiResult<Response> {
    if extract_key(&headers).is_none() {
        return Err(ApiError::unauthorized(
            "/metrics requires an API key when METRICS_REQUIRE_API_KEY is set",
        ));
    }
    auth_and_rate_limit(state, connect_info, headers, req, next).await
}

pub async fn auth_and_rate_limit(
    State(state): State<AppState>,
    ConnectInfo(_socket_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    req: Request,
    next: Next,
) -> ApiResult<Response> {
    state.http_requests.fetch_add(1, Ordering::Relaxed);

    let method = req.method().to_string();
    let uri = req.uri().to_string();
    let route = uri.split('?').next().unwrap_or("").to_string();

    let (identity, limit, is_authenticated, _key_hash_opt) = match extract_key(&headers) {
        // Public reads (#772): with REQUIRE_API_KEY=false a valid key adds its own
        // rate limit and identity but never removes anonymous read access, so the
        // `read` scope is only enforced when keys are required.
        Some(key) if !state.require_auth => {
            let resolved = resolve_key(&state, &key, &route, &method).await?;
            (
                format!("key:{}", resolved.hash),
                resolved.rate_limit_per_min,
                true,
                Some(resolved.hash),
            )
        }
        Some(key) => authenticate(&state, &key, &route, &method, SCOPE_READ).await?,
        // #776: webhook creation always requires a key, regardless of
        // REQUIRE_API_KEY, so no subscription can be created without an owner.
        None => return Err(ApiError::unauthorized("missing API key")),
    };

    // Treat malformed/non-positive persisted limits as the strictest valid limit.
    let limit = limit.max(1);
    let rl_status = state.limiter.check(&identity, limit).await;
    if !rl_status.allowed {
        if is_authenticated {
            let hash_prefix = identity.split(':').nth(1).unwrap_or("unknown");
            log_audit_event(&state, hash_prefix, &route, &method, 429);
        }
        return Ok(rate_limited_response(
            limit,
            rl_status.retry_after_secs,
            rl_status.tokens_remaining,
        ));
    }

    let response = next.run(req).await;
    let status = response.status().as_u16();

    if is_authenticated {
        let hash_prefix = identity.split(':').nth(1).unwrap_or("unknown");
        log_audit_event(&state, hash_prefix, &route, &method, status);
    }

    Ok(response)
}

/// Middleware for expensive RPC-backed routes that hit upstream Soroban RPC.
/// These routes use a separate, tighter rate limit to prevent exhaustion of
/// shared RPC quota. Optionally requires authentication even when the main
/// API doesn't, providing additional protection for expensive operations.
///
/// Anonymous callers are now keyed per-IP (`anon:{ip}`) rather than sharing a
/// single global `"anon"` bucket — preventing a single client from exhausting
/// the /call and /simulate budget for everyone (#429).
pub async fn rpc_auth_and_rate_limit(
    State(state): State<AppState>,
    ConnectInfo(socket_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    req: Request,
    next: Next,
) -> ApiResult<Response> {
    state.http_requests.fetch_add(1, Ordering::Relaxed);

    let method = req.method().to_string();
    let uri = req.uri().to_string();
    let route = uri.split('?').next().unwrap_or("").to_string();

    let (identity, limit, is_authenticated, _key_hash_opt) = match extract_key(&headers) {
        Some(key) => authenticate(&state, &key, &route, &method, SCOPE_RPC).await?,
        None => {
            if state.rpc_require_auth {
                return Err(ApiError::unauthorized(
                    "RPC routes require API key; missing or invalid key",
                ));
            }
            // #429: key per-IP so each client has an independent budget.
            let client_ip = extract_client_ip(&headers, Some(socket_addr), &state.ip_config);
            (
                format!("anon:{client_ip}"),
                state.rpc_anon_rate_limit,
                false,
                None,
            )
        }
    };

    let rl_status = state.rpc_limiter.check(&identity, limit).await;
    if !rl_status.allowed {
        if is_authenticated {
            let hash_prefix = identity.split(':').nth(1).unwrap_or("unknown");
            log_audit_event(&state, hash_prefix, &route, &method, 429);
        }
        // #429: use the shared helper so RPC-route 429s also carry Retry-After
        // and X-RateLimit-* headers.
        return Ok(rate_limited_response(
            limit,
            rl_status.retry_after_secs,
            rl_status.tokens_remaining,
        ));
    }

    let response = next.run(req).await;
    let status = response.status().as_u16();

    if is_authenticated {
        let hash_prefix = identity.split(':').nth(1).unwrap_or("unknown");
        log_audit_event(&state, hash_prefix, &route, &method, status);
    }

    Ok(response)
}

/// Middleware for webhook subscription creation (POST /webhooks).
/// Uses a separate rate limiter with a lower limit for anonymous callers
/// to prevent unbounded subscription creation.
///
/// Injects `CallerKeyHash` into request extensions when the caller is
/// authenticated, so `create_webhook` can set `owner_key_hash` (#421).
pub async fn webhook_auth_and_rate_limit(
    State(state): State<AppState>,
    ConnectInfo(socket_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    mut req: Request,
    next: Next,
) -> ApiResult<Response> {
    state.http_requests.fetch_add(1, Ordering::Relaxed);

    let method = req.method().to_string();
    let uri = req.uri().to_string();
    let route = uri.split('?').next().unwrap_or("").to_string();

    let (identity, limit, is_authenticated, key_hash_opt) = match extract_key(&headers) {
        Some(key) => authenticate(&state, &key, &route, &method, SCOPE_WEBHOOKS_WRITE).await?,
        None => {
            if state.require_auth {
                return Err(ApiError::unauthorized("missing API key"));
            }
            let client_ip = extract_client_ip(&headers, Some(socket_addr), &state.ip_config);
            (
                format!("anon:{client_ip}"),
                state.anon_rate_limit,
                false,
                None,
            )
        }
    };

    let rl_status = state.webhook_limiter.check(&identity, limit).await;
    if !rl_status.allowed {
        if is_authenticated {
            let hash_prefix = identity.split(':').nth(1).unwrap_or("unknown");
            log_audit_event(&state, hash_prefix, &route, &method, 429);
        }
        return Ok(rate_limited_response(
            limit,
            rl_status.retry_after_secs,
            rl_status.tokens_remaining,
        ));
    }

    // Inject the authenticated caller's key hash so create_webhook can set
    // owner_key_hash on the new subscription (#421).
    if is_authenticated {
        if let Some(hash) = key_hash_opt {
            req.extensions_mut().insert(CallerKeyHash(hash));
        }
    }

    let response = next.run(req).await;
    let status = response.status().as_u16();

    if is_authenticated {
        let hash_prefix = identity.split(':').nth(1).unwrap_or("unknown");
        log_audit_event(&state, hash_prefix, &route, &method, status);
    }

    Ok(response)
}

/// Middleware for webhook management routes (GET/DELETE/PATCH /webhooks and
/// related sub-routes). **Always** requires a valid API key, regardless of the
/// `REQUIRE_API_KEY` setting (#420).
///
/// The rationale: `REQUIRE_API_KEY=false` is a "public data reads are allowed"
/// flag. It was never intended to allow anonymous callers to enumerate, delete,
/// or hijack webhook subscriptions. Webhook management is inherently a
/// privileged, mutating operation and must always be authenticated.
///
/// Injects the caller's SHA-256 key hash as an Axum extension
/// (`CallerKeyHash`) so that webhook handlers can scope their queries to the
/// authenticated key (#421).
pub async fn webhook_manage_auth_and_rate_limit(
    State(state): State<AppState>,
    ConnectInfo(_socket_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    mut req: Request,
    next: Next,
) -> ApiResult<Response> {
    state.http_requests.fetch_add(1, Ordering::Relaxed);

    let method = req.method().to_string();
    let uri = req.uri().to_string();
    let route = uri.split('?').next().unwrap_or("").to_string();

    // Webhook management routes ALWAYS require a valid API key.
    // We intentionally do not check `state.require_auth` here — anonymous
    // callers cannot list or modify webhook subscriptions on any deployment.
    let key = extract_key(&headers).ok_or_else(|| {
        ApiError::unauthorized(
            "webhook management routes require an API key regardless of REQUIRE_API_KEY",
        )
    })?;

    // Resolve through the same path as every other route group, so the key
    // cache (#430) and revocation handling stay in one place (#560).
    let required = if method == "GET" {
        SCOPE_READ
    } else {
        SCOPE_WEBHOOKS_WRITE
    };
    let (identity, limit, _, _) = authenticate(&state, &key, &route, &method, required).await?;
    let hash = identity.trim_start_matches("key:").to_string();

    // Separate `manage:` namespace so webhook management never shares a
    // bucket with data reads for the same key (#771).
    let identity = format!("manage:{hash}");
    let rl_status = state.limiter.check(&identity, limit).await;
    if !rl_status.allowed {
        log_audit_event(&state, &hash, &route, &method, 429);
        return Ok(rate_limited_response(
            limit,
            rl_status.retry_after_secs,
            rl_status.tokens_remaining,
        ));
    }

    // Inject the caller's key hash into request extensions so webhook handlers
    // can scope their queries (#421). Handlers extract it with
    // `Extension::<CallerKeyHash>`.
    req.extensions_mut().insert(CallerKeyHash(hash.clone()));

    let response = next.run(req).await;
    let status = response.status().as_u16();
    log_audit_event(&state, &hash, &route, &method, status);

    Ok(response)
}

/// The SHA-256 key hash of the authenticated caller, injected into request
/// extensions by [`webhook_manage_auth_and_rate_limit`] for use by webhook
/// handlers to scope queries (#421).
#[derive(Clone)]
pub struct CallerKeyHash(pub String);

/// Identity of an authenticated admin caller, inserted by [`admin_auth`]. The
/// value is a short fingerprint of the admin token (never the token itself),
/// recorded as the actor in the audit log (#431).
#[derive(Clone)]
pub struct AdminCaller(pub String);

/// Byte comparison that does not return early on the first mismatch. Only the
/// length is observable, which is fixed for the configured token.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Guard for the `/admin` routes (#431).
///
/// When `ADMIN_TOKEN` is unset the routes behave as if they do not exist (404),
/// so an instance that does not opt in exposes no admin surface. Otherwise the
/// presented credential (`Authorization: Bearer` or `x-api-key`) must equal the
/// configured token. API keys are deliberately not accepted here.
pub async fn admin_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut req: Request,
    next: Next,
) -> ApiResult<Response> {
    let Some(expected) = state.config.admin_token.as_deref() else {
        return Err(ApiError::not_found("not found"));
    };
    let presented = extract_key(&headers).unwrap_or_default();
    if !constant_time_eq(presented.as_bytes(), expected.as_bytes()) {
        return Err(ApiError::unauthorized("invalid admin credentials"));
    }
    let fingerprint = hash_key(expected)[..8].to_string();
    req.extensions_mut().insert(AdminCaller(fingerprint));
    Ok(next.run(req).await)
}

/// Per-IP concurrency limiter middleware. Rejects requests when a single IP
/// has too many in-flight requests, preventing slowloris-style attacks.
pub async fn concurrency_limit(
    State(state): State<AppState>,
    ConnectInfo(socket_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    mut req: Request,
    next: Next,
) -> Response {
    let client_ip = extract_client_ip(&headers, Some(socket_addr), &state.ip_config);
    let Some(slot) = state
        .concurrency_limiter
        .try_acquire(&client_ip, state.max_concurrent_per_ip)
    else {
        return concurrency_limited_response(state.max_concurrent_per_ip);
    };

    // Insert the client IP into extensions so release middleware can access it.
    req.extensions_mut().insert(client_ip.clone());

    // The slot is released when `slot` drops. That happens after the response is
    // produced, or earlier if the timeout layer or a client disconnect cancels this
    // future, so a cancelled request cannot leak its slot.
    let response = next.run(req).await;
    drop(slot);

    response
}

/// Per-client-IP rate limiting for sibling-instance mounts (#442).
///
/// API keys belong to the mounted upstream, not to this instance, so every
/// caller is limited by IP here; the upstream still applies its own auth and
/// per-key limits. The resolved IP is handed to the proxy handler, which
/// appends it to `X-Forwarded-For` so the upstream sees the real client
/// rather than this proxy's single address.
pub async fn proxy_rate_limit(
    State(state): State<AppState>,
    ConnectInfo(socket_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    mut req: Request,
    next: Next,
) -> ApiResult<Response> {
    state.http_requests.fetch_add(1, Ordering::Relaxed);

    let client_ip = extract_client_ip(&headers, Some(socket_addr), &state.ip_config);
    let rl_status = state
        .proxy_limiter
        .check(
            &format!("proxy:{client_ip}"),
            state.config.proxy.rate_limit_per_min,
        )
        .await;
    if !rl_status.allowed {
        return Err(ApiError::too_many_requests(rl_status.retry_after_secs));
    }

    req.extensions_mut()
        .insert(crate::routes::proxy::ClientIp(client_ip));
    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderName, HeaderValue};

    fn make_headers(name: &str, value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
        h
    }

    fn cfg(hops: usize) -> IpConfig {
        IpConfig {
            trusted_proxy_hops: hops,
            platform_header: None,
        }
    }

    fn cfg_with_platform(hops: usize, header: &str) -> IpConfig {
        IpConfig {
            trusted_proxy_hops: hops,
            platform_header: Some(header.to_lowercase()),
        }
    }

    // ── extract_key ──────────────────────────────────────────────────────────

    #[test]
    fn bearer_scheme_is_case_insensitive() {
        for scheme in ["Bearer", "bearer", "BEARER", "bEaReR"] {
            let h = make_headers("authorization", &format!("{scheme} mytoken"));
            assert_eq!(
                extract_key(&h).as_deref(),
                Some("mytoken"),
                "failed for scheme {scheme:?}"
            );
        }
    }

    #[test]
    fn surrounding_whitespace_is_trimmed() {
        let h = make_headers("authorization", "  Bearer   mytoken  ");
        assert_eq!(extract_key(&h).as_deref(), Some("mytoken"));
    }

    #[test]
    fn missing_token_returns_none() {
        assert_eq!(extract_key(&make_headers("authorization", "Bearer ")), None);
        assert_eq!(extract_key(&make_headers("authorization", "Bearer")), None);
    }

    #[test]
    fn x_api_key_is_extracted() {
        let h = make_headers("x-api-key", "myapikey");
        assert_eq!(extract_key(&h).as_deref(), Some("myapikey"));
    }

    #[test]
    fn absent_auth_returns_none() {
        assert_eq!(extract_key(&HeaderMap::new()), None);
    }

    // ── extract_client_ip — #428 ─────────────────────────────────────────────

    /// With one trusted hop, the rightmost XFF entry (not the leftmost) is used.
    /// This prevents spoofing via `X-Forwarded-For: 1.2.3.4, <real-ip>`.
    #[test]
    fn xff_rightmost_hop_is_used_not_leftmost() {
        let h = make_headers("x-forwarded-for", "1.2.3.4, 5.6.7.8");
        // With hops=1: rightmost entry is 5.6.7.8 (added by the proxy).
        // The client the proxy saw is one position to the left: 5.6.7.8.
        // Wait — with hops=1 we take parts.len()-1 = index 1 = "5.6.7.8".
        // The attacker's "1.2.3.4" is ignored.
        assert_eq!(extract_client_ip(&h, None, &cfg(1)), "5.6.7.8");
    }

    #[test]
    fn single_entry_xff_with_one_hop() {
        let h = make_headers("x-forwarded-for", "1.2.3.4");
        // Only one entry; saturating_sub(1) = 0, so we take that entry.
        assert_eq!(extract_client_ip(&h, None, &cfg(1)), "1.2.3.4");
    }

    #[test]
    fn zero_hops_ignores_xff() {
        let h = make_headers("x-forwarded-for", "1.2.3.4, 5.6.7.8");
        // With hops=0 XFF is not consulted; falls back to socket (None → "unknown").
        assert_eq!(extract_client_ip(&h, None, &cfg(0)), "unknown");
    }

    #[test]
    fn unset_trusted_proxy_hops_defaults_to_zero() {
        assert_eq!(parse_trusted_proxy_hops(None, None), 0);
        assert_eq!(parse_trusted_proxy_hops(Some("not-a-number"), None), 0);
        assert_eq!(parse_trusted_proxy_hops(Some(" 2 "), None), 2);
    }

    #[test]
    fn legacy_trust_xff_maps_to_one_hop_only_when_canonical_setting_is_unset() {
        let headers = make_headers("x-forwarded-for", "1.2.3.4, 5.6.7.8");
        let legacy_hops = parse_trusted_proxy_hops(None, Some("true"));
        assert_eq!(legacy_hops, 1);
        assert_eq!(extract_client_ip(&headers, None, &cfg(legacy_hops)), "5.6.7.8");
        assert_eq!(parse_trusted_proxy_hops(None, Some("false")), 0);
        assert_eq!(parse_trusted_proxy_hops(Some("0"), Some("true")), 0);
        assert_eq!(parse_trusted_proxy_hops(Some("2"), Some("true")), 2);
    }

    #[test]
    fn default_config_ignores_spoofed_xff_when_exposed_directly() {
        let cfg = IpConfig {
            trusted_proxy_hops: parse_trusted_proxy_hops(None, None),
            platform_header: None,
        };
        let peer: SocketAddr = "10.0.0.5:4321".parse().unwrap();
        let h = make_headers("x-forwarded-for", "9.9.9.9");
        assert_eq!(extract_client_ip(&h, Some(peer), &cfg), "10.0.0.5");
    }

    #[test]
    fn fewer_xff_entries_than_hops_falls_back_to_socket() {
        let peer: SocketAddr = "10.0.0.5:4321".parse().unwrap();
        let h = make_headers("x-forwarded-for", "1.2.3.4");
        assert_eq!(extract_client_ip(&h, Some(peer), &cfg(2)), "10.0.0.5");
    }

    #[test]
    fn parse_client_ip_accepts_ip_forms_and_strips_port() {
        assert_eq!(parse_client_ip("1.2.3.4"), Some("1.2.3.4".into()));
        assert_eq!(parse_client_ip(" 1.2.3.4:5555 "), Some("1.2.3.4".into()));
        assert_eq!(parse_client_ip("2001:db8::1"), Some("2001:db8::1".into()));
        assert_eq!(
            parse_client_ip("[2001:db8::1]:443"),
            Some("2001:db8::1".into())
        );
        assert_eq!(parse_client_ip("[2001:db8::1]"), Some("2001:db8::1".into()));
    }

    #[test]
    fn parse_client_ip_rejects_non_ip_values() {
        assert_eq!(parse_client_ip(""), None);
        assert_eq!(parse_client_ip("unknown"), None);
        assert_eq!(parse_client_ip("1.2.3.4:notaport"), None);
        assert_eq!(parse_client_ip("1.2.3.4:99999"), None);
        assert_eq!(parse_client_ip("[2001:db8::1]x"), None);
        assert_eq!(parse_client_ip(&"x".repeat(4096)), None);
    }

    #[test]
    fn invalid_xff_entry_falls_back_to_socket() {
        let peer: SocketAddr = "10.0.0.5:4321".parse().unwrap();
        let h = make_headers("x-forwarded-for", "1.2.3.4, not-an-ip");
        assert_eq!(extract_client_ip(&h, Some(peer), &cfg(1)), "10.0.0.5");
    }

    #[test]
    fn invalid_platform_header_falls_back_to_xff() {
        let mut h = HeaderMap::new();
        h.insert(
            HeaderName::from_bytes(b"fly-client-ip").unwrap(),
            HeaderValue::from_str("x".repeat(256).as_str()).unwrap(),
        );
        h.insert(
            HeaderName::from_bytes(b"x-forwarded-for").unwrap(),
            HeaderValue::from_str("1.2.3.4, 5.6.7.8").unwrap(),
        );
        let ip = extract_client_ip(&h, None, &cfg_with_platform(1, "fly-client-ip"));
        assert_eq!(ip, "5.6.7.8");
    }

    #[test]
    fn platform_header_takes_priority_over_xff() {
        let mut h = HeaderMap::new();
        h.insert(
            HeaderName::from_bytes(b"fly-client-ip").unwrap(),
            HeaderValue::from_str("9.9.9.9").unwrap(),
        );
        h.insert(
            HeaderName::from_bytes(b"x-forwarded-for").unwrap(),
            HeaderValue::from_str("1.2.3.4, 5.6.7.8").unwrap(),
        );
        let ip = extract_client_ip(&h, None, &cfg_with_platform(1, "fly-client-ip"));
        assert_eq!(ip, "9.9.9.9");
    }

    #[test]
    fn falls_back_to_socket_when_no_headers() {
        use std::net::{IpAddr, Ipv4Addr};
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 4321);
        assert_eq!(
            extract_client_ip(&HeaderMap::new(), Some(addr), &cfg(1)),
            "10.0.0.1"
        );
    }

    #[test]
    fn spoofed_leftmost_entries_do_not_change_bucket() {
        // An attacker sends many different leftmost entries.
        // With hops=1, the rightmost (proxy-appended) entry is always used.
        let cfg = cfg(1);
        let addrs = [
            "10.0.0.1, 5.6.7.8",
            "10.0.0.2, 5.6.7.8",
            "10.0.0.3, 5.6.7.8",
        ];
        for xff in addrs {
            let h = make_headers("x-forwarded-for", xff);
            assert_eq!(
                extract_client_ip(&h, None, &cfg),
                "5.6.7.8",
                "rightmost entry must be stable regardless of spoofed leftmost: {xff}"
            );
        }
    }
}

// ---- HTTP-level integration tests ----------------------------------------
//
// These tests boot the real Axum router against a live Postgres instance and
// drive requests with reqwest. They verify auth, rate-limiting, and the error
// envelope without mocking any middleware.
//
// Run with:
//   cargo test -p lumenqraph-api -- --ignored --test-threads=1
//
// --test-threads=1 is required: each test drops and recreates the public
// schema, which would race with any parallel test.

#[cfg(test)]
pub(crate) mod integration_tests {
    use std::net::SocketAddr;
    use std::sync::atomic::AtomicU64;
    use std::sync::Arc;

    use sqlx::postgres::PgPoolOptions;
    use sqlx::PgPool;

    use super::hash_key;
    use crate::auth::IpConfig;
    use crate::key_cache::KeyCache;
    use crate::rate_limit::RateLimiter;
    use crate::routes;
    use crate::rpc::RpcClient;
    use crate::specs::SpecCache;
    use crate::state::AppState;

    // ---- test fixtures ----

    pub(crate) async fn db_pool() -> PgPool {
        let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL must be set");
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect(&url)
            .await
            .expect("connect to test database");
        for stmt in ["DROP SCHEMA public CASCADE", "CREATE SCHEMA public"] {
            sqlx::query(stmt)
                .execute(&pool)
                .await
                .expect("reset schema");
        }
        sqlx::migrate!("../../migrations")
            .run(&pool)
            .await
            .expect("run migrations");
        pool
    }

    pub(crate) fn make_state(pool: PgPool, require_auth: bool, anon_rate: i32) -> AppState {
        use crate::call_cache::CallCache;
        use crate::concurrency_limit::ConcurrencyLimiter;
        use crate::metrics_middleware::MetricsCollector;
        use crate::read_cost_limit::ReadCostLimitConfig;

        AppState {
            pool,
            event_fanout: Arc::new(crate::routes::stream::EventFanout::new()),
            require_auth,
            anon_rate_limit: anon_rate,
            limiter: Arc::new(RateLimiter::memory()),
            http_requests: Arc::new(AtomicU64::new(0)),
            rpc: RpcClient::new("http://127.0.0.1:26657", 30),
            specs: Arc::new(SpecCache::new()),
            mounts: Arc::new(vec![]),
            rpc_limiter: Arc::new(RateLimiter::memory()),
            rpc_require_auth: false,
            rpc_anon_rate_limit: 100,
            metrics: Arc::new(MetricsCollector::new()),
            call_cache: Arc::new(CallCache::new(100, 5)),
            build_info: Arc::new(crate::state::BuildInfo {
                version: "test".to_string(),
                commit: "test".to_string(),
                build_time: "test".to_string(),
            }),
            concurrency_limiter: Arc::new(ConcurrencyLimiter::new()),
            max_concurrent_per_ip: 100,
            read_cost_limit_config: ReadCostLimitConfig::default(),
            readyz_lag_threshold: 100,
            readyz_max_age_secs: 120,
            health_max_lag_ledgers: 100,
            health_max_stale_secs: 120,
            metrics_require_auth: false,
            proxy_limiter: Arc::new(RateLimiter::memory()),
            webhook_limiter: Arc::new(RateLimiter::memory()),
            config: Arc::new(crate::config::ApiConfig::test_default()),
            key_cache: Arc::new(KeyCache::new(
                256,
                std::time::Duration::from_secs(30),
                std::time::Duration::from_secs(5),
            )),
            ip_config: IpConfig {
                trusted_proxy_hops: 0,
                platform_header: None,
            },
            audit_tx: None,
            audit_dropped: Arc::new(AtomicU64::new(0)),
            shutdown: tokio_util::sync::CancellationToken::new(),
        }
    }

    pub(crate) async fn spawn_server(state: AppState) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let app = routes::router(state).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        format!("http://{addr}")
    }

    async fn insert_api_key(pool: &PgPool, key: &str, revoked: bool) {
        let hash = hash_key(key);
        sqlx::query(
            "INSERT INTO api_keys (key_hash, revoked, rate_limit_per_min, created_at)
             VALUES ($1, $2, 100, NOW())",
        )
        .bind(&hash)
        .bind(revoked)
        .execute(pool)
        .await
        .expect("insert api key");
    }

    async fn insert_api_key_with_scopes(pool: &PgPool, key: &str, scopes: &[&str]) {
        let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
        sqlx::query(
            "INSERT INTO api_keys (key_hash, revoked, rate_limit_per_min, created_at, scopes)
             VALUES ($1, false, 100, NOW(), $2)",
        )
        .bind(hash_key(key))
        .bind(&scopes)
        .execute(pool)
        .await
        .expect("insert scoped api key");
    }

    // ---- tests ----

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn health_is_public_even_when_auth_required() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let res = reqwest::get(format!("{base}/health")).await.unwrap();
        assert_eq!(res.status(), 200);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn metrics_is_public_even_when_auth_required() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let res = reqwest::get(format!("{base}/metrics")).await.unwrap();
        assert_eq!(res.status(), 200);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn expired_key_returns_401_key_expired() {
        let pool = db_pool().await;
        sqlx::query(
            "INSERT INTO api_keys (key_hash, revoked, rate_limit_per_min, created_at, expires_at)
             VALUES ($1, false, 100, NOW(), NOW() - interval '1 minute')",
        )
        .bind(hash_key("lqk_expired_key"))
        .execute(&pool)
        .await
        .expect("insert expired api key");
        let base = spawn_server(make_state(pool, true, 60)).await;
        let res = reqwest::Client::new()
            .get(format!("{base}/contracts"))
            .header("x-api-key", "lqk_expired_key")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 401);
        let body = res.text().await.unwrap();
        assert!(body.contains("key_expired"), "body was {body}");
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn read_only_key_cannot_create_webhook() {
        let pool = db_pool().await;
        insert_api_key_with_scopes(&pool, "lqk_read_only_key", &["read"]).await;
        let base = spawn_server(make_state(pool.clone(), true, 60)).await;
        let res = reqwest::Client::new()
            .post(format!("{base}/webhooks"))
            .header("x-api-key", "lqk_read_only_key")
            .json(&serde_json::json!({
                "url": "https://example.com/hook",
                "events": ["contract_call"]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 403);
        assert!(res.text().await.unwrap().contains("insufficient_scope"));
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn anon_request_allowed_when_auth_not_required() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, false, 60)).await;
        let res = reqwest::get(format!("{base}/contracts")).await.unwrap();
        assert_eq!(res.status(), 200);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn anon_request_blocked_when_auth_required() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let res = reqwest::get(format!("{base}/contracts")).await.unwrap();
        assert_eq!(res.status(), 401);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn valid_key_via_x_api_key_header_allows_request() {
        let pool = db_pool().await;
        insert_api_key(&pool, "lqk_good_key", false).await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let client = reqwest::Client::new();
        let res = client
            .get(format!("{base}/contracts"))
            .header("x-api-key", "lqk_good_key")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn valid_key_via_bearer_header_allows_request() {
        let pool = db_pool().await;
        insert_api_key(&pool, "lqk_bearer_key", false).await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let client = reqwest::Client::new();
        let res = client
            .get(format!("{base}/contracts"))
            .header("Authorization", "Bearer lqk_bearer_key")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn revoked_key_returns_401() {
        let pool = db_pool().await;
        insert_api_key(&pool, "lqk_revoked_key", true).await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let client = reqwest::Client::new();
        let res = client
            .get(format!("{base}/contracts"))
            .header("x-api-key", "lqk_revoked_key")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 401);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn unknown_key_returns_401() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let client = reqwest::Client::new();
        let res = client
            .get(format!("{base}/contracts"))
            .header("x-api-key", "lqk_completely_unknown_key")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 401);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn rate_limit_blocks_excess_requests() {
        let pool = db_pool().await;
        // anon_rate=2: first two requests succeed, third hits the bucket limit.
        let base = spawn_server(make_state(pool, false, 2)).await;
        let client = reqwest::Client::new();
        for _ in 0..2 {
            let res = client
                .get(format!("{base}/contracts"))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), 200, "first two requests must succeed");
        }
        let res = client
            .get(format!("{base}/contracts"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 429, "third request must be rate-limited");
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn error_responses_have_json_error_envelope() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, true, 60)).await;
        let res = reqwest::get(format!("{base}/contracts")).await.unwrap();
        assert_eq!(res.status(), 401);
        let body: serde_json::Value = res.json().await.unwrap();
        assert!(
            body.get("error").is_some(),
            "error responses must carry an 'error' field: {body}"
        );
        assert!(
            body["error"].is_string(),
            "error field must be a string: {body}"
        );
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn rate_limit_response_has_error_envelope() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, false, 1)).await;
        let client = reqwest::Client::new();
        // Exhaust the single token.
        client
            .get(format!("{base}/contracts"))
            .send()
            .await
            .unwrap();
        let res = client
            .get(format!("{base}/contracts"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 429);
        let body: serde_json::Value = res.json().await.unwrap();
        assert!(body.get("error").is_some(), "429 must have error envelope");
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn authenticated_webhook_create_stores_owner_key_hash() {
        let pool = db_pool().await;
        insert_api_key_with_scopes(&pool, "lqk_owner_key", &["webhooks:write"]).await;
        let base = spawn_server(make_state(pool.clone(), true, 60)).await;
        let client = reqwest::Client::new();
        let res = client
            .post(format!("{base}/webhooks"))
            .header("x-api-key", "lqk_owner_key")
            .json(&serde_json::json!({
                "url": "https://example.com/hook",
                "events": ["contract_call"]
            }))
            .send()
            .await
            .unwrap();
        assert!(
            res.status().is_success(),
            "authenticated create must succeed, got {}",
            res.status()
        );
        let owner: Option<String> =
            sqlx::query_scalar("SELECT owner_key_hash FROM webhook_subscriptions")
                .fetch_one(&pool)
                .await
                .expect("fetch owner_key_hash");
        assert_eq!(owner.as_deref(), Some(hash_key("lqk_owner_key").as_str()));
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn anonymous_webhook_create_stores_null_owner_key_hash() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool.clone(), false, 60)).await;
        let client = reqwest::Client::new();
        let res = client
            .post(format!("{base}/webhooks"))
            .json(&serde_json::json!({
                "url": "https://example.com/anon-hook",
                "events": ["contract_call"]
            }))
            .send()
            .await
            .unwrap();
        assert!(
            res.status().is_success(),
            "anonymous create must succeed when auth is not required, got {}",
            res.status()
        );
        let owner: Option<String> =
            sqlx::query_scalar("SELECT owner_key_hash FROM webhook_subscriptions")
                .fetch_one(&pool)
                .await
                .expect("fetch owner_key_hash");
        assert_eq!(owner, None);
    }

    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn rate_limit_response_has_retry_after_header() {
        let pool = db_pool().await;
        let base = spawn_server(make_state(pool, false, 1)).await;
        let client = reqwest::Client::new();
        // Exhaust the single token.
        client
            .get(format!("{base}/contracts"))
            .send()
            .await
            .unwrap();
        let res = client
            .get(format!("{base}/contracts"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 429);
        let retry_after = res
            .headers()
            .get("retry-after")
            .expect("429 responses must carry a Retry-After header")
            .to_str()
            .unwrap();
        assert!(
            retry_after.parse::<u64>().is_ok(),
            "Retry-After must be an integer number of seconds, got {retry_after:?}"
        );
    }
}
