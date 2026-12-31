# Contracts

| Path | Contract | Status |
|---|---|---|
| `diagnostics/diagnostic-report.v1.schema.json` | `ferrum.diagnostic_report` v1, JSON Schema 2020-12 | Implemented by `ferrum-alloy-diagnostics`; vendored and pinned from `contracts-edge-1.7.0` under `ferrum-contracts/`; shared status **EXISTING**/implemented with root's accepted unchanged v1 freeze. Anvil's read-only importer is merged and qualified in [#312](https://github.com/ferrum-edge/ferrum-anvil/pull/312). |
| `ferrum-contracts/schemas/diagnostic-ref/v1.schema.json` | `ferrum.diagnostic_ref` v1, JSON Schema 2020-12 | Vendored and pinned from `contracts-edge-1.7.0` (byte-identical to earlier v1 freezes); Alloy validates and binds authenticated lookup records per ADR 0009 |
| `ferrum-contracts/fixtures/diagnostic-ref/{valid,invalid}/*.json` | Ten selected released lookup record fixtures | Byte-exact from `contracts-edge-1.7.0`; parser, binding, and hosted HTTP fixture tests |
| `ferrum-contracts/fixtures/service-manifest/{valid,invalid}/*.json` | The shared `ferrum.service_manifest` v1 fixtures | Byte-exact from `contracts-edge-1.7.0`; `pinned_service_manifest_fixtures_match_validate` in `crates/ferrum-alloy-edge/tests/pairing.rs` requires `ServiceManifest` to accept every valid fixture and refuse every invalid one. |
| `ferrum-contracts/vocabularies/mcp-openapi-bridge.json` | Edge `x-ferrum-mcp` OpenAPI-to-MCP bridge admission vocabulary (`schemas/vocabulary-mcp-openapi-bridge/v1.schema.json` and fixtures) | Byte-exact from `contracts-edge-1.7.0`; `mcp_openapi_bridge_constants_match_the_pinned_vocabulary` in `crates/ferrum-alloy-edge/tests/pairing.rs` checks Alloy's copied constants in `crates/ferrum-alloy-edge/src/agents.rs` against it. |
| `fixtures/reports/*.json` | Reports exercising rules r001–r004, r006, and r007 (including an observed Ferrum Edge diagnostic reference), a forged `verified` claim, a newer minor version (1.1), and an unsupported major version (2.0) | Used by `crates/ferrum-alloy-diagnostics/tests` and the CLI tests; `fixtures/reports/gateway-diagnostic-ref.json` is a candidate for upstreaming to ferrum-contracts |
| `fixtures/reports/*.expected.txt` | Deterministic rendering snapshots | Regenerate with `UPDATE_SNAPSHOTS=1` and review the diff |
| `fixtures/otlp/*.jsonl` | OTLP/JSON trace exports (Collector `file` exporter format) with Ferrum Edge and Alloy spans | Importer tests |
| `fixtures/manifests/*.toml` | `ferrum.service_manifest` v1 examples | **EXISTING**/implemented with root's accepted unchanged v1 freeze published in `contracts-edge-0.9.11`; fixture comments retain historical PROPOSED text. Foundry [#540](https://github.com/ferrum-edge/ferrum-foundry/pull/540) and Nexus [#519](https://github.com/ferrum-edge/ferrum-nexus/pull/519) have merged, qualified authenticated previews as of 2026-10-04. |
| `fixtures/manifests/*.edge.yaml` | Generated Ferrum Edge file-mode configuration | Snapshots; regenerate with `UPDATE_SNAPSHOTS=1` in hosted CI. CI validates `plain-http.edge.yaml` and `minimal.edge.yaml` (no `gateway.otel_endpoint`, so its `otel_tracing` plugin is propagation-only) with `ferrum-edge validate` on every supported Edge release (`v1.7.0` and `v1.6.0`), and serves `minimal.edge.yaml` in front of a header-echo backend to check that a caller's `traceparent`/`tracestate` never reach it. `orders-api.toml` and its snapshot export to `https://otel-collector:4318`. |
| `fixtures/openapi/orders-api.{toml,input.json}` | A manifest with the `[agents]` section and a utoipa-style document declaring agent tools (`x-ferrum-mcp`) | `[agents]` is included in the shared service-manifest schema; the extension is validated against supported Edge `1.x` releases (`v1.7.0` and `v1.6.0`) |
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
no symbolic links, content hashes). The pin is `contracts-edge-1.7.0` at
`bdc4689f733ce70b4fcd4c60344712774216f67e` (SSH-signed tag object
`f452b5924887682f7b785e323c50ad77a67049a3`, 35 pinned files). Both shared v1
contracts are EXISTING/implemented; both the canonical provenance and Alloy's
own copy (`diagnostics/diagnostic-report.v1.schema.json`) record
`availability: released` (`v0.1.0`, `c949978d7e90be33bac6a16e23744bcdd4ee3924`)
while retaining the original qualified owner commit in `coordinated_release`;
the wire schema is unchanged. The
vendored files are byte-verified and never edited or line-ending converted
(`.gitattributes` marks them `-text`). The pairing tests in
`crates/ferrum-alloy-edge/tests/pairing.rs` verify every vendored file's SHA-256,
compare Alloy's gateway error tokens, released gateway diagnostic headers, and
`x-ferrum-mcp` bridge admission constants with the pinned vocabularies, compare
the entire diagnostic-report schema with the pin except `$id` and `x-contract`
(including all descriptions), and check the shared Finding fixtures against
Alloy's schema and `Finding` type.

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

Outside `$id` and `x-contract`, the adopted `diagnostic-report` v1 wire schema
is unchanged from the original `contracts-edge-0.9.11` freeze (including all
descriptions and historical PROPOSED/incomplete-import wording); `contracts-edge-1.0.1`
(unchanged in `contracts-edge-1.1.0`, `contracts-edge-1.1.1`, `contracts-edge-1.2.0`, `contracts-edge-1.2.1`, `contracts-edge-1.3.0`, `contracts-edge-1.4.0`, `contracts-edge-1.5.0`, `contracts-edge-1.6.0` and `contracts-edge-1.7.0`) updates `x-contract` provenance and publication metadata to reflect Alloy's
`v0.1.0` release while preserving `coordinated_release.contracts_tag = "contracts-edge-0.9.11"`,
and local `contracts_tag`/`contracts_commit` track this adoption. All 12
diagnostic fixtures remain byte-identical. Canonical deployment schemas and
fixtures are outside Alloy's adoption scope and grant Alloy no deployment
capability. Never rewrite canonical-owned bytes or weaken full schema parity
outside `$id`/`x-contract`. This adoption updates the pin and local metadata
together. The current
[contracts-edge-1.7.0 release](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.7.0)
pins Ferrum Edge `v1.7.0` (`4b510626b22ca87b3625f7d3db5a550a617899a8`) across 35
vendored files: the two gateway vocabularies, the `mcp-openapi-bridge`
vocabulary with its schema and four fixtures, the `diagnostic-ref`,
`diagnostic-report`, and `service-manifest` v1 schemas, and the 24 shared
diagnostic-finding, diagnostic-ref, and service-manifest fixtures. This is the
pin of Alloy `v1.7.0`. Relative to the prior `contracts-edge-1.6.0` pin
(`844e283df52724a5ca98255224d44b702e5bc9ac`, Edge `v1.6.0`, Alloy `v1.6.0`),
only the three vocabularies changed: their Edge provenance `ref`/`commit` and
`edge_release`, and in the two gateway vocabularies `main_branch_delta`. No
`X-Gateway-Error` token, token meaning, `ErrorClass` value or meaning,
`x-ferrum-mcp` admission constant, or gateway header name, role or direction
changed, and every vendored schema and fixture is byte-identical. The five schemas whose Edge
provenance this tag updates (`admin-conditional-snapshot` v1,
`admin-deployment-snapshot` v2, `admin-deployment-mutation-acknowledgement` v1,
`backend-egress-policy` v2 and `vocabulary-backend-egress-policy` v2) are not
among the vendored files. The `contracts-edge-1.6.0` adoption (Alloy `v1.6.0`) moved from the
`contracts-edge-1.5.0` pin (`80d0953bc4bc35a27a6a1c84fd8b2db7ae4cdce1`,
Edge `v1.5.0`), and only the three vocabularies changed: their Edge provenance
and version numbers, and in the two gateway vocabularies `main_branch_delta` and
one provenance note each. The note in `gateway-headers.json` says that request
trailers lose the whole `x-forwarded-*` namespace; the one in
`gateway-errors.json` says that its values are unchanged. No token, token
meaning, `ErrorClass` value or meaning, admission constant, or gateway header
name, role or direction changed, and every vendored schema and fixture was
byte-identical. The `contracts-edge-1.5.0` adoption (Alloy
`v1.5.0`) moved from the `contracts-edge-1.4.0` pin
(`8f10c57c3293cae0a578bc73a908a60deaeea2f6`, Edge `v1.4.0`), and only the three
vocabularies changed, in the same provenance and version fields.
The `contracts-edge-1.4.0` adoption (Alloy `v1.4.0`) moved from the
`contracts-edge-1.3.0` pin (`33e9ca2d530faca2a30895f0fa1908b16701b23b`,
Edge `v1.3.0`), and only the three vocabularies changed. `gateway-errors.json`
updated the meanings of the `ErrorClass` values `protocol_error`,
`connection_pool_error` and `connection_closed` (Edge #8252, #8258), its notes
and the names of its sources; all three moved their Edge provenance
`ref`/`commit` and `edge_release`, and the two gateway vocabularies their
`main_branch_delta`. No `X-Gateway-Error` token, token meaning, `ErrorClass`
value, `x-ferrum-mcp` admission constant, or gateway header entry changed, and
every vendored schema and fixture was byte-identical.
The `contracts-edge-1.3.0` adoption (Alloy `v1.3.0`) moved from the
`contracts-edge-1.2.1` pin (`3566db430163a24b4ec45b6f536f1d6592cdac85`,
Edge `v1.2.1`), and only the three vocabularies changed. `gateway-errors.json`
widened the meanings of the `ErrorClass` values `protocol_error` and
`connection_pool_error` (Edge #8244) and extended its notes; all three moved their
Edge provenance `ref`/`commit` and `edge_release`, and the two gateway
vocabularies their `main_branch_delta`. No `X-Gateway-Error` token, token
meaning, `ErrorClass` value, `x-ferrum-mcp` admission constant, or gateway
header entry changed, and every vendored schema and fixture was byte-identical.
The `contracts-edge-1.2.1` adoption (between Alloy `v1.2.0` and `v1.3.0`) moved from the
`contracts-edge-1.2.0` pin and changed only Edge provenance and version numbers.
The `contracts-edge-1.2.0` adoption (Alloy `v1.2.0`) moved from the
`contracts-edge-1.1.1` pin (`10dd907b8051372b69cac1e699ba6bada4ac8688`,
Edge `v1.1.1`): `vocabularies/gateway-errors.json` added the `ErrorClass` values
`request_header_too_large` and `backend_protocol_mismatch` and widened the
meaning of `connection_failure`, described six existing classes in more detail,
and mapped `dispatch_policy_rejected` to `connection_failure`. The three
vocabularies moved their Edge provenance, `edge_release`, `main_branch_delta`
and note text. No
`X-Gateway-Error` token, `x-ferrum-mcp` admission constant, or gateway header
name, role, or direction changed, and every vendored fixture was byte-identical.
The `contracts-edge-1.1.1` adoption (after Alloy `v1.1.0`) moved from the
`contracts-edge-1.1.0` pin and changed only Edge provenance and descriptive
text. The `contracts-edge-1.1.0` adoption (Alloy
`v1.1.0`) moved from the `contracts-edge-1.0.1` pin (`fe3d0661d5262fb920fe44c481b73f1bd1c5df7d`,
Edge `v1.0.1`), only the three vocabularies changed: their Edge provenance
`ref`/`commit`, `edge_release`, `main_branch_delta` and note text, and the
`X-Gateway-Upstream-Status` `edge_behavior` text in
`vocabularies/gateway-headers.json`, which then also named strict locality
keeping an unhealthy local target. No `X-Gateway-Error` token, token meaning,
`ErrorClass`, `x-ferrum-mcp` admission constant, or gateway header name, role,
or direction changed, and every vendored schema and fixture was byte-identical.
The earlier `contracts-edge-1.0.1` adoption (Alloy `v1.0.0`) moved from the
`0.9.21` pin, adopted `mcp-openapi-bridge` for automated constant-parity
checks, and updated the `diagnostic-report` and `service-manifest` v1 owner
provenance to released Alloy `v0.1.0`.

## Service manifest schema

ferrum-contracts publishes `schemas/service-manifest/v1.schema.json` (EXISTING/implemented),
transcribed from `manifest.rs`, with `additionalProperties: false` at the top
level. The shared schema includes the optional `[agents]` section (`enabled`,
`endpoint_path`, `namespace`). Alloy vendors it byte-exact from
`contracts-edge-1.7.0` at
`ferrum-contracts/schemas/service-manifest/v1.schema.json` (listed in the PIN).
`every_accepted_otel_endpoint_validates_against_service_manifest_v1` in
`crates/ferrum-alloy-edge/tests/export.rs` runs every `gateway.otel_endpoint`
case Alloy's tests use through matchers of the schema's two patterns (and checks
that the vendored patterns are the ones implemented), so nothing Alloy accepts
there is refused by v1. Alloy's own parser accepts manifests with or without
`[agents]`. The canonical schema is a transcription, not an owner-exported
schema: post-default validation, derived resource ID lengths and endpoint relationships
still belong to the owner parser. Consumer presentation bounds do not redefine them.
