//! Database schema versioning shared by every service.
//!
//! Migrations are applied by one explicit step (`lumenqraph-indexer migrate`),
//! run as a compose init container, a Fly `release_command`, or by
//! `run-all-in-one.sh`. Every other service only *verifies* the schema at
//! startup with [`check`]: it refuses to start against a database that is
//! missing migrations this binary was built with, and reports migrations it
//! doesn't know about (a newer binary has already upgraded the schema) so the
//! caller can warn about version skew.

use sqlx::migrate::Migrator;
use sqlx::PgPool;

/// The migrations embedded in every binary at build time.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// How the database schema relates to the migrations embedded in this binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaStatus {
    /// Exactly the embedded migrations are applied.
    Current,
    /// Every embedded migration is applied, plus newer ones this binary
    /// doesn't know about. Usually a rolling upgrade in progress; safe as long
    /// as the newer migrations are backwards compatible.
    Ahead { unknown_versions: Vec<i64> },
}

/// Why the database schema is incompatible with this binary.
#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error(
        "database schema is not initialized (no _sqlx_migrations table); \
         run `lumenqraph-indexer migrate` before starting this service"
    )]
    Uninitialized,
    #[error(
        "database schema is behind this binary: migrations {missing:?} are not applied; \
         run `lumenqraph-indexer migrate` before starting this service"
    )]
    Behind { missing: Vec<i64> },
    #[error(
        "migration {version} is recorded as failed (dirty); fix the database manually, \
         then re-run `lumenqraph-indexer migrate`"
    )]
    Dirty { version: i64 },
    #[error(
        "migration {version} was applied with different contents than the one embedded \
         in this binary (checksum mismatch)"
    )]
    ChecksumMismatch { version: i64 },
    #[error("failed to read applied migrations: {0}")]
    Database(#[from] sqlx::Error),
}

/// Compare the migrations applied to the database with [`MIGRATOR`].
///
/// Read-only: it never creates or alters anything, so it is safe to call from
/// every service on every start.
pub async fn check(pool: &PgPool) -> Result<SchemaStatus, SchemaError> {
    let embedded: Vec<(i64, &[u8])> = MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .map(|m| (m.version, &*m.checksum))
        .collect();
    check_against(pool, &embedded).await
}

/// [`check`] against an explicit `(version, checksum)` list, so tests can
/// exercise every database state without depending on the real migrations.
async fn check_against(
    pool: &PgPool,
    embedded: &[(i64, &[u8])],
) -> Result<SchemaStatus, SchemaError> {
    let table_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
            .fetch_one(pool)
            .await?;
    if !table_exists {
        return Err(SchemaError::Uninitialized);
    }

    let applied: Vec<AppliedMigration> =
        sqlx::query_as("SELECT version, success, checksum FROM _sqlx_migrations ORDER BY version")
            .fetch_all(pool)
            .await?;

    classify(&applied, embedded)
}

/// One row of `_sqlx_migrations`: `(version, success, checksum)`.
type AppliedMigration = (i64, bool, Vec<u8>);

/// Pure comparison behind [`check`]: classify the applied migrations against
/// the embedded `(version, checksum)` list.
///
/// Order of precedence: a dirty (failed) row first, then a checksum mismatch,
/// then missing versions (behind), then unknown versions (ahead).
fn classify(
    applied: &[AppliedMigration],
    embedded: &[(i64, &[u8])],
) -> Result<SchemaStatus, SchemaError> {
    if let Some((version, _, _)) = applied.iter().find(|(_, success, _)| !success) {
        return Err(SchemaError::Dirty { version: *version });
    }

    let mut missing = Vec::new();
    for (version, embedded_checksum) in embedded {
        match applied.iter().find(|(v, _, _)| v == version) {
            None => missing.push(*version),
            Some((_, _, checksum)) if checksum.as_slice() != *embedded_checksum => {
                return Err(SchemaError::ChecksumMismatch { version: *version });
            }
            Some(_) => {}
        }
    }
    if !missing.is_empty() {
        return Err(SchemaError::Behind { missing });
    }

    let unknown_versions: Vec<i64> = applied
        .iter()
        .map(|(v, _, _)| *v)
        .filter(|v| !embedded.iter().any(|(e, _)| e == v))
        .collect();
    if unknown_versions.is_empty() {
        Ok(SchemaStatus::Current)
    } else {
        Ok(SchemaStatus::Ahead { unknown_versions })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &[u8] = b"checksum-a";
    const B: &[u8] = b"checksum-b";
    const C: &[u8] = b"checksum-c";
    const HINT: &str = "lumenqraph-indexer migrate";

    /// The migrations "embedded in the binary" for these tests.
    fn embedded() -> Vec<(i64, &'static [u8])> {
        vec![(1, A), (2, B), (3, C)]
    }

    fn row(version: i64, success: bool, checksum: &[u8]) -> AppliedMigration {
        (version, success, checksum.to_vec())
    }

    fn status(applied: &[AppliedMigration]) -> SchemaStatus {
        classify(applied, &embedded()).unwrap()
    }

    fn error(applied: &[AppliedMigration]) -> SchemaError {
        classify(applied, &embedded()).unwrap_err()
    }

    fn missing_of(err: SchemaError) -> Vec<i64> {
        match err {
            SchemaError::Behind { missing } => missing,
            other => panic!("expected Behind, got {other:?}"),
        }
    }

    fn dirty_of(err: SchemaError) -> i64 {
        match err {
            SchemaError::Dirty { version } => version,
            other => panic!("expected Dirty, got {other:?}"),
        }
    }

    fn mismatch_of(err: SchemaError) -> i64 {
        match err {
            SchemaError::ChecksumMismatch { version } => version,
            other => panic!("expected ChecksumMismatch, got {other:?}"),
        }
    }

    // ── pure classification (runs without a database) ───────────────────────

    #[test]
    fn fully_migrated_is_current() {
        let applied = vec![row(1, true, A), row(2, true, B), row(3, true, C)];
        assert_eq!(status(&applied), SchemaStatus::Current);
    }

    #[test]
    fn database_ahead_of_binary_reports_unknown_versions() {
        let applied = vec![
            row(1, true, A),
            row(2, true, B),
            row(3, true, C),
            row(4, true, b"new"),
            row(5, true, b"newer"),
        ];
        let expected = SchemaStatus::Ahead {
            unknown_versions: vec![4, 5],
        };
        assert_eq!(status(&applied), expected);
    }

    #[test]
    fn database_behind_binary_lists_missing_versions() {
        let applied = vec![row(1, true, A)];
        assert_eq!(missing_of(error(&applied)), vec![2, 3]);
    }

    #[test]
    fn empty_migrations_table_is_behind_by_everything() {
        assert_eq!(missing_of(error(&[])), vec![1, 2, 3]);
    }

    #[test]
    fn dirty_migration_row_is_rejected() {
        let applied = vec![row(1, true, A), row(2, false, B), row(3, true, C)];
        assert_eq!(dirty_of(error(&applied)), 2);
    }

    #[test]
    fn dirty_row_takes_precedence_over_missing_versions() {
        let applied = vec![row(1, false, A)];
        assert_eq!(dirty_of(error(&applied)), 1);
    }

    #[test]
    fn checksum_mismatch_is_rejected() {
        let applied = vec![row(1, true, A), row(2, true, b"x"), row(3, true, C)];
        assert_eq!(mismatch_of(error(&applied)), 2);
    }

    #[test]
    fn behind_and_ahead_at_once_is_behind() {
        // A gap in the middle (version 2 missing) is still "behind" even when
        // newer unknown migrations exist.
        let applied = vec![row(1, true, A), row(3, true, C), row(9, true, b"x")];
        assert_eq!(missing_of(error(&applied)), vec![2]);
    }

    #[test]
    fn behind_message_names_missing_versions_and_the_fix() {
        let msg = SchemaError::Behind {
            missing: vec![20261101, 20261102],
        }
        .to_string();
        assert!(msg.contains("20261101"), "got: {msg}");
        assert!(msg.contains("20261102"), "got: {msg}");
        assert!(msg.contains(HINT), "got: {msg}");
    }

    #[test]
    fn uninitialized_and_dirty_messages_include_a_hint() {
        let uninitialized = SchemaError::Uninitialized.to_string();
        assert!(uninitialized.contains(HINT), "got: {uninitialized}");
        let dirty = SchemaError::Dirty { version: 7 }.to_string();
        assert!(dirty.contains("migration 7"), "got: {dirty}");
        assert!(dirty.contains(HINT), "got: {dirty}");
    }

    // ── database-backed (run with `-- --ignored` and TEST_DATABASE_URL) ─────

    /// A throwaway schema holding only a hand-written `_sqlx_migrations`
    /// table. Nothing outside the schema is touched; it is dropped at the end.
    struct ScratchSchema {
        admin: PgPool,
        pool: PgPool,
        name: String,
    }

    impl ScratchSchema {
        async fn new() -> Self {
            use sqlx::postgres::PgPoolOptions;
            use sqlx::Executor;

            let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL");
            let admin = PgPoolOptions::new()
                .max_connections(1)
                .connect(&url)
                .await
                .expect("connect to TEST_DATABASE_URL");
            let name = format!("schema_check_{}", uuid::Uuid::new_v4().simple());
            let create = format!("CREATE SCHEMA \"{name}\"");
            sqlx::query(&create).execute(&admin).await.unwrap();

            let search_path = format!("SET search_path TO \"{name}\"");
            let pool = PgPoolOptions::new()
                .max_connections(1)
                .after_connect(move |conn, _meta| {
                    let search_path = search_path.clone();
                    Box::pin(async move {
                        conn.execute(search_path.as_str()).await?;
                        Ok(())
                    })
                })
                .connect(&url)
                .await
                .unwrap();
            Self { admin, pool, name }
        }

        async fn create_table(&self) {
            sqlx::query(
                "CREATE TABLE _sqlx_migrations (
                    version BIGINT PRIMARY KEY,
                    description TEXT NOT NULL DEFAULT '',
                    installed_on TIMESTAMPTZ NOT NULL DEFAULT now(),
                    success BOOLEAN NOT NULL,
                    checksum BYTEA NOT NULL,
                    execution_time BIGINT NOT NULL DEFAULT 0
                )",
            )
            .execute(&self.pool)
            .await
            .unwrap();
        }

        async fn insert(&self, version: i64, success: bool, checksum: &[u8]) {
            sqlx::query(
                "INSERT INTO _sqlx_migrations (version, success, checksum) VALUES ($1, $2, $3)",
            )
            .bind(version)
            .bind(success)
            .bind(checksum)
            .execute(&self.pool)
            .await
            .unwrap();
        }

        /// Record every migration of [`embedded`] as successfully applied.
        async fn apply_all(&self) {
            for (version, checksum) in embedded() {
                self.insert(version, true, checksum).await;
            }
        }

        async fn check(&self) -> Result<SchemaStatus, SchemaError> {
            check_against(&self.pool, &embedded()).await
        }

        async fn cleanup(self) {
            self.pool.close().await;
            let sql = format!("DROP SCHEMA IF EXISTS \"{}\" CASCADE", self.name);
            let _ = sqlx::query(&sql).execute(&self.admin).await;
            self.admin.close().await;
        }
    }

    #[tokio::test]
    #[ignore] // Requires TEST_DATABASE_URL
    async fn db_without_migrations_table_is_uninitialized() {
        let db = ScratchSchema::new().await;
        let res = db.check().await;
        db.cleanup().await;
        match res {
            Err(SchemaError::Uninitialized) => {}
            other => panic!("expected Uninitialized, got {other:?}"),
        }
    }

    #[tokio::test]
    #[ignore]
    async fn db_fully_migrated_is_current() {
        let db = ScratchSchema::new().await;
        db.create_table().await;
        db.apply_all().await;
        let res = db.check().await;
        db.cleanup().await;
        assert_eq!(res.unwrap(), SchemaStatus::Current);
    }

    #[tokio::test]
    #[ignore]
    async fn db_ahead_of_binary_warns_and_continues() {
        let db = ScratchSchema::new().await;
        db.create_table().await;
        db.apply_all().await;
        db.insert(4, true, b"future").await;
        let res = db.check().await;
        db.cleanup().await;
        let expected = SchemaStatus::Ahead {
            unknown_versions: vec![4],
        };
        assert_eq!(res.unwrap(), expected);
    }

    #[tokio::test]
    #[ignore]
    async fn db_behind_binary_fails_listing_missing_versions() {
        let db = ScratchSchema::new().await;
        db.create_table().await;
        db.insert(1, true, A).await;
        let res = db.check().await;
        db.cleanup().await;
        let err = res.unwrap_err();
        assert!(err.to_string().contains("[2, 3]"), "got: {err}");
        assert_eq!(missing_of(err), vec![2, 3]);
    }

    #[tokio::test]
    #[ignore]
    async fn db_with_empty_migrations_table_is_behind() {
        let db = ScratchSchema::new().await;
        db.create_table().await;
        let res = db.check().await;
        db.cleanup().await;
        assert_eq!(missing_of(res.unwrap_err()), vec![1, 2, 3]);
    }

    #[tokio::test]
    #[ignore]
    async fn db_with_dirty_migration_row_is_rejected() {
        let db = ScratchSchema::new().await;
        db.create_table().await;
        db.insert(1, true, A).await;
        db.insert(2, true, B).await;
        db.insert(3, false, C).await;
        let res = db.check().await;
        db.cleanup().await;
        assert_eq!(dirty_of(res.unwrap_err()), 3);
    }
}
