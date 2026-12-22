# Multi-stage build producing one image with all four service binaries.
# Uses rustls throughout (no OpenSSL), so the runtime only needs CA certs.
#
# Dependency caching: a cargo-chef planner emits recipe.json (the dependency
# graph only), and the builder cooks it before any source is copied. A
# source-only change therefore reuses the cached dependency layer and only
# recompiles the workspace crates. BuildKit cache mounts keep the cargo
# registry/git caches warm across builds (see cache-from/cache-to in CI).

# The base image only needs to be new enough for rustup to install the pinned
# channel from rust-toolchain.toml (currently 1.85); the floating `rust:1-slim`
# tag satisfies that, and the builder below selects the exact pinned toolchain.
FROM rust:1-slim@sha256:17d1ba895198f9934c6314ec5346a0d5115372f3243390c3d731e242f35c2f27 AS chef
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config \
    && rm -rf /var/lib/apt/lists/*
# cargo-chef is pinned (#988): `--locked` only fixes cargo-chef's own
# dependency tree, so without `--version` the caching behaviour baked into the
# image depends on whatever release was newest on the day of the build.
RUN cargo install cargo-chef --version 0.1.78 --locked

FROM chef AS planner
# Copy only what `cargo chef prepare` needs to resolve the workspace graph:
# the manifests, the lockfile and the crate sources. Everything else (docs,
# .github, monitoring, scripts, SDKs) is excluded by .dockerignore so edits
# there never invalidate this layer.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo chef prepare --recipe-path recipe.json

# Third-party licence notices (#889). Generated from the workspace dependency
# graph with cargo-about so the runtime image ships the attribution material
# the dependency licences require. Kept in its own stage so the tool install
# does not bloat the builder or runtime layers.
FROM chef AS licenses
# Same reasoning as cargo-chef above (#988): pin cargo-about so the licence
# notice generation, and therefore THIRD_PARTY_LICENSES, is reproducible.
RUN cargo install cargo-about --version 0.9.3 --locked
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY about.toml ./
COPY about.hbs ./
RUN cargo about generate --config about.toml --output-file THIRD_PARTY_LICENSES

FROM chef AS builder
# Copy the pinned toolchain first so rustup installs and selects the exact
# Rust version declared in rust-toolchain.toml (matching CI) instead of the
# floating toolchain baked into the base image.
COPY rust-toolchain.toml ./
RUN rustup show active-toolchain \
    && rustc --version > /rustc-version.txt
# Cook the dependency graph from the recipe before copying any source, so a
# source-only change does not invalidate the compiled dependencies.
COPY --from=planner /app/recipe.json recipe.json
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    cargo chef cook --release --locked --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
# Build-time metadata baked into the binary via option_env!() macros.
# Pass these with --build-arg GIT_COMMIT=$(git rev-parse --short HEAD)
# and --build-arg BUILD_TIME=$(date -u +%Y-%m-%dT%H:%M:%SZ) at image
# build time so the /health endpoint reports real values instead of "unknown".
ARG GIT_COMMIT=""
ARG BUILD_TIME=""
ENV LUMENQRAPH_GIT_SHA=${GIT_COMMIT}
ENV LUMENQRAPH_BUILD_TIME=${BUILD_TIME}
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    cargo build --release --locked --workspace

# Explorer UI bundle (#635). Built in its own Node stage: scripts/build.mjs
# generates app.js (not committed) and index.html, which must exist in the
# image for the page's <script src="app.js"> to load under the CSP.
FROM node:22-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e AS explorer-build
WORKDIR /app/explorer
COPY explorer/package.json explorer/package-lock.json ./
RUN npm ci
COPY explorer/ ./
RUN npm run build

FROM debian:bookworm-slim@sha256:3783cc01769c7b2b1b83a5c5ad96c815348e28ed7da68e2e3687004faa906251 AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/lumenqraph-indexer /usr/local/bin/
COPY --from=builder /app/target/release/lumenqraph-api /usr/local/bin/
COPY --from=builder /app/target/release/lumenqraph-webhooks /usr/local/bin/
COPY --from=builder /app/target/release/lumenqraph-mcp /usr/local/bin/
# Record the rustc version used to build the binaries so it is observable
# from the image (e.g. `docker run --rm --entrypoint cat <image> /rustc-version.txt`).
# This is the source of truth for the toolchain check in docker.yml.
COPY --from=builder /rustc-version.txt /rustc-version.txt
# Third-party licence notices for the statically linked crates (#889).
# Readable by the non-root lumenqraph user:
#   docker run --rm <image> cat /usr/share/doc/lumenqraph/THIRD_PARTY_LICENSES
COPY --from=licenses /app/THIRD_PARTY_LICENSES /usr/share/doc/lumenqraph/THIRD_PARTY_LICENSES
RUN chmod 0644 /usr/share/doc/lumenqraph/THIRD_PARTY_LICENSES \
    && chmod 0755 /usr/share/doc/lumenqraph
# Static explorer UI, served same-origin by the API (EXPLORER_DIR=/app/explorer).
# Only the built artifacts are shipped: the sources, tests and node_modules stay
# out of the runtime image.
COPY --from=explorer-build /app/explorer/index.html /app/explorer/app.js /app/explorer/
# Entrypoint for single-slot hosts that run the indexer + API as one process
# (Render's free tier has no worker type). Unused by compose/Fly.
# Migrations are applied by the indexer binary's own `migrate` subcommand
# (embedded via sqlx::migrate!), so the runtime image needs no sqlx-cli.
COPY scripts/run-all-in-one.sh /usr/local/bin/
RUN chmod +x /usr/local/bin/run-all-in-one.sh
# Create a non-root user and group for running services
RUN groupadd -r lumenqraph && useradd -r -g lumenqraph lumenqraph
# Set permissions on the app directory
RUN chown -R lumenqraph:lumenqraph /app
# Switch to non-root user
USER lumenqraph
# Health probe for the default (API) command. Each binary has a built-in
# `healthcheck` subcommand that GETs its own health endpoint on localhost, so
# no curl/wget is needed in the runtime image (#469). Compose overrides this
# per service with the matching binary.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["lumenqraph-api", "healthcheck"]
# Default to the API; override `command:` per service in compose.
CMD ["lumenqraph-api"]
