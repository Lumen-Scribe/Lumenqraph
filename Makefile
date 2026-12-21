.PHONY: help db db-down migrate seed build test test-db test-smoke fmt lint doc-check indexer api webhooks backfill up down mcp sdk-ts sdk-py openapi-check migrations-lint deny audit dashboards-check env-check config-docs-check sensitive-logging-check repo-hygiene-check scripts-test ci

help:
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' $(MAKEFILE_LIST) | \
	  awk 'BEGIN{FS=":.*?## "}{printf "  \033[36m%-16s\033[0m %s\n", $$1, $$2}'

db: ## Start local Postgres
	docker compose up -d

db-down: ## Stop local Postgres
	docker compose down

migrate: ## Apply database migrations and exit
	cargo run -p lumenqraph-indexer -- migrate

seed: ## Populate demo dataset for local exploration
	@if [ -z "$$DATABASE_URL" ]; then \
	  export DATABASE_URL=postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph; \
	fi; \
	psql "$$DATABASE_URL" -v ON_ERROR_STOP=1 -f scripts/seed.sql

build: ## Build the workspace
	cargo build --locked --workspace

test: ## Run tests (unit + integration, no Postgres required)
	cargo test --locked --workspace

test-db: db ## Run Postgres-backed tests (requires TEST_DATABASE_URL or a running local Postgres)
	@if [ -z "$$TEST_DATABASE_URL" ]; then \
	  export TEST_DATABASE_URL=postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph_test; \
	fi; \
	psql "$$TEST_DATABASE_URL" -v ON_ERROR_STOP=1 -c 'SELECT 1' >/dev/null 2>&1 || \
	  psql "postgres://lumenqraph:lumenqraph@localhost:5432/postgres" -v ON_ERROR_STOP=1 \
	    -c 'CREATE DATABASE lumenqraph_test' >/dev/null 2>&1 || true; \
	cargo test --locked -p lumenqraph-indexer  -- --ignored; \
	cargo test --locked -p lumenqraph-webhooks -- --ignored; \
	cargo test --locked -p lumenqraph-api      -- --ignored; \
	cargo test --locked -p lumenqraph-mcp      -- --ignored

test-smoke: db ## Run the gated end-to-end smoke test (requires TEST_DATABASE_URL or a running local Postgres)
	@if [ -z "$$TEST_DATABASE_URL" ]; then \
	  export TEST_DATABASE_URL=postgres://lumenqraph:lumenqraph@localhost:5432/lumenqraph_test; \
	fi; \
	psql "$$TEST_DATABASE_URL" -v ON_ERROR_STOP=1 -c 'SELECT 1' >/dev/null 2>&1 || \
	  psql "postgres://lumenqraph:lumenqraph@localhost:5432/postgres" -v ON_ERROR_STOP=1 \
	    -c 'CREATE DATABASE lumenqraph_test' >/dev/null 2>&1 || true; \
	cargo test --locked -p lumenqraph-indexer --features smoke-tests smoke -- --ignored

fmt: ## Format
	cargo fmt --all

lint: ## Clippy (deny warnings)
	cargo clippy --workspace --all-targets -- -D warnings

doc-check: ## Build rustdoc with warnings denied (matches the CI rustdoc job, #796)
	RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items

indexer: ## Run the indexer (live)
	cargo run -p lumenqraph-indexer

backfill: ## Run backfill from START_LEDGER (make backfill LEDGER=123, or DOCKER=1 for the container image)
	./scripts/backfill.sh $(if $(DOCKER),--docker) $(LEDGER) $(BACKFILL_ARGS)

api: ## Run the API
	cargo run -p lumenqraph-api

webhooks: ## Run the webhooks service
	cargo run -p lumenqraph-webhooks

mcp: ## Run the MCP server
	cargo run -p lumenqraph-mcp

sdk-ts: ## Typecheck, lint, test, and verify codegen for the TypeScript SDK
	cd sdk/typescript && npm ci && npm run typecheck && npm run lint && npm test && npm run codegen:check

sdk-py: ## Install, test, and typecheck the Python SDK
	cd sdk/python && pip install -e '.[dev]' && pytest && mypy .

openapi-check: ## Verify openapi.yaml matches the API's generated schema
	cargo run -p lumenqraph-api -- --print-openapi | python3 scripts/check_openapi_drift.py openapi.yaml -

migrations-lint: ## Check new and changed migrations for lock-unsafe SQL
	bash scripts/lint_migrations.sh $(if $(BASE_REF),$(BASE_REF))

explorer-install: ## Install explorer dependencies
	cd explorer && npm ci

explorer-build: ## Build the explorer UI
	cd explorer && npm run build

explorer-lint: ## Lint the explorer code
	cd explorer && npm run lint

explorer-test: ## Run explorer Playwright tests
	cd explorer && npx playwright install --with-deps && npm test

explorer-serve: ## Serve the explorer locally (dev mode)
	cd explorer && npm run dev

explorer: explorer-install explorer-lint explorer-build explorer-test ## Run all explorer checks (install, lint, build, test)

deny: ## Run cargo-deny supply-chain checks
	cargo deny check

audit: ## Run cargo-audit for known vulnerabilities
	cargo audit

dashboards-check: ## Validate dashboard metric definitions
	python3 scripts/validate_dashboard_metrics.py

env-check: ## Verify .env.example documents every env var the code reads
	python3 scripts/check_env_example.py

config-docs-check: ## Verify configuration docs cover every config option the code reads
	python3 scripts/check_config_docs.py

sensitive-logging-check: ## Verify no secrets or sensitive values are logged
	python3 scripts/check_sensitive_logging.py

repo-hygiene-check: ## Verify repository hygiene rules
	python3 scripts/check_repository_hygiene.py

scripts-test: ## Run the fixture tests for the CI gate scripts
	python3 -m pytest scripts/test_check_sensitive_logging.py scripts/test_validate_dashboard_metrics.py scripts/test_check_openapi_drift.py scripts/test_check_env_example.py scripts/test_check_config_docs.py

ci: fmt lint env-check config-docs-check dashboards-check sensitive-logging-check repo-hygiene-check scripts-test test sdk-ts sdk-py openapi-check explorer deny ## Run the same checks as CI (minus network-dependent E2E)

up: ## Full stack in Docker
	docker compose -f docker-compose.full.yml up --build -d

down: ## Stop the full stack
	docker compose -f docker-compose.full.yml down
