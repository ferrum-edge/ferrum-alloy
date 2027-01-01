# ferrum-alloy

Batteries-included [Axum](https://docs.rs/axum) application toolkit with optional Ferrum Edge integration. `AlloyApp` provides typed configuration, RFC 9457 problem responses, health and readiness, limits, graceful shutdown, and request telemetry, while handlers, extractors, routers, and Tower middleware stay ordinary Axum.

Every integration is an optional Cargo feature, and none is on by default: `otel`, `tls`, `edge`, `postgres`, `openapi`, `openapi-ui`, `jwt`, `http-client`, `compression`, `cors`, `diagnostics`, and `full` for all of them.

`openapi-ui` embeds Swagger UI, which is licensed under Apache-2.0; its license and notices are in [`assets/swagger-ui/`](assets/swagger-ui/), and those of the packages bundled in it are in [`THIRD-PARTY-NOTICES.txt`](assets/swagger-ui/THIRD-PARTY-NOTICES.txt).

See the [workspace README](https://github.com/ferrum-edge/ferrum-alloy/blob/main/README.md) and [configuration](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/configuration.md).

Diagnostic retention uses `RequestContext::diagnostic_id()`, an immutable local request id independent of accepted remote correlation. Repeated remote id/trace pairs keep separate local records; external aliases are usable only while they name one retained owner. HTTP correlation headers and trace propagation retain their existing behavior. See [diagnostic policy](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/configuration.md#diagnostics-feature-diagnostics) for non-destructive count/byte admission and bounded alias lookup.

## Status

Published to [crates.io](https://crates.io/crates/ferrum-alloy) from `v1.1.0` (`v1.0.0` was released from Git only): `cargo add ferrum-alloy`, or depend on it by git tag, revision, or path, as [getting started](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/getting-started.md) describes. [Release readiness](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/release.md) lists what every release must satisfy.

## License

Apache License 2.0 ([LICENSE](LICENSE)) for every release after `1.7.0`; `1.7.0` and earlier were published under PolyForm Noncommercial 1.0.0. "Ferrum Alloy" and the crate and command names are working names.
