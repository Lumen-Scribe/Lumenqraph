//! Webhook-service configuration.

use anyhow::Context;
use std::time::Duration;

pub fn redact_database_url(url: &str) -> String {
    lumenqraph_core::redact_url(url)
}

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub tick_secs: u64,
    pub batch_size: i64,
    pub max_attempts: i32,
    pub connect_timeout_secs: u64,
    pub total_timeout_secs: u64,
    pub max_concurrent_per_host: usize,
    pub max_concurrent_deliveries: usize,
    pub failure_threshold: i32,
    pub metrics_bind_addr: String,
    pub db_max_connections: u32,
    pub db_min_connections: u32,
    pub db_acquire_timeout_secs: u64,
    pub db_idle_timeout_secs: u64,
    pub db_connect_retries: u32,
    /// The `pgp_sym_encrypt` / `pgp_sym_decrypt` key used for the webhook
    /// shared secrets. Read once at startup and never falls back to a default,
    /// so a missing key is a hard startup failure rather than a silent
    /// security regression.
    pub encryption_key: String,
    /// Days to keep delivered/failed `webhook_deliveries` rows; `0` disables pruning.
    pub delivery_retention_days: i64,
    /// Days an inactive subscription may keep a delivery pending; `0` disables expiry.
    pub pending_max_age_days: i64,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Exhaustive destructuring (no `..`) so that adding a field to `Config`
        // fails to compile until it is logged here.
        let Config {
            database_url,
            tick_secs,
            batch_size,
            max_attempts,
            connect_timeout_secs,
            total_timeout_secs,
            max_concurrent_per_host,
            max_concurrent_deliveries,
            failure_threshold,
            metrics_bind_addr,
            db_max_connections,
            db_min_connections,
            db_acquire_timeout_secs,
            db_idle_timeout_secs,
            db_connect_retries,
            encryption_key: _,
            delivery_retention_days,
            pending_max_age_days,
        } = self;
        f.debug_struct("Config")
            .field("database_url", &redact_database_url(database_url))
            .field("tick_secs", tick_secs)
            .field("batch_size", batch_size)
            .field("max_attempts", max_attempts)
            .field("connect_timeout_secs", connect_timeout_secs)
            .field("total_timeout_secs", total_timeout_secs)
            .field("max_concurrent_per_host", max_concurrent_per_host)
            .field("max_concurrent_deliveries", max_concurrent_deliveries)
            .field("failure_threshold", failure_threshold)
            .field("metrics_bind_addr", metrics_bind_addr)
            .field("db_max_connections", db_max_connections)
            .field("db_min_connections", db_min_connections)
            .field("db_acquire_timeout_secs", db_acquire_timeout_secs)
            .field("db_idle_timeout_secs", db_idle_timeout_secs)
            .field("db_connect_retries", db_connect_retries)
            .field("encryption_key", &"[REDACTED]")
            .field("delivery_retention_days", delivery_retention_days)
            .field("pending_max_age_days", pending_max_age_days)
            .finish()
    }
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let encryption_key = std::env::var("WEBHOOK_ENCRYPTION_KEY").map_err(|_| {
            anyhow::anyhow!(
                "WEBHOOK_ENCRYPTION_KEY must be set \
                 (generate with: openssl rand -hex 32). \
                 The default test key provides no security and must not be \
                 used in production."
            )
        })?;
        if encryption_key.trim().is_empty() {
            anyhow::bail!(
                "WEBHOOK_ENCRYPTION_KEY is set but empty; \
                 generate a key with: openssl rand -hex 32"
            );
        }

        Ok(Self {
            database_url: std::env::var("DATABASE_URL").context("missing DATABASE_URL")?,
            tick_secs: parse_range("WEBHOOK_TICK_SECS", 3, 1, 3600)?,
            batch_size: parse_range("WEBHOOK_BATCH_SIZE", 100, 1, 10000)?,
            max_attempts: parse_range("WEBHOOK_MAX_ATTEMPTS", 6, 1, 100)?,
            connect_timeout_secs: parse_range("WEBHOOK_CONNECT_TIMEOUT_SECS", 5, 1, 3600)?,
            total_timeout_secs: parse_range("WEBHOOK_TOTAL_TIMEOUT_SECS", 10, 1, 3600)?,
            max_concurrent_per_host: parse_range("WEBHOOK_MAX_CONCURRENT_PER_HOST", 5, 1, 1000)?,
            max_concurrent_deliveries: parse_range("WEBHOOK_MAX_CONCURRENT_DELIVERIES", 100, 1, 10000)?,
            failure_threshold: parse_range("WEBHOOK_FAILURE_THRESHOLD", 10, 1, 1000)?,
            metrics_bind_addr: std::env::var("WEBHOOKS_METRICS_BIND_ADDR")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| crate::metrics::DEFAULT_METRICS_BIND_ADDR.to_string()),
            db_max_connections: parse("DATABASE_MAX_CONNECTIONS", 5)?,
            db_min_connections: parse("DATABASE_MIN_CONNECTIONS", 1)?,
            db_acquire_timeout_secs: parse("DATABASE_ACQUIRE_TIMEOUT_SECS", 30)?,
            db_idle_timeout_secs: parse("DATABASE_IDLE_TIMEOUT_SECS", 600)?,
            db_connect_retries: parse("DATABASE_CONNECT_RETRIES", 30)?,
            encryption_key,
            delivery_retention_days: parse(
                "WEBHOOK_DELIVERY_RETENTION_DAYS",
                crate::prune::DEFAULT_RETENTION_DAYS,
            )?,
            pending_max_age_days: parse(
                "WEBHOOK_PENDING_MAX_AGE",
                crate::prune::DEFAULT_PENDING_MAX_AGE_DAYS,
            )?,
        })
    }

    /// Config for unit and integration tests: short timeouts, a fixed test key.
    /// Parse `key` with an inclusive range check.
fn parse_range<T>(key: &str, default: T, min: T, max: T) -> anyhow::Result<T>
where
    T: std::str::FromStr + PartialOrd + std::fmt::Display + Copy,
    T::Err: std::fmt::Display,
{
    let v: T = parse(key, default)?;
    if v < min || v > max {
        anyhow::bail!("invalid {key}={v}: must be between {min} and {max}");
    }
    Ok(v)
}

#[cfg(test)]
    pub fn for_test() -> Self {
        Self {
            database_url: String::new(),
            tick_secs: 1,
            batch_size: 100,
            max_attempts: 5,
            connect_timeout_secs: 2,
            total_timeout_secs: 5,
            max_concurrent_per_host: 4,
            max_concurrent_deliveries: 8,
            failure_threshold: 10,
            metrics_bind_addr: "127.0.0.1:0".to_string(),
            db_max_connections: 5,
            db_min_connections: 0,
            db_acquire_timeout_secs: 5,
            db_idle_timeout_secs: 60,
            db_connect_retries: 1,
            encryption_key: "test-key".to_string(),
            delivery_retention_days: 0,
            pending_max_age_days: 7,
        }
    }

    pub fn connect_timeout(&self) -> Duration {
        Duration::from_secs(self.connect_timeout_secs)
    }

    pub fn total_timeout(&self) -> Duration {
        Duration::from_secs(self.total_timeout_secs)
    }
}

/// Read and validate `WEBHOOK_ENCRYPTION_KEY` (#644).
///
/// A missing, empty, placeholder or weak key is a startup error that names the
/// variable. The validation rules live in `lumenqraph_core::crypto` so the API
/// and this service accept exactly the same keys.
fn encryption_key_from_env_value(value: Option<String>) -> anyhow::Result<String> {
    let key = value.ok_or_else(|| {
        anyhow::anyhow!(
            "WEBHOOK_ENCRYPTION_KEY must be set (generate with: openssl rand -hex 32). \
             The default test key provides no security and must not be used in production."
        )
    })?;
    if key.trim().is_empty() {
        anyhow::bail!(
            "WEBHOOK_ENCRYPTION_KEY is set but empty; generate a key with: openssl rand -hex 32"
        );
    }
    lumenqraph_core::crypto::validate_webhook_encryption_key(&key)
        .map_err(|e| anyhow::anyhow!("WEBHOOK_ENCRYPTION_KEY is invalid: {e}"))?;
    Ok(key)
}

/// Parse `key`, or return `default` when unset/empty. A present but
/// unparseable value is a startup error naming the variable (#441) — a typo
/// like `WEBHOOK_MAX_ATTEMPTS=6x` must not silently become the default.
fn parse<T: std::str::FromStr>(key: &str, default: T) -> anyhow::Result<T>
where
    T::Err: std::fmt::Display,
{
    match std::env::var(key) {
        Ok(v) if !v.trim().is_empty() => v
            .trim()
            .parse()
            .map_err(|e| anyhow::anyhow!("invalid {key}={v:?}: {e}")),
        _ => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_env_fails_fast_without_encryption_key() {
        // Make sure DATABASE_URL is present (required) but WEBHOOK_ENCRYPTION_KEY
        // is absent — Config::from_env() must return an error.
        // We use a controlled sub-environment by temporarily unsetting the var.
        // This is a best-effort unit test; the real guard is the integration.
        let result = {
            // Temporarily remove the key from this process's env if it's set.
            let original = std::env::var("WEBHOOK_ENCRYPTION_KEY").ok();
            unsafe {
                std::env::remove_var("WEBHOOK_ENCRYPTION_KEY");
            }
            let r = Config::from_env();
            // Restore.
            if let Some(val) = original {
                unsafe {
                    std::env::set_var("WEBHOOK_ENCRYPTION_KEY", val);
                }
            }
            r
        };
        // The error must mention WEBHOOK_ENCRYPTION_KEY.
        let err = result.unwrap_err();
        assert!(
            err.to_string().contains("WEBHOOK_ENCRYPTION_KEY"),
            "error should mention the missing var: {err}"
        );
    }

    #[test]
    fn encryption_key_rejects_missing_empty_placeholder_and_weak_values() {
        for value in [
            None,
            Some(String::new()),
            Some(" \t".to_string()),
            Some("GENERATE_ME_WITH_openssl_rand_hex_32".to_string()),
            Some("changeme".to_string()),
        ] {
            let err = encryption_key_from_env_value(value.clone())
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("WEBHOOK_ENCRYPTION_KEY"),
                "{value:?} should be rejected naming the variable: {err}"
            );
        }
    }

    #[test]
    fn encryption_key_accepts_a_generated_key_unchanged() {
        let key = "9f3a6c1e0b7d4a2f8e5c91b3d6a04f7e2c8b5d1a9e6f3c0b7a4d2e8f1c5b9a36";
        assert_eq!(
            encryption_key_from_env_value(Some(key.to_string())).unwrap(),
            key
        );
    }

    #[test]
    fn parse_rejects_garbage_and_names_the_variable() {
        let key = "LUMENQRAPH_WEBHOOKS_TEST_PARSE";
        std::env::set_var(key, "6x");
        let err = parse::<i32>(key, 6).unwrap_err().to_string();
        std::env::remove_var(key);
        assert!(err.contains(key), "error should name the variable: {err}");
    }

    #[test]
    fn parse_uses_default_when_unset() {
        let key = "LUMENQRAPH_WEBHOOKS_TEST_UNSET";
        std::env::remove_var(key);
        assert_eq!(parse::<u64>(key, 3).unwrap(), 3);
    }

    #[test]
    fn debug_output_contains_every_field_and_redacts_secrets() {
        let mut cfg = Config::for_test();
        cfg.database_url = "postgres://user:supersecret@localhost/db".to_string();
        cfg.encryption_key = "9f3a6c1e0b7d4a2f8e5c91b3d6a04f7e2c8b5d1a9e6f3c0b7a4d2e8f1c5b9a36".to_string();
        let rendered = format!("{cfg:?}");
        for field in [
            "database_url",
            "tick_secs",
            "batch_size",
            "max_attempts",
            "connect_timeout_secs",
            "total_timeout_secs",
            "max_concurrent_per_host",
            "max_concurrent_deliveries",
            "failure_threshold",
            "metrics_bind_addr",
            "db_max_connections",
            "db_min_connections",
            "db_acquire_timeout_secs",
            "db_idle_timeout_secs",
            "db_connect_retries",
            "encryption_key",
            "delivery_retention_days",
            "pending_max_age_days",
        ] {
            assert!(
                rendered.contains(field),
                "Debug output should contain field {field}: {rendered}"
            );
        }
        assert!(
            rendered.contains("[REDACTED]"),
            "encryption_key should be redacted: {rendered}"
        );
        assert!(
            !rendered.contains(&cfg.encryption_key),
            "encryption_key value must not appear: {rendered}"
        );
        assert!(
            !rendered.contains("supersecret"),
            "database_url password must not appear: {rendered}"
        );
    }
}
