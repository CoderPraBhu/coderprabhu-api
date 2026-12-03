# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

Rust REST API for https://coderprabhu.com. It records site visits in MongoDB and serves visitor stats to the UI.
It replaced a Spring Boot app in December 2026 to cut pod memory (JVM ~180 MB RSS, Rust ~26 MB). The Java code is
kept on the `prerust` branch; `docs/RUST_VS_JAVA.md` explains the port for Java developers and lists the
intentional behaviour differences.

Related repositories:
- UI: https://github.com/CoderPraBhu/coderprabhu-ui (default branch `master`)
- K8S: https://github.com/CoderPraBhu/coderprabhu-k8s

Default branch of this repo: `main`.

## Stack

- axum (HTTP) on tokio (2 worker threads), the official `mongodb` crate (rustls), serde, chrono + chrono-tz,
  tower-http (CORS), tracing, `ua-parser` with uap-core's `regexes.yaml` (read with `serde_yaml_ng`; `serde_yaml` is deprecated) for User-Agent parsing
- Image: multi-stage `Dockerfile` (`rust:1-trixie` builder → `gcr.io/distroless/cc-debian13:nonroot`;
  keep both on the same Debian release, a newer builder glibc breaks the binary), built and deployed by
  `cloudbuild.yaml` (tags `:latest` and `:$BUILD_ID`, deploys `:$BUILD_ID`, waits for the rollout)

## Commands

```bash
cargo build --release            # binary: target/release/coderprabhu-api
cargo test                       # unit + router tests (no MongoDB needed)
cargo clippy --all-targets -- -D warnings
cargo fmt
./target/release/coderprabhu-api # serves :8080 against mongodb://localhost:27017
```

## Configuration (env vars)

- `PORT` (default 8080), `RUST_LOG` (default `info`).
- Production (Atlas): `MONGODB_HOST`, `MONGODB_USER`, `MONGODB_PASSWORD`, `MONGODB_DB_NAME`, `MONGODB_OPTIONS`;
  when `MONGODB_HOST` is set, the app builds a `mongodb+srv://` URI from them. Otherwise `MONGODB_URI`, falling
  back to `mongodb://localhost:27017/CoderPraBhuApi`. A local MongoDB is all that is needed to run and test.
  Never commit values for these, and never point local runs at the production database.
- The database name is hardcoded to `CoderPraBhuApi` (as the Java app did); collection `visitor`.

## Endpoints

| Path      | Returns                                                          |
|-----------|------------------------------------------------------------------|
| `/`       | `Home` (text)                                                    |
| `/hello`  | `Moto: Build. Ship. Repeat.` (text)                               |
| `/visit`  | Records a visit; returns the visitor JSON (`device`, `id`, `ip`, `zonedDateTime`) |
| `/count`  | Total visits (number)                                            |
| `/unique` | Unique visitors (number)                                         |
| `/actuator/health/liveness`, `/actuator/health/readiness` | `{"status":"UP"}` (k8s probes; paths kept from Spring) |

CORS is `*` on all routes; every response carries the headers Spring Security used to add
(`nosniff`, `X-Frame-Options: DENY`, no-cache).

Code layout: `src/main.rs` (config, runtime, graceful shutdown), `src/routes.rs` (handlers, CORS, headers),
`src/store.rs` (MongoDB), `src/device.rs` (User-Agent → `Chrome 120.0 - Mac OS X 10.15`).

## Testing

- `cargo test` covers device strings, IP extraction, timestamp format, JSON field order and the non-DB routes.
- Manual check after changes: run the binary, then `curl` `/`, `/hello`, `/count`, `/visit`, `/unique`.
- Verify persistence through the API, not the database: read `/count` before and after a `/visit`
  (it should go up by one). The API abstracts MongoDB, so no `mongosh` checks are needed.
- End-to-end with the UI: run this API, run the UI dev server (`npm start` in coderprabhu-ui, port 3000),
  and drive the page with Playwright; see the UI repo's CLAUDE.md.

## Docker and deploy

- The `Dockerfile` caches dependencies with a stub `main.rs`, then `touch`es `src/main.rs` before the real build:
  without that, `COPY` keeps older mtimes and cargo ships the stub (this caused a CrashLoopBackOff once).
  A build-stage smoke test fails the image if the binary exits within 3 s. Keep both.
- The stub build appends `[lints.cargo] unused_dependencies = "allow"` to its copy of `Cargo.toml` (the stub uses
  no dependency, so cargo warned once per dependency in Cloud Build); the real build re-copies the original manifest.
- Cloud Build machines start with an empty Docker cache, so `cloudbuild.yaml` pulls the previous build stage
  (`:build-cache`), builds with `--cache-from` it and pushes it again. Cloud Build uses the legacy Docker builder
  (`Step 1/12 :` log lines), where `--cache-from` works with plain pulled images. A new `rust:1-trixie` or a
  changed `Cargo.toml`/`Cargo.lock` means a full dependency rebuild (expected).
- Cloud Build deploys the immutable `:$BUILD_ID` tag (it rewrites `:latest` in the manifest before `kubectl apply`),
  so every build rolls out a new pod, then waits for `kubectl rollout status` and fails if the pod doesn't get ready.
  Check what's live with `kubectl get deployment coderprabhu-api-app -o wide` (image tag = build ID).
  A manual `kubectl apply -f k8s/` switches back to `:latest`.

## Dependency upgrades

- `cargo update` (within semver ranges); `cargo update --dry-run --verbose` lists newer incompatible versions.
  Commit `Cargo.lock`. Do not look versions up on the web.
- `regexes.yaml` is uap-core's User-Agent data, embedded at compile time. To refresh it, copy `regexes.yaml`
  from https://github.com/ua-parser/uap-core.
- A major-version jump (e.g. axum 0.8 -> 0.9) is its own PR.

## Conventions

- Work on a branch (`deps/...`, `tests/...`, `docs/...`) and open a PR to `main`.
- No passwords, tokens or other secrets in code, config or Markdown.
