# Contracts

| Path | Contract | Status |
|---|---|---|
| `diagnostics/diagnostic-report.v1.schema.json` | `ferrum.diagnostic_report` v1, JSON Schema 2020-12 | Implemented by `ferrum-alloy-diagnostics`; vendored and pinned from `contracts-edge-1.0.1` under `ferrum-contracts/`; shared status **EXISTING**/implemented with root's accepted unchanged v1 freeze. Anvil's read-only importer is merged and qualified in [#312](https://github.com/ferrum-edge/ferrum-anvil/pull/312). |
| `ferrum-contracts/schemas/diagnostic-ref/v1.schema.json` | `ferrum.diagnostic_ref` v1, JSON Schema 2020-12 | Vendored and pinned from `contracts-edge-1.0.1` (byte-identical to earlier v1 freezes); Alloy validates and binds authenticated lookup records per ADR 0009 |
| `ferrum-contracts/fixtures/diagnostic-ref/{valid,invalid}/*.json` | Ten selected released lookup record fixtures | Byte-exact from `contracts-edge-1.0.1`; parser, binding, and hosted HTTP fixture tests |
| `ferrum-contracts/fixtures/service-manifest/{valid,invalid}/*.json` | The shared `ferrum.service_manifest` v1 fixtures | Byte-exact from `contracts-edge-1.0.1`; `pinned_service_manifest_fixtures_match_validate` in `crates/ferrum-alloy-edge/tests/pairing.rs` requires `ServiceManifest` to accept every valid fixture and refuse every invalid one. |
| `ferrum-contracts/vocabularies/mcp-openapi-bridge.json` | Edge `x-ferrum-mcp` OpenAPI-to-MCP bridge admission vocabulary (`schemas/vocabulary-mcp-openapi-bridge/v1.schema.json` and fixtures) | Byte-exact from `contracts-edge-1.0.1`; `agents::tests::mcp_openapi_bridge_constants_match_the_pinned_vocabulary` checks Alloy's copied constants in `crates/ferrum-alloy-edge/src/agents.rs` against it. |
| `fixtures/reports/*.json` | Reports exercising rules r001–r004, r006, and r007 (including an observed Ferrum Edge diagnostic reference), a forged `verified` claim, a newer minor version (1.1), and an unsupported major version (2.0) | Used by `crates/ferrum-alloy-diagnostics/tests` and the CLI tests; `fixtures/reports/gateway-diagnostic-ref.json` is a candidate for upstreaming to ferrum-contracts |
| `fixtures/reports/*.expected.txt` | Deterministic rendering snapshots | Regenerate with `UPDATE_SNAPSHOTS=1` and review the diff |
| `fixtures/otlp/*.jsonl` | OTLP/JSON trace exports (Collector `file` exporter format) with Ferrum Edge and Alloy spans | Importer tests |
| `fixtures/manifests/*.toml` | `ferrum.service_manifest` v1 examples | **EXISTING**/implemented with root's accepted unchanged v1 freeze published in `contracts-edge-0.9.11`; fixture comments retain historical PROPOSED text. Foundry [#540](https://github.com/ferrum-edge/ferrum-foundry/pull/540) and Nexus [#519](https://github.com/ferrum-edge/ferrum-nexus/pull/519) have merged, qualified authenticated previews as of 2026-10-04. |
| `fixtures/manifests/*.edge.yaml` | Generated Ferrum Edge file-mode configuration | Snapshots; regenerate with `UPDATE_SNAPSHOTS=1` in hosted CI. CI validates `plain-http.edge.yaml` and `minimal.edge.yaml` (no `gateway.otel_endpoint`, so its `otel_tracing` plugin is propagation-only) with `ferrum-edge validate` on every supported Edge release (`v1.0.1`), and serves `minimal.edge.yaml` in front of a header-echo backend to check that a caller's `traceparent`/`tracestate` never reach it. `orders-api.toml` and its snapshot export to `https://otel-collector:4318`. |
| `fixtures/openapi/orders-api.{toml,input.json}` | A manifest with the `[agents]` section and a utoipa-style document declaring agent tools (`x-ferrum-mcp`) | `[agents]` is included in the shared service-manifest schema; the extension is validated against supported Edge `1.x` releases (`v1.0.1`) |
| `fixtures/openapi/orders-api.openapi.json` | What `openapi export` writes for them | Snapshot; regenerate with `UPDATE_SNAPSHOTS=1`. CI submits it to the real `POST /api-specs` on every supported Edge release (`edge-config` job). |

A parity test (`crates/ferrum-alloy-diagnostics/tests/schema_parity.rs`) fails when the Rust enums and the JSON Schema disagree.

Owner and consumer qualification, the shared v1 freeze and the adoption history
(#27 and #28 are closed) are recorded in the
[owner/adoption record](../docs/shared-contract-qualification.md) and the
[consumer evidence ledger](../docs/implementation-status.md#cross-repository-dependencies).

## Ferrum contracts pin

`ferrum-contracts/` vendors the gateway vocabularies, diagnostic-report and
diagnostic-ref schemas, and diagnostic-finding, diagnostic-ref, and service-manifest fixtures from the tag recorded
in `ferrum-contracts/PIN`. The PIN uses the canonical consumer format of
ferrum-contracts' [consumer-pins.md](https://github.com/ferrum-edge/ferrum-contracts/blob/main/docs/consumer-pins.md):
plain text with `tag`, `commit` and `edge_version` lines, then one
`<sha256>  <path>` row per vendored file, paths relative to
`ferrum-contracts/` and sorted byte by byte (`sha256sum -c` checks it from that
directory). The pairing test parses it strictly by line position and runs every
required check (strict parse, headers, sorted unique rows, tree equality with
no symbolic links, content hashes). The pin is `contracts-edge-1.0.1` at
`fe3d0661d5262fb920fe44c481b73f1bd1c5df7d` (SSH-signed tag object
`a834ad82cc4c5e987eba122f542e9d3aee90d1b8`, 35 pinned files). Both shared v1
contracts are EXISTING/implemented; both the canonical provenance and Alloy's
own copy (`diagnostics/diagnostic-report.v1.schema.json`) record
`availability: released` (`v0.1.0`, `c949978d7e90be33bac6a16e23744bcdd4ee3924`)
while retaining the original qualified owner commit in `coordinated_release`;
the wire schema is unchanged. The
vendored files are byte-verified and never edited or line-ending converted
(`.gitattributes` marks them `-text`). The pairing tests in
`crates/ferrum-alloy-edge/tests/pairing.rs` and `crates/ferrum-alloy-edge/src/agents.rs`
verify every vendored file's SHA-256, compare Alloy's gateway error tokens,
released gateway diagnostic headers, and `x-ferrum-mcp` bridge admission
constants with the pinned vocabularies, compare the entire diagnostic-report
schema with the pin except `$id` and `x-contract` (including all descriptions),
and check the shared Finding fixtures against Alloy's schema and `Finding` type.

The pinned token meanings are Edge's release-specific wording. Alloy never
renders them: rule `alloy.r007` renders the version-neutral explanations in
`catalog::EDGE_GATEWAY_ERROR_TOKENS`, because a header names no Edge version
and a token's meaning must never be narrowed. The pairing test records the
pinned meanings separately so that a pin bump that changes one fails until
Alloy's explanations are re-reviewed.

To bump the pin, select a released `contracts-edge-*` tag, download the adopted
files from that tag into the same paths, update the `tag`, `commit`,
`edge_version` and file rows in `ferrum-contracts/PIN` (keeping the rows
sorted) and the pinned tag/commit assertion in
`crates/ferrum-alloy-edge/tests/pairing.rs`, then run CI. Update local
vocabulary copies to match and review any reported drift, including the
recorded pinned meanings.

The adopted report is byte-identical to the v0.9.11 pin and differs from r2 only
in `x-contract`. Its `coordinated_release.contracts_tag` records the original
v0.9.11 freeze, while local `contracts_tag`/`contracts_commit` track this adoption.
All 12 diagnostic fixtures remain byte-identical. Canonical deployment
schemas/fixtures are outside this 16-file scope and grant Alloy no deployment
capability. (The pin has since grown to 29 files: #319 vendored the 12
`service-manifest` fixtures of the `contracts-edge-0.9.20` tag, and the
`service-manifest` v1 schema was added from `contracts-edge-0.9.21` for the
endpoint parity test.) All descriptions outside `$id`/`x-contract`, including historical
PROPOSED/incomplete-import wording, remain exactly paired with the qualified owner. Current status is in `x-contract`; the
tagged metadata's prepared/pending-publication text records the pre-publication
state, superseded by the [actual release](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-0.9.11)
published at 22:41:21 UTC on 2026-10-04. Never rewrite canonical-owned bytes or
weaken full schema parity to change those descriptions. This adoption updates the
pin and local metadata together. The current
[contracts-edge-1.0.1 release](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.0.1)
pins Ferrum Edge `v1.0.1` (`a2974b9f1594de32fec3722612f899946486a8ab`) across 35
vendored files: the two gateway vocabularies, the `mcp-openapi-bridge`
vocabulary with its schema and four fixtures, the `diagnostic-ref`,
`diagnostic-report`, and `service-manifest` v1 schemas, and the 24 shared
diagnostic-finding, diagnostic-ref, and service-manifest fixtures. Relative to
the prior `0.9.21` pin, no `X-Gateway-Error` token, token meaning, or gateway
header entry changed, `diagnostic-report` and `service-manifest` v1 updated
their owner provenance to released Alloy `v0.1.0`, and `mcp-openapi-bridge`
was adopted for automated constant-parity checks.

## Service manifest schema

ferrum-contracts publishes `schemas/service-manifest/v1.schema.json` (EXISTING/implemented),
transcribed from `manifest.rs`, with `additionalProperties: false` at the top
level. The shared schema includes the optional `[agents]` section (`enabled`,
`endpoint_path`, `namespace`). Alloy vendors it byte-exact from
`contracts-edge-1.0.1` at
`ferrum-contracts/schemas/service-manifest/v1.schema.json` (listed in the PIN).
`every_accepted_otel_endpoint_validates_against_service_manifest_v1` in
`crates/ferrum-alloy-edge/tests/export.rs` runs every `gateway.otel_endpoint`
case Alloy's tests use through matchers of the schema's two patterns (and checks
that the vendored patterns are the ones implemented), so nothing Alloy accepts
there is refused by v1. Alloy's own parser accepts manifests with or without
`[agents]`. The canonical schema is a transcription, not an owner-exported
schema: post-default validation, derived resource ID lengths and endpoint relationships
still belong to the owner parser. Consumer presentation bounds do not redefine them.
