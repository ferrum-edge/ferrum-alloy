# ferrum-alloy-diagnostics

Versioned, language-neutral diagnostic evidence schema for Ferrum Alloy, with a bounded parser, OTLP/JSON import, and deterministic diagnosis rules. It depends only on serde and has no HTTP or async dependencies. Rules use no network and no AI, and every finding lists what it does not prove.

See [measurement semantics](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/measurement-semantics.md).

## Status

Published to [crates.io](https://crates.io/crates/ferrum-alloy-diagnostics) from `v1.1.0` (`v1.0.0` was released from Git only): `cargo add ferrum-alloy-diagnostics`, or depend on it by git tag, revision, or path, as [getting started](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/getting-started.md) describes. [Release readiness](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/release.md) lists what every release must satisfy.

## License

Apache License 2.0 ([LICENSE](LICENSE)) for every release after `1.7.0`; `1.7.0` and earlier were published under PolyForm Noncommercial 1.0.0. "Ferrum Alloy" and the crate and command names are working names.
