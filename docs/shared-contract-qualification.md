# Shared contract v1 qualification, freeze and adoption

2026-10-04. **Root accepted the unchanged shared v1 freeze at qualified Alloy owner
`81cbb410d34ff5fba1f3d54cfd2e7ebccaed397e`; canonical publication is complete.**
[`contracts-edge-0.9.11`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-0.9.11)
at `390edbd5b2485af0988e02f7827fde778d76ae0a` marks `ferrum.diagnostic_report` v1
and `ferrum.service_manifest` v1 EXISTING/implemented. This branch then adopted
`contracts-edge-0.9.12` and verified Edge v0.9.12 (the dated qualification
record below); `main` then adopted
[`contracts-edge-0.9.17`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-0.9.17)
at `f7ba1a9b9885900d1e110f76d38e37a02eda13c8` with Edge v0.9.17 (baseline) and
v0.9.15 (previous), then
[`contracts-edge-0.9.19`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-0.9.19)
at `d96b0292a0f87647f7552f25e0e5ce1b4ae30f8b` with Edge v0.9.19 (baseline) and
v0.9.17 (previous); both pairings passed on `main` at `322a5f1` by
[push CI 41588507875](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41588507875).
That adoption moved the `orders-api` manifest fixture and its snapshot to
`https://otel-collector:4318`, because Edge v0.9.19 drops a cleartext exporter
to a host that is not a loopback IP literal. `main` then adopted
[`contracts-edge-0.9.20`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-0.9.20)
at `39da322083044c2e92617209e62983c92387f0ad` (SSH-signed tag object
`82b277b495e73cfadfacb6f3123de02a984658e4`) with Edge v0.9.20 (baseline) and
v0.9.19 (previous); both pairings passed on `main` at `3c7a040`
by [push CI 41809300101](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41809300101). Only the two gateway vocabularies change: their
`edge_release` and Edge provenance, Edge's notes, a new `docs/size_limits.md`
source, and the `protocol_error` `ErrorClass` meaning (a gRPC backend failure
seen at or after the client deadline now settles as that deadline). No
`X-Gateway-Error` token, token meaning, header or availability changes. The report and diagnostic-ref schemas
and all 12 diagnostic fixtures are byte-identical to `contracts-edge-0.9.19`,
and the local report `x-contract` `contracts_tag`/`contracts_commit` name the
new pin. No producer wire fields, bounds, enums, reader rules or fixture
payloads change. The only generated snapshot changes are the known Edge
release/source headers.

The historical Edge v0.9.21 bump ([#334](https://github.com/ferrum-edge/ferrum-alloy/pull/334))
adopted
[`contracts-edge-0.9.21`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-0.9.21)
at `92d8da5be93ea1ece9f47729b1f7aa10ae8a7c3f` (SSH-signed tag object
`3e7e10ef6d4aefa9874319326943ec2186b29981`) with Edge v0.9.21 (baseline) and
v0.9.20 (previous), passing on `main` at `d54999f` via
[push CI 45810462627](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/45810462627).
That pre-1.0 window is now historical.

For Alloy `v1.0.0`, the repository adopted signed
[`contracts-edge-1.0.1`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.0.1)
at `fe3d0661d5262fb920fe44c481b73f1bd1c5df7d` (SSH-signed tag object
`a834ad82cc4c5e987eba122f542e9d3aee90d1b8`) paired with Ferrum Edge `v1.0.1`
(`a2974b9f1594de32fec3722612f899946486a8ab`), as recorded in
[compatibility.json](compatibility.json) and `contracts/ferrum-contracts/PIN`
(35 pinned files). Relative to `contracts-edge-0.9.21`, no `X-Gateway-Error`
token, token meaning, `ErrorClass` value, or gateway header name, role, or
direction changed; `diagnostic-report` and `service-manifest` v1 updated owner
provenance to released Alloy `v0.1.0` (`c949978d7e90be33bac6a16e23744bcdd4ee3924`)
while retaining the original qualified owner commit in `coordinated_release`;
and `vocabularies/mcp-openapi-bridge.json`, its v1 schema, and its four
fixtures were added to `PIN` and verified against `crates/ferrum-alloy-edge/src/agents.rs`
by `crates/ferrum-alloy-edge/tests/pairing.rs`.

For Alloy `v1.1.0`, the repository adopted signed
[`contracts-edge-1.1.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.1.0)
at `d773575ae688a5c66f5a0b36949c52700d8a871c` (SSH-signed tag object `37ca1518e7c19a93bae4d25915c9cfcbf2f4c4a8`)
paired with Ferrum Edge `v1.1.0` (`2835498fa6b0f270ea3e1110553fed55e2fc3c0c`,
baseline) and `v1.0.1` (previous), as recorded in
[compatibility.json](compatibility.json) and `contracts/ferrum-contracts/PIN`
(the same 35 pinned files). Relative to `contracts-edge-1.0.1`, only
`vocabularies/gateway-errors.json`, `vocabularies/gateway-headers.json` and
`vocabularies/mcp-openapi-bridge.json` change, in their Edge provenance,
`edge_release`, `main_branch_delta` and note text, plus the
`X-Gateway-Upstream-Status` `edge_behavior` text. No `X-Gateway-Error` token,
token meaning, `ErrorClass` value, `x-ferrum-mcp` admission constant, or
gateway header name, role, or direction changed; the `diagnostic-report`,
`diagnostic-ref`, `service-manifest` and `vocabulary-mcp-openapi-bridge`
schemas and all 28 vendored fixtures are byte-identical, and the local report
`x-contract` `contracts_tag`/`contracts_commit` name the new pin.

After Alloy `v1.1.0`, the repository adopted signed
[`contracts-edge-1.1.1`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.1.1)
at `10dd907b8051372b69cac1e699ba6bada4ac8688` (SSH-signed tag object `711900cdedf00c5b8b5616d733854bf36f64ddc4`)
paired with Ferrum Edge `v1.1.1` (`ff9cd8e0fc4a1456505d378d922773e9b3fbdb13`,
baseline) and `v1.1.0` (previous), as recorded in
[compatibility.json](compatibility.json) and `contracts/ferrum-contracts/PIN`
(the same 35 pinned files). Relative to `contracts-edge-1.1.0`, only the three
vocabularies change, in their Edge provenance, `edge_release`, the
gateway-errors `v1.1.1` re-read note, and `main_branch_delta`. No
`X-Gateway-Error` token, token meaning, `ErrorClass` value, `x-ferrum-mcp`
admission constant, or gateway header entry changed; every vendored schema and
fixture is byte-identical, and the local report `x-contract`
`contracts_tag`/`contracts_commit` name the new pin.

For Alloy `v1.2.0`, the repository adopted signed
[`contracts-edge-1.2.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.2.0)
at `119cafd9bb306fb0bad461cd97b5189134538935` (SSH-signed tag object `96e98bc5935049d0175bcb95838042c555bc9994`)
paired with Ferrum Edge `v1.2.0` (`409d89d65fa3df52f014e669d43735337dbd9865`,
baseline) and `v1.1.1` (previous), as recorded at that tag in
[compatibility.json](https://github.com/ferrum-edge/ferrum-alloy/blob/v1.2.0/docs/compatibility.json)
and
[`contracts/ferrum-contracts/PIN`](https://github.com/ferrum-edge/ferrum-alloy/blob/v1.2.0/contracts/ferrum-contracts/PIN)
(the same 35 pinned files). Relative to `contracts-edge-1.1.1`, the
`gateway-errors` vocabulary adds the `ErrorClass` values
`request_header_too_large` and `backend_protocol_mismatch` and widens the
meaning of `connection_failure`, describes six existing classes in more detail,
and maps `dispatch_policy_rejected` to `connection_failure`. The three
vocabularies move their Edge provenance, `edge_release`, `main_branch_delta`
and note text. No
`X-Gateway-Error` token, `x-ferrum-mcp` admission constant, or gateway header
name, role, or direction changed; every vendored fixture is byte-identical, and
the local report `x-contract` `contracts_tag`/`contracts_commit` name the new
pin.

Between Alloy `v1.2.0` and `v1.3.0`, the repository adopted signed
[`contracts-edge-1.2.1`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.2.1)
at `3566db430163a24b4ec45b6f536f1d6592cdac85` (SSH-signed tag object `ea0cd2dd571993ca98b7afb4f8a3abbd1f999979`)
paired with Ferrum Edge `v1.2.1` (`39f4422d16d24aac8e246648900b9c58b72f1d1d`,
baseline) and `v1.2.0` (previous)
(the same 35 pinned files). Relative to `contracts-edge-1.2.0`, only the three
vocabularies change, in their Edge provenance, `edge_release`, and the version
numbers and commits in `main_branch_delta`. No `X-Gateway-Error` token, token
meaning, `ErrorClass` value, `x-ferrum-mcp` admission constant, or
gateway header entry changed; every vendored schema and fixture was
byte-identical.

For Alloy `v1.3.0`, the repository adopted signed
[`contracts-edge-1.3.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.3.0)
at `33e9ca2d530faca2a30895f0fa1908b16701b23b` (SSH-signed tag object `f82b8ba1b1c327681c0698e83913bcee80da48f8`)
paired with Ferrum Edge `v1.3.0` (`31b54427a73511f4702121b35bbc8f4b194f2718`,
baseline) and `v1.2.1` (previous)
(the same 35 pinned files). Relative to `contracts-edge-1.2.1`, only the three
vocabularies changed. `gateway-errors.json` widened the meanings of the
`ErrorClass` values `protocol_error` and `connection_pool_error` (Edge #8244) and
extended its notes; all three moved their Edge provenance and `edge_release`, and
the two gateway vocabularies their `main_branch_delta`. No `X-Gateway-Error`
token, token meaning, `ErrorClass` value, `x-ferrum-mcp` admission constant, or
gateway header entry changed; every vendored schema and fixture was
byte-identical.

For Alloy `v1.4.0`, the repository adopted signed
[`contracts-edge-1.4.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.4.0)
at `8f10c57c3293cae0a578bc73a908a60deaeea2f6` (SSH-signed tag object `b6e67a087d2f40431769cd0d589a84854f7feecd`)
paired with Ferrum Edge `v1.4.0` (`51db83be5d135b3d0351914a5555d52622a98865`,
baseline) and `v1.3.0` (previous)
(the same 35 pinned files). Relative to `contracts-edge-1.3.0`, only the three
vocabularies changed. `gateway-errors.json` updated the meanings of the
`ErrorClass` values `protocol_error`, `connection_pool_error` and
`connection_closed` (Edge #8252, #8258), its notes and the names of its sources;
all three moved their Edge provenance and `edge_release`, and the two gateway
vocabularies their `main_branch_delta`. No `X-Gateway-Error` token, token
meaning, `ErrorClass` value, `x-ferrum-mcp` admission constant, or gateway
header entry changed; every vendored schema and fixture was byte-identical.

For Alloy `v1.5.0`, the repository adopted signed
[`contracts-edge-1.5.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.5.0)
at `80d0953bc4bc35a27a6a1c84fd8b2db7ae4cdce1` (SSH-signed tag object `ae1ac3b3fc966cf6ee340bbf110e5a8ca898f1da`)
paired with Ferrum Edge `v1.5.0` (`bb0ac8d7ef7b4730503da236ac2ec4ede0a83366`,
baseline) and `v1.4.0` (previous)
(the same 35 pinned files). Relative to `contracts-edge-1.4.0`, only the three
vocabularies changed, in their Edge provenance and `edge_release`, and the two
gateway vocabularies in their `main_branch_delta`. No `X-Gateway-Error` token,
token meaning, `ErrorClass` value or meaning, `x-ferrum-mcp` admission constant,
or gateway header entry changed; every vendored schema and fixture was
byte-identical.

For Alloy `v1.6.0`, the repository adopted signed
[`contracts-edge-1.6.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.6.0)
at `844e283df52724a5ca98255224d44b702e5bc9ac` (SSH-signed tag object `93ada44d275bd689083e06132b649b6a29be878a`)
paired with Ferrum Edge `v1.6.0` (`2c97e5870c91b6bef1e553496b6722a6fdb5f832`,
baseline) and `v1.5.0` (previous)
(the same 35 pinned files). Relative to `contracts-edge-1.5.0`, only the three
vocabularies changed, in their Edge provenance and `edge_release`, and the two
gateway vocabularies in their `main_branch_delta` and one provenance note each.
The note in `gateway-headers.json` says that request trailers now lose the whole
`x-forwarded-*` namespace; Alloy reads no request trailer, so nothing in it
follows. The note in `gateway-errors.json` says that its values are unchanged.
No `X-Gateway-Error` token, token meaning, `ErrorClass` value or meaning,
`x-ferrum-mcp` admission constant, or gateway header name, role or direction
changed; every vendored schema and fixture was byte-identical.

For Alloy `v1.7.0`, the repository adopts signed
[`contracts-edge-1.7.0`](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-1.7.0)
at `bdc4689f733ce70b4fcd4c60344712774216f67e` (SSH-signed tag object `f452b5924887682f7b785e323c50ad77a67049a3`)
paired with Ferrum Edge `v1.7.0` (`4b510626b22ca87b3625f7d3db5a550a617899a8`,
baseline) and `v1.6.0` (previous), as recorded in
[compatibility.json](compatibility.json) and `contracts/ferrum-contracts/PIN`
(the same 35 pinned files). Relative to `contracts-edge-1.6.0`, only the three
vocabularies change, in their Edge provenance and `edge_release`, and the two
gateway vocabularies in their `main_branch_delta`. No `X-Gateway-Error` token,
token meaning, `ErrorClass` value or meaning, `x-ferrum-mcp` admission constant,
or gateway header name, role or direction changed; every vendored schema and
fixture is byte-identical, and the local report `x-contract`
`contracts_tag`/`contracts_commit` name the new pin.

## v0.9.12 adoption (2026-10-05, historical)

The canonical v0.9.12 release was published at 13:58:38 UTC after its sole
main PUSH [Validate contracts run 37320780987](https://github.com/ferrum-edge/ferrum-contracts/actions/runs/37320780987)
succeeded. All 16 existing adopted paths match that immutable Git tree. The
report and all 12 diagnostic fixtures are byte-identical to the v0.9.11 pin;
the diagnostic-ref schema refreshes only provenance. The report's original
v0.9.11 coordinated-release metadata and its freeze-time owner `unreleased`
availability remain intact (Alloy has since been released as `v0.1.0`).
The two gateway vocabularies refresh Edge provenance, and admin ETag/If-Match
wording adds deployment-v1. Alloy consumes no new admin deployment surface or
schema. The [inventory](edge-contract-inventory.md#historical-re-audits) records
the static re-audit and unchanged data-plane/trust/lifecycle boundaries.

The preceding bot head `39e9404` passed both release-specific Edge jobs in
[run 37328114541](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/37328114541)
but failed all three OS test jobs and feature combinations because both
canonical vocabularies still named v0.9.11. Its separate PR workflow ran no
jobs (`action_required`). The pin repair requires fresh whole-head hosted
qualification; those earlier passing subsets and upstream publication do not
qualify the repaired commit. Historical freeze/publication evidence follows.

## Qualified inputs

The [implementation ledger](implementation-status.md#cross-repository-dependencies)
records hosted gates, merge commits and consumer limits for these immutable inputs:

| Consumer | Qualified head | Scope |
|---|---|---|
| [Anvil #312](https://github.com/ferrum-edge/ferrum-anvil/pull/312) | [`591cb734`](https://github.com/ferrum-edge/ferrum-anvil/tree/591cb7343dc2cac3a3b540cdc7ba4dd7f2826c0d) | Merged bounded read-only diagnostic importer; all 27 canonical fixtures plus the real Alloy golden from `0c260f5379939ff46d681666bfbcd65b8518b08d`, with native Linux/macOS/Windows qualification. |
| [Foundry #540](https://github.com/ferrum-edge/ferrum-foundry/pull/540) | [`ea322e9f`](https://github.com/ferrum-edge/ferrum-foundry/tree/ea322e9f584885c09e59fcbbbe255148754b476c) | Merged authenticated, namespace-authorized, redacted manifest preview with strict shared-fixture tests and gateway admission coverage. |
| [Nexus #519](https://github.com/ferrum-edge/ferrum-nexus/pull/519) | [`77fdb767`](https://github.com/ferrum-edge/ferrum-nexus/tree/77fdb767ec8ef04e88f13df9fb291bc77fbd0344) | Merged strict manifest preview and unreleased MCP subsets; all 11 checks across both PR workflows passed, including all eight required Actions checks; zero review threads. Root recorded whole-scope and fresh independent reviews. |
| [GitForgeOps #461](https://github.com/ferrum-edge/ferrum-edge-git-forge-ops/pull/461) | [`e06f986d`](https://github.com/ferrum-edge/ferrum-edge-git-forge-ops/tree/e06f986dfeabb9bcb0c546c74b646f01e1c2a932) | Merged validation of two actual Alloy-generated resource trees, not direct manifest JSON adoption or production apply. |

The diagnostic importer exists and is qualified. Existing manifest fields now have
agreement through two qualified strict consumer fixture suites:
[Foundry](https://github.com/ferrum-edge/ferrum-foundry/blob/ea322e9f584885c09e59fcbbbe255148754b476c/server/routes/service-manifest.test.ts)
and [Nexus](https://github.com/ferrum-edge/ferrum-nexus/blob/77fdb767ec8ef04e88f13df9fb291bc77fbd0344/server/src/test/service-manifest.test.ts).
Both consume canonical r2 fixtures; consumer presentation bounds do not redefine
the producer contract. The current Alloy producer's v1 wire fields and bounds remain
unchanged at the [qualified owner source](https://github.com/ferrum-edge/ferrum-alloy/tree/81cbb410d34ff5fba1f3d54cfd2e7ebccaed397e).
Its sole applicable main PUSH [CI 37238543236](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/37238543236)
passed all 18 checks/jobs. Root accepted the owner qualification and unchanged v1
freeze after full owner review and fresh independent review with no findings.
Those gates qualify that immutable owner, not this later adoption commit.

## Authority and release limits

Foundry's [accepted presentation ADR](https://github.com/ferrum-edge/ferrum-foundry/blob/ea322e9f584885c09e59fcbbbe255148754b476c/docs/adr/0001-alloy-authenticated-presentation.md)
preserves the boundary: no new diagnostics backend or trace store, no production
apply, URL fetch, TLS-file read or diagnostic import. Anvil's preview remains
unverified/unknown. Service reports and manifest previews grant no confirmation
authority; only a bound authenticated Edge-admin G01 record may confirm its own
recorded facts under [ADR 0009](adr/0009-authenticated-edge-diagnostic-lookup.md), never timing attribution.

`contracts-edge-0.9.9-r2` at
[`591c73a3`](https://github.com/ferrum-edge/ferrum-contracts/tree/591c73a3f965fdab440c3a76b2707accdf491ba5)
and its pins/PROPOSED annotations remain historical released bytes. Their older
incomplete-consumer wording does not negate the qualified inputs above. The new
[canonical adoption record](https://github.com/ferrum-edge/ferrum-contracts/blob/390edbd5b2485af0988e02f7827fde778d76ae0a/docs/adoption.md)
binds those same four slices and qualified Alloy owner. The owner's
[pairing test](https://github.com/ferrum-edge/ferrum-alloy/blob/81cbb410d34ff5fba1f3d54cfd2e7ebccaed397e/crates/ferrum-alloy-edge/tests/pairing.rs)
compares the entire diagnostic-report schema outside `$id` and `x-contract`,
**including descriptions**.

The canonical [PR #13](https://github.com/ferrum-edge/ferrum-contracts/pull/13)
merged at 22:40:08 UTC with final reviewed head
`0cf926686f2164ad0b4de7b27e2eb5a25df6a261` as its second parent. Final-head
[CI 37240041628](https://github.com/ferrum-edge/ferrum-contracts/actions/runs/37240041628)
and exact merge/main PUSH [CI 37240886730](https://github.com/ferrum-edge/ferrum-contracts/actions/runs/37240886730)
passed; the canonical tag/release was published at 22:41:21 UTC.

Canonical `x-contract` carries the EXISTING/implemented decision with owner
`availability: unreleased`. Report descriptions outside `$id`/`x-contract`
still contain the historical PROPOSED and untested-import text copied from owner
81cbb. They are exact historical annotations, not a reversal of current status.
The tagged source's prepared/pending-publication wording records its earlier
state; the actual GitHub release above records completed publication. Vendored
bytes are never manually rewritten, and parity still includes every description.
The manifest schema remains a transcription of owner structs and validation;
post-default bounds, derived IDs and endpoint relationships remain owner rules.

1. **Adoption candidate (this branch, 2026-10-05; superseded on `main` by the
   `contracts-edge-0.9.17` / Edge v0.9.17 adoption named above):** pin all 16 adopted files byte-exact from
   the canonical tag, update every checksum and local report status metadata,
   and pair the Edge baseline with `v0.9.12` at
   `0d917701b63ef38210c49df830f48cf0457cbc7d`, default image index
   `sha256:80526b59cbbdc2bfcc8bae9241da4e5395414cf07bf0be4effd4c73c51684ee4`.
   Keep v0.9.11 as the previous release under the existing latest-plus-previous policy.
2. **Fresh hosted adoption gates (root):** require formatting, full pairing/schema
   parity, strict fixtures, HTTP lookup and both Edge matrix jobs on the new Alloy
   commit; qualified owner/canonical CI does not establish this branch's CI result.
   Preserve immutable earlier consumer slices and qualify each new consumer pin
   separately, including strict manifest/cross-store/HTTP boundaries.
3. **Tracker disposition (root):** #27 closed as completed on 2026-10-06 and #28 on
   2026-11-05. Neither closure grants performance, production-apply, trace-store or
   separate crate publishing acceptance.

This accepted shared freeze does not grant
the separate owner publishing approval that any registry release needs; [#24](release.md#distribution-decision) first settled on Git-only distribution, and the owner approved crates.io publication from `v1.1.0` on 2026-12-05.
