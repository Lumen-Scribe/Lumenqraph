//! Minimal Soroban RPC client for the read layer: `simulateTransaction` (to
//! execute contract view functions read-only) and `getNetwork` (so the API can
//! report which network it indexes).

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use stellar_xdr::curr::{
    ContractDataDurability, ContractExecutable, LedgerEntryData, LedgerKey, LedgerKeyContractCode,
    LedgerKeyContractData, Limits, ReadXdr, ScAddress, ScVal, WriteXdr,
};
use tokio::sync::OnceCell;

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

#[derive(Clone)]
pub struct RpcClient {
    http: reqwest::Client,
    urls: Vec<String>,
    /// The RPC's network passphrase, fetched once on first use. A deployment
    /// never changes network mid-flight, so a success is cached for good;
    /// failures are not cached, so a flaky first probe gets retried.
    passphrase: Arc<OnceCell<String>>,
}

/// The outcome of a simulation: either the result (base64 `ScVal`) plus the
/// events the call would emit and its estimated resource fee, or a contract- or
/// host-level error message.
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
    /// base64 `DiagnosticEvent`s the call would emit.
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerEntriesResult {
    #[serde(default)]
    entries: Option<Vec<LedgerEntryItem>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerEntryItem {
    xdr: String,
    #[serde(default)]
    last_modified_ledger_seq: i64,
}

#[derive(Deserialize)]
struct LedgerEntriesEnvelope {
    result: Option<LedgerEntriesResult>,
    error: Option<RpcError>,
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
            passphrase: Arc::new(OnceCell::new()),
        }
    }

    /// The network passphrase this RPC serves, e.g.
    /// `"Public Global Stellar Network ; September 2015"`. `None` if the RPC
    /// can't be reached right now (in which case a later call retries).
    pub async fn network_passphrase(&self) -> Option<String> {
        self.passphrase
            .get_or_try_init(|| async {
                #[derive(Deserialize)]
                struct Network {
                    passphrase: String,
                }
                let req = serde_json::json!({
                    "jsonrpc": "2.0", "id": 1, "method": "getNetwork"
                });
                #[derive(Deserialize)]
                struct Env {
                    result: Option<Network>,
                }
                let env: Env = self.post_json(&req).await?;
                env.result
                    .map(|n| n.passphrase)
                    .ok_or_else(|| anyhow::anyhow!("rpc returned no network"))
            })
            .await
            .ok()
            .cloned()
    }

    /// The cached network passphrase, without any RPC I/O. `None` until a probe
    /// has succeeded (see [`RpcClient::warm_network_passphrase`]).
    pub fn cached_network_passphrase(&self) -> Option<String> {
        self.passphrase.get().cloned()
    }

    /// Resolve the passphrase in the background, retrying with capped backoff
    /// until the RPC answers. Request handlers never wait on this.
    pub async fn warm_network_passphrase(&self) {
        let mut delay = Duration::from_secs(1);
        while self.network_passphrase().await.is_none() {
            tracing::warn!(
                retry_in_secs = delay.as_secs(),
                "rpc network passphrase unavailable, retrying"
            );
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(60));
        }
    }

    /// Simulate a base64 transaction envelope. `Ok(SimOutcome::Error)` carries a
    /// client-facing message (e.g. the function trapped); `Err` is transport.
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
            None => Ok(SimOutcome::Error(
                "simulation returned no result value".to_string(),
            )),
        }
    }

    /// Fetch and XDR-decode a single ledger entry by key, with the ledger it was
    /// last modified at. `None` if absent.
    async fn get_ledger_entry(
        &self,
        key: &LedgerKey,
    ) -> anyhow::Result<Option<(LedgerEntryData, i64)>> {
        let key_b64 = key
            .to_xdr_base64(Limits::none())
            .map_err(|e| anyhow::anyhow!("encode ledger key: {e}"))?;
        let req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getLedgerEntries",
            "params": { "keys": [key_b64] }
        });
        let env: LedgerEntriesEnvelope = self.post_json(&req).await?;

        if let Some(e) = env.error {
            return Err(anyhow::anyhow!("rpc error: {}", e.message));
        }
        let result = env
            .result
            .ok_or_else(|| anyhow::anyhow!("rpc returned no result"))?;
        let Some(first) = result.entries.unwrap_or_default().into_iter().next() else {
            return Ok(None);
        };
        let data = LedgerEntryData::from_xdr_base64(&first.xdr, Limits::none())
            .map_err(|e| anyhow::anyhow!("decode ledger entry: {e}"))?;
        Ok(Some((data, first.last_modified_ledger_seq)))
    }

    /// Fetch a contract's deployed WASM (hex hash, raw bytes, and last modified ledger seq).
    /// Returns `Ok(None)` for contracts with no WASM (e.g. a Stellar Asset Contract)
    /// or when the ledger entries are not found.
    pub async fn get_contract_wasm(
        &self,
        contract_id: &str,
    ) -> anyhow::Result<Option<(String, Vec<u8>, i64)>> {
        let addr = ScAddress::from_str(contract_id)
            .map_err(|e| anyhow::anyhow!("invalid contract id {contract_id}: {e}"))?;

        let instance_key = LedgerKey::ContractData(LedgerKeyContractData {
            contract: addr,
            key: ScVal::LedgerKeyContractInstance,
            durability: ContractDataDurability::Persistent,
        });
        let Some((entry, ledger_seq)) = self.get_ledger_entry(&instance_key).await? else {
            return Ok(None);
        };
        let wasm_hash = match entry {
            LedgerEntryData::ContractData(cd) => match cd.val {
                ScVal::ContractInstance(inst) => match inst.executable {
                    ContractExecutable::Wasm(hash) => hash,
                    ContractExecutable::StellarAsset => return Ok(None),
                },
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };

        let hash_hex = hex::encode(wasm_hash.0);
        let code_key = LedgerKey::ContractCode(LedgerKeyContractCode { hash: wasm_hash });
        let Some((entry, _)) = self.get_ledger_entry(&code_key).await? else {
            return Ok(None);
        };
        match entry {
            LedgerEntryData::ContractCode(cc) => Ok(Some((hash_hex, cc.code.into(), ledger_seq))),
            _ => Ok(None),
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
                            tokio::time::sleep(Duration::from_millis(
                                100 * (attempt as u64 + 1),
                            ))
                            .await;
                        }
                        continue;
                    }
                };

                let retry_after = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.trim().parse::<u64>().ok())
                    .map(Duration::from_secs);
                let status = response.status();
                if status.is_success() {
                    return response.json::<T>().await.map_err(Into::into);
                }

                if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    last_error =
                        Some(anyhow::anyhow!("RPC endpoint {url} returned HTTP {status}"));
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

#[cfg(test)]
mod passphrase_cache_tests {
    use super::*;

    /// `/health` reads the cache on the request path, so an unresolved
    /// passphrase must be reported immediately without touching the RPC.
    #[test]
    fn cached_passphrase_is_none_before_any_probe() {
        let client = RpcClient::new("http://127.0.0.1:1", 1);
        assert!(client.cached_network_passphrase().is_none());
    }
}
