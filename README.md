<p align="center">
  <img src="docs/ferrum_alloy.png" alt="Ferrum Alloy" width="400" />
</p>

<h1 align="center">Ferrum Alloy</h1>

<p align="center"><b>Production-ready Axum. Connected to the Edge.</b></p>

<p align="center">
  <a href="https://github.com/ferrum-edge/ferrum-alloy/actions/workflows/ci.yml"><img src="https://github.com/ferrum-edge/ferrum-alloy/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <a href="https://github.com/ferrum-edge/ferrum-alloy/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License" /></a>
  <img src="https://img.shields.io/badge/rust-1.94%2B-orange?logo=rust" alt="Rust 1.94+" />
  <img src="https://img.shields.io/badge/edition-2024-orange" alt="Rust edition 2024" />
  <a href="https://docs.rs/axum"><img src="https://img.shields.io/badge/built%20on-Axum-blueviolet" alt="Built on Axum" /></a>
  <img src="https://img.shields.io/badge/release-v1.7.0-green" alt="Release: v1.7.0" />
</p>

Ferrum Alloy is a batteries-included toolkit for Rust API services built on [Axum](https://docs.rs/axum). It takes care of the repetitive production setup: configuration, errors, health, limits, graceful shutdown, and request telemetry. Handlers, extractors, state, routers, and Tower middleware stay ordinary Axum.

Alloy works on its own. Behind [Ferrum Edge](https://github.com/ferrum-edge/ferrum-edge), it also shows a verified request story shared with the gateway. You can see which gateway span each service span belongs to and whether the gateway's identity was cryptographically verified. You can also see what the evidence does and does not prove about where the time went.

> **v1.7.0.** Alloy is distributed from Git tags and, from `v1.1.0`, also on crates.io (`v1.0.0` shipped from Git only; see the [distribution decision](docs/release.md#distribution-decision)). Tagged 1.x releases follow [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html) under the [stability policy](docs/release.md#stability-policy) and, when paired with Ferrum Edge, support the Ferrum Edge `1.x` window recorded at their tag in [docs/compatibility.json](docs/compatibility.json): `v1.7.0` pairs with Edge `v1.7.0` and `v1.6.0` ([latest release](docs/compatibility.md#latest-alloy-release)). Pushing a `vX.Y.Z` tag on `main` automatically publishes the GitHub Release with an attested CycloneDX SBOM (`ferrum-alloy-<tag>.cdx.json`) and `SHA256SUMS`, then the five crates to crates.io ([release workflow](docs/release.md#automated-github-release-workflow)). The shared diagnostic-report and service-manifest v1 wire contracts are frozen and pinned to `contracts-edge-1.7.0` (see [Contracts](#contracts)). [Implementation status](docs/implementation-status.md) lists what is implemented and tested.

## Quick start

```toml
[dependencies]
ferrum-alloy = { git = "https://github.com/ferrum-edge/ferrum-alloy", tag = "v1.7.0" }
axum = "0.8" # Alloy 1.x is built on Axum 0.8 and does not re-export it
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

`v1.7.0` is the last release under PolyForm Noncommercial 1.0.0. The next release is the first under Apache-2.0 ([License](#license)).

```rust
use axum::{Router, routing::get};
use ferrum_alloy::AlloyApp;

async fn hello() -> &'static str {
    "Hello from Ferrum Alloy"
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let router = Router::new().route("/hello", get(hello));

    AlloyApp::new("hello-api").router(router).run().await?;

    Ok(())
}
```

You can adopt it in two ways:

| | How |
|---|---|
| **New service** | Run `ferrum-alloy new orders-api`, or use `AlloyApp` directly. |
| **Existing Axum app** | Add only `ferrum-alloy-telemetry`, a Tower layer (and `tower` itself, if you do not depend on it yet). You keep your runtime, subscriber, router, and server. |

To go further, read [Getting started](docs/getting-started.md).

## Features

| Area | What you get |
|---|---|
| **Configuration** | Typed and strict. Precedence is builder, then `FERRUM_ALLOY_*`, then TOML, then defaults. Secrets are redacted. See [configuration](docs/configuration.md). |
| **Errors** | RFC 9457 Problem Details for framework errors and Problem-returning extractors. Application bodies are never rewritten. |
| **Health** | Minimal liveness, cached single-flight readiness, and a draining state. Detailed management health always requires a configured operator token, even on loopback. |
| **Limits & lifecycle** | Body, header, connection, and admission limits. A deadline on time to response headers, which never cuts SSE streams. SIGTERM draining with a time budget and forced close. |
| **Truthful telemetry** | Request ids and route-template metrics. W3C trace context is accepted only from trusted transport peers. Accounting ends exactly once, when the response *body* ends. OTLP export is bounded and counts any loss. |
| **Optional batteries** | Cargo features: `otel`, `tls` (rustls with verified client identity), `edge`, `postgres` (SQLx), `openapi` (utoipa), `openapi-ui` (Swagger UI from embedded assets, following the document's listener and token policy), `jwt` (JWKS), `http-client`, `compression`, `cors`, and `diagnostics` (tenant-scoped retrieval of one request's evidence from a running service). |

Detailed health, metrics, and management OpenAPI/UI always require a configured `management.token` of at least 32 characters, even on loopback; diagnostic retrieval keeps its separate tenant authorizer. See [security](docs/security.md#management-surface).

### CLI

| Command | Purpose |
|---|---|
| `ferrum-alloy new` | Creates a starter project that compiles and passes its own tests |
| `ferrum-alloy check` | Validates configuration |
| `ferrum-alloy openapi export` | Exports the OpenAPI spec, with the AI-agent tool metadata Ferrum Edge reads (`x-ferrum-mcp`), and detects drift |
| `ferrum-alloy edge export` | Exports Edge file-mode YAML (checked in CI with `ferrum-edge validate`) or a GitForgeOps tree |
| `ferrum-alloy diagnose` | Explains evidence deterministically, from files or from one request's live report fetched from a running service on explicit request |
| `ferrum-alloy version` | Prints tool and contract versions |

## Workspace

| Crate | Purpose |
|---|---|
| [`ferrum-alloy`](crates/ferrum-alloy) | `AlloyApp`, configuration, server, problems, health, limits, and optional batteries |
| [`ferrum-alloy-telemetry`](crates/ferrum-alloy-telemetry) | Tower/Axum instrumentation that works on its own, trust classification, and the OpenTelemetry bridge |
| [`ferrum-alloy-edge`](crates/ferrum-alloy-edge) | Ferrum Edge contracts, gateway trust modes, the service manifest, and config export |
| [`ferrum-alloy-diagnostics`](crates/ferrum-alloy-diagnostics) | Versioned evidence schema, bounded parser, deterministic rules, and OTLP/JSON import |
| [`ferrum-alloy-cli`](crates/ferrum-alloy-cli) | The `ferrum-alloy` command |
| [`examples/`](examples) | `minimal`, `existing-axum`, `postgres-api`, `edge-observability` (real Edge and Collector), `openapi-ui` (the documentation UI for CI's browser smoke test), and `bench` (overhead harness) |

## Documentation

| Guide | |
|---|---|
| [Getting started](docs/getting-started.md) | First service, and adding Alloy to an existing app |
| [Configuration](docs/configuration.md) | Every setting and environment variable |
| [Measurement semantics](docs/measurement-semantics.md) | What every timing means |
| [Security model](docs/security.md) | Trust boundaries and peer identity |
| [Edge contract inventory](docs/edge-contract-inventory.md) | Contracts with Ferrum Edge, both implemented and proposed |
| [AI-agent tools](docs/agent-tools.md) | Offering operations to AI agents through Ferrum Edge's OpenAPI to MCP bridge, and what is safe to expose |
| [Compatibility](docs/compatibility.md) | The exact tested matrix |
| [Architecture decisions](docs/adr/README.md) | ADRs |
| [Implementation status](docs/implementation-status.md) | What is built and tested |
| [Testing](docs/testing.md) | Property tests and fuzz targets for untrusted input |
| [Benchmarks](docs/benchmarks.md) | Overhead measurements, the hosted regression gate and its budgets, and their limits |
| [Release readiness](docs/release.md) | The distribution decision (Git tags and crates.io), the 1.0 stability policy, packaging checks, automated tag-to-release SBOM, crate provenance, and crates.io publication, the release checklist, and deferred registry decisions |

## Contracts

[ferrum-contracts](https://github.com/ferrum-edge/ferrum-contracts) is the org's central store for shared vocabularies, JSON schemas, and fixtures.
This repo consumes its `gateway-errors`, `gateway-headers`, and `mcp-openapi-bridge` vocabularies, `diagnostic-report`, `diagnostic-ref`, `service-manifest`, and `vocabulary-mcp-openapi-bridge` schemas, and diagnostic-finding, diagnostic-ref, service-manifest, and `vocabulary-mcp-openapi-bridge` fixtures.
The adopted tag is [`contracts-edge-1.7.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.7.0) at `bdc4689f733ce70b4fcd4c60344712774216f67e` (SSH-signed tag object `f452b5924887682f7b785e323c50ad77a67049a3`).
Alloy owns two contracts published there: `ferrum.diagnostic_report` v1 and `ferrum.service_manifest` v1, both **EXISTING**/implemented (see the [owner/adoption record](docs/shared-contract-qualification.md)). `v1.0.0` shipped from Git only; from `v1.1.0` onward, the five library and CLI crates are also published to crates.io (see [release readiness](docs/release.md#distribution-decision)).
The pin and vendored files live in [`contracts/ferrum-contracts/PIN`](contracts/ferrum-contracts/PIN) and `contracts/ferrum-contracts/` (35 pinned files).
See the [contracts guide](contracts/README.md) for details.
Shared contract changes land in ferrum-contracts first, then are re-vendored here; shared contracts are never edited locally.

## Stability

From `1.0.0` onward, tagged releases follow semantic versioning across the public Rust API of the five crates, the `ferrum-alloy` command line and its exit codes, configuration (including the documented `RUST_LOG`, `OTEL_*`, and proxy variables), the generated project layout and `ferrum-service.toml`, the diagnostic-report and service-manifest v1 wire contracts, and the built-in endpoints and metric names. Upgrading a public dependency (such as `axum`, `tower-layer`/`tower-service`, `sqlx`, `utoipa-axum`, `tracing-subscriber`, or `reqwest`) across an incompatible version, or removing a deprecated item, happens only in a major release, except under the policy's security exception, which takes precedence over its other rules; raising the MSRV (now 1.94) is a minor release, never a patch. Manifest checks that mirror Ferrum Edge's own admission rules may change, in minor releases, as the supported Edge window rolls. The [stability policy](docs/release.md#stability-policy) lists what is and is not covered, forward-only starter migrations, the deprecation process, and the 1.x support window.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo test -p ferrum-alloy-cli --test cli -- --ignored   # generate, build, and test starter projects
cargo deny check
```

The Ferrum Edge end-to-end stack is defined in [`examples/edge-observability/compose.yaml`](examples/edge-observability/compose.yaml).

## Related projects

- [Ferrum Edge](https://github.com/ferrum-edge/ferrum-edge): a high-performance edge proxy built in Rust
- [Ferrum Foundry](https://github.com/ferrum-edge/ferrum-foundry): an admin panel for Ferrum Edge
- [Ferrum Nexus](https://github.com/ferrum-edge/ferrum-nexus): a developer portal and workflow layer for Ferrum Edge

## License

Copyright 2026 Ferrum Edge LLC. Ferrum Alloy is licensed under the [Apache License 2.0](LICENSE), so you can use, modify and distribute it, in commercial products too. This covers every file from ferrum-contracts that this repository carries (schemas, fixtures and vocabularies).

It applies to `main` and to every release after `1.7.0`; releases up to and including `1.7.0` were published under PolyForm Noncommercial 1.0.0. It does not cover Ferrum Edge itself, which has its own license: see [licensing](https://ferrumedge.com/licensing).

"Ferrum Alloy" and the crate and command names are working names. Trademark clearance and a separate product homepage remain [open decisions](docs/release.md#deferred-registry-decisions), and no trademark search has been done.

Files under [`crates/ferrum-alloy/assets/swagger-ui/`](crates/ferrum-alloy/assets/swagger-ui/) are third-party code (Swagger UI, feature `openapi-ui`) and are licensed only under their own terms: Apache-2.0 for Swagger UI, and for the packages bundled in it the licenses in [`THIRD-PARTY-NOTICES.txt`](crates/ferrum-alloy/assets/swagger-ui/THIRD-PARTY-NOTICES.txt). The repository's own license does not replace those terms.
