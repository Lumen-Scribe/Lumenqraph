use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use sqlx::postgres::PgPoolOptions;
use sqlx::Executor;
use tracing::{info, warn};

const ACQUIRE_BUCKETS: [f64; 10] = [
    0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.5, 1.0, 5.0, 30.0,
];

static DB_POOL_ACQUIRE_TIMEOUTS_TOTAL: AtomicU64 = AtomicU64::new(0);
static DB_POOL_ACQUIRE_DURATION: Mutex<AcquireHistogram> = Mutex::new(AcquireHistogram::new());

struct AcquireHistogram {
    counts: [u64; ACQUIRE_BUCKETS.len()],
    count: u64,
    sum: f64,
}

impl AcquireHistogram {
    const fn new() -> Self {
        Self {
            counts: [0; ACQUIRE_BUCKETS.len()],
            count: 0,
            sum: 0.0,
        }
    }

    fn observe(&mut self, elapsed: Duration) {
        let secs = elapsed.as_secs_f64();
        for (i, le) in ACQUIRE_BUCKETS.iter().enumerate() {
            if secs <= *le {
                self.counts[i] += 1;
            }
        }
        self.count += 1;
        self.sum += secs;
    }
}

/// Record a completed `pool.acquire()` duration.
pub fn observe_acquire_duration(elapsed: Duration) {
    let mut hist = DB_POOL_ACQUIRE_DURATION
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    hist.observe(elapsed);
}

/// Increment the pool acquire-timeout counter.
pub fn record_acquire_timeout() {
    DB_POOL_ACQUIRE_TIMEOUTS_TOTAL.fetch_add(1, Ordering::Relaxed);
}

/// Acquire a connection from `pool`, recording acquire latency and timeouts.
pub async fn acquire_conn(
    pool: &sqlx::PgPool,
) -> Result<sqlx::pool::PoolConnection<sqlx::Postgres>, sqlx::Error> {
    let start = Instant::now();
    let res = pool.acquire().await;
    observe_acquire_duration(start.elapsed());
    if matches!(&res, Err(sqlx::Error::PoolTimedOut)) {
        record_acquire_timeout();
    }
    res
}

/// Render `lumenqraph_db_pool_*` metrics in Prometheus text exposition format.
pub fn render_pool_metrics(body: &mut String, pool: &sqlx::PgPool) {
    let size = pool.size() as usize;
    let idle = pool.num_idle();
    let in_use = size.saturating_sub(idle);
    let max = pool.options().get_max_connections() as usize;

    body.push_str("# HELP lumenqraph_db_pool_connections Postgres connection pool connections by state\n");
    body.push_str("# TYPE lumenqraph_db_pool_connections gauge\n");
    body.push_str(&format!(
        "lumenqraph_db_pool_connections{{state=\"idle\"}} {idle}\n"
    ));
    body.push_str(&format!(
        "lumenqraph_db_pool_connections{{state=\"in_use\"}} {in_use}\n"
    ));
    body.push_str(&format!(
        "lumenqraph_db_pool_connections{{state=\"max\"}} {max}\n"
    ));

    body.push_str("# HELP lumenqraph_db_pool_acquire_timeouts_total Total Postgres pool acquire timeouts\n");
    body.push_str("# TYPE lumenqraph_db_pool_acquire_timeouts_total counter\n");
    body.push_str(&format!(
        "lumenqraph_db_pool_acquire_timeouts_total {}\n",
        DB_POOL_ACQUIRE_TIMEOUTS_TOTAL.load(Ordering::Relaxed)
    ));

    let (counts, count, sum) = {
        let hist = DB_POOL_ACQUIRE_DURATION
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        (hist.counts, hist.count, hist.sum)
    };
    body.push_str("# HELP lumenqraph_db_pool_acquire_duration_seconds Postgres pool acquire latency\n");
    body.push_str("# TYPE lumenqraph_db_pool_acquire_duration_seconds histogram\n");
    for (i, le) in ACQUIRE_BUCKETS.iter().enumerate() {
        body.push_str(&format!(
            "lumenqraph_db_pool_acquire_duration_seconds_bucket{{le=\"{le}\"}} {}\n",
            counts[i]
        ));
    }
    body.push_str(&format!(
        "lumenqraph_db_pool_acquire_duration_seconds_bucket{{le=\"+Inf\"}} {count}\n"
    ));
    body.push_str(&format!(
        "lumenqraph_db_pool_acquire_duration_seconds_sum {sum}\n"
    ));
    body.push_str(&format!(
        "lumenqraph_db_pool_acquire_duration_seconds_count {count}\n"
    ));
}

/// Common Postgres pool settings shared by every Lumenqraph service.
#[derive(Debug, Clone)]
pub struct DbConfig {
    pub max_connections: u32,
    pub min_connections: u32,
    pub acquire_timeout_secs: u64,
    pub idle_timeout_secs: u64,
    pub connect_retries: u32,
}

impl Default for DbConfig {
    fn default() -> Self {
        Self {
            max_connections: 10,
            min_connections: 0,
            acquire_timeout_secs: 30,
            idle_timeout_secs: 600,
            connect_retries: 30,
        }
    }
}

/// Delay before the first connection retry.
pub const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(1);
/// Upper bound for the doubling delay between connection retries.
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

/// The delay after `current`: doubled, capped at [`MAX_RETRY_DELAY`].
fn next_retry_delay(current: Duration) -> Duration {
    current.saturating_mul(2).min(MAX_RETRY_DELAY)
}

/// Default `lock_timeout` applied to the migration connection.
pub const DEFAULT_MIGRATION_LOCK_TIMEOUT: &str = "5s";
/// Default `statement_timeout` applied to the migration connection.
pub const DEFAULT_MIGRATION_STATEMENT_TIMEOUT: &str = "60s";

/// Timeouts applied to the migration connection before any migration runs.
///
/// A migration that cannot take its locks within `lock_timeout` fails fast
/// instead of queueing behind a long transaction and stalling traffic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationTimeouts {
    /// Postgres duration string, e.g. `5s`, `500ms`, `1min`.
    pub lock_timeout: String,
    /// Postgres duration string, e.g. `60s`, `1min`.
    pub statement_timeout: String,
}

impl Default for MigrationTimeouts {
    fn default() -> Self {
        Self {
            lock_timeout: DEFAULT_MIGRATION_LOCK_TIMEOUT.to_string(),
            statement_timeout: DEFAULT_MIGRATION_STATEMENT_TIMEOUT.to_string(),
        }
    }
}

impl MigrationTimeouts {
    /// Read `MIGRATION_LOCK_TIMEOUT` and `MIGRATION_STATEMENT_TIMEOUT` from the
    /// environment, falling back to the defaults when unset or empty.
    pub fn from_env() -> anyhow::Result<Self> {
        let lock_timeout = env_duration("MIGRATION_LOCK_TIMEOUT", DEFAULT_MIGRATION_LOCK_TIMEOUT)?;
        let statement_timeout = env_duration(
            "MIGRATION_STATEMENT_TIMEOUT",
            DEFAULT_MIGRATION_STATEMENT_TIMEOUT,
        )?;
        Ok(Self {
            lock_timeout,
            statement_timeout,
        })
    }
}

/// Read a Postgres duration string from `var`, validating it, or return
/// `default` when the variable is unset or empty.
fn env_duration(var: &str, default: &str) -> anyhow::Result<String> {
    match std::env::var(var) {
        Ok(value) if value.trim().is_empty() => Ok(default.to_string()),
        Ok(value) => {
            let value = value.trim().to_string();
            validate_pg_duration(var, &value)?;
            Ok(value)
        }
        Err(std::env::VarError::NotPresent) => Ok(default.to_string()),
        Err(std::env::VarError::NotUnicode(_)) => {
            Err(anyhow!("{var} must be valid UTF-8"))
        }
    }
}

/// Accept the Postgres duration forms we document: a positive integer
/// followed by a unit (`us`, `ms`, `s`, `min`, `h`, `d`), or `0`.
fn validate_pg_duration(var: &str, value: &str) -> anyhow::Result<()> {
    const UNITS: [&str; 6] = ["us", "ms", "s", "min", "h", "d"];
    let lower = value.to_ascii_lowercase();
    if lower == "0" {
        return Ok(());
    }
    let digits_len = lower
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if digits_len == 0 {
        return Err(anyhow!(
            "{var} must be a Postgres duration such as `5s`, `500ms` or `1min`, got {value:?}"
        ));
    }
    let unit = &lower[digits_len..];
    if !UNITS.contains(&unit) {
        return Err(anyhow!(
            "{var} must be a Postgres duration such as `5s`, `500ms` or `1min`, got {value:?}"
        ));
    }
    Ok(())
}

/// Apply the migration timeouts to `conn`.
///
/// `SET` is session-local, so this overrides the `statement_timeout = '15s'`
/// installed by [`pool_options`]'s `after_connect` hook on this connection.
pub async fn apply_migration_timeouts(
    conn: &mut sqlx::PgConnection,
    timeouts: &MigrationTimeouts,
) -> anyhow::Result<()> {
    // Values are validated by `MigrationTimeouts::from_env`, but quote them
    // anyway so a hand-built struct can never inject SQL.
    let lock = timeouts.lock_timeout.replace('\'', "''");
    let statement = timeouts.statement_timeout.replace('\'', "''");
    conn.execute(format!("SET lock_timeout = '{lock}'").as_str())
        .await
        .map_err(|e| anyhow!("failed to set lock_timeout to {lock:?}: {e}"))?;
    conn.execute(format!("SET statement_timeout = '{statement}'").as_str())
        .await
        .map_err(|e| anyhow!("failed to set statement_timeout to {statement:?}: {e}"))?;
    Ok(())
}

/// Run `migrator` on a dedicated connection with the migration timeouts
/// applied first. Both the indexer's `migrate` subcommand and its startup
/// migration path should go through this.
pub async fn run_migrations_with_timeouts(
    pool: &sqlx::PgPool,
    migrator: &sqlx::migrate::Migrator,
    timeouts: &MigrationTimeouts,
) -> anyhow::Result<()> {
    let mut conn = pool.acquire().await?;
    apply_migration_timeouts(&mut conn, timeouts).await?;
    migrator
        .run_direct(&mut *conn)
        .await
        .map_err(|e| anyhow!("migration failed: {e}"))?;
    Ok(())
}
=======

/// Connect with bounded exponential backoff so startup tolerates a database
/// becoming ready after the service process (common in compose deployments).
///
/// Error messages, logged or returned, never contain the password from
/// `database_url`.
pub async fn connect_with_retry(
    database_url: &str,
    config: &DbConfig,
) -> anyhow::Result<sqlx::PgPool> {
    retry_with_backoff(config.connect_retries, move || async move {
        pool_options(config)
            .connect(database_url)
            .await
            .map_err(|error| redact_credentials(&error.to_string(), database_url))
    })
    .await
    .map_err(|error| {
        anyhow!(
            "failed to connect to Postgres after {} retries: {error}",
            config.connect_retries
        )
    })
}

/// Pool settings applied to every connection attempt.
fn pool_options(config: &DbConfig) -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(config.max_connections)
        .min_connections(config.min_connections)
        .acquire_timeout(Duration::from_secs(config.acquire_timeout_secs))
        .idle_timeout(Duration::from_secs(config.idle_timeout_secs))
        // #648: pin every session to UTC so `timestamp`/`timestamptz`
        // comparisons never depend on the server's default TimeZone.
        .after_connect(|conn, _meta| {
            Box::pin(async move {
                conn.execute("SET TIME ZONE 'UTC'").await?;
                conn.execute("SET application_name = 'lumenqraph'").await?;
                conn.execute("SET statement_timeout = '15s'").await?;
                Ok(())
            })
        })
}

/// The retry loop behind [`connect_with_retry`], with the connector injected
/// so it can be tested with virtual time. Makes up to `retries + 1` attempts,
/// sleeping [`INITIAL_RETRY_DELAY`] after the first failure and doubling the
/// delay (capped at [`MAX_RETRY_DELAY`]) after each further one. Returns the
/// last error once the retries are exhausted.
async fn retry_with_backoff<T, E, F, Fut>(retries: u32, mut connect: F) -> Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    let mut attempt = 0;
    let mut retry_delay = INITIAL_RETRY_DELAY;
    loop {
        match connect().await {
            Ok(value) => {
                if attempt > 0 {
                    info!(attempt, "successfully connected to Postgres after retries");
                }
                return Ok(value);
            }
            Err(error) if attempt < retries => {
                attempt += 1;
                warn!(%error, attempt, max_retries = retries, retry_delay_secs = retry_delay.as_secs(), "failed to connect to Postgres, retrying");
                tokio::time::sleep(retry_delay).await;
                retry_delay = next_retry_delay(retry_delay);
            }
            Err(error) => return Err(error),
        }
    }
}

const REDACTED: &str = "***";

/// Remove every credential in `database_url` from `message`: the URL itself
/// (replaced by a password-free form), the userinfo password, and a
/// `password=` query parameter, in raw and percent-decoded form.
fn redact_credentials(message: &str, database_url: &str) -> String {
    let mut out = message.to_string();
    let Ok(parsed) = url::Url::parse(database_url) else {
        // Unparseable: never echo the URL at all.
        if !database_url.is_empty() {
            out = out.replace(database_url, "<database url>");
        }
        return out;
    };

    let mut secrets: Vec<String> = Vec::new();
    if let Some(password) = parsed.password() {
        secrets.push(password.to_string());
        secrets.push(percent_decode(password));
    }
    for (key, value) in parsed.query_pairs() {
        if key.eq_ignore_ascii_case("password") {
            secrets.push(value.into_owned());
        }
    }

    let mut safe_url = parsed.clone();
    if parsed.password().is_some() {
        let _ = safe_url.set_password(Some(REDACTED));
    }
    out = out.replace(database_url, safe_url.as_str());

    // Longest first, so a secret that contains another is removed whole.
    secrets.retain(|s| !s.is_empty());
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in &secrets {
        out = out.replace(secret.as_str(), REDACTED);
    }
    out
}

/// Decode `%XX` escapes; invalid escapes are kept as-is.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    /// These need a throwaway Postgres (run with `-- --ignored`):
    ///
    ///   TEST_DATABASE_URL=postgres://…/lumenqraph cargo test -p lumenqraph-core -- --ignored

    fn test_url() -> String {
        std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL")
    }

    /// #997: the migration connection gets the configured timeouts, overriding
    /// the pool's default `statement_timeout = '15s'`.
    #[tokio::test]
    #[ignore]
    async fn migration_connection_applies_timeouts() {
        let pool = connect_with_retry(&test_url(), &DbConfig::default())
            .await
            .unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let timeouts = MigrationTimeouts {
            lock_timeout: "2s".to_string(),
            statement_timeout: "45s".to_string(),
        };
        apply_migration_timeouts(&mut conn, &timeouts).await.unwrap();

        let lock: String = sqlx::query_scalar("SHOW lock_timeout")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        let statement: String = sqlx::query_scalar("SHOW statement_timeout")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert_eq!(lock, "2s");
        assert_eq!(statement, "45s");
    }

    /// #997: a migration blocked by a conflicting lock fails fast with a
    /// lock_timeout error instead of hanging.
    #[tokio::test]
    #[ignore]
    async fn blocked_migration_fails_fast_with_lock_timeout() {
        let pool = connect_with_retry(&test_url(), &DbConfig::default())
            .await
            .unwrap();
        let table = format!("lock_timeout_probe_{}", std::process::id());
        sqlx::query(&format!("DROP TABLE IF EXISTS {table}"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(&format!("CREATE TABLE {table} (id INT PRIMARY KEY)"))
            .execute(&pool)
            .await
            .unwrap();

        // Hold an ACCESS EXCLUSIVE lock on the table in an open transaction.
        let mut blocker = pool.acquire().await.unwrap();
        sqlx::query("BEGIN").execute(&mut *blocker).await.unwrap();
        sqlx::query(&format!("LOCK TABLE {table} IN ACCESS EXCLUSIVE MODE"))
            .execute(&mut *blocker)
            .await
            .unwrap();

        let mut conn = pool.acquire().await.unwrap();
        let timeouts = MigrationTimeouts {
            lock_timeout: "500ms".to_string(),
            statement_timeout: "30s".to_string(),
        };
        apply_migration_timeouts(&mut conn, &timeouts).await.unwrap();

        let start = Instant::now();
        let err = sqlx::query(&format!("ALTER TABLE {table} ADD COLUMN extra INT"))
            .execute(&mut *conn)
            .await
            .expect_err("ALTER TABLE should be blocked by the held lock");
        let elapsed = start.elapsed();

        let msg = err.to_string();
        assert!(
            msg.contains("lock timeout") || msg.contains("canceling statement"),
            "expected a lock_timeout error, got: {msg}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "migration should fail fast, took {elapsed:?}"
        );

        sqlx::query("ROLLBACK").execute(&mut *blocker).await.unwrap();
        drop(blocker);
        sqlx::query(&format!("DROP TABLE IF EXISTS {table}"))
            .execute(&pool)
            .await
            .unwrap();
    }

    #[test]
    fn migration_timeout_defaults_are_used_when_env_is_unset() {
        // `from_env` reads process env; assert the defaults directly so the
        // test is independent of the ambient environment.
        let defaults = MigrationTimeouts::default();
        assert_eq!(defaults.lock_timeout, "5s");
        assert_eq!(defaults.statement_timeout, "60s");
    }

    #[test]
    fn migration_timeout_validation_accepts_postgres_durations() {
        for ok in ["5s", "500ms", "1min", "2h", "100us", "1d", "0"] {
            assert!(validate_pg_duration("MIGRATION_LOCK_TIMEOUT", ok).is_ok(), "{ok}");
        }
        for bad in ["", "abc", "5", "5x", "-1s", "5 s", "1.5s"] {
            let err = validate_pg_duration("MIGRATION_LOCK_TIMEOUT", bad)
                .expect_err("should reject");
            assert!(
                err.to_string().contains("MIGRATION_LOCK_TIMEOUT"),
                "error should name the variable: {err}"
            );
        }
    }

    /// #648: every pooled connection runs in UTC, whatever the server default.
    #[tokio::test]
    #[ignore]
    async fn pooled_sessions_run_in_utc() {
        let pool = connect_with_retry(&test_url(), &DbConfig::default())
            .await
            .unwrap();
        let tz: String = sqlx::query_scalar("SHOW TIME ZONE")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(tz, "UTC");
    }

    /// #648: a `timestamptz` bound filter (the form `list_events` and `/stats`
    /// now use) selects the same rows regardless of the session time zone.
    /// The old `::timestamp` cast would drop the zone and shift the window.
    #[tokio::test]
    #[ignore]
    async fn timestamptz_filter_is_session_timezone_independent() {
        let pool = connect_with_retry(&test_url(), &DbConfig::default())
            .await
            .unwrap();
        let mut conn = pool.acquire().await.unwrap();
        sqlx::query("CREATE TEMP TABLE tz_probe (ts TIMESTAMPTZ NOT NULL)")
            .execute(&mut *conn)
            .await
            .unwrap();
        for ts in [
            "2026-03-01 00:00:00+00",
            "2026-03-01 12:00:00+00",
            "2026-03-02 00:00:00+00",
        ] {
            sqlx::query("INSERT INTO tz_probe (ts) VALUES ($1::timestamptz)")
                .bind(ts)
                .execute(&mut *conn)
                .await
                .unwrap();
        }
        let since = Utc.with_ymd_and_hms(2026, 3, 1, 10, 0, 0).unwrap();

        // A TEMP table lives on one connection, so every zone is queried on
        // that same connection. `SET TIME ZONE` is session-local, so each
        // iteration deliberately moves away from the UTC pooled default.
        for tz in ["UTC", "America/New_York", "Asia/Tokyo"] {
            sqlx::query(&format!("SET TIME ZONE '{tz}'"))
                .execute(&mut *conn)
                .await
                .unwrap();
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM tz_probe WHERE ($1::timestamptz IS NULL OR ts >= $1)",
            )
            .bind(since)
            .fetch_one(&mut *conn)
            .await
            .unwrap();
            assert_eq!(count, 2, "time zone {tz} changed the rows selected");
        }
    }

    #[tokio::test]
    async fn render_pool_metrics_exports_gauges_timeouts_and_histogram() {
        let pool = PgPoolOptions::new()
            .max_connections(7)
            .connect_lazy("postgres://localhost:5432/lumenqraph")
            .unwrap();
        observe_acquire_duration(Duration::from_millis(12));
        record_acquire_timeout();

        let mut body = String::new();
        render_pool_metrics(&mut body, &pool);

        assert!(body.contains("# TYPE lumenqraph_db_pool_connections gauge"));
        assert!(body.contains("lumenqraph_db_pool_connections{state=\"idle\"} 0\n"));
        assert!(body.contains("lumenqraph_db_pool_connections{state=\"in_use\"} 0\n"));
        assert!(body.contains("lumenqraph_db_pool_connections{state=\"max\"} 7\n"));
        assert!(body.contains("# TYPE lumenqraph_db_pool_acquire_timeouts_total counter"));
        assert!(body.contains("lumenqraph_db_pool_acquire_timeouts_total "));
        assert!(body.contains("# TYPE lumenqraph_db_pool_acquire_duration_seconds histogram"));
        assert!(body.contains("lumenqraph_db_pool_acquire_duration_seconds_bucket{le=\"0.025\"} "));
        assert!(body.contains("lumenqraph_db_pool_acquire_duration_seconds_bucket{le=\"+Inf\"} "));
        assert!(body.contains("lumenqraph_db_pool_acquire_duration_seconds_sum "));
        assert!(body.contains("lumenqraph_db_pool_acquire_duration_seconds_count "));
    }

    // ── connect_with_retry: retry / backoff / failure (#862) ────────────────

    use std::sync::atomic::AtomicU32;
    use std::sync::Arc;

    /// Run `retry_with_backoff` against a connector that fails `failures`
    /// times, returning the result, the attempt count, and the virtual time
    /// offset (seconds since start) of every attempt.
    async fn run_retry(
        retries: u32,
        failures: u32,
    ) -> (Result<&'static str, String>, u32, Vec<u64>) {
        let attempts = Arc::new(AtomicU32::new(0));
        let times = Arc::new(Mutex::new(Vec::new()));
        let start = tokio::time::Instant::now();
        let result = retry_with_backoff(retries, || {
            let attempts = attempts.clone();
            let times = times.clone();
            async move {
                times.lock().unwrap().push(start.elapsed().as_secs());
                let n = attempts.fetch_add(1, Ordering::SeqCst) + 1;
                if n <= failures {
                    Err(format!("attempt {n} failed"))
                } else {
                    Ok("pool")
                }
            }
        })
        .await;
        let times = times.lock().unwrap().clone();
        (result, attempts.load(Ordering::SeqCst), times)
    }

    #[tokio::test(start_paused = true)]
    async fn first_attempt_success_does_not_sleep() {
        let (result, attempts, times) = run_retry(5, 0).await;
        assert_eq!(result.unwrap(), "pool");
        assert_eq!(attempts, 1);
        assert_eq!(times, vec![0]);
    }

    #[tokio::test(start_paused = true)]
    async fn succeeds_after_n_failures() {
        let (result, attempts, times) = run_retry(10, 3).await;
        assert_eq!(result.unwrap(), "pool");
        assert_eq!(attempts, 4);
        // Delays 1s, 2s, 4s between attempts.
        assert_eq!(times, vec![0, 1, 3, 7]);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_after_connect_retries_with_the_last_error() {
        let (result, attempts, _) = run_retry(3, u32::MAX).await;
        assert_eq!(attempts, 4, "one initial attempt plus three retries");
        assert_eq!(result.unwrap_err(), "attempt 4 failed");
    }

    #[tokio::test(start_paused = true)]
    async fn zero_retries_means_a_single_attempt() {
        let (result, attempts, times) = run_retry(0, u32::MAX).await;
        assert!(result.is_err());
        assert_eq!(attempts, 1);
        assert_eq!(times, vec![0]);
    }

    #[tokio::test(start_paused = true)]
    async fn success_on_the_last_allowed_attempt() {
        let (result, attempts, _) = run_retry(3, 3).await;
        assert_eq!(result.unwrap(), "pool");
        assert_eq!(attempts, 4);
    }

    #[tokio::test(start_paused = true)]
    async fn backoff_doubles_and_caps_at_thirty_seconds() {
        let (_, _, times) = run_retry(8, u32::MAX).await;
        let gaps: Vec<u64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        assert_eq!(gaps, vec![1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn next_retry_delay_doubles_then_saturates() {
        let secs = Duration::from_secs;
        assert_eq!(next_retry_delay(secs(1)), secs(2));
        assert_eq!(next_retry_delay(secs(16)), MAX_RETRY_DELAY);
        assert_eq!(next_retry_delay(MAX_RETRY_DELAY), MAX_RETRY_DELAY);
        assert_eq!(next_retry_delay(Duration::MAX), MAX_RETRY_DELAY);
    }

    #[test]
    fn redaction_removes_the_userinfo_password() {
        let url = "postgres://indexer:hunter2-secret@db.internal:5432/lumenqraph";
        let safe = "postgres://indexer:***@db.internal:5432/lumenqraph";
        let msg = format!("connect {url}: password hunter2-secret rejected");
        let out = redact_credentials(&msg, url);
        assert!(!out.contains("hunter2-secret"), "got: {out}");
        assert!(out.contains(safe), "got: {out}");
    }

    #[test]
    fn redaction_handles_percent_encoded_passwords() {
        let url = "postgres://u:p%40ss%2Fw0rd@localhost/db";
        let out = redact_credentials("auth failed for p@ss/w0rd and p%40ss%2Fw0rd", url);
        assert!(!out.contains("p@ss/w0rd"), "got: {out}");
        assert!(!out.contains("p%40ss%2Fw0rd"), "got: {out}");
    }

    #[test]
    fn redaction_removes_a_password_query_parameter() {
        let url = "postgres://u@localhost/db?password=qwerty-123&sslmode=disable";
        let out = redact_credentials(&format!("bad url {url}"), url);
        assert!(!out.contains("qwerty-123"), "got: {out}");
    }

    #[test]
    fn redaction_never_echoes_an_unparseable_url() {
        let url = "not a url :secret@";
        let out = redact_credentials(&format!("invalid: {url}"), url);
        assert!(!out.contains("secret"), "got: {out}");
    }

    #[test]
    fn redaction_leaves_messages_without_credentials_alone() {
        let url = "postgres://u@localhost/db";
        assert_eq!(
            redact_credentials("connection refused", url),
            "connection refused"
        );
    }

    /// End to end: an unreachable database yields an error that names the
    /// retry count and contains no credentials.
    #[tokio::test]
    async fn connect_failure_message_is_credential_free() {
        let url = "postgres://lumen:Sup3rS3cretPw@127.0.0.1:1/lumenqraph";
        let config = DbConfig {
            acquire_timeout_secs: 1,
            connect_retries: 0,
            ..DbConfig::default()
        };
        let err = connect_with_retry(url, &config)
            .await
            .expect_err("port 1 is not a Postgres server");
        let msg = format!("{err:#}");
        assert!(msg.contains("after 0 retries"), "got: {msg}");
        assert!(!msg.contains("Sup3rS3cretPw"), "got: {msg}");
    }

    // ── documented defaults vs. code ───────────────────────────────────────

    fn repo_file(rel: &str) -> String {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join(rel);
        match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => panic!("read {}: {e}", path.display()),
        }
    }

    /// The first integer literal after `needle` in `src` (the default passed
    /// to the env helper next to the variable name).
    fn default_after(src: &str, needle: &str) -> u32 {
        let Some(pos) = src.find(needle) else {
            panic!("{needle} not found");
        };
        let rest = &src[pos + needle.len()..];
        let digits: String = rest
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit() || *c == '_')
            .filter(|c| *c != '_')
            .collect();
        match digits.parse() {
            Ok(n) => n,
            Err(_) => panic!("no default after {needle}"),
        }
    }

    /// (service row in docs/DEPLOYMENT.md, source file, max-connections needle,
    /// connect-retries needle).
    const SERVICES: [(&str, &str, &str, &str); 4] = [
        (
            "Indexer",
            "crates/lumenqraph-indexer/src/config.rs",
            "\"INDEXER_DATABASE_MAX_CONNECTIONS\",",
            "\"INDEXER_DATABASE_CONNECT_RETRIES\",",
        ),
        (
            "API",
            "crates/lumenqraph-api/src/config.rs",
            "env_range(\"DATABASE_MAX_CONNECTIONS\",",
            "env_range(\"DATABASE_CONNECT_RETRIES\",",
        ),
        (
            "MCP",
            "crates/lumenqraph-mcp/src/main.rs",
            "\"MCP_DATABASE_MAX_CONNECTIONS\",",
            "\"MCP_DATABASE_CONNECT_RETRIES\",",
        ),
        (
            "Webhooks",
            "crates/lumenqraph-webhooks/src/config.rs",
            "parse(\"DATABASE_MAX_CONNECTIONS\",",
            "parse(\"DATABASE_CONNECT_RETRIES\",",
        ),
    ];

    fn documented_max_connections(doc: &str, service: &str) -> u32 {
        let prefix = format!("| {service} |");
        let row = doc
            .lines()
            .find(|l| l.starts_with(&prefix))
            .unwrap_or_else(|| panic!("no `{prefix}` row in docs/DEPLOYMENT.md"));
        row.split('|')
            .nth(2)
            .and_then(|c| c.trim().parse().ok())
            .unwrap_or_else(|| panic!("bad max-connections cell in {row:?}"))
    }

    #[test]
    fn documented_pool_defaults_match_the_code() {
        let doc = repo_file("docs/DEPLOYMENT.md");
        let defaults = DbConfig::default();
        let mut total = 0;
        for (service, file, max_needle, retries_needle) in SERVICES {
            let src = repo_file(file);
            let documented = documented_max_connections(&doc, service);
            let in_code = default_after(&src, max_needle);
            assert_eq!(documented, in_code, "{service}: {file}");
            total += documented;

            let retries = default_after(&src, retries_needle);
            assert_eq!(retries, defaults.connect_retries, "{service}");
        }

        let total_row = doc
            .lines()
            .find(|l| l.starts_with("| **Total budget** |"))
            .expect("total budget row");
        let expected = format!("**{total}**");
        assert!(total_row.contains(&expected), "{total_row}");
    }

    #[test]
    fn documented_backoff_range_matches_the_code() {
        let doc = repo_file("docs/DEPLOYMENT.md");
        let range = format!(
            "({}\u{2013}{} seconds)",
            INITIAL_RETRY_DELAY.as_secs(),
            MAX_RETRY_DELAY.as_secs()
        );
        assert!(
            doc.contains(&range),
            "docs/DEPLOYMENT.md should describe the backoff as {range}"
        );
    }
}
