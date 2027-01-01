# ADR 0001: Workspace crates and dependency boundaries

**Status:** Accepted (2026-09-26). Amended (2026-12-29): lists the `openapi-ui` and `diagnostics` features added since, and the crates.io publication the owner decided on 2026-12-05.

## Context

Alloy has to be adoptable in two ways:

- **Existing Axum applications:** telemetry only, keeping their runtime, subscriber, and router.
- **New applications:** full defaults.

Offline tooling, such as `ferrum-alloy diagnose` and possibly other products, must read diagnostic evidence without an HTTP stack. A minimal service must not compile database drivers, JWT stacks, exporters, or gateway code.

## Decision

Five crates, with dependencies flowing one way:

```text
ferrum-alloy-diagnostics   serde only: schema, parser, rules, OTLP import
        ▲
ferrum-alloy-telemetry     http/tower/tracing; optional axum, subscriber, x509, otel
        ▲
ferrum-alloy-edge          telemetry; optional axum (diagnostics in tests only)
        ▲ (feature `edge`)
ferrum-alloy               AlloyApp, config, server, batteries (all optional features);
                           diagnostics with feature `diagnostics`
        ▲
ferrum-alloy-cli           umbrella (no features) + edge + diagnostics
```

- Telemetry never depends on the umbrella. The Edge adapter never depends on the umbrella.
- `ferrum-alloy-diagnostics` is the one crate beyond the four originally planned. It exists because offline diagnosis needs no async runtime, and because the schema should stay light enough for other products to reuse.
- Every integration is an additive feature: `otel`, `edge`, `tls`, `postgres`, `openapi`, `openapi-ui`, `jwt`, `http-client`, `compression`, `cors`, `diagnostics`. The default is none. CI checks each feature alone, `--no-default-features`, and `full`, and fails if the minimal build pulls in sqlx, jsonwebtoken, utoipa, reqwest, opentelemetry, rustls, the Edge adapter, or the diagnostics crate.
- Configuration types are always compiled, so enabling a section without its feature is reported rather than ignored.
- The five crates are `publish = true` and on crates.io from `v1.1.0`, under the [distribution decision](../release.md#distribution-decision) that replaced the original `publish = false`. That stays the workspace's value, which the examples inherit. A new member needs `publish.workspace = true` or its own `publish = false` to stay private; with no `publish` setting, Cargo allows publishing it.
- All crates are licensed Apache-2.0 on `main` and in every release after `1.7.0` (owner decision, 2027-01-01). Releases up to and including `1.7.0` keep the PolyForm Noncommercial 1.0.0 terms, with dual commercial licensing, that they shipped with. The Swagger UI files that `ferrum-alloy` bundles keep their own licenses, which its manifest's license expression includes.

## Consequences

- The CLI links the umbrella crate (and axum) to validate configuration exactly as startup does.
- Adding a crate requires a real boundary, like the one diagnostics has.
