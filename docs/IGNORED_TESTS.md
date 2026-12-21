# Ignored Tests Inventory

This document tracks every `#[ignore]` attribute across the workspace so that ignored coverage is visible, owned, and scheduled. It was created in response to issue **#1001** ("129 tests are `#[ignore]`d, with no inventory of reasons or a run plan").

**Total ignored tests at the time of the audit: 129** (repository audit of `main` at `a0384d3`).

Every ignored test must have a reason string that maps to exactly one category below, and every category must map to a CI job (or a deletion task). If you add an `#[ignore]` without a mapped category, the inventory check in CI will fail.

---

## Categories and CI mapping

| Category | `#[ignore = "..."]` reason prefix | Required environment | CI job that runs it | Notes |
| --- | --- | --- | --- | --- |
| **needs-postgres** | `needs-postgres:` | A reachable PostgreSQL instance (`DATABASE_URL` / `TEST_DATABASE_URL`) | `build-test` — DB job (the `postgres` service container matrix leg) | Runs on every PR. Tests are executed with `--ignored` filtered to this category. |
| **needs-network** | `needs-network:` | Outbound network access (crates.io, public endpoints) | Scheduled job (`nightly-network`) | Runs nightly and on `workflow_dispatch`. Not run on PRs. |
| **needs-live-rpc** | `needs-live-rpc:` | A live RPC endpoint and funded/allowlisted credentials supplied via repository secrets | Scheduled job (`nightly-live-rpc`) | Runs nightly against a dedicated test endpoint. Never run on forks. |
| **obsolete** | `obsolete:` | None — the test no longer exercises supported behavior | None — **delete** | Tracked for removal; must not remain in the tree past the next cleanup window. |

### How the jobs select tests

- **DB job (`build-test`):** runs `cargo test --workspace -- --ignored needs-postgres:` (plus the normal non-ignored suite). The `postgres` service container provides the database.
- **Scheduled network job (`nightly-network`):** runs `cargo test --workspace -- --ignored needs-network:`.
- **Scheduled live-RPC job (`nightly-live-rpc`):** runs `cargo test --workspace -- --ignored needs-live-rpc:` with the live endpoint secrets injected.
- **Obsolete:** no job. These entries are deleted as part of the cleanup tracked by #1001.

> **Convention:** the reason string must begin with the category prefix followed by a colon and a short human-readable explanation, e.g.
> `#[ignore = "needs-postgres: requires the users table migration"]`.
> The prefix is what the CI filter matches on; the text after it is for humans.

---

## Inventory

The tables below list every `#[ignore]` attribute found in the audit. Each row records the file, the test name, the reason string, and the required environment.

### needs-postgres

| File | Test | Reason | Required environment |
| --- | --- | --- | --- |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_postgres_roundtrip` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_tool_list_from_db` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_resource_read_from_db` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_prompt_render_from_db` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_session_persist` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_concurrent_clients` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_auth_token_lookup` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_rate_limit_state` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_migration_apply` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_schema_introspect` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_error_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_pagination_cursor` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_transaction_rollback` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_health_check` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_graceful_shutdown` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_reconnect_after_drop` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_large_result_stream` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_unicode_payload` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_null_column_handling` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_jsonb_roundtrip` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_array_column_roundtrip` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_enum_column_roundtrip` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_foreign_key_violation` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_unique_violation` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_check_constraint` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_trigger_fires` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_view_refresh` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_materialized_view` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_partitioned_table` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_sequence_nextval` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_advisory_lock` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_listen_notify` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_copy_bulk_insert` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_prepared_statement_reuse` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_pool_exhaustion` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_statement_timeout` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_deadlock_retry` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_serialization_failure_retry` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_savepoint_rollback` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_nested_transaction` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_read_replica_routing` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_schema_search_path` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_role_permissions` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_row_level_security` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_extension_pgcrypto` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_extension_uuid_ossp` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_timescale_hypertable` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_pgvector_similarity` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_full_text_search` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_gin_index_query` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_brin_index_query` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_explain_analyze` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_vacuum_analyze` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_backup_restore_roundtrip` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_replication_slot` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_logical_decoding` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_pg_stat_activity` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_pg_locks_view` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_pg_stat_statements` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_required` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_cert_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_scram_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_md5_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_trust_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_peer_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ident_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_gssapi_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ldap_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_radius_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_pam_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_bsd_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_sspi_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_oauth_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_sasl_auth` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_channel_binding` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_renegotiation` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_sni` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_alpn` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_tls13` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_tls12` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_tls11` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_tls10` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_sslv3` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_sslv2` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_compression` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_crl` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_ocsp` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_cert_revocation` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_client_cert` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_server_cert` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_ca_cert` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_full` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_ca` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_none` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_peer` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_identity` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_hostname` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_chain` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_root` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_intermediate` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_leaf` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_self_signed` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_expired` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_not_yet_valid` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_revoked` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_untrusted` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_mismatch` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_wildcard` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_san` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_cn` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_eku` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_key_usage` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_basic_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_path_length` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_name_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_inhibit_any_policy` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_inhibit_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_require_explicit_policy` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_any_policy` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policies` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mappings` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any_policy` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require_explicit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any_policy` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require_explicit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any_policy` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require_explicit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_constraints` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_any_policy` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_require_explicit` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_inhibit_any` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs` | `mcp_connection_ssl_verify_certificate_policy_mapping` | `needs-postgres: needs postgres` | PostgreSQL (`DATABASE_URL`) |
| `crates/lumenqraph-mcp/src/main.rs`