# Ferrum Alloy agent guide

Ferrum Alloy is a Rust API toolkit on Axum with optional Ferrum Edge integration. It is a Cargo workspace (edition 2024, MSRV 1.94, toolchain pinned in `rust-toolchain.toml`), licensed PolyForm Noncommercial 1.0.0 with dual commercial licensing. The five library and CLI crates (`ferrum-alloy`, `-telemetry`, `-edge`, `-diagnostics`, `-cli`) set `publish = true` and go to crates.io from `.github/workflows/release.yml`, starting with the first release after `v1.0.0`; examples and the fuzz crate stay `publish = false`.

## Layout and boundaries

- `crates/ferrum-alloy-diagnostics`: serde-only evidence schema, parser, rules, OTLP import. No HTTP or async dependencies.
- `crates/ferrum-alloy-telemetry`: Tower/Axum instrumentation. Must not depend on the umbrella crate.
- `crates/ferrum-alloy-edge`: Edge adapter. May depend on telemetry and diagnostics, never on the umbrella crate.
- `crates/ferrum-alloy`: `AlloyApp` and batteries. Every integration is an additive, optional feature; the default is none.
- `crates/ferrum-alloy-cli`: the `ferrum-alloy` binary and its embedded project templates.
- `examples/*`: compiled and tested in CI. `edge-observability` runs real Ferrum Edge.

## Before every commit

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-features
```

Local cargo runs are permitted in this repository; hosted CI remains the source of truth. When templates change, also run `cargo test -p ferrum-alloy-cli --test cli -- --ignored`. When dependencies change, run `cargo deny check`. Docker-based checks, such as the Edge end-to-end stack and PostgreSQL, run in CI.

## Engineering rules

- No `unwrap`/`expect`/`panic` in library code. The workspace lints deny them; tests opt out explicitly.
- Never install a global subscriber, OpenTelemetry provider, or crypto provider from library code. `AlloyApp` may install a subscriber only in `TelemetryInit::Auto` when none exists.
- Trust comes from transport identity (`PeerInfo`), never from headers. Do not add a `trusted = true` switch.
- Do not invent Ferrum Edge contracts. Anything new goes into `docs/edge-contract-inventory.md` marked PROPOSED, until Edge implements it.
- Shared contracts live in ferrum-contracts; see the README's Contracts section and `contracts/README.md` before changing vendored files.
- Timing fields must be defined in `docs/measurement-semantics.md` and `crates/ferrum-alloy-diagnostics/src/catalog.rs` before they are exposed. Unknown is not zero. Never sum nested durations. Never call a residual "network latency".
- Diagnosis rules stay deterministic, with no network and no AI. Every finding lists `does_not_prove`. Offline input never yields `confirmed`.
- New `FERRUM_ALLOY_*` variables go in `config::ENV_VARS` and `docs/configuration.md`; a test enforces this.
- Changing the pinned Edge image means updating `docs/compatibility.json` (its `edge_support.tested` list is CI's Edge matrix), `docs/compatibility.md`, the demo Dockerfile, `contract::EDGE_*`, the `edge_contract` release in `crates/ferrum-alloy-cli/tests/cli.rs`, and the `*.edge.yaml` fixture headers; `crates/ferrum-alloy-edge/tests/pairing.rs` enforces the pairing, and the export snapshot tests (`crates/ferrum-alloy-edge/tests/export.rs`) check the fixture headers. The support window is the latest Ferrum Edge `1.x` release plus the previous `1.x` release when one exists (1.0-only support floor from Alloy 1.0.0). `.github/workflows/edge-bump.yml` proposes new releases.
- Snapshots (`*.expected.txt`, `*.edge.yaml`) regenerate with `UPDATE_SNAPSHOTS=1`. Review the diff.

## Agent-dispatch skills

`.agents/skills/` holds skills that dispatch external CLI coding agents as workers on isolated git worktrees; `.claude/skills/` holds the Claude Code entry points for them. The set mirrors [ferrum-edge](https://github.com/ferrum-edge/ferrum-edge)'s `.agents/skills`, adapted to this repository. Each skill's `scripts/dispatch-agent.sh` pins the worker model, and `references/agent-brief.md` and `references/continuation-brief.md` are the worker briefs.

| Skill | Worker model | CLI |
| --- | --- | --- |
| `astra-agents`, `sol-agents` | `gpt-6.2-astra`, `gpt-6.2-sol` | `codex` |
| `opus-agents` | `claude-opus-5-5[1m]` | `claude` |
| `muse-agents` | `muse-wonder-full-1.0` | `muse` |
| `antigravity-neon-agents` | `gemini-4-neon` | `agy` |
| `deepseek-flash-agents`, `qwen-agents` | opencode models pinned per launcher | `opencode` |

"Muse ultra" or "opus high" means: use that skill as the orchestrator and dispatch a worker at that reasoning effort. Workers run the "Before every commit" checks above, treat hosted CI as the source of truth, and never dispatch nested workers.

## PRs

Use concise imperative commit messages. PRs need a summary, the changes, and a test plan. Never merge or publish without the owner's approval. Pushing an approved `vX.Y.Z` tag on `main` triggers `.github/workflows/release.yml` to validate the workspace version and `origin/main` reachability, generate `ferrum-alloy-<tag>.cdx.json` and `SHA256SUMS`, attest build provenance for the SBOM, and publish the GitHub Release (see `docs/release.md`).

`AGENTS.md` and `CLAUDE.md` are the same guide under two names; edit both. CI's Format job fails when they differ.
