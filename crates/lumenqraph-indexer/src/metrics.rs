//! Small in-process gauges exported on `/metrics` (#746).
//!
//! These report how many state-indexing candidates the per-cycle caps pushed to
//! a later cycle. A persistently non-zero value means the caps are binding.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static DEFERRED_STATE_CONTRACTS: AtomicU64 = AtomicU64::new(0);
static DEFERRED_STATE_KEYS: AtomicU64 = AtomicU64::new(0);
static HEARTBEAT_TIMESTAMP_SECONDS: AtomicU64 = AtomicU64::new(0);
static RETENTION_CUTOFF_LEDGER: AtomicU64 = AtomicU64::new(0);

/// Record the current Unix timestamp (in seconds) as the poll-loop heartbeat.
pub fn record_heartbeat() {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    record_heartbeat_timestamp(secs);
}

/// Record an explicit Unix timestamp (in seconds) as the poll-loop heartbeat.
pub fn record_heartbeat_timestamp(secs: u64) {
    HEARTBEAT_TIMESTAMP_SECONDS.store(secs, Ordering::Relaxed);
}

/// Record how many contracts were deferred in the current cycle.
pub fn record_deferred_state_contracts(n: u64) {
    DEFERRED_STATE_CONTRACTS.store(n, Ordering::Relaxed);
}

/// Record how many storage keys were deferred in the current cycle.
pub fn record_deferred_state_keys(n: u64) {
    DEFERRED_STATE_KEYS.store(n, Ordering::Relaxed);
}

/// Record the effective retention cutoff ledger (rows at or below it are pruned).
pub fn record_retention_cutoff_ledger(ledger: i64) {
    RETENTION_CUTOFF_LEDGER.store(ledger.max(0) as u64, Ordering::Relaxed);
}

/// Append the gauges in Prometheus text format.
pub fn render(body: &mut String) {
    for (name, help, value) in [
        (
            "lumenqraph_indexer_state_contracts_deferred",
            "Contracts deferred to a later cycle by MAX_STATE_CONTRACTS_PER_CYCLE (current cycle)",
            &DEFERRED_STATE_CONTRACTS,
        ),
        (
            "lumenqraph_indexer_state_keys_deferred",
            "Storage keys deferred to a later cycle by MAX_STATE_KEYS_PER_CYCLE (current cycle)",
            &DEFERRED_STATE_KEYS,
        ),
        (
            "lumenqraph_indexer_heartbeat_timestamp_seconds",
            "Unix timestamp in seconds of the last poll loop iteration",
            &HEARTBEAT_TIMESTAMP_SECONDS,
        ),
        (
            "lumenqraph_indexer_retention_cutoff_ledger",
            "Effective retention cutoff ledger; rows at or below it are pruned",
            &RETENTION_CUTOFF_LEDGER,
        ),
    ] {
        body.push_str(&format!("# HELP {name} {help}\n# TYPE {name} gauge\n"));
        body.push_str(&format!("{name} {}\n", value.load(Ordering::Relaxed)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeat_timestamp_updates_and_renders() {
        record_heartbeat_timestamp(1_700_000_000);
        let mut body = String::new();
        render(&mut body);
        assert!(body.contains("# TYPE lumenqraph_indexer_heartbeat_timestamp_seconds gauge"));
        assert!(body.contains("lumenqraph_indexer_heartbeat_timestamp_seconds 1700000000\n"));

        record_heartbeat();
        let mut body_now = String::new();
        render(&mut body_now);
        let line = body_now
            .lines()
            .find(|l| l.starts_with("lumenqraph_indexer_heartbeat_timestamp_seconds "))
            .expect("heartbeat metric line present");
        let ts: u64 = line
            .split_whitespace()
            .nth(1)
            .expect("timestamp value")
            .parse()
            .expect("valid u64");
        assert!(ts > 1_700_000_000);
    }

    #[test]
    fn retention_cutoff_ledger_updates_and_renders() {
        record_retention_cutoff_ledger(12_345);
        let mut body = String::new();
        render(&mut body);
        assert!(body.contains("# TYPE lumenqraph_indexer_retention_cutoff_ledger gauge"));
        assert!(body.contains("lumenqraph_indexer_retention_cutoff_ledger 12345\n"));

        record_retention_cutoff_ledger(67_890);
        let mut body_updated = String::new();
        render(&mut body_updated);
        assert!(body_updated.contains("lumenqraph_indexer_retention_cutoff_ledger 67890\n"));
    }
}
