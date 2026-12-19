//! Minimal Soroban RPC client: just `simulateTransaction`, for the
//! `call_contract` tool's read-only view calls.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::Serialize;

pub fn parse_rpc_urls(rpc_url: Option<&str>) -> Vec<String> {
    let multi = std::env::var("RPC_URLS").unwrap_or_default();
    if !multi.trim().is_empty() {
        multi
            .split(',')
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    } else if let Some(url) = rpc_url.filter(|url| !url.trim().is_empty()) {
        vec![url.trim().to_string()]
    } else {
        Vec::new()
    }
}

pub fn parse_rpc_headers(raw: &str) -> anyhow::Result<reqwest::header::HeaderMap> {
    use std::str::FromStr;

    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(reqwest::header::HeaderMap::new());
    }

    let pairs: Vec<(String, String)> = if raw.starts_with('{') {
        let map: std::collections::BTreeMap<String, String> =
            serde_json::from_str(raw).map_err(|error| {
                anyhow::anyhow!("RPC_HEADERS JSON must be an object of string values: {error}")
            })?;
        map.into_iter().collect()
    } else {
        raw.split(';')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| {
                let (name, value) = entry
                    .split_once('=')
                    .ok_or_else(|| anyhow::anyhow!("RPC_HEADERS entries must be Name=value"))?;
                Ok((name.trim().to_string(), value.trim().to_string()))
            })
            .collect::<anyhow::Result<Vec<_>>>()?
    };

    let mut headers = reqwest::header::HeaderMap::new();
    for (name, value) in pairs {
        let header_name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| anyhow::anyhow!("RPC_HEADERS has an invalid header name `{name}`"))?;
        let mut header_value = reqwest::header::HeaderValue::from_str(&value)
            .map_err(|_| anyhow::anyhow!("RPC_HEADERS value for `{name}` is not valid"))?;
        header_value.set_sensitive(true);
        headers.append(header_name, header_value);
    }
    Ok(headers)
}

/// Per-client RPC rate limiter.
///
/// Each client (session or token) gets its own sliding-window bucket, while a
/// shared global bucket acts as an outer bound on total throughput so a single
/// noisy client cannot starve the others.
#[derive(Clone)]
pub struct RpcRateLimiter {
    limit_per_min: usize,
    global_limit_per_min: usize,
    per_client: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
    global: Arc<Mutex<VecDeque<Instant>>>,
}

impl RpcRateLimiter {
    pub fn new(limit_per_min: usize) -> Self {
        let limit_per_min = limit_per_min.max(1);
        Self {
            limit_per_min,
            global_limit_per_min: limit_per_min,
            per_client: Arc::new(Mutex::new(HashMap::new())),
            global: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    /// Sets the outer global cap (total requests per minute across all clients).
    pub fn with_global_limit(mut self, global_limit_per_min: usize) -> Self {
        self.global_limit_per_min = global_limit_per_min.max(1);
        self
    }

    /// Attempts to consume one request for `client_key`.
    ///
    /// Returns `Ok(())` when allowed, or `Err(retry_after)` with the number of
    /// seconds the caller should wait before retrying.
    pub fn try_consume(&self, client_key: &str) -> Result<(), u64> {
        let now = Instant::now();
        let window = Duration::from_secs(60);

        // Check and trim per-client state outside the global bucket. This is
        // deliberately performed before consuming either budget so rejected
        // clients cannot drain the shared limit.
        let mut per_client: MutexGuard<'_, HashMap<String, VecDeque<Instant>>> =
            self.per_client.lock().unwrap_or_else(|e| e.into_inner());

        per_client.retain(|_, recent| {
            recent.retain(|ts| now.duration_since(*ts) < window);
            !recent.is_empty()
        });

        let recent = per_client.entry(client_key.to_string()).or_default();
        recent.retain(|ts| now.duration_since(*ts) < window);
        if recent.len() >= self.limit_per_min {
            return Err(retry_after(recent, now, window));
        }

        // Outer bound: total throughput across all clients.
        {
            let mut global: MutexGuard<'_, VecDeque<Instant>> =
                self.global.lock().unwrap_or_else(|e| e.into_inner());
            global.retain(|ts| now.duration_since(*ts) < window);
            if global.len() >= self.global_limit_per_min {
                return Err(retry_after(&global, now, window));
            }
            global.push_back(now);
        }

        recent.push_back(now);
        Ok(())
    }
}

fn retry_after(recent: &VecDeque<Instant>, now: Instant, window: Duration) -> u64 {
    match recent.front() {
        Some(oldest) => {
            let elapsed = now.duration_since(*oldest);
            window.saturating_sub(elapsed).as_secs().max(1)
        }
        None => window.as_secs().max(1),
    }
}

#[derive(Clone)]
pub struct RpcClient {
    http: reqwest::Client,
    urls: Vec<String>,
}

pub enum SimOutcome {
    Ok {
        result_xdr: String,
        events: Vec<String>,
        min_resource_fee: Option<String>,
        latest_ledger: i64,
    },
    Error(String),
}

#[derive(Deserialize)]
struct RpcEnvelope {
    result: Option<SimulateResult>,
    error: Option<RpcError>,
}

#[derive(Deserialize)]
struct RpcError {
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SimulateResult {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    results: Option<Vec<SimResultItem>>,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    min_resource_fee: Option<String>,
    #[serde(default)]
    latest_ledger: i64,
}

#[derive(Deserialize)]
struct SimResultItem {
    xdr: String,
}

impl RpcClient {
    pub fn new(url: impl Into<String>, timeout_secs: u64) -> Self {
        Self::with_urls(vec![url.into()], timeout_secs)
    }

    pub fn with_urls(urls: Vec<String>, timeout_secs: u64) -> Self {
        Self::with_urls_and_headers(urls, timeout_secs, reqwest::header::HeaderMap::new())
    }

    pub fn with_urls_and_headers(
        urls: Vec<String>,
        timeout_secs: u64,
        headers: reqwest::header::HeaderMap,
    ) -> Self {
        assert!(!urls.is_empty(), "at least one RPC URL is required");
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .default_headers(headers)
            .build()
            .expect("failed to build HTTP client");
        Self {
            http,
            urls,
        }
    }

    pub async fn simulate(&self, tx_xdr: &str) -> anyhow::Result<SimOutcome> {
        let req = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "simulateTransaction",
            "params": { "transaction": tx_xdr }
        });
        let env: RpcEnvelope = self.post_json(&req).await?;

        if let Some(e) = env.error {
            return Err(anyhow::anyhow!("rpc error: {}", e.message));
        }
        let result = env
            .result
            .ok_or_else(|| anyhow::anyhow!("rpc returned no result"))?;
        if let Some(err) = result.error {
            return Ok(SimOutcome::Error(err));
        }
        let events = result.events.clone();
        let min_resource_fee = result.min_resource_fee.clone();
        match result.results.and_then(|mut v| v.drain(..).next()) {
            Some(item) => Ok(SimOutcome::Ok {
                result_xdr: item.xdr,
                events,
                min_resource_fee,
                latest_ledger: result.latest_ledger,
            }),
            None => Ok(SimOutcome::Error("simulation returned no value".into())),
        }
    }

    async fn post_json<T>(&self, req: &impl Serialize) -> anyhow::Result<T>
    where
        T: for<'de> Deserialize<'de>,
    {
        let mut last_error: Option<anyhow::Error> = None;
        for url in &self.urls {
            for attempt in 0..3 {
                let response = match self.http.post(url).json(req).send().await {
                    Ok(response) => response,
                    Err(error) => {
                        last_error = Some(error.into());
                        if attempt < 2 {
                            tokio::time::sleep(Duration::from_millis(100 * (attempt as u64 + 1)))
                                .await;
                        }
                        continue;
                    }
                };

                let retry_after = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| parse_retry_after(value));
                let status = response.status();
                if status.is_success() {
                    return response
                        .json::<T>()
                        .await
                        .map_err(Into::into);
                }

                if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    last_error = Some(anyhow::anyhow!(
                        "RPC endpoint {url} returned HTTP {status}"
                    ));
                    if attempt < 2 {
                        let delay = retry_after.unwrap_or(Duration::from_millis(
                            100 * (attempt as u64 + 1),
                        ));
                        tokio::time::sleep(delay.min(Duration::from_secs(60))).await;
                    }
                    continue;
                }

                return Err(anyhow::anyhow!(
                    "RPC endpoint {url} returned HTTP {status}"
                ));
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("RPC request failed")))
    }
}

fn parse_retry_after(value: &str) -> Option<Duration> {
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_clients_have_independent_budgets() {
        let limiter = RpcRateLimiter::new(2).with_global_limit(100);

        // Client A exhausts its own budget.
        assert!(limiter.try_consume("client-a").is_ok());
        assert!(limiter.try_consume("client-a").is_ok());
        assert!(limiter.try_consume("client-a").is_err());

        // Client B is unaffected by A's usage.
        assert!(limiter.try_consume("client-b").is_ok());
        assert!(limiter.try_consume("client-b").is_ok());
        assert!(limiter.try_consume("client-b").is_err());
    }

    #[test]
    fn global_cap_bounds_total_throughput() {
        let limiter = RpcRateLimiter::new(10).with_global_limit(2);
        assert!(limiter.try_consume("client-a").is_ok());
        assert!(limiter.try_consume("client-b").is_ok());
        // Global cap reached even though each client is under its own budget.
        assert!(limiter.try_consume("client-c").is_err());
    }

    #[test]
    fn limited_request_returns_retry_after_hint() {
        let limiter = RpcRateLimiter::new(1);
        assert!(limiter.try_consume("client-a").is_ok());
        let retry_after = limiter.try_consume("client-a").unwrap_err();
        assert!((1..=60).contains(&retry_after));
    }
}
