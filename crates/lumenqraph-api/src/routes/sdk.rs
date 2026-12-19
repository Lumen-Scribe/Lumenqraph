//! `GET /contracts/:id/sdk` — a generated, typed client for the contract.
//!
//! The client is generated on demand from the contract's on-chain interface
//! (see `lumenqraph_core::codegen`), so it is always in sync with what is
//! actually deployed — and `?version=N` generates from a historical interface
//! version, i.e. "the client your integration was built against before the
//! upgrade".

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use lumenqraph_core::codegen;
use sha2::Digest;
use serde::Deserialize;

use crate::error::{ApiError, ApiResult};
use crate::extract::ValidContractId;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SdkQuery {
    /// Target language: `ts` (default), `python`, or `rust`.
    lang: Option<String>,
    /// Generate from a historical interface version instead of the current one.
    version: Option<i32>,
}

/// The supported codegen languages, together with their content-type and file
/// extension.
enum Lang {
    TypeScript,
    Python,
    Rust,
}

impl Lang {
    fn from_str(s: &str) -> Option<Self> {
        match s {
            "ts" | "typescript" => Some(Self::TypeScript),
            "python" | "py" => Some(Self::Python),
            "rust" | "rs" => Some(Self::Rust),
            _ => None,
        }
    }

    fn content_type(&self) -> &'static str {
        match self {
            Self::TypeScript => "text/typescript; charset=utf-8",
            Self::Python => "text/x-python; charset=utf-8",
            Self::Rust => "text/x-rust; charset=utf-8",
        }
    }

    fn extension(&self) -> &'static str {
        match self {
            Self::TypeScript => "ts",
            Self::Python => "py",
            Self::Rust => "rs",
        }
    }
}

/// The download filename for generated code: `{contract_id}.{ext}` for the
/// current interface, `{contract_id}.v{version}.{ext}` for a historical one.
fn sdk_filename(contract_id: &str, version: Option<i32>, lang: &Lang) -> String {
    match version {
        Some(v) => format!("{contract_id}.v{v}.{}", lang.extension()),
        None => format!("{contract_id}.{}", lang.extension()),
    }
}

pub async fn contract_sdk(
    State(state): State<AppState>,
    headers: HeaderMap,
    ValidContractId(contract_id): ValidContractId,
    Query(q): Query<SdkQuery>,
) -> ApiResult<Response> {
    let lang_str = q.lang.as_deref().unwrap_or("ts");
    let lang = Lang::from_str(lang_str).ok_or_else(|| {
        ApiError::bad_request(format!(
            "unsupported lang {lang_str:?}; supported: ts, python, rust"
        ))
    })?;

    let spec = match q.version {
        Some(v) => state.specs.at_version(&state.pool, &contract_id, v).await?,
        None => state.specs.current(&state.pool, &contract_id).await?,
    };
    let Some(parsed) = spec.parsed.as_ref() else {
        // We stored a section we can't parse — our bug, not the caller's.
        return Err(ApiError::Internal(anyhow::anyhow!(
            "stored spec section could not be parsed"
        )));
    };

    let code = match lang {
        Lang::TypeScript => codegen::typescript_client(&contract_id, parsed),
        Lang::Python => codegen::python_client(&contract_id, parsed),
        Lang::Rust => codegen::rust_client(&contract_id, parsed),
    };
    let etag = format!("\"{}\"", hex::encode(sha2::Sha256::digest(code.as_bytes())));
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response());
    }

    let filename = sdk_filename(&contract_id, q.version, &lang);
    Ok((
        [
            (header::CONTENT_TYPE, lang.content_type().to_string()),
            (header::ETAG, etag),
            (header::CACHE_CONTROL, "public, max-age=300".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{filename}\""),
            ),
        ],
        code,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    //! Handler-level tests for `GET /contracts/:id/sdk` (#865). The spec
    //! cache is seeded with a real parsed interface, so generated output is
    //! compared byte-for-byte against the codegen functions a client would
    //! receive, through the same handler the route uses.
    use super::*;
    use crate::specs::CachedSpec;
    use stellar_xdr::curr::{
        Limits, ScSpecEntry, ScSpecFunctionV0, ScSpecTypeDef, ScSymbol, WriteXdr,
    };

    const CONTRACT_ID: &str = "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4";

    /// XDR for `fn balance() -> u32`.
    fn spec_section() -> Vec<u8> {
        let entry = ScSpecEntry::FunctionV0(ScSpecFunctionV0 {
            doc: "".try_into().unwrap(),
            name: ScSymbol("balance".try_into().unwrap()),
            inputs: vec![].try_into().unwrap(),
            outputs: vec![ScSpecTypeDef::U32].try_into().unwrap(),
        });
        entry.to_xdr(Limits::none()).unwrap()
    }

    fn parsed_spec() -> lumenqraph_core::ContractSpec {
        lumenqraph_core::ContractSpec::from_spec_xdr(&spec_section())
            .map(|p| p.spec)
            .expect("seed spec parses")
    }

    fn cached_spec(parsed: Option<lumenqraph_core::ContractSpec>) -> CachedSpec {
        CachedSpec {
            section: spec_section(),
            parsed,
            wasm_hash: "test-hash".to_string(),
        }
    }

    /// State whose spec cache serves `CONTRACT_ID` (current and version 2)
    /// without touching the lazy pool.
    fn seeded_state() -> AppState {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://test:test@localhost:5432/test")
            .unwrap();
        let state = crate::state::test_state(pool);
        state
            .specs
            .seed(CONTRACT_ID, cached_spec(Some(parsed_spec())));
        state
            .specs
            .seed_version(CONTRACT_ID, 2, cached_spec(Some(parsed_spec())));
        state
    }

    async fn get(
        state: AppState,
        lang: Option<&str>,
        version: Option<i32>,
        if_none_match: Option<&str>,
    ) -> ApiResult<Response> {
        let mut headers = HeaderMap::new();
        if let Some(etag) = if_none_match {
            headers.insert(header::IF_NONE_MATCH, etag.parse().unwrap());
        }
        contract_sdk(
            State(state),
            headers,
            ValidContractId(CONTRACT_ID.to_string()),
            Query(SdkQuery {
                lang: lang.map(str::to_string),
                version,
            }),
        )
        .await
    }

    async fn body_text(resp: Response) -> String {
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    fn header_str<'a>(resp: &'a Response, name: &axum::http::header::HeaderName) -> &'a str {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_else(|| panic!("response carries {name}"))
    }

    #[test]
    fn language_aliases_content_types_and_extensions() {
        for alias in ["ts", "typescript"] {
            let lang = Lang::from_str(alias).unwrap();
            assert_eq!(lang.content_type(), "text/typescript; charset=utf-8");
            assert_eq!(lang.extension(), "ts");
        }
        for alias in ["python", "py"] {
            let lang = Lang::from_str(alias).unwrap();
            assert_eq!(lang.content_type(), "text/x-python; charset=utf-8");
            assert_eq!(lang.extension(), "py");
        }
        for alias in ["rust", "rs"] {
            let lang = Lang::from_str(alias).unwrap();
            assert_eq!(lang.content_type(), "text/x-rust; charset=utf-8");
            assert_eq!(lang.extension(), "rs");
        }
        assert!(Lang::from_str("cobol").is_none());
        assert!(Lang::from_str("").is_none());
    }

    #[test]
    fn sdk_filename_embeds_version_only_when_requested() {
        assert_eq!(
            sdk_filename(CONTRACT_ID, None, &Lang::TypeScript),
            format!("{CONTRACT_ID}.ts")
        );
        assert_eq!(
            sdk_filename(CONTRACT_ID, Some(2), &Lang::Python),
            format!("{CONTRACT_ID}.v2.py")
        );
    }

    #[tokio::test]
    async fn unsupported_lang_is_a_bad_request() {
        let err = get(seeded_state(), Some("cobol"), None, None)
            .await
            .err()
            .expect("unsupported lang is rejected before any spec lookup");
        assert!(
            matches!(
                err,
                ApiError::Status(StatusCode::BAD_REQUEST, crate::error::ErrorCode::BadRequest, _)
            ),
            "expected 400 bad_request, got {err:?}"
        );
    }

    #[tokio::test]
    async fn default_lang_is_typescript_matching_codegen_output() {
        let resp = get(seeded_state(), None, None, None).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            header_str(&resp, &header::CONTENT_TYPE),
            "text/typescript; charset=utf-8"
        );
        assert!(header_str(&resp, &header::ETAG).starts_with('"'));
        assert_eq!(
            header_str(&resp, &header::CONTENT_DISPOSITION),
            format!("inline; filename=\"{CONTRACT_ID}.ts\"")
        );
        assert_eq!(
            header_str(&resp, &header::CACHE_CONTROL),
            "public, max-age=300"
        );
        let body = body_text(resp).await;
        assert_eq!(body, codegen::typescript_client(CONTRACT_ID, &parsed_spec()));
    }

    #[tokio::test]
    async fn each_language_returns_its_codegen_output_and_headers() {
        let parsed = parsed_spec();
        for (lang, content_type, ext, expected) in [
            (
                "python",
                "text/x-python; charset=utf-8",
                "py",
                codegen::python_client(CONTRACT_ID, &parsed),
            ),
            (
                "rs",
                "text/x-rust; charset=utf-8",
                "rs",
                codegen::rust_client(CONTRACT_ID, &parsed),
            ),
            (
                "typescript",
                "text/typescript; charset=utf-8",
                "ts",
                codegen::typescript_client(CONTRACT_ID, &parsed),
            ),
        ] {
            let resp = get(seeded_state(), Some(lang), None, None).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "{lang}");
            assert_eq!(header_str(&resp, &header::CONTENT_TYPE), content_type, "{lang}");
            assert_eq!(
                header_str(&resp, &header::CONTENT_DISPOSITION),
                format!("inline; filename=\"{CONTRACT_ID}.{ext}\""),
                "{lang}"
            );
            assert_eq!(body_text(resp).await, expected, "{lang}");
        }
    }

    #[tokio::test]
    async fn version_query_generates_from_the_historical_spec() {
        let resp = get(seeded_state(), Some("py"), Some(2), None)
            .await
            .unwrap();
        assert_eq!(
            header_str(&resp, &header::CONTENT_DISPOSITION),
            format!("inline; filename=\"{CONTRACT_ID}.v2.py\"")
        );
        assert_eq!(
            body_text(resp).await,
            codegen::python_client(CONTRACT_ID, &parsed_spec())
        );
    }

    #[tokio::test]
    async fn if_none_match_returns_not_modified() {
        let first = get(seeded_state(), None, None, None).await.unwrap();
        let etag = header_str(&first, &header::ETAG).to_string();

        let second = get(seeded_state(), None, None, Some(&etag))
            .await
            .unwrap();
        assert_eq!(second.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(header_str(&second, &header::ETAG), etag);
        assert!(body_text(second).await.is_empty());
    }

    #[tokio::test]
    async fn unparsable_stored_spec_is_an_internal_error() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://test:test@localhost:5432/test")
            .unwrap();
        let state = crate::state::test_state(pool);
        state.specs.seed(CONTRACT_ID, cached_spec(None));

        let err = get(state, None, None, None).await.err().expect("500");
        assert!(
            matches!(err, ApiError::Internal(_)),
            "a stored-but-unparsable spec is our bug, got {err:?}"
        );
    }

    /// A SAC has events but no spec section: the route surfaces the spec
    /// cache's 404 rather than generating a client. Needs Postgres.
    #[tokio::test]
    #[ignore = "needs postgres"]
    async fn sac_without_a_spec_is_not_found() {
        let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL");
        let schema = format!("test_{}", uuid::Uuid::new_v4().simple());
        let admin = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .expect("connect to TEST_DATABASE_URL");
        sqlx::query(&format!("CREATE SCHEMA \"{schema}\""))
            .execute(&admin)
            .await
            .expect("create test schema");
        admin.close().await;

        let option = format!("-c search_path={schema},public");
        let sep = if url.contains('?') { "&" } else { "?" };
        let schema_url = format!("{url}{sep}options={}", percent_encode(&option));
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect(&schema_url)
            .await
            .expect("connect with search_path");
        sqlx::migrate!("../../migrations").run(&pool).await.expect("migrate");

        // An event row and nothing else: this is a SAC from the API's view.
        sqlx::query(
            "INSERT INTO events (event_id, contract_id, ledger, ledger_closed_at, event_type,
                                 topics, value, tx_hash, in_successful_call, paging_token)
             VALUES ('sac-evt-1', $1, 1, now(), 'contract', '[]', 'v', 'tx', true, 'sac-evt-1')",
        )
        .bind(CONTRACT_ID)
        .execute(&pool)
        .await
        .expect("insert SAC event");

        let err = get(crate::state::test_state(pool), None, None, None)
            .await
            .err()
            .expect("a SAC has no generated client");
        assert!(
            matches!(
                err,
                ApiError::Status(StatusCode::NOT_FOUND, crate::error::ErrorCode::SpecUnavailable, _)
            ),
            "expected 404 spec_unavailable, got {err:?}"
        );
    }

    fn percent_encode(s: &str) -> String {
        s.chars()
            .flat_map(|c| match c {
                'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => vec![c],
                c => format!("%{:02X}", c as u32).chars().collect(),
            })
            .collect()
    }
}
