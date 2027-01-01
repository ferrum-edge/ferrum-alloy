# ferrum-alloy-cli

The `ferrum-alloy` command:

- `new`: starter projects that compile and pass their own tests. The project templates are compiled into the binary.
- `check`: configuration validation.
- `openapi export`: with drift detection, and the AI-agent tool metadata (`x-ferrum-mcp`) Ferrum Edge reads, checked against Edge's rules ([AI-agent tools](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/agent-tools.md)).
- `edge export`: Ferrum Edge file-mode YAML or a GitForgeOps tree.
- `diagnose`: deterministic explanations of evidence from files, or a service report fetched with `--url` (`FERRUM_ALLOY_DIAGNOSTICS_TOKEN` or `--token-file`). An explicit `--edge-admin-url` and separate trusted `--edge-observation` capture resolve a released Edge G01 record using only `FERRUM_ALLOY_EDGE_DIAGNOSTICS_TOKEN`; only its bound record finding may be confirmed (ADR 0009). Credentials never come from arguments.
- `version`: the tool version, the diagnostic-report and service-manifest schema versions, and the pinned Edge contract release and source commit (`--format human`, the default, or `json`).

See [getting started](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/getting-started.md).

## Status

Published to [crates.io](https://crates.io/crates/ferrum-alloy-cli) from `v1.1.0` (`v1.0.0` was released from Git only): install the `ferrum-alloy` command with `cargo install --locked ferrum-alloy-cli`, or from Git with `cargo install --locked --git https://github.com/ferrum-edge/ferrum-alloy --tag v1.7.0 ferrum-alloy-cli`, as [getting started](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/getting-started.md) describes. [Release readiness](https://github.com/ferrum-edge/ferrum-alloy/blob/main/docs/release.md) lists what every release must satisfy.

## License

Apache License 2.0 ([LICENSE](LICENSE)) for every release after `1.7.0`; `1.7.0` and earlier were published under PolyForm Noncommercial 1.0.0. "Ferrum Alloy" and the crate and command names are working names.
