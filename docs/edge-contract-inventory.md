# Ferrum Edge contract inventory

This document lists every Ferrum Edge header, attribute, endpoint, error token, and timing field Ferrum Alloy relies on, emits, or deliberately does not rely on. Each entry gives its source, producer, consumer, trust rules, lifecycle boundary, protocol coverage, tests, and status. Every item was checked against Edge source; nothing is listed as a contract on the strength of an example or design note alone.

**Status values**

| Status | Meaning |
|---|---|
| **EXISTING** | Present in the Edge release below and verified in its source. For Alloy-owned items, implemented in this repository. |
| **PROPOSED** | Not implemented by its would-be producer or consumer. Historical PROPOSED descriptions/fixture comments are retained for exact pairing; current shared v1 status is EXISTING/implemented in canonical `x-contract`. |
| **UNAVAILABLE** | Not produced by supported Edge `v1.7.0` (the contract baseline) or `v1.6.0`. Alloy must not assume it and reports it as missing evidence. Historical release-specific absences are marked separately. |

## Revisions inspected

| Repository | Revision | Role |
|---|---|---|
| ferrum-edge/ferrum-edge | `v1.7.0` = `4b510626b22ca87b3625f7d3db5a550a617899a8` (2026-12-31) | **Contract baseline** (Alloy `v1.7.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:e64576587891c0a674c8c998f2ad932443ecb86c7e76eb40bafa4fdc15c2da69`, `openapi.yaml` SHA-256 `866ca3b1bc55f23c66fda380393d06333cf0f3826022944eea4aeb750a712aa4`, `info.version` `1.7.0`, ConfigSync build identity `1.7.0+configsync.r12`). Cosign-verified keyless in Edge release run 52942040459 (job `Sign and attest release images`): the signature, the SLSA provenance and the SPDX SBOM attestations of this index digest, against Edge's release workflow for `v1.7.0` at that commit. Item-by-item static re-audit of `v1.6.0..v1.7.0` below (2026-12-31). |
| ferrum-edge/ferrum-edge | `v1.6.0` = `2c97e5870c91b6bef1e553496b6722a6fdb5f832` (2026-12-29) | Previous release under the latest-plus-previous policy (previous release for Alloy `v1.7.0`, contract baseline for Alloy `v1.6.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:ee8f41fba300e079d6955a0a88442904db18722513c74c68d3636b6e3099e076`, `openapi.yaml` SHA-256 `9fc22497782a392b0f22697671780485f25dde34f599c8668f6de7aa0f826b40`, `info.version` `1.6.0`, ConfigSync build identity `1.6.0+configsync.r12`). Cosign-verified keyless in Edge release run 52691714001 (job `Sign and attest release images`): the signature, the SLSA provenance and the SPDX SBOM attestations of this index digest, against Edge's release workflow for `v1.6.0` at that commit. Item-by-item static re-audit of `v1.5.0..v1.6.0` below (2026-12-29). |
| ferrum-edge/ferrum-edge | `v1.5.0` = `bb0ac8d7ef7b4730503da236ac2ec4ede0a83366` (2026-12-28) | Older release, outside the support window since the `v1.7.0` baseline (previous release for Alloy `v1.6.0`, contract baseline for Alloy `v1.5.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:12751507a8188894a3362439aa1eb3333bc90abddc6d4d5337608fe0fe34aa12`, `openapi.yaml` SHA-256 `dc1303e9fb008bc615da53fc049978b4ceb76c1ee52bf4590e50f03066b3939b`, `info.version` `1.5.0`, ConfigSync build identity `1.5.0+configsync.r12`). Cosign-verified keyless in Edge release run 52424798089 (job `Sign and attest release images`): the signature, the SLSA provenance and the SPDX SBOM attestations of this index digest, against Edge's release workflow for `v1.5.0` at that commit. Item-by-item static re-audit of `v1.4.0..v1.5.0` below (2026-12-28). |
| ferrum-edge/ferrum-edge | `v1.4.0` = `51db83be5d135b3d0351914a5555d52622a98865` (2026-12-25) | Older release, outside the support window since the `v1.6.0` baseline (previous release for Alloy `v1.5.0`, contract baseline for Alloy `v1.4.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:94967df3c530313b8b5407debb1c3aafd16c72c265611a59d3aaad7854301973`, `openapi.yaml` SHA-256 `c45256e3a74d1bd97105ac03a9005ef12f11eb46bf0ffb2946052477ff818823`, `info.version` `1.4.0`, ConfigSync build identity `1.4.0+configsync.r12`). Cosign-verified keyless in Edge release run 51850877928 (job `Sign and attest release images`): the signature, the SLSA provenance and the SPDX SBOM attestations of this index digest, against Edge's release workflow for `v1.4.0` at that commit. Item-by-item static re-audit of `v1.3.0..v1.4.0` below (2026-12-25). |
| ferrum-edge/ferrum-edge | `v1.3.0` = `31b54427a73511f4702121b35bbc8f4b194f2718` (2026-12-24) | Older release, outside the support window since the `v1.5.0` baseline (previous release for Alloy `v1.4.0`, contract baseline for Alloy `v1.3.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:488185ef6d923238c1d6ee6403c7ae7775017138a6ca11d1b5fb8d2cdfee47cb`, `openapi.yaml` SHA-256 `626f9dfd48c9038c504927e7b9142760f246be38ad3bdceb6bc7074edb57fd39`, `info.version` `1.3.0`, ConfigSync build identity `1.3.0+configsync.r12`), Cosign-verified keyless in Edge release run 51561124253 (job `Sign and attest release images`): the signature, the SLSA provenance and the SPDX SBOM attestations of this index digest, against Edge's release workflow for `v1.3.0` at that commit. The signature was verified again in edge-bump run 51589040144. Item-by-item static re-audit of `v1.2.1..v1.3.0` below (2026-12-24). |
| ferrum-edge/ferrum-edge | `v1.2.1` = `39f4422d16d24aac8e246648900b9c58b72f1d1d` (2026-12-23) | Older release, outside the support window since the `v1.4.0` baseline (previous release for Alloy `v1.3.0`, contract baseline between Alloy `v1.2.0` and `v1.3.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:a151015b7cc2753d344d15c99559547507102513c95d1f8d2165688cb737e205`, `openapi.yaml` SHA-256 `e33a3611b0042510d89f1966f6d5a66d300fc0924bf8852ff5d9829e529ce52b`, `info.version` `1.2.1`, ConfigSync build identity `1.2.1+configsync.r12`), Cosign-verified keyless in Edge release run 51190254434 (job `Sign and attest release images`): the signature, the SLSA provenance and the SPDX SBOM attestations of this index digest, against Edge's release workflow for `v1.2.1` at that commit. Patch release on the `1.2` line. Item-by-item static re-audit of `v1.2.0..v1.2.1` below (2026-12-23). |
| ferrum-edge/ferrum-edge | `v1.2.0` = `409d89d65fa3df52f014e669d43735337dbd9865` (2026-12-22) | Older release, outside the support window since the `v1.3.0` baseline (contract baseline for Alloy `v1.2.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:c9bc8fad24a31737db1e265c99f166a2ea313beea39e2bccb1d15ce374af7add`, `openapi.yaml` SHA-256 `95d5f304aa8a7293b45e73d4be30a03f49ebc57a452f6afc5949f0bb4287a52b`, `info.version` `1.2.0`, ConfigSync build identity `1.2.0+configsync.r12`), Cosign-verified keyless in Edge release run 51055116922 (job `Sign and attest release images`): the signature, the SLSA provenance and the SPDX SBOM attestations of this index digest, against Edge's release workflow for `v1.2.0` at that commit. Item-by-item static re-audit of `v1.1.1..v1.2.0` below (2026-12-22). |
| ferrum-edge/ferrum-edge | `v1.1.1` = `ff9cd8e0fc4a1456505d378d922773e9b3fbdb13` (2026-12-12) | Older release, outside the support window since the `v1.2.1` baseline (contract baseline between Alloy `v1.1.0` and `v1.2.0`, previous release for Alloy `v1.2.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:0eff61885c189f43cd884c93fa086575cc61104a21cb17a5d77ee3f20de4d05c`, `openapi.yaml` SHA-256 `b14909f8f08ba870604110248db9fc1561e7db624b9198c3fe2318d4dfac0c4b`, `info.version` `1.1.1`, ConfigSync build identity `1.1.1+configsync.r10`), Cosign-verified keyless against Edge's release workflow for `v1.1.1` at that commit in edge-bump run 49444811531 (2026-12-15). Patch release on the `1.1` line. Item-by-item static re-audit of `v1.1.0..v1.1.1` below (2026-12-15). |
| ferrum-edge/ferrum-edge | `v1.1.0` = `2835498fa6b0f270ea3e1110553fed55e2fc3c0c` (2026-12-07) | Older release, outside the support window since the `v1.2.0` baseline (contract baseline for Alloy `v1.1.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:e1ca062a74e6f5839d5970ee25f6ad1107f93377f4ecc8e49bbc13c6beaf2e09`, `openapi.yaml` SHA-256 `91352fd2cd92ed8bc0158ae6f2d8700466e2e1332537212e4f0824b79de5b754`, `info.version` `1.1.0`, ConfigSync build identity `1.1.0+configsync.r10`), re-verified with Cosign in the same edge-bump run. Item-by-item static re-audit of `v1.0.1..v1.1.0` below (2026-12-07). |
| ferrum-edge/ferrum-edge | `v1.0.1` = `a2974b9f1594de32fec3722612f899946486a8ab` (2026-12-04) | Older release, outside the support window since the `v1.1.1` baseline (contract baseline for Alloy `v1.0.0`, previous release for Alloy `v1.1.0`). Published default multi-arch index (`ferrumedge/ferrum-edge@sha256:c86003cf…e9bce631`, `openapi.yaml` SHA-256 `f8f157402d2a01d3085e05e3d0be964ad66c4771616613b1c9804b6eeb8a5adf`). First published `1.0` Edge binary and container release; item-by-item static re-audit of `v0.9.21..v1.0.1` below (2026-12-04). |
| ferrum-edge/ferrum-edge | `v0.9.21` = `f9915358c8032214f4034a17c28cdf72d14006c3` (2026-11-22) | Historical, unsupported `0.x` release (`ferrumedge/ferrum-edge@sha256:e6b0e480…4f93be`), superseded by the `1.0` support floor at Alloy `v1.0.0`. |
| ferrum-edge/ferrum-edge | `v0.9.20` = `e4a606a00352674daaef08636e3e359e6c48ba18` (2026-11-03) | Previous release under the latest-plus-previous policy (`ferrumedge/ferrum-edge@sha256:32a0b057…9a2689`), Cosign-verified keyless against Edge's release workflow for `refs/tags/v0.9.20` at that commit in edge-bump run 41653512435 (2026-11-03); item-by-item static re-audit of `v0.9.19..v0.9.20` below (2026-11-04); the v0.9.20/v0.9.19 pairings and the `contracts-edge-0.9.20` adoption passed on `main` at `3c7a040` by [push CI 41809300101](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41809300101). |
| ferrum-edge/ferrum-edge | `v0.9.19` = `510ce7121c3d9754110d330a30a3bd9b7a7b278e` (2026-10-27) | Older, unsupported release (`ferrumedge/ferrum-edge@sha256:0e2ed6d7…3cb80e`), Cosign-verified in edge-bump run 40503054714 (2026-10-27); item-by-item static re-audit of `v0.9.17..v0.9.19` in [Historical re-audits](#historical-re-audits) (2026-11-03); the v0.9.19/v0.9.17 pairings and the `contracts-edge-0.9.19` adoption passed hosted CI on `main` at `322a5f1` ([push CI 41588507875](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41588507875)). v0.9.18 was tagged but never published. |
| ferrum-edge/ferrum-edge | `v0.9.17` = `669c574c1d1e88e84dccb26a8159939e6694644d` (2026-10-10) | Older, unsupported release (`ferrumedge/ferrum-edge@sha256:f8942bed…5fd41d1`); vocabulary/schema re-audit via the `contracts-edge-0.9.17` pin (2026-10-12); the item-by-item source checklist for `v0.9.15..v0.9.17` was not recorded; the v0.9.17/v0.9.15 pairings passed hosted CI on `main` at `4b18d45` ([push CI 38685262610](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/38685262610)). |
| ferrum-edge/ferrum-edge | `v0.9.15` = `25b37395ff61bfea0f3ffd189d9011c4984fa755` (2026-10-08) | Older, unsupported release (`ferrumedge/ferrum-edge@sha256:29b468df…436eaca3`); its historical re-audit is retained in [Historical re-audits](#historical-re-audits). |
| ferrum-edge/ferrum-edge | `v0.9.14` = `9bd4d5f9caa4ebe8f0ea13e76d8a6e2172eaca7d` (2026-10-07) | Older, unsupported release (`ferrumedge/ferrum-edge@sha256:15442f1b…0da5e3f8`); its historical re-audit is retained in [Historical re-audits](#historical-re-audits). |
| ferrum-edge/ferrum-edge | `v0.9.13` = `9b83115de7ec23ab51ec4feae6bed65e596db425` (2026-10-06) | Older, unsupported release (`ferrumedge/ferrum-edge@sha256:6caa0987…05862e50`); its historical re-audit is retained in [Historical re-audits](#historical-re-audits). |
| ferrum-edge/ferrum-edge | `v0.9.11` = `c764084b3b51c3f7ffde268c039688d35e49c553` (2026-10-04) | Older, unsupported release under the previous support window (`ferrumedge/ferrum-edge@sha256:2476b502…0d36e`); its historical re-audit is retained in [Historical re-audits](#historical-re-audits). |
| ferrum-edge/ferrum-edge | `v0.9.10` = `ee040d5e3281fde424aa65f5b18004852c5b53b0` (2026-10-01) | Older, unsupported release (`ferrumedge/ferrum-edge@sha256:430d6a7d…c7dd4cc`). Historical unmarked Edge file:line references below remain from v0.9.10 unless another revision is named. |
| ferrum-edge/ferrum-edge | `v0.9.9` = `234717ce41965cd1e2b5c6c761a25475c5d7628c` (2026-10-01) | Older, unsupported release retained for historical source/qualification references. Line references marked "v0.9.9" are from this revision. |
| ferrum-edge/ferrum-edge | `v0.9.8` = `e27f2109216352c3fe9e67a7014611f3f66daa91` (2026-09-27) | Older, unsupported release retained as historical comparison for telemetry and security behavior. |
| ferrum-edge/ferrum-edge | `05997cee91bb4e1fa3dd1e64506b1512c7b16b8a` (main, 2026-09-24) | Unmarked historical line references below were spot-checked at v0.9.9 where their files were unchanged. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.7.0` = `bdc4689f733ce70b4fcd4c60344712774216f67e` | Signed canonical tag (SSH-signed tag object `f452b5924887682f7b785e323c50ad77a67049a3`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`) for Alloy `v1.7.0`. Only the three vocabularies changed relative to `contracts-edge-1.6.0`: all three move their Edge provenance (`v1.7.0`, `4b510626b22ca87b3625f7d3db5a550a617899a8`) and `edge_release`, and the two gateway vocabularies their `main_branch_delta`. No `X-Gateway-Error` token, token meaning, `ErrorClass` value or meaning, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. The five schemas whose Edge provenance this tag updates (`admin-conditional-snapshot` v1, `admin-deployment-snapshot` v2, `admin-deployment-mutation-acknowledgement` v1, `backend-egress-policy` v2 and `vocabulary-backend-egress-policy` v2) are not among the pinned files. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.6.0` = `844e283df52724a5ca98255224d44b702e5bc9ac` | Historical pin for the v1.6.0 baseline (Alloy `v1.6.0`). Published signed canonical tag (SSH-signed tag object `93ada44d275bd689083e06132b649b6a29be878a`, verified against the previous pin's `docs/allowed_signers`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Only the three vocabularies changed relative to `contracts-edge-1.5.0`: all three move their Edge provenance (`v1.6.0`, `2c97e5870c91b6bef1e553496b6722a6fdb5f832`) and `edge_release`, and the two gateway vocabularies their `main_branch_delta` and one provenance note each. The note in `vocabularies/gateway-headers.json` says that request trailers now lose the whole `x-forwarded-*` namespace; the one in `vocabularies/gateway-errors.json` says that its values are unchanged. No `X-Gateway-Error` token, token meaning, `ErrorClass` value or meaning, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.5.0` = `80d0953bc4bc35a27a6a1c84fd8b2db7ae4cdce1` | Historical pin for the v1.5.0 baseline (Alloy `v1.5.0`). Published signed canonical tag (SSH-signed tag object `ae1ac3b3fc966cf6ee340bbf110e5a8ca898f1da`, verified against the previous pin's `docs/allowed_signers`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Only the three vocabularies changed relative to `contracts-edge-1.4.0`: all three move their Edge provenance (`v1.5.0`, `bb0ac8d7ef7b4730503da236ac2ec4ede0a83366`) and `edge_release`, and the two gateway vocabularies their `main_branch_delta`. No `X-Gateway-Error` token, token meaning, `ErrorClass` value or meaning, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.4.0` = `8f10c57c3293cae0a578bc73a908a60deaeea2f6` | Historical pin for the v1.4.0 baseline (Alloy `v1.4.0`). Published signed canonical tag (SSH-signed tag object `b6e67a087d2f40431769cd0d589a84854f7feecd`, verified against the tag's `docs/allowed_signers`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Only the three vocabularies changed relative to `contracts-edge-1.3.0`. `vocabularies/gateway-errors.json` updates the meanings of the `error_classes` `protocol_error`, `connection_pool_error` and `connection_closed`, its notes and the names of its sources; all three move their Edge provenance (`v1.4.0`, `51db83be5d135b3d0351914a5555d52622a98865`) and `edge_release`, and the two gateway vocabularies their `main_branch_delta`. No `X-Gateway-Error` token, token meaning, `ErrorClass` value, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.3.0` = `33e9ca2d530faca2a30895f0fa1908b16701b23b` | Historical pin for the v1.3.0 baseline (Alloy `v1.3.0`). Published signed canonical tag (SSH-signed tag object `f82b8ba1b1c327681c0698e83913bcee80da48f8`, verified against the tag's `docs/allowed_signers`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Only the three vocabularies changed relative to `contracts-edge-1.2.1`. `vocabularies/gateway-errors.json` widens the meanings of the `error_classes` `protocol_error` and `connection_pool_error` and extends its notes; all three move their Edge provenance (`v1.3.0`, `31b54427a73511f4702121b35bbc8f4b194f2718`) and `edge_release`, and the two gateway vocabularies their `main_branch_delta`. No `X-Gateway-Error` token, token meaning, `ErrorClass` value, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.2.1` = `3566db430163a24b4ec45b6f536f1d6592cdac85` | Historical pin for the v1.2.1 baseline (between Alloy `v1.2.0` and `v1.3.0`). Published signed canonical tag (SSH-signed tag object `ea0cd2dd571993ca98b7afb4f8a3abbd1f999979`, verified against the tag's `docs/allowed_signers`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Only `vocabularies/gateway-errors.json`, `vocabularies/gateway-headers.json` and `vocabularies/mcp-openapi-bridge.json` changed relative to `contracts-edge-1.2.0`: Edge provenance (`v1.2.1`, `39f4422d16d24aac8e246648900b9c58b72f1d1d`), `edge_release`, and the version numbers and commits in `main_branch_delta`. No `X-Gateway-Error` token, token meaning, `ErrorClass`, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.2.0` = `119cafd9bb306fb0bad461cd97b5189134538935` | Historical pin for the v1.2.0 baseline (Alloy `v1.2.0`). Published signed canonical tag (SSH-signed tag object `96e98bc5935049d0175bcb95838042c555bc9994`, verified against the tag's `docs/allowed_signers`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Relative to `contracts-edge-1.1.1`, `vocabularies/gateway-errors.json` adds the `error_classes` `request_header_too_large` and `backend_protocol_mismatch` and widens the `connection_failure` meaning (`dispatch_policy_rejected` now maps to it) and describes six existing classes in more detail, and the three vocabularies move their Edge provenance (`v1.2.0`, `409d89d65fa3df52f014e669d43735337dbd9865`), `edge_release`, `main_branch_delta` and note text. No `X-Gateway-Error` token, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.1.1` = `10dd907b8051372b69cac1e699ba6bada4ac8688` | Historical pin for the v1.1.1 baseline (adopted after Alloy `v1.1.0`). Published signed canonical tag (SSH-signed tag object `711900cdedf00c5b8b5616d733854bf36f64ddc4`, verified against the tag's `docs/allowed_signers`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Only `vocabularies/gateway-errors.json`, `vocabularies/gateway-headers.json` and `vocabularies/mcp-openapi-bridge.json` changed relative to `contracts-edge-1.1.0`: Edge provenance (`v1.1.1`, `ff9cd8e0fc4a1456505d378d922773e9b3fbdb13`), `edge_release`, the gateway-errors `v1.1.1` re-read note, and the `main_branch_delta` commit and summaries (Edge `main` `ab8e260f3028450d6dbb025235ab663b8df7e603`, unreleased). No `X-Gateway-Error` token, token meaning, `ErrorClass`, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.1.0` = `d773575ae688a5c66f5a0b36949c52700d8a871c` | Historical pin for the v1.1.0 baseline (Alloy `v1.1.0`). Published signed canonical tag (SSH-signed tag object `37ca1518e7c19a93bae4d25915c9cfcbf2f4c4a8`) adopted byte-exact across the same 35 pinned files (`contracts/ferrum-contracts/PIN`). Only `vocabularies/gateway-errors.json`, `vocabularies/gateway-headers.json` and `vocabularies/mcp-openapi-bridge.json` changed relative to `contracts-edge-1.0.1`: Edge provenance (`v1.1.0`, `2835498fa6b0f270ea3e1110553fed55e2fc3c0c`), `edge_release`, `main_branch_delta`, note text and the `X-Gateway-Upstream-Status` `edge_behavior` text. No `X-Gateway-Error` token, token meaning, `ErrorClass`, `x-ferrum-mcp` admission constant, or gateway header name/role/direction changed; every vendored schema and fixture is byte-identical. |
| ferrum-edge/ferrum-contracts | `contracts-edge-1.0.1` = `fe3d0661d5262fb920fe44c481b73f1bd1c5df7d` | Historical pin for the v1.0.1 baseline (Alloy `v1.0.0`). Published signed canonical tag (SSH-signed tag object `a834ad82cc4c5e987eba122f542e9d3aee90d1b8`) adopted byte-exact across 35 pinned files (`contracts/ferrum-contracts/PIN`), including the `mcp-openapi-bridge` vocabulary, its schema, and its four fixtures (`ferrum-contracts#96`). No `X-Gateway-Error` token, token meaning, `ErrorClass`, or gateway header name/role/direction changed relative to `contracts-edge-0.9.21`; `diagnostic-report` and `service-manifest` v1 updated owner provenance to released Alloy `v0.1.0`. |
| ferrum-edge/ferrum-contracts | `contracts-edge-0.9.21` = `92d8da5be93ea1ece9f47729b1f7aa10ae8a7c3f` | Historical pin for the v0.9.21 baseline. |
| ferrum-edge/ferrum-contracts | `contracts-edge-0.9.20` = `39da322083044c2e92617209e62983c92387f0ad` | Historical pin for the v0.9.20 baseline. Published canonical tag (SSH-signed tag object `82b277b495e73cfadfacb6f3123de02a984658e4`, verified against the tag's `docs/allowed_signers`) adopted byte-exact for the same 16 selected vocabularies, schemas and fixtures (`contracts/ferrum-contracts/PIN`); only `vocabularies/gateway-errors.json` and `vocabularies/gateway-headers.json` changed, both in `edge_release`/provenance only apart from gateway-errors' notes, its new `docs/size_limits.md` source and its `protocol_error` `ErrorClass` meaning. No token, token meaning or header entry changed. The diagnostic-ref and diagnostic-report schemas and all 12 vendored fixtures are byte-identical. The tag's 12 `service-manifest` fixtures were later vendored from the same tag (#319), so the pin now covers 28 files. |
| ferrum-edge/ferrum-contracts | `contracts-edge-0.9.19` = `d96b0292a0f87647f7552f25e0e5ce1b4ae30f8b` | Historical pin for the v0.9.19 baseline; only the two gateway vocabularies changed (broader `connection_failure` statuses, `x-ferrum-peer-spiffe-id` and the mesh ext-authz headers). There is no `contracts-edge-0.9.18`. |
| ferrum-edge/ferrum-contracts | `contracts-edge-0.9.17` = `f7ba1a9b9885900d1e110f76d38e37a02eda13c8` | Historical pin for the v0.9.17 baseline; added the `loop_detected` token/rejection phase and clarified timeout meanings. |
| ferrum-edge/ferrum-contracts | `contracts-edge-0.9.15` = `6fb64c5dc2e014204c17609fc717d976f3b4589e` | Historical pin for the v0.9.15 baseline. |
| ferrum-edge/ferrum-contracts | `contracts-edge-0.9.11` = `390edbd5b2485af0988e02f7827fde778d76ae0a` | Historical pin and original accepted shared v1 freeze; its wire schema outside `$id`/`x-contract` remains unchanged in the current canonical bytes, while later pins update `x-contract` provenance and publication metadata. |
| ferrum-edge/ferrum-contracts | `contracts-edge-0.9.9-r2` = `591c73a3f965fdab440c3a76b2707accdf491ba5` | Historical qualified consumer pin; original released bytes and annotations remain immutable. |
| ferrum-edge/ferrum-anvil | `075890f9418718113d5d83da4074c6b00b92bde9` (origin/main) | `DiagnosticFinding` schema, Edge v0.9.7 outcome catalog, G01 proposal. |
| ferrum-edge/ferrum-foundry | `e2f60b1eb0e881b3302ee7416df2d085f757dec4` | Pinned-Edge approach (`docs/compatibility.json`). No diagnostic UI. |
| ferrum-edge/ferrum-nexus | `b803a95cf4afd012d3cbb93324f5beac937b20c0` | OpenAPI 3.x publication through Edge `/api-specs`. |
| ferrum-edge/ferrum-edge-git-forge-ops | `fa56bd790e848544fdc9fea1a1ac3024d514a3b6` | `kind`/`spec` resource format. |
| ferrum-edge/ferrumedge | `0b796393b63e12a9fd643430446620dc23f140a8` | Historical website snapshot; its inspected source did not mention Alloy. |
| ferrum-edge/ferrumedge | `47d8abf8e8bda470ba76e38e33dff4c83ddb3839` | Alloy page, last changed in that commit and unchanged through website main `1a9221e93610394615179f26f2c038fb489cf2ba` (inspected 2026-11-27): [immutable source](https://github.com/ferrum-edge/ferrumedge/blob/47d8abf8e8bda470ba76e38e33dff4c83ddb3839/alloy.html). It presents Alloy `v0.1.0` as released (Git-only) with that release's Edge v0.9.20/v0.9.19 window. |
| ferrum-edge/ferrumedge | `7dd3c54cedbb9724804bd5a1e03d3c254a0eba6c` | Historical Alloy page (inspected 2026-11-21): it described Alloy's unreleased main source, pinned at `13d3493530c7b0985ea98261d17ff6a908a167a2`, as pre-release with Edge v0.9.20 and v0.9.19. |

The historical consumer revisions above support the inventory's source references. Consumer qualification, the shared v1 freeze and the adoption history are recorded in the [owner/adoption record](shared-contract-qualification.md) and the [ledger](implementation-status.md#cross-repository-dependencies).

**v1.7.0 static re-audit (2026-12-31).** Compared `v1.6.0..v1.7.0` (`4b510626b22ca87b3625f7d3db5a550a617899a8`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.7.0`. This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** None of the files in checklist step 1 changed. In `src/`, only `src/plugins/` changed: seven AI plugins (`ai_federation`, `ai_prompt_shield`, `ai_request_guard`, `ai_response_guard`, `ai_semantic_cache`, `ai_semantic_firewall` and `ai_tool_governor`), five helper files in `src/plugins/utils/` that read AI requests and answers, and the visibility of one function in `src/plugins/waf/`. Everything else in `src/` is byte-identical, `src/proxy/`, `src/config/`, `src/admin/`, `src/tls/` and `src/diagnostic_ref.rs` included.
2. **`src/retry.rs`:** byte-identical: the nine `X-Gateway-Error` tokens and their meanings, the 21 `ErrorClass` values and the class-to-token mapping are as in `v1.6.0`. No explanation, does-not-prove list or rule version changes.
3. **`src/proxy/headers.rs`:** byte-identical: the response strip, the request headers and request trailers Edge removes or overwrites, and `is_consumer_assertion_header` are as in `v1.6.0`, so `forwarded-for.json` keeps zero divergences.
4. **`src/plugins/`:** `otel_tracing.rs`, `correlation_id.rs`, `stdout_logging.rs`, `mcp_openapi_bridge.rs` and `mcp_gateway.rs` are byte-identical, so span kinds, `gateway.*` attributes, `traceparent` parsing, the request-ID grammar and the `x-ferrum-mcp` rules are as in `v1.6.0`. No new timing field.
5. **`src/config/types.rs`:** byte-identical: no configuration field was added, removed or re-validated, so every field `edge export` writes is read as before.
6. **Rejection phases:** none added or changed; `docs/plugin_execution_order.md` is byte-identical.
7. **TLS to the service:** unchanged; Edge's locked dependency versions are those of `v1.6.0`.
8. **Database:** no migration. `v1.6.0` and `v1.7.0` use the same database schema. An upgrade from `v1.4.0` or earlier still runs the migration of `v1.5.0`.
9. **What Edge newly refuses:** no configuration. The AI plugins read more text of AI requests and answers, such as cited sources and the input and results of provider-run tools, so they can refuse requests and answers that `v1.6.0` let through. `edge export` writes no AI plugin, and Alloy's fixtures and examples have none. The [Edge upgrade guide](https://github.com/ferrum-edge/ferrum-edge/blob/v1.7.0/docs/upgrade_guide.md#upgrading-to-170) lists the changes for a gateway that uses them. `v1.7.0` also fixes [GHSA-7qw3-mh9h-85g8](https://github.com/ferrum-edge/ferrum-edge/security/advisories/GHSA-7qw3-mh9h-85g8), a denial of service in `ai_semantic_firewall` and `ai_semantic_cache` of `v1.6.0` and earlier.
10. **UNAVAILABLE entries:** none is produced by `v1.7.0`.

**v1.6.0 static re-audit (2026-12-29).** Compared `v1.5.0..v1.6.0` (`2c97e5870c91b6bef1e553496b6722a6fdb5f832`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.6.0`. This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** Of the files in checklist step 1, `src/config/types.rs` and `src/proxy/headers.rs` changed (steps 3 and 5). `src/retry.rs`, `src/plugins/otel_tracing.rs` and `src/plugins/correlation_id.rs` are byte-identical, and so are `src/plugins/stdout_logging.rs`, `src/diagnostic_ref.rs`, `src/policy_path.rs`, `src/proxy/client_ip.rs`, `src/health_check.rs`, `src/config/file_loader.rs` and `src/admin/api_specs/extractor.rs`. Most other changes are in the AI plugins, the mesh and its Kubernetes and Istio translation, the FIPS policy, HTTP/3 and the configuration databases.
2. **`src/retry.rs`:** byte-identical: the nine `X-Gateway-Error` tokens and their meanings, the 21 `ErrorClass` values and the class-to-token mapping are as in `v1.5.0`. No explanation, does-not-prove list or rule version changes.
3. **`src/proxy/headers.rs`:** one rule changes, `is_forbidden_backend_request_trailer_name`. A request trailer whose name starts with `x-forwarded-` (any letter case, `_` read as `-`) no longer reaches the service. `v1.5.0` removed only `x-forwarded-for`, `x-forwarded-proto` and `x-forwarded-host` there. With the `grpc_web` plugin, Edge refuses a translated request that has such a trailer. The initial header block is not affected. Alloy takes the forwarded chain only from request headers and reads no request trailer, so nothing in Alloy follows. A handler that reads request trailers itself no longer sees these names. The response strip, the request headers Edge overwrites and `is_consumer_assertion_header` are as in `v1.5.0`, so `forwarded-for.json` keeps zero divergences.
4. **`src/plugins/`:** span kinds, `gateway.*` attributes, `traceparent` parsing, the request-ID grammar and the `x-ferrum-mcp` rules are unchanged; `src/plugins/mcp_openapi_bridge.rs` and `src/plugins/mcp_gateway.rs` change in comments only. No new timing field.
5. **`src/config/types.rs`:** no configuration field was added, removed or renamed. An HTTP proxy with a `listen_path` and a `listen_port` may now leave out `backend_scheme`, which is then `https`; `v1.5.0` refuses that configuration. `edge export` always writes `backend_scheme` and never `listen_port`, so both supported releases read its output alike.
6. **Rejection phases:** none added. An HBONE `CONNECT` whose upstream has no target to select now gets the existing phase `no_upstream_target` with `503`, which rule `alloy.r001` already recognizes. `docs/plugin_execution_order.md` lists more hook phases for `ai_transcript_audit` and `rate_limiting`; `edge export` writes neither plugin.
7. **TLS to the service:** unchanged. With FIPS mode enforced, Edge also refuses `allow_plaintext: true` for `otel_tracing` and seven other plugins. `edge export` never writes `allow_plaintext`.
8. **Database:** no migration. `v1.5.0` and `v1.6.0` use the same database schema. An upgrade from `v1.4.0` or earlier still runs the migration of `v1.5.0`.
9. **What Edge newly refuses:** some mesh policies, Istio resources, HTTPRoutes, AI plugin settings and AI requests that `v1.5.0` accepted, and the settings and requests in steps 3 and 7. Alloy's export, fixtures and examples contain none of them. The [Edge upgrade guide](https://github.com/ferrum-edge/ferrum-edge/blob/v1.6.0/docs/upgrade_guide.md#upgrading-to-160) lists them for a gateway that also has other configuration.
10. **UNAVAILABLE entries:** none is produced by `v1.6.0`.

**v1.5.0 static re-audit (2026-12-28).** Compared `v1.4.0..v1.5.0` (`bb0ac8d7ef7b4730503da236ac2ec4ede0a83366`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.5.0`. This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** None of the files in checklist step 1 changed. `src/proxy/`, `src/http3/`, `src/admin/api_specs/`, `src/diagnostic_ref.rs`, `src/policy_path.rs`, `src/config/file_loader.rs`, `src/plugins/mod.rs`, `src/plugins/mcp_openapi_bridge.rs` and `src/plugins/mcp_gateway.rs` are byte-identical too. The source changes are confined to the configuration databases and their migrations (`src/config/`), the restore answer (`src/admin/mod.rs`), `src/plugins/request_deduplication.rs`, the construction of the TLS provider (`src/fips/`, and a comment in `src/tls/mod.rs`) and test support in `src/lib.rs`.
2. **`src/retry.rs`:** byte-identical: the nine `X-Gateway-Error` tokens and their meanings, the 21 `ErrorClass` values and the class-to-token mapping are as in `v1.4.0`. No explanation, does-not-prove list or rule version changes.
3. **`src/proxy/headers.rs`:** byte-identical: the response strip, the request headers Edge overwrites, and `is_consumer_assertion_header` are as in `v1.4.0`, so `forwarded-for.json` keeps zero divergences.
4. **`src/plugins/`:** span kinds, `gateway.*` attributes, `traceparent` parsing, the request-ID grammar and the `x-ferrum-mcp` rules are unchanged. `src/plugins/request_deduplication.rs` changes which stored responses a cleanup keeps and when the lease of a request in flight starts (Edge #8266); `edge export` never writes this plugin. No new timing field.
5. **`src/config/types.rs`:** byte-identical: no configuration field was added, removed or re-validated, so every field `edge export` writes is read as before.
6. **Rejection phases:** none added or changed; `docs/plugin_execution_order.md` is byte-identical.
7. **TLS to the service.** The ordinary build puts rustls's `ring` provider together from public parts, because rustls deprecated its constructor (Edge #8097). Edge's tests require the same cipher suites, key-exchange groups and signature algorithms in the same order, so what Edge offers an Alloy service does not change.
8. **Database.** `v1.5.0` has the first database migration of the 1.x line: one index on `config_changes` (SQL migration `V002`, MongoDB index plan version 2, Edge #8270). `v1.4.0` refuses to start on the migrated database. The pairing Alloy tests runs Edge in `file` mode, which has no database.
9. **What Edge newly refuses:** nothing. One answer changes: an unconditional `POST /restore` that stops at a stored resource it cannot decode names the resource in the new field `restore_error_details`, and on SQL databases a trust bundle that cannot be decoded now gives that `500` instead of `503`. Alloy never calls this endpoint.
10. **UNAVAILABLE entries:** none is produced by `v1.5.0`.

**v1.4.0 static re-audit (2026-12-25).** Compared `v1.3.0..v1.4.0` (`51db83be5d135b3d0351914a5555d52622a98865`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.4.0`. This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** Of the files in checklist step 1, only `src/retry.rs` and `src/config/types.rs` changed. `src/proxy/headers.rs`, `src/plugins/otel_tracing.rs`, `src/plugins/correlation_id.rs`, `src/plugins/mcp_openapi_bridge.rs`, `src/diagnostic_ref.rs`, `src/policy_path.rs` and `src/admin/api_specs/extractor.rs` are byte-identical.
2. **`src/retry.rs`:** the nine `X-Gateway-Error` tokens and their meanings, the 21 `ErrorClass` values and the class-to-token mapping are unchanged. Three kinds of failure get another existing class. None occurs between Edge and a service that `edge export` configures, because each needs native gRPC, a mesh sidecar or an HTTP/3 backend:
   - A native gRPC response that the gateway buffers and the backend cuts off with `RST_STREAM` or `GOAWAY` is `protocol_error`; it was `connection_reset` (Edge #8252).
   - A request on a mesh sidecar's own HTTP/2 connection that the peer refused unprocessed is `connection_pool_error` (token `connection_failure`); it was `protocol_error` (token `backend_error`). The request must have no body, or the gateway must still hold all of it (Edge #8258).
   - An HTTP/3 backend response to an HTTP/3 client that is longer or shorter than its `Content-Length` is `protocol_error` or `connection_closed`, and the client's stream is reset; `v1.3.0` passed it on as complete (Edge #8252).
3. **Explanations.** The `connection_failure` explanation already names a connected backend that refused the request unprocessed, the `backend_error` explanation still holds, and the `gateway.error.class` finding names a class without a meaning of its own. No explanation, does-not-prove list or rule version changes.
4. **HTTP/2 client.** The vendored HTTP/2 client settles a request that it had already handed over when the connection closes by that request's own stream (Edge #8252). In `v1.3.0` a graceful `GOAWAY` sent at that moment could end such a request with the connection's error although the backend may have processed it, or although its response had arrived. This concerns a service that closes HTTP/2 connections while it shuts down.
5. **`src/proxy/headers.rs`:** byte-identical: the response strip, the request headers Edge overwrites, and `is_consumer_assertion_header` are as in `v1.3.0`, so `forwarded-for.json` keeps zero divergences.
6. **`src/plugins/`:** span kinds, `gateway.*` attributes, `traceparent` parsing, the request-ID grammar and the `x-ferrum-mcp` rules are unchanged. `src/plugins/mcp_gateway.rs` finds sessions to expire through an index and reads streamed answers with fewer copies; limits and eviction order stay the same. No new timing field.
7. **`src/config/types.rs`:** route conflicts are found through an index with the same overlap rules, and `BackendTlsConfig` has a new runtime-only field that is never read from or written to a configuration. No configuration field was added, removed or re-validated. `src/admin/api_specs/handlers.rs` changes how a spec is stored and deleted, not what is accepted.
8. **Rejection phases:** none added or changed; `docs/plugin_execution_order.md` is byte-identical.
9. **What Edge newly refuses:** a restore with a proxy-scoped plugin on a proxy that does not support it, a value too long for its MySQL column, some uploads under `openapi_validator`, and the HTTP/3 responses above. `edge export` writes a file-mode configuration without these plugins, so none concerns it.
10. **UNAVAILABLE entries:** none is produced by `v1.4.0`.

**v1.3.0 static re-audit (2026-12-24).** Compared `v1.2.1..v1.3.0` (`31b54427a73511f4702121b35bbc8f4b194f2718`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.3.0` (tag commit `33e9ca2d530faca2a30895f0fa1908b16701b23b`). This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** Of the files in checklist step 1, only `src/retry.rs` and `src/config/types.rs` changed. `src/proxy/headers.rs`, `src/plugins/otel_tracing.rs`, `src/plugins/correlation_id.rs`, `src/plugins/mcp_openapi_bridge.rs`, `src/plugins/mcp_gateway.rs`, `src/plugins/mod.rs`, `src/diagnostic_ref.rs`, `src/policy_path.rs`, `src/config/file_loader.rs` and `src/admin/api_specs/` are byte-identical.
2. **`src/retry.rs`:** the nine `X-Gateway-Error` tokens and their meanings, the 21 `ErrorClass` values and the class-to-token mapping are unchanged. Two classes cover more cases (Edge #8244):
   - `protocol_error` (token `backend_error`) now includes a backend HTTP/2 `RST_STREAM` or `GOAWAY` with reason `NO_ERROR` that ends a response while its body is read. `v1.2.1` took it as the end of the body and passed the shortened response on as complete. A response that the gateway buffers now answers `502`. A streamed response ends with an error after its status was sent, so it carries no token; the class is in the gateway log's `body_error_class`. A reset after the end of the response is still not a failure, and the HTTP/2 library under Alloy resets a stream with this code on its own only then.
   - `connection_pool_error` (token `connection_failure`) now includes, on Edge's reqwest path too (retries, among others), a new HTTP/1.1 connection that the backend closes while the request still waits to be sent. `v1.2.1` reported it there as `connection_closed` or `connection_reset`, with token `backend_error`. `retry_on_connect_failure` now applies to it whatever the method; `edge export` writes no `retry`.
3. **Explanations.** The `backend_error` explanation ("the backend exchange failed") and the `gateway.error.class` finding, which names the class without a meaning of its own, still hold. The `connection_failure` explanation in `catalog::EDGE_GATEWAY_ERROR_TOKENS` and the `alloy.r007` does-not-prove list now also name a connection that the backend closed before the request was sent. This holds for `v1.2.1` too, whose direct HTTP/1.1 pool already used the class. The rule version stays 6, which Alloy `v1.3.0` ships first. No rule treats a response as complete because the gateway did.
4. **`src/proxy/headers.rs`:** byte-identical: the response strip, the request headers Edge overwrites, and `is_consumer_assertion_header` are as in `v1.2.1`, so `forwarded-for.json` keeps zero divergences.
5. **`src/plugins/`:** changes are confined to `jwks_auth`, `ai_semantic_cache`, `response_caching` and helpers they share; `edge export` writes none of these plugins. Span kinds, `gateway.*` attributes, `traceparent` parsing, the request-ID grammar and the `x-ferrum-mcp` rules are unchanged. No new timing field.
6. **`src/config/types.rs`:** only equality derives and helper functions changed; no field was added, removed or re-validated, and the `otel_tracing` keys are the same. Two optional plugin keys are new, `cache_verified_tokens` (`jwks_auth`) and `redis_local_copy_max_bytes` (`ai_semantic_cache`). `v1.2.1` refuses both as unknown keys. Alloy writes neither.
7. **Rejection phases:** none added or changed. `docs/plugin_execution_order.md` only words the CORS preflight exemption of `grpc_method_router` more exactly.
8. **Messages Edge newly refuses:** a bare LF in the trailer section of a chunked HTTP/1.1 body, and an HTTP/1.1 response head above 408 KiB from a backend. The second concerns only a service that sends several hundred KiB of response headers. The DTLS, HTTP/3 preflight and `POST /batch` refusals do not concern Alloy.
9. **UNAVAILABLE entries:** none is produced by `v1.3.0`.

**v1.2.1 static re-audit (2026-12-23).** Compared `v1.2.0..v1.2.1` (`39f4422d16d24aac8e246648900b9c58b72f1d1d`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.2.1` (tag commit `3566db430163a24b4ec45b6f536f1d6592cdac85`). This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** `v1.2.1` is a patch release. Its Rust source changes are confined to `src/grpc/` (a 30-second limit for a control plane's answer to `Subscribe`), `src/modes/mesh/` and `src/identity/` (limits for a silent mesh control plane or SPIRE agent), and the vendored hyper HTTP/2 client. `docker-compose.yml` publishes the sample control plane's gRPC port on loopback only. Of these, only the HTTP/2 client is used by the file-mode gateway Alloy is paired with.
2. **`src/retry.rs` and `src/diagnostic_ref.rs`:** byte-identical. The nine `X-Gateway-Error` tokens, their meanings, the 21 `ErrorClass` values, the diagnostic-reference grammar and the record format are unchanged.
3. **`src/proxy/`:** byte-identical, including `headers.rs`: the response strip, the request headers Edge overwrites, and `is_consumer_assertion_header` are as in `v1.2.0`, so `forwarded-for.json` keeps zero divergences.
4. **`src/plugins/`:** byte-identical, including `otel_tracing.rs`, `correlation_id.rs` and `mcp_openapi_bridge.rs`: span kinds, `gateway.*` attributes, `traceparent` parsing, the request-ID grammar and the `x-ferrum-mcp` rules are unchanged. No new timing field.
5. **`src/config/`, `src/admin/` and `src/policy_path.rs`:** byte-identical; no exported field Alloy writes changed. `openapi.yaml` changes only version numbers.
6. **Rejection phases:** none added or changed. `docs/plugin_execution_order.md` and `docs/error_classification.md` are byte-identical.
7. **HTTP/2 client race.** A request handed to a backend HTTP/2 connection just as that connection ended could wait for `backend_read_timeout_ms`, or without a limit when that is `0`. It now fails at once as a request that never reached the backend (Edge #8207). The classification code is unchanged.
8. **UNAVAILABLE entries:** none is produced by `v1.2.1`.

**v1.2.0 static re-audit (2026-12-22).** Compared `v1.1.1..v1.2.0` (`409d89d65fa3df52f014e669d43735337dbd9865`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.2.0` (tag commit `119cafd9bb306fb0bad461cd97b5189134538935`). This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **`src/retry.rs`:** the nine `X-Gateway-Error` tokens are unchanged. `ErrorClass` grows from 19 to 21 values: `request_header_too_large` (Edge #8082, a client request whose header or trailer section exceeds the HTTP/3 backend's limit, normally answered `431` without a token) and `backend_protocol_mismatch` (Edge #8170, the backend accepted the connection but does not serve the HTTP version the request needs). Both are in `edge_record::ERROR_CLASSES`, so a looked-up record that carries one is interpreted, not unknown.
2. **`connection_failure` is wider.** It now also covers `dispatch_policy_rejected` when the gateway refuses before any dial (Edge #7732: an egress policy denial, a DestinationRule `http1MaxPendingRequests` overflow, or a backend TLS SNI refusal), which `v1.1.1` reported as `backend_error`, and a native gRPC call to a backend that does not speak HTTP/2 (`backend_protocol_mismatch`; the same class over HTTP/1.1 or WebSocket stays `backend_error`). `catalog::EDGE_GATEWAY_ERROR_TOKENS` and the `alloy.r007` does-not-prove list name the gateway's own limits and egress policy, and the rule version is 5 in Alloy `v1.2.0`. From Alloy `v1.3.0`, the explanation also covers a connected backend that refused the request unprocessed (`connection_pool_error`) or does not serve the needed HTTP version, and the rule version is 6. The explanation still holds for `v1.1.1`.
3. **Rejection phases:** `no_upstream_target` (Edge #7971) is new: `503` when a proxy's `upstream_id` resolves to no target, before the circuit breaker, admission and any dial, on every HTTP version. It is in `catalog::EDGE_PRE_UPSTREAM_PHASES`. `request_body_refused_during_dispatch` (Edge #7605) is not mapped, because it names an upload refused after dispatch began. The five token-mapped `detail.rejection_phase` values of the diagnostic record are unchanged.
4. **`src/diagnostic_ref.rs`:** the lookup schema and the reference grammar are unchanged. `created_at` and `expires_at` are written with 0, 3, 6 or 9 fractional digits instead of being cut to milliseconds (Edge #7629). Up to `v1.1.1`, the cut could place `created_at` before the client's own request start, and binding then refused a matching record. Alloy reads up to nine digits and compares them exactly.
5. **`src/proxy/headers.rs`:** `is_consumer_assertion_header`, `is_gateway_assertion_header` and the response strip of gateway-owned headers are unchanged. Underscore spellings of hop-by-hop, framing, `Content-Type` and `Content-Encoding` request headers no longer reach the backend. Alloy reads only the hyphenated names, so its verdicts do not change. `forwarded-for.json` keeps zero divergences.
6. **`src/plugins/otel_tracing.rs`, `attempt_spans.rs` and `correlation_id.rs`:** span kinds, `gateway.*` attribute names and meanings, `traceparent` parsing and the request-ID grammar are unchanged. No new timing field.
7. **`src/config/types.rs`:** no exported field changed. A `backend_path` with `?`, `#` or whitespace is now refused (Edge #7894); manifest validation never accepted one in `api.service_base_path`. `src/policy_path.rs` is unchanged where Alloy ports it.
8. **`x-ferrum-mcp`:** the admission constants are unchanged. A server URL over 2,048 bytes, before or after its variables are replaced, is refused (Edge #8141, `MAX_SPEC_SERVER_URL_BYTES`); `agents::lint` has the same limit. Under a `listen_path` ending in `/`, the key `/` is now that path with its `/` (Edge #7683); it was the path without it. While `v1.1.1` was in the window, `openapi export` refused both root routes of such a path when stripping is off; it now exports the one Edge forwards, with the trailing `/`, as the key `/`. Edge also bounds the size of `pattern`s in tool input schemas (Edge #8138), which `openapi export` does not check.
9. **UNAVAILABLE entries:** none is produced by `v1.2.0`.

**v1.1.1 static re-audit (2026-12-15).** Compared `v1.1.0..v1.1.1` (`ff9cd8e0fc4a1456505d378d922773e9b3fbdb13`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.1.1` (tag commit `10dd907b8051372b69cac1e699ba6bada4ac8688`). This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** `v1.1.1` is a patch release: `serde_json` 1.0.157 for three RustSec advisories (Edge #7599), native HTTP/3 backend `Host` synthesis and deduplication, and `ferrum-edge health` probing for IPv4-mapped wildcard admin binds (Edge #7594). Its Rust source changes are confined to `src/cli.rs` (`ferrum-edge health` target), `src/http3/server.rs` (`build_h3_backend_headers`), and `src/proxy/mod.rs` (`build_http3_backend_headers`). `src/retry.rs`, `src/proxy/headers.rs`, `src/plugins/` (including `otel_tracing.rs`, `correlation_id.rs`, `mod.rs`, and `mcp_openapi_bridge.rs`), `src/config/` (including `types.rs`), `src/admin/`, `src/diagnostic_ref.rs`, `docs/plugin_execution_order.md`, and `docs/error_classification.md` are byte-identical to `v1.1.0`. `openapi.yaml` changes only `info.version` and five example version strings.
2. **`X-Gateway-Error` and diagnostic-ref phases:** unchanged (same 9 tokens, 19 `ErrorClass` values, class-to-token and rejection-phase mapping, and `http_backend_failure_status_and_body`), so `contract::GATEWAY_ERROR_TOKENS`, `catalog::EDGE_GATEWAY_ERROR_TOKENS`, `catalog::EDGE_PRE_UPSTREAM_PHASES`, rule `alloy.r007`, and the pinned meanings stand.
3. **`src/proxy/headers.rs`:** unchanged; gateway-owned response-header stripping, `X-Forwarded-For` forwarding, and `is_consumer_assertion_header` are as in `v1.1.0`, so `forwarded-for.json` keeps zero divergences. The HTTP/3 `Host` fix applies only to native HTTP/3 backends, which `ferrum-alloy edge export` never configures (Edge reaches Alloy over HTTPS with HTTP/2 through ALPN).
4. **`src/plugins/otel_tracing.rs` and `src/plugins/correlation_id.rs`:** unchanged, so span kinds, `gateway.*` attribute names, `traceparent` parsing, and the request-ID grammar are unchanged. No new timing field.
5. **`src/config/types.rs` and `x-ferrum-mcp`:** unchanged; no exported field Alloy writes changed, and `vocabularies/mcp-openapi-bridge.json` (`contracts-edge-1.1.1`) changes only provenance and `edge_release`.
6. **UNAVAILABLE entries:** a patch release with no telemetry, header, or endpoint change produces none of them.

**v1.1.0 static re-audit (2026-12-07).** Compared `v1.0.1..v1.1.0` (`2835498fa6b0f270ea3e1110553fed55e2fc3c0c`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.1.0` (vendored from its final content; tag commit `d773575ae688a5c66f5a0b36949c52700d8a871c`). This is source evidence; the release-specific Edge jobs run in hosted CI.

1. **Changed files.** `src/retry.rs`, `src/proxy/headers.rs`, `src/plugins/otel_tracing.rs`, and `src/plugins/correlation_id.rs` are unchanged from `v1.0.1`. `src/config/types.rs` adds only a `#[serde(skip)]` process-local field (`GatewayConfig::plugin_configs_before_local_injection`, Edge #7571), `src/plugins/mod.rs` adds the repeated query credential scan (Edge #7592 and the repeated-query-credential security fix), `src/proxy/mod.rs` changes `backend_path` joining (Edge #7567) and the authentication phase, and `docs/plugin_execution_order.md` adds `repeated_query_credential_rejection` outside the trigger boundary.
2. **`X-Gateway-Error` and diagnostic-ref phases:** unchanged (same 9 tokens, 19 `ErrorClass` values, class-to-token and rejection-phase mapping, and `http_backend_failure_status_and_body`). The repeated query credential `401` and the `ai_rate_limiter` oversized-reservation `400` are plugin rejections with no token or `error_class`; neither is an admission phase in `catalog::EDGE_PRE_UPSTREAM_PHASES`.
3. **`src/proxy/headers.rs`:** unchanged; `X-Forwarded-For` peer-only forwarding (Edge #7547), gateway-owned response-header stripping, and `is_consumer_assertion_header` are as in `v1.0.1`, so `forwarded-for.json` keeps zero divergences. The vendored `gateway-headers.json` rewords `X-Gateway-Upstream-Status`'s `edge_behavior` (degraded initial selection, including strict locality keeping an unhealthy local target); Alloy does not interpret that header.
4. **`src/plugins/otel_tracing.rs` and `src/plugins/correlation_id.rs`:** unchanged, so span kinds, `gateway.*` attribute names, `traceparent` parsing, and the request-ID grammar are unchanged.
5. **`src/config/types.rs`, `backend_path`, and `x-ferrum-mcp`:** no exported field Alloy writes changed. Edge #7567 now joins a `backend_path` ending in `/` with exactly one `/`; `ferrum-alloy edge export` always writes `backend_path` without its trailing `/` (`api.service_base_path` trimmed), so exported configurations forward the same paths. `src/admin/` and `src/plugins/mcp_openapi_bridge.rs` are unchanged, and `vocabularies/mcp-openapi-bridge.json` (`contracts-edge-1.1.0`) changes only provenance and `edge_release`.
6. **Plugins Alloy exports:** only `correlation_id` and `otel_tracing`; the `key_auth`, `jwt_auth`, `jwks_auth`, `oauth2_introspection`, `oidc_relying_party` and `ai_rate_limiter` changes in `v1.1.0` do not affect exported configurations.

**v1.0.1 static re-audit (2026-12-04).** Compared `v0.9.21..v1.0.1` (`a2974b9f1594de32fec3722612f899946486a8ab`) against the checklist in [compatibility.md](compatibility.md#re-audit-checklist) and `contracts-edge-1.0.1` (`fe3d0661d5262fb920fe44c481b73f1bd1c5df7d`):

1. **Changed files.** `src/retry.rs` and `docs/plugin_execution_order.md` are unchanged from `v0.9.21`. `src/plugins/otel_tracing.rs`, `src/plugins/correlation_id.rs`, `src/proxy/headers.rs`, `src/config/types.rs`, and `src/plugins/mod.rs` changed.
2. **`X-Gateway-Error` and diagnostic-ref phases:** unchanged (same 9 tokens, 19 `ErrorClass` values, and rejection phases).
3. **`src/proxy/headers.rs`:** Edge #7547 aligns outbound `X-Forwarded-For` to forward only Edge's direct peer on peer fallback and hardens `FERRUM_REAL_IP_HEADER`/`X-Real-IP`/`Forwarded` stripping and non-UTF-8 fail-closed handling; gateway-owned response headers and `is_consumer_assertion_header` are unchanged. Alloy retired all pre-1.0 `edge_0_9` parity overrides with zero divergences.
4. **`src/plugins/otel_tracing.rs` and `src/plugins/correlation_id.rs`:** internal ID/timestamp helpers and conditional `AFTER_PROXY` hook only; span kinds, `gateway.*` attribute names, `traceparent` parsing, and request-ID grammar are unchanged.
5. **`src/config/types.rs` and `x-ferrum-mcp`:** no exported field Alloy writes changed; `vocabularies/mcp-openapi-bridge.json` is vendored from `contracts-edge-1.0.1` and verified against `crates/ferrum-alloy-edge/src/agents.rs`.

**v0.9.21 static re-audit (2026-11-26).** Compared the published tags
`v0.9.20..v0.9.21` item by item. Edge references are from the named tag. This
is source evidence, not execution of Alloy's new head; the release-specific Edge
jobs for the v0.9.21 bump (#334) passed on `main` at `d54999f` by
[push CI 45810462627](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/45810462627).

1. **Changed files.** All five core files changed: `src/config/types.rs`
   (+216/-193), `src/proxy/headers.rs` (+169/-27), `src/retry.rs` (+90/-89),
   `src/plugins/otel_tracing.rs` (+19/-17) and
   `src/plugins/correlation_id.rs` (+8/-14), so every entry they back was
   re-read under items 2 to 9, together with `src/plugins/mod.rs`,
   `src/diagnostic_ref.rs`, `docs/plugin_execution_order.md` and the
   `x-ferrum-mcp` extractor. `src/plugins/otel_tracing/attempt_spans.rs` is
   unchanged.
2. **`X-Gateway-Error`: same nine tokens and meanings.** The nine
   `HTTP_OBSERVABILITY_ERROR_CLASSES` tokens, the 19 `ErrorClass` values,
   `request_reached_wire`, `x_gateway_error_token_for_class` and the dispatch
   failure statuses are unchanged, so `contract::GATEWAY_ERROR_TOKENS`,
   `catalog::EDGE_GATEWAY_ERROR_TOKENS` and the `alloy.r007` does-not-prove
   list need no change. `token_for_rejection_phase` drops the HTTP/3-only
   `circuit_breaker` alias of `circuit_breaker_open` (Edge #7158), which
   Alloy never mapped. The error classifier is now phase-gated (Edge #7213,
   #7185): a refusal, timeout, TLS failure or `EADDRNOTAVAIL` seen after the
   connect phase, including on an established WebSocket session or in a
   response body, is classified post-wire (`ConnectionReset` or
   `ReadWriteTimeout`, so `backend_error` or `backend_timeout`) instead of as
   a connect failure. That only narrows when Edge emits `connection_failure`
   toward its pinned pre-wire meaning; Alloy's explanations already hold for
   both releases. The PIN and all 29 selected files match
   `contracts-edge-0.9.21` byte-exact; only the two gateway vocabularies and
   two service-manifest fixtures changed (see the revision table), and the
   pinned token meanings in the pairing test stand.
3. **`src/proxy/headers.rs`: no contract change.** The backend-response strip
   set (`strip_gateway_owned_diagnostic_response_headers`) and
   `is_consumer_assertion_header` are byte-identical. New: a shared WebSocket
   backend handshake strip set (Edge #7414), the configuration-time
   `is_reserved_assertion_destination` rule for plugin claim headers, and
   request-trailer stripping of a route's owned assertion headers, matched
   the way CGI-style backends fold names (Edge #7064). None changes a header
   Alloy reads; Alloy's export configures no claim-header plugin.
4. **`src/plugins/otel_tracing.rs`: no change to what Alloy reads.** Span
   kinds, the attempt CLIENT span, `gateway.*` attribute names (every one
   Alloy reads is still written), `parse_traceparent` and
   `trace_context_trust` are unchanged. Three per-transaction log lines move
   from INFO to DEBUG, and the trace owner records the `traceparent` it
   minted so `response_caching` and `ai_semantic_cache` can leave it out of
   their cache keys (Edge #7130); the header sent to the backend is
   unchanged.
5. **`src/plugins/correlation_id.rs`: grammar unchanged.** The unknown-key
   check moves to a shared helper with the same three keys
   (`header_name`, `echo_downstream`, `inbound_policy`).
6. **`src/config/types.rs` and allowed keys.** Every field the export writes
   is still accepted with the same meaning, the `RetryConfig` fields used by
   the end-to-end stack are unchanged, and the `otel_tracing`
   `ALLOWED_CONFIG_KEYS` and endpoint rule are unchanged. `Proxy` drops the
   unused `pool_max_requests_per_connection` and the port overrides drop
   `http_max_requests_per_connection`; the export writes neither. The end-to-end
   environment variables (`FERRUM_POOL_WARMUP_ENABLED`,
   `FERRUM_POOL_HTTP2_CONNECTIONS_PER_HOST`, `FERRUM_DIAGNOSTIC_REFS`,
   `FERRUM_TLS_CA_BUNDLE_PATH`) still exist. The `x-ferrum-mcp` endpoint
   overlap rule (any operation path, bridged or not, under every effective
   server base; Edge #7406, #7410) is the one `ferrum_alloy_edge::agents`
   ports (#313, #318), with two gaps known at this audit that need a
   document Alloy's own export does not produce: Alloy read a referenced Path
   Item's `servers` from the `$ref` target and did not apply Edge's sibling
   overlay on the referring item (since closed for `servers` and operations,
   #407), and it does not enforce Edge v0.9.21's per-document
   overlap budget (65,536 operation and server-base paths, 16 MiB of path
   text). v0.9.21 also refuses, for the whole document (`422
   UnsupportedOperationField`), a Path Item under `paths` or
   `components.pathItems` with the OpenAPI 3.2 `query` or
   `additionalOperations` fields; `openapi export` now refuses such a
   document too, since `--input` would otherwise pass them through. It
   refuses `If-Match` on `POST /api-specs`, which Alloy and CI never send.
7. **Plugin ordering and rejection phases.** All 17 earlier
   `catalog::EDGE_PRE_UPSTREAM_PHASES` are still emitted. New
   transaction-log phases: `grpc_post_required` (a non-`POST` gRPC or
   gRPC-Web request, refused before any plugin) and
   `request_body_refused_before_authenticate`, `_before_authorize`,
   `_before_before_proxy` and `_before_dispatch` (an HTTP/1.1 or HTTP/2 body
   refused while buffered, `413`/`408`/`503`; these refusals wrote no
   transaction log before, Edge #7163) are pre-upstream and are added to
   `catalog::EDGE_PRE_UPSTREAM_PHASES`. The gateway-internal
   `invalid_backend_path`, `websocket_upgrade_unavailable` and
   `mesh_transport_dispatch_required` exits (Edge #7156, #7157) are
   deliberately not mapped: not every site that logs them is shown to
   precede every upstream attempt, and rule `alloy.r001` ignores unknown
   phases. None of these is one of the five token-mapped
   `detail.rejection_phase` values, which are unchanged.
8. **Reserved `x-consumer-*` handling.** `is_consumer_assertion_header` and
   the gateway-headers entries are unchanged in name, role and direction.
   A trigger-skipped `spiffe_identity` instance with `forward_identity`
   still strips client copies of `x-ferrum-peer-spiffe-id` (Edge #7064);
   Alloy does not consume that header.
9. **Previously unavailable entries.** v0.9.21 produces no entry marked
   UNAVAILABLE. In `all` mode it also stamps `X-Ferrum-Diagnostic-Ref` on a
   recorded gRPC-Web rejection carried in an HTTP `200` (Edge #7411); the
   reference grammar is unchanged, Edge still puts it on no span, and Alloy
   serves no gRPC.

**v0.9.20 static re-audit (2026-11-04).** Compared the published tags
`v0.9.19..v0.9.20` item by item. Edge references are from the named tag. This
is source evidence, not execution of Alloy's new head; the v0.9.20 bump's
pull-request CI runs the release-specific Edge jobs.

1. **Changed files.** `src/retry.rs` is unchanged. `src/config/types.rs`
   (12 lines) renames `tcp_tls` to `tcps` in comments and one
   `stream_proxy_protocol` validation message. `src/plugins/otel_tracing.rs`
   (+7) and `src/plugins/correlation_id.rs` (+6) only declare their
   `lifecycle_hooks()` (Edge #6975). `src/proxy/headers.rs` (+11/-3) only
   extracts `parse_connection_listed_from_str_values` from
   `parse_connection_listed_from_str_map`. `src/plugins/mod.rs` and
   `docs/plugin_execution_order.md` were re-read under items 7 and 8.
2. **`X-Gateway-Error`: unchanged.** The nine tokens, 19 `ErrorClass` values,
   class-to-token mapping and `http_backend_failure_status_and_body` statuses
   are unchanged, so `contract::GATEWAY_ERROR_TOKENS`,
   `catalog::EDGE_GATEWAY_ERROR_TOKENS` and the `alloy.r007` does-not-prove
   list need no change. The PIN and all 16 selected files match
   `contracts-edge-0.9.20` byte-exact. Only the two gateway vocabularies
   changed: `edge_release` and provenance, gateway-errors' notes, its new
   `docs/size_limits.md` source (pre-routing refusals framed for gRPC and
   gRPC-Web clients, Edge #6965, #6969) and its `protocol_error` `ErrorClass`
   meaning (a gRPC backend failure seen at or after the client deadline settles
   as that deadline, Edge #6973, #6979). Every token meaning and header entry
   is unchanged, so the pinned meanings in the pairing test stand. Alloy
   serves no gRPC, and the framed gRPC refusals carry no token.
3. **`src/proxy/headers.rs`: no contract change.** The backend-response strip
   set and the overwritten request headers are unchanged. A routed HTTP
   request with an empty plugin chain now dispatches from a view of its wire
   headers, but only when they map 1:1 onto the materialized map (unique
   names, values kept unchanged, no reserved assertion names; Edge #6671), so
   the backend receives the same headers. This can apply to an exported proxy
   with neither `correlation_id` nor `otel_tracing`; no header Alloy reads
   changes.
4. **`src/plugins/otel_tracing.rs`: no change to what Alloy reads.** Span
   kinds, `gateway.*` attribute names, `parse_traceparent`,
   `trace_context_trust` and the attempt CLIENT span are unchanged
   (`attempt_spans.rs` only adds a header view). The declared hooks
   (`on_request_received`, `before_proxy`, `after_proxy`, `log`) are the ones
   it implements, and Edge's skip of undeclared hooks changes no ordering or
   result.
5. **`src/plugins/correlation_id.rs`: grammar unchanged.** Only the hook
   declaration was added.
6. **`src/config/types.rs` and allowed keys.** Every field the export writes
   is still accepted with the same meaning; the `otel_tracing`
   `ALLOWED_CONFIG_KEYS` and the `allow_plaintext` endpoint rule are
   unchanged. Nested plugin config objects are now closed (Edge #6967, #6972),
   but the exported `correlation_id` and `otel_tracing` configs are flat. The
   new `FERRUM_HTTP_CLIENT_WRITE_TIMEOUT_SECONDS` client write-stall bound
   (Edge #6998, default 60 s) concerns the gateway's clients, not Alloy.
7. **Plugin ordering and rejection phases.** No rejection phase was added or
   removed, and all 17 `catalog::EDGE_PRE_UPSTREAM_PHASES` are still emitted.
   The ordering doc adds the hook-skip rule and shortens the priority-band
   table to examples; priorities are unchanged.
8. **Reserved `x-consumer-*` handling.** `is_consumer_assertion_header` and
   the gateway-headers vocabulary entries are unchanged.
9. **Previously unavailable entries.** v0.9.20 produces no entry marked
   UNAVAILABLE.

## 1. Request metadata Edge sends to the service

| Item | Status | Source (Edge) | Producer → consumer | Trust rules | Lifecycle | Protocols | Tests |
|---|---|---|---|---|---|---|---|
| `traceparent` | EXISTING | v0.9.9 `src/plugins/otel_tracing.rs:1013-1041` (`before_proxy`), parse `:710`; per-attempt value `src/plugins/otel_tracing/attempt_spans.rs:252-300`. v0.9.8 `otel_tracing.rs:978-998`, parse `:675-711` | `otel_tracing` plugin → Alloy telemetry layer | Only the `otel_tracing` plugin touches it: without the plugin Edge forwards a caller's value verbatim (it is not in `BACKEND_REQUEST_STRIP_HEADER_NAMES`), so `edge export` attaches the plugin to every proxy, with `trace_context_trust: untrusted`, and without `gateway.otel_endpoint` in propagation-only mode with `generate_trace_id: false`, where `before_proxy` removes every casing and inserts nothing (#307). With the plugin, Edge removes every case variant and inserts its own value. The parent id is the **Edge SERVER span** in v0.9.8, and in v0.9.9 the **Edge CLIENT span of the attempt** on instrumented dispatch paths (v0.9.9 re-audit item 4); flags are only `00`/`01`. Alloy accepts it only from a trusted peer (default `trusted_peers`). Receiving it never authenticates anything. | Request head, once per attempt. **In v0.9.8 every retry attempt carries the same value** (`src/proxy/mod.rs` `proxy_to_backend_retry` reuses headers); in v0.9.9 each instrumented attempt carries its own span id. | HTTP/1.1 and HTTP/2 to Alloy. The e2e run used HTTP/2 via ALPN. | Edge: `tests/unit/plugins/otel_tracing_tests.rs` (`…propagates_existing_traceparent`, `…before_proxy_replaces_all_caller_trace_context_casings`, `…untrusted_parent_creates_fresh_root`). Alloy: `crates/ferrum-alloy-telemetry/tests/context_and_trust.rs`, `crates/ferrum-alloy/tests/gateway_mtls.rs`, `edge-e2e` (including the retry case: two Alloy SERVER spans under the same Edge SERVER span, each through its own attempt span on v0.9.9) |
| `tracestate` | EXISTING | `otel_tracing.rs:924`, `:941-944` | Edge → Alloy | Forwarded verbatim only when Edge trusted the caller's context (`trace_context_trust: trusted`); otherwise dropped. Edge adds no member. v0.9.19 also validates the W3C grammar with an 8 KiB cap and drops an invalid value while still honouring `traceparent`. Alloy validates the W3C grammar (≤32 members, ≤512 bytes) and propagates only accepted values. | Request head | HTTP/1.1, HTTP/2 | Edge: `…preserves_tracestate`, `…invalid_parent_drops_tracestate`. Alloy: `tracestate_validation_follows_the_w3c_grammar` |
| `baggage` | EXISTING (pass-through) | Not touched by `otel_tracing`. Mesh egress strip only: `src/proxy/mod.rs:32881-32894` | Client → Edge → service | Untrusted. Alloy never parses it and never forwards it; `http_client` strips it. | Request head | all | Alloy: `trace_context_goes_only_to_listed_hosts` |
| `x-request-id` | EXISTING (when the `correlation_id` plugin is attached) | v0.9.9 `src/plugins/correlation_id.rs:218-223` (grammar), `:268` (256-byte limit); unchanged from v0.9.8 apart from the `x-consumer-*` `header_name` refusal (`:175-180`) | `correlation_id` → Alloy | Edge keeps a client value of at most 256 bytes of `[A-Za-z0-9._-]`, otherwise generates a UUIDv4. Alloy applies the same rule, except that it replaces `.` and `..` (URL dot segments, which could not address a retained diagnostic report), and reuses Edge's id when Edge is a trusted peer (`telemetry.request_id.accept_incoming` defaults to `trusted_peers`). It is a correlation aid, not a credential. Without the plugin Edge sends no request id, and Alloy generates one. | Request head; Edge echoes it on responses and rejects | all | Edge: `tests/unit/plugins/correlation_id_tests.rs`. Alloy: `valid_request_ids_are_kept_and_echoed`, `invalid_or_oversized_request_ids_are_replaced`, `edge-e2e` ("Alloy used the gateway's request id") |
| `x-consumer-username` | EXISTING | Doc `docs/plugins.md:288-297`. Built `src/plugins/mod.rs:6516-6560`, injected `src/proxy/mod.rs:16606-16645` (v0.9.9 `refresh_backend_gateway_assertion_headers`, `:17154`). Client copies stripped: v0.9.9 the whole namespace (`src/plugins/mod.rs:6553-6556`, `:6600-6609`; `src/proxy/headers.rs:618-628`); v0.9.8 this name only (`src/plugins/mod.rs:6363-6368`) | Edge auth plugins → Alloy Edge adapter (`GatewayContext`) | Accepted only when the peer is a **verified mTLS identity** in `trust.identities` and `edge.accept_consumer_identity = true`. Otherwise removed before handlers run. Network-boundary trust never authorizes it. Authentication by Edge; authorization stays in the application. | Request head | all | Alloy: `crates/ferrum-alloy-edge/tests/policy.rs`, `gateway_mtls.rs` |
| `x-consumer-custom-id` | EXISTING | same as above | same | same | same | same | same |
| `x-consumer-*` (other names) | EXISTING in v0.9.9 (gateway-owned namespace); gap in v0.9.8 | v0.9.9: `is_consumer_assertion_header` (`src/proxy/headers.rs:129-143`, case-insensitive, `_` equals `-`), dropped at ingress (`src/plugins/mod.rs:6600-6609`) and on every outbound path (Edge #5880). v0.9.8: only the two exact names are reserved on the plain HTTP path (`src/plugins/mod.rs:6363-6368`) | client → service (v0.9.8 only) | Behind v0.9.8 a client can send, for example, `X-Consumer-Role` through Edge; behind v0.9.9 it cannot. Alloy removes the whole namespace (any case, `_` read as `-`) from every request that is not from a verified identity with `accept_consumer_identity` on, and exposes only the two names above in `GatewayContext`. | — | v0.9.9: HTTP/1.1, HTTP/2, HTTP/3, gRPC, WebSocket. v0.9.8: HTTP | — |
| `X-Forwarded-For` | EXISTING | v1.0.1 `src/proxy/headers.rs:390-445` (Edge #7547) and `src/proxy/mod.rs` (`build_xff_value`) | Edge → Alloy | Reconciled with Edge's resolved `client_ip` across every outbound protocol path (HTTP/1.1, HTTP/2, HTTP/3, HBONE, gRPC, WebSocket upgrade). Whenever Edge resolves the direct peer (`client_ip == peer_ip` — untrusted peer, non-UTF-8 field line dropped during materialization, ASCII malformed boundary, all-trusted chain, or rejected `FERRUM_REAL_IP_HEADER`), the inbound chain is **replaced** with `peer_ip` alone so outbound XFF never preserves malformed or discarded untrusted entries. When the direct peer is trusted and `client_ip != peer_ip`, Edge checks what a right-to-left `FERRUM_TRUSTED_PROXIES` walk of the materialized chain resolves to: if it matches `client_ip`, `peer_ip` is appended; otherwise `client_ip, peer_ip` is seeded (or replaces the inbound chain if `client_ip` itself is inside `FERRUM_TRUSTED_PROXIES` or the inbound value is blank/not wire-forwardable). When `FERRUM_REAL_IP_HEADER` is configured, non-exact aliases are stripped at ingress and sealed across primary and secondary egress, untrusted or rejected values are stripped at ingress, and configured names are stripped from request trailers. Alloy exposes the chain only from a verified identity: `GatewayContext.edge_peer_address` is the last hop, and `GatewayContext.client_address` repeats Edge's XFF resolution (`client_ip::resolve_client_ip_field_lines`: the last entry outside the trusted list decides, falling back to the peer) with `edge.trusted_proxies`, which must equal Edge's `FERRUM_TRUSTED_PROXIES`, and which must stay empty when Edge uses `FERRUM_REAL_IP_HEADER` (then `client_address` is Edge's peer) (#308). Neither is used for trust decisions. | Request head | all | Edge: `tests/functional/functional_forwarded_via_headers_test.rs`. Alloy: `verified_gateway_identity_is_handed_off`, `client_address_repeats_edges_forwarded_for_resolution`, `real_ip_header_layouts_never_report_a_caller_chosen_entry`, `trusted_proxies_resolve_the_client_edge_resolved`, `forwarded_headers_never_establish_trust`, `ci/edge_parity.py` |
| `X-Forwarded-Proto`, `X-Forwarded-Host` | EXISTING | `src/proxy/mod.rs:42075-42086`, `src/proxy/headers.rs:127-170` | Edge → service | Overwritten by Edge. Alloy does not consume them. | Request head | all | Edge functional tests |
| `Forwarded` | EXISTING (opt-in) | v1.0.1 `src/proxy/headers.rs:432-445` (Edge #7547); `FERRUM_ADD_FORWARDED_HEADER`, default `false` (`src/config/env_config.rs:5564`) | Edge → service | When `FERRUM_ADD_FORWARDED_HEADER` is enabled, all inbound `Forwarded` lines are discarded and replaced with Edge's `for=<client_ip>` element on every path. When disabled, valid UTF-8 `Forwarded` passes through on HTTP/1.1, HTTP/2, native HTTP/3, and HTTP/3 WebSocket, and is stripped on HTTP/3-to-H1/H2 and HTTP/3-to-gRPC bridges. If any raw `Forwarded` field line is not valid UTF-8, header materialization omits every `Forwarded` field line (fail closed); rejected in translated gRPC-Web request trailer blocks. Alloy ignores it. | Request head | all | Edge functional tests |
| `Via` | EXISTING | v1.0.1 `src/proxy/mod.rs:11270-11279`, default on (`src/config/env_config.rs:5562`) | Edge → service | Appended; spoofable. Not an Edge marker for Alloy. | Request and response | all | — |
| `X-Real-IP`, `X-Forwarded-Port` | EXISTING | v1.0.1 `src/proxy/headers.rs:432-445` (Edge #7547), `:340-342` (`is_proxy_generated_forwarding_header`) | client → service | `X-Real-IP` is not generated by Edge; it is stripped from untrusted peers on primary and secondary requests, stripped from native request trailers, rejected (`ERR_TRAILER_NAME_FORBIDDEN`) in translated gRPC-Web request trailer blocks, and omitted completely during materialization if any raw field line is not valid UTF-8. From trusted peers, valid UTF-8 `X-Real-IP` passes through only when not rejected as `FERRUM_REAL_IP_HEADER`. `X-Forwarded-Port` is not generated and not stripped from request headers; from `v1.6.0`, Edge removes it from request trailers, as every `x-forwarded-*` name. Alloy ignores both. | Request head | all | — |
| `x-geo-country`, `x-path-param-*` | EXISTING | `src/plugins/mod.rs:6142-6146` | Edge → service | Stripped from clients, injected by Edge. Alloy removes both unless the peer is a verified identity with `accept_consumer_identity` on: `x-geo-country` is a `gateway_assertion` in the pinned vocabulary, and `x-path-param-*` is `ferrum_owned` with direction `gateway_to_backend` (Edge writes the route's captures and strips client copies, `is_path_param_assertion_header`), so a direct caller could forge it too (`contract::GATEWAY_WRITTEN_HEADER_PREFIXES`). It consumes neither. | Request head | all | Alloy: `every_forged_gateway_assertion_is_removed_without_a_verified_gateway`, `gateway_written_headers_match_the_pinned_vocabulary` |
| Route id header (`x-ferrum-route-id` or similar) | **UNAVAILABLE** | none (`grep x-ferrum` finds only internal and admin names) | — | Alloy uses its own route template. | — | — | — |
| Attempt number or attempt id to the backend | **UNAVAILABLE** as a header | none | — | Alloy reports it as missing evidence. In v0.9.8 retries appear as sibling Alloy SERVER spans under one Edge SERVER span; in v0.9.9 each is under its own attempt span (§4), whose number scopes that attempt's evidence. | — | — | Alloy rule `alloy.gateway.multiple_service_attempts` |
| Diagnostics-request header | **UNAVAILABLE** | none | — | — | — | — | — |
| Signed gateway context | **UNAVAILABLE** | none | — | Alloy relies on mTLS identity instead. It does not add ad hoc signatures. | — | — | — |

## 2. Gateway identity toward the service

| Item | Status | Source | Notes | Tests |
|---|---|---|---|---|
| Backend client certificate: `backend_tls_client_cert_path` / `backend_tls_client_key_path` (proxy, upstream, or global `FERRUM_BACKEND_TLS_CLIENT_CERT_PATH`) | EXISTING | `src/config/types.rs:2720-2724` (proxy), `:1928-1931` (upstream); `docs/backend_mtls.md:24-35` | With `upstream_id` set, the upstream's TLS settings win. Pointing the paths at SPIFFE SVID files presents an SVID. Edge does not present an SVID automatically. | e2e: Edge presents `spiffe://ferrum.demo/ns/edge/sa/gateway` and Alloy verifies it (`peer.trust=verified_identity`) |
| Server verification: `backend_tls_verify_server_cert` (default true), `backend_tls_server_ca_cert_path` | EXISTING | `types.rs:2728-2732`, `:1934-1937` | A custom CA replaces public roots. | e2e (Alloy's demo CA) |
| Active health probes present the backend client certificate | EXISTING | `src/health_check.rs:2729-2750`, `:3661-3683` | So `client_auth = required` works with Edge health checks. | Generated upstream in the e2e stack |
| `X-Authenticated-Identity` | EXISTING in v0.9.15; consumed as `GatewayContext.authenticated_identity` | `contracts-edge-0.9.15` `vocabularies/gateway-headers.json`; `src/proxy/headers.rs` (`is_consumer_assertion_header`), Edge #6088 | External authenticated identity or display claim, emitted only when the auth flow has no mapped Consumer. It is not emitted with `X-Consumer-Username`; client copies are removed, and the header is forbidden as a configured mutation destination. | Alloy exposes it as `GatewayContext.authenticated_identity` only from a verified identity with `accept_consumer_identity` on, and removes it from every other request (GHSA-hh7p-48xw-gwqg; `verified_gateway_hands_off_the_external_authenticated_identity`, `every_forged_gateway_assertion_is_removed_without_a_verified_gateway`). It is not a Consumer assertion (`IDENTITY_HEADERS`); telemetry rejects it as a configured request-ID header. |
| `x-ferrum-peer-spiffe-id` | EXISTING since v0.9.19; not consumed by Alloy | `contracts-edge-0.9.21` `vocabularies/gateway-headers.json` (`gateway_to_backend`) | The mesh peer's SPIFFE ID, sent to the backend only with `spiffe_identity.forward_identity=true`; client copies are stripped. It is not a mapped Consumer assertion. | Alloy removes it unless the peer is a verified identity with `accept_consumer_identity` on, and does not put it in `GatewayContext` (pairing test `forwarded_peer_spiffe_id_is_not_a_consumer_identity_header`); telemetry rejects it as a configured request-ID header (`RESERVED_ID_HEADERS`). |
| `x-ferrum-source-principal`, `x-ferrum-source-namespace`, `x-ferrum-source-service-account`, `x-ferrum-request-principal` | EXISTING since v0.9.19; not consumed by Alloy | `contracts-edge-0.9.21` `vocabularies/gateway-headers.json` | Sent only on mesh ext-authz check requests, never to the backend. | Removed like every `gateway_assertion` header, so an Alloy ext-authz recipient cannot be handed forged principals by a direct caller (`gateway_assertion_headers_match_the_pinned_vocabulary`). |

## 3. Edge responses and error signals

| Item | Status | Source | Semantics | Trust | Alloy use |
|---|---|---|---|---|---|
| `X-Gateway-Error` | EXISTING | `src/retry.rs:212-244` (tokens), `:310-318` (class mapping), unchanged through v0.9.15 from v0.9.9 and v0.9.8; v0.9.17 adds `loop_detected` (`contracts-edge-0.9.17` vocabulary); v0.9.19 keeps the nine tokens and broadens the statuses `connection_failure` arrives with (`contracts-edge-0.9.19` vocabulary, Edge #6770, #6771); v0.9.20 leaves `src/retry.rs` and every token meaning unchanged (`contracts-edge-0.9.20` vocabulary); v0.9.21 keeps every token meaning and classifies post-connect failures post-wire (`contracts-edge-0.9.21` vocabulary, Edge #7213); v1.0.1, v1.1.0 and v1.1.1 leave `src/retry.rs` and all nine tokens unchanged (`contracts-edge-1.0.1`, `contracts-edge-1.1.0` and `contracts-edge-1.1.1` vocabularies); v1.2.0 keeps the nine tokens and widens `connection_failure` (`contracts-edge-1.2.0` vocabulary, Edge #7732, #8170); v1.2.1 leaves `src/retry.rs` unchanged (`contracts-edge-1.2.1` vocabulary); v1.3.0 keeps the nine tokens and their meanings and reports more failures as `protocol_error` and `connection_pool_error` (`contracts-edge-1.3.0` vocabulary, Edge #8244); v1.4.0 keeps the nine tokens and their meanings and moves three kinds of failure to other existing classes (`contracts-edge-1.4.0` vocabulary, Edge #8252, #8258); v1.5.0, v1.6.0 and v1.7.0 leave `src/retry.rs` unchanged (`contracts-edge-1.5.0`, `contracts-edge-1.6.0` and `contracts-edge-1.7.0` vocabularies); backend copies stripped by v0.9.9 `src/proxy/headers.rs:809`, `:852-870` (v0.9.8 `:754-757`, `:777-816`) | Closed vocabulary, on gateway-authored 5xx only: `connection_failure`, `backend_timeout`, `backend_error`, `circuit_breaker_open`, `overload`, `config_stale`, `concurrency_limit`, and `request_timeout` (a route's total request deadline expired before any backend held the request): eight tokens in v0.9.15. v0.9.17 adds a ninth, `loop_detected`, for the pre-routing `X-Ferrum-Hops` hop-limit refusal (HTTP 508, no backend contacted); an outer gateway relaying that 508 reports `backend_error`, so the token alone does not prove which hop refused. v0.9.19 also sends `connection_failure` with `504` (connect timeout) or `503` (a pooled-transport DestinationRule `maxConnections` refusal before dialing), not only `502`; v1.2.0 also sends it for the gateway's own policy refusals before a dial and for native gRPC to a backend without HTTP/2. In every case the request did not reach the service. `backend_timeout` denotes a gateway backend or route timeout; releases before v0.9.8 also used it for route deadlines that expired before dispatch. The header alone does not prove whether the service received the request. | Supported Edge `1.x` releases strip backend-supplied copies at every backend response boundary; legacy releases before v0.9.8 do not on every path (Anvil `catalog/ferrum/ferrum-edge-0.9.7/outcomes.json`). The header is unauthenticated and names no Edge version, so it stays unverified evidence. | Diagnosis rule `alloy.r007` caps confidence at `likely`, keeps the broader pre-v0.9.8 meaning of `backend_timeout` because a header names no release, and lists what each token does not prove. For example, `connection_failure` does not prove a DNS failure, or that the backend refused or failed the connection: the gateway's own limits or egress policy can refuse first. Nor does it prove that no connection was made: a connected backend can refuse the request unprocessed or close the connection before it is sent. Alloy infers nothing from the status code alone. An unknown token yields `unknown`. `edge-e2e` checks `connection_failure` for a refused backend connection on every configured release in `edge_support.tested`. |
| `X-Ferrum-Diagnostic-Ref` | EXISTING since v0.9.9, retained in supported Edge `1.x` (off by default); UNAVAILABLE in legacy v0.9.8 | v0.9.9 `src/diagnostic_ref.rs:82` (`DIAGNOSTIC_REF_HEADER`), `:96-122` (`fd1_`/`fd2_` forms), stamped as the last step before the client response head (`stamp_response_headers`, `:1672`); backend and plugin copies stripped (`src/proxy/headers.rs:838-870`); enabled by `FERRUM_DIAGNOSTIC_REFS` (`src/config/env_config.rs:4574`, default `off`). `docs/error_classification.md` "Gateway diagnostic references", `docs/admin_api.md` "Diagnostic References". Pinned grammar: `contracts-edge-1.7.0` `vocabularies/gateway-headers.json` (`values.pattern`) | An opaque reference, `fd1_<32 lowercase hex>`, or `fd2_<8 lowercase hex replica id>_<32 lowercase hex>` with `FERRUM_DIAGNOSTIC_REF_REPLICA_TAG=true`. It embeds nothing. `errors` mode stamps every HTTP/1.1, HTTP/2, and HTTP/3 response that carries the gateway's own `X-Gateway-Error` token; `all` mode also stamps plugin rejections, gateway policy refusals, and routing `404`s. A backend's own response, relayed or replayed by a plugin, never carries one. | Gateway-owned whatever the setting, but unauthenticated: the header names no Edge version, and any server can send one. It is a pointer to authenticated evidence, never evidence itself. | Recorded from a response a client observed as a `client.response_header` event (`measurement-semantics.md`, `catalog::EDGE_DIAGNOSTIC_REF_HEADER`); Edge puts it on no span (§4). Rule `alloy.r007` reports a well-formed reference as `alloy.edge.diagnostic_ref` (`likely`, naming the lookup in `confirm_with`) and anything else as `alloy.edge.diagnostic_ref_malformed` (`unknown`, never offered for lookup); neither changes another finding. `catalog::is_edge_diagnostic_ref` implements the pinned grammar, which the pairing test compares. `edge-e2e` turns references on (`FERRUM_DIAGNOSTIC_REFS=errors`) and checks on every configured release in `edge_support.tested` that the refused connection's `502` carries a well-formed reference that diagnosis records. |
| `X-Ferrum-Diagnostic-Owner-Replica` | EXISTING in v0.9.9 (admin lookup only) | v0.9.9 `src/diagnostic_ref.rs:127` | On a lookup `404` for an `fd2_` reference another replica minted, names the owner replica, only for a caller whose token passed the scope and namespace checks. | Admin response header. | Not followed: the explicit ADR 0009 lookup never uses an owner hint for automatic routing or retry. |
| `X-Gateway-Upstream-Status: degraded` | EXISTING | v0.9.9 `src/proxy/mod.rs:42523`, `:42625`; v0.9.8 `:41018`, `:41120` | The initial target selection was degraded: the all-unhealthy fallback target was used, or (as the `contracts-edge-1.1.0` vocabulary states) strict locality kept an unhealthy local target while a remote target was healthy. | Stripped from backend responses in supported Edge `1.x` releases (same list as `X-Gateway-Error`) | Not interpreted yet |
| Gateway error bodies `{"error":"…"}` | EXISTING | `src/proxy/mod.rs:25817`, `:48013-48040` | Plain JSON, not Problem Details. | — | Not parsed. Body text is weak evidence (Anvil convention). |
| `traceparent` echoed to the client | EXISTING | v0.9.9 `otel_tracing.rs:1043-1050` (`after_proxy`); v0.9.8 `:1000-1014` | The Edge SERVER span. In v0.9.8 this is the value Edge sent upstream; in v0.9.9 the backend receives the attempt's CLIENT span instead. | — | `edge-e2e` checks it names the Edge SERVER span, and that the Alloy span is under it, directly or through one attempt span. |
| `Server-Timing` | EXISTING (untouched) | No references in `src/`, `tests/`, `docs/` | Edge neither emits nor strips it. It is not in the backend-response strip set (`src/proxy/headers.rs:745-757`). | — | Alloy's opt-in `Server-Timing` would reach clients unchanged. **Not tested through Edge.** |

## 4. Edge telemetry (OTLP) Alloy interprets

Edge exports **OTLP/HTTP JSON only** (`otel_tracing.rs:2165-2173`), hand-written without an OTel SDK, and, in v0.9.8, only **SERVER** spans (`:140-173`), with no CLIENT spans for upstream attempts and no per-retry spans. v0.9.9 adds one CLIENT span per backend attempt (row below). The span ends at transaction summary time, which for streamed responses is body completion (`src/proxy/deferred_log.rs`).

| Attribute | Status | Source | Meaning | Alloy handling |
|---|---|---|---|---|
| `gateway.latency.total_ms` | EXISTING | `otel_tracing.rs:2419` | Handler entry until summary; refreshed at body completion for streamed responses. | `edge.request.total` |
| `gateway.latency.backend_ttfb_ms` | EXISTING | `:2420` | Backend dispatch start until response headers, **across every retry attempt and backoff**. For buffered responses it **equals the full backend exchange** (`src/proxy/mod.rs:39286-39292`). Always exported; `-1` means unknown. | `edge.backend.time_to_headers`. A negative value becomes `unavailable`, never zero. |
| `gateway.latency.backend_total_ms` | EXISTING | `:2448-2452` | Buffered responses only. Omitted when unknown. | `edge.backend.total` |
| `gateway.latency.processing_ms`, `gateway.overhead_ms`, `gateway.plugin_execution_ms` | EXISTING | `:2424-2458` | Derived (`src/plugins/mod.rs:8234-8251`). | `edge.plugin_execution` only |
| Diagnostic reference on a span | **UNAVAILABLE** | none: v0.9.9 `otel_tracing.rs` and `attempt_spans.rs` export no reference attribute | Edge stamps the reference only on the client response (§3). | The OTLP importer records no reference; only a client-observed header does. |
| `gateway.response.streamed` | EXISTING | `:2538-2559` | Whether the response streamed. | Selects which Alloy measurement is comparable (rule `alloy.r003`). |
| `gateway.error.class` | EXISTING | `:2538-2559`, classes `src/retry.rs:23-173` | Typed gateway failure class (21 values from v1.2.0, 19 in v1.1.1). | `edge.gateway_error` event |
| `gateway.proxy.id` | EXISTING | `:2466` | Proxy id. | Attribute only |
| `http.route` | EXISTING, **different meaning** | `:3482-3516` | Holds the **proxy name**, not a path template. | Never compared with Alloy's `http.route`. |
| `http.response.status_code` | EXISTING | `:2433` | Final status. | `edge.response` event |
| Resource `telemetry.sdk.name = "ferrum-edge"`, scope `ferrum-edge` | EXISTING | `:2639-2659` | Producer identification. | Used by the OTLP importer, which marks provenance `unverified`. |
| Sampling: `root_sampling`, `root_sampling_ratio`; parent-based only for trusted callers | EXISTING | `:3088-3149`, `:3433-3442` | An untrusted caller's sampled flag has no effect. | Matches Alloy's policy. |
| CLIENT span per backend attempt: `gateway.backend.attempt`, `http.request.resend_count`, `gateway.backend.retry_reason`, `server.address`/`server.port`, `http.response.status_code` or `error.type` | EXISTING in v0.9.9 | v0.9.9 `attempt_spans.rs:679-751` (`otlp_attempt_span`) | One span per backend attempt, parent = the Edge SERVER span; the backend's `traceparent` names it. | `edge.backend.attempt` event: its span link, which links the service span under it to the gateway request (rules follow at most one attempt hop), with `gateway.backend.attempt` as the attempt scope and `gateway.backend.retry_reason` as the `retry_reason` attribute. `server.address`, `server.port`, `http.request.resend_count`, the status, and `error.type` are not interpreted. |
| Attempt CLIENT span start and end | EXISTING in v0.9.9 | `attempt_spans.rs:679-681`, `:744-745` (end = start + the attempt's monotonic duration) | From dispatch until the outcome is known: the response head when streamed, the complete response when buffered, except that a buffered attempt on the HTTP/3 frontend's bridge to an HTTP/1.1 or HTTP/2 backend usually ends at its response head (`docs/plugins.md` "Backend attempt spans"). Retry backoff falls between attempt spans. | `edge.backend.attempt.duration`, scoped to the attempt; `unavailable` when a timestamp is missing or the end precedes the start. A buffered attempt is compared with the service only when it reports `gateway.backend.connection.reused`, which the bridge's attempts never do. No backoff duration is derived. |
| `gateway.backend.connection.reused` | EXISTING in v0.9.9 (direct HTTP/2 and gRPC pools only) | `attempt_spans.rs:712-717`; set by `src/proxy/http2_pool.rs:1120`, `src/proxy/grpc_proxy.rs:1159` | `true` when the attempt rode a pooled connection it did not open, `false` when it set one up, including a failed setup. Omitted by the bundled HTTP/1.1 client, the HTTP/3 pool, the HBONE and mesh-mTLS pools, and an attempt that joined a connection another request was setting up. | `edge.backend.connection_reused` event (`reused` attribute), scoped to the attempt. `true` makes that attempt's setup `not_applicable`. Its presence marks a buffered attempt's end as the complete response. |
| `gateway.backend.connection.setup_ms` | EXISTING in v0.9.9 (direct HTTP/2 and gRPC pools only) | `attempt_spans.rs:719`, `:728-731` | Whole connection establishment by this attempt, DNS through the HTTP/2 handshake. | `edge.backend.connection.setup`, scoped to the attempt. Absent is unknown, never zero; diagnosis then lists `gateway connection setup timing` as missing unless the connection was reused. |
| `gateway.backend.connection.dns_ms` | EXISTING in v0.9.9 (when the pool timed the phase) | `attempt_spans.rs:720`, `:728-731` | DNS resolution for the connection the attempt set up. | `edge.backend.connection.dns`, scoped to the attempt. A component of setup, never added to it. |
| `gateway.backend.connection.tcp_connect_ms` | EXISTING in v0.9.9 (when the pool timed the phase) | `attempt_spans.rs:721-724`, `:728-731` | TCP connect for the connection the attempt set up. | `edge.backend.connection.tcp_connect`, scoped to the attempt. A component of setup, never added to it. |
| `gateway.backend.connection.tls_handshake_ms` | EXISTING in v0.9.9 (when the pool timed the phase) | `attempt_spans.rs:725-731` | TLS handshake for the connection the attempt set up. | `edge.backend.connection.tls_handshake`, scoped to the attempt. A component of setup, never added to it. |
| Semantic-convention version / `schema_url` | **UNAVAILABLE** | none | Names match the stable HTTP conventions. | — |
| Per-attempt duration, connection setup (DNS/TCP/TLS), connection reuse flag | **UNAVAILABLE** in v0.9.8; EXISTING in v0.9.9 on attempt CLIENT spans (rows above) | v0.9.8: `final_backend_dispatch_elapsed` exists internally but is not exported (`src/proxy/mod.rs:39993`). | — | For v0.9.8 input, reported as `missing_evidence` in diagnosis and never inferred. v0.9.9 input is interpreted per the rows above. |
| Retry backoff duration | **UNAVAILABLE** in both releases | v0.9.9 `docs/plugins.md` "Backend attempt spans": backoff falls between attempt spans | — | Not inferred, by design (a 1.0 limitation): Alloy derives no backoff from the gap between attempt spans, which can also hold target selection and gateway-local waits. |

## 5. Edge transaction logs

These fields exist in Edge access logs (`TransactionSummary`, `src/plugins/mod.rs:7893-8123`). Alloy reads them only when an operator supplies them in a diagnostic report; there is no automated collection.

| Field | Status | Meaning |
|---|---|---|
| `latency_total_ms`, `latency_backend_ttfb_ms`, `latency_backend_total_ms` | EXISTING | As in §4; `-1` means unknown. |
| `metadata.rejection_phase` | EXISTING | The phase that rejected before upstream: `authenticate`, `authorize`, `before_proxy`, `on_request_received`, `circuit_breaker_open`, `no_upstream_target` (from v1.2.0), … Maps to Alloy's `edge.request.rejected` (`phase`). Plugin identity is not recorded. |
| `error_class`, `body_error_class` | EXISTING | Typed classes (`src/retry.rs:151-173`) |
| Warning log `"Retrying backend request"` with `attempt` | EXISTING | v0.9.9 `src/proxy/mod.rs:40744` (v0.9.8 `:39282`). Log only; not in transaction summaries. v0.9.9 also records each attempt on its CLIENT span (§4). |

## 6. Endpoints

| Endpoint | Status | Notes |
|---|---|---|
| Edge active health check `GET {http_path}` (default `/health`, healthy `[200, 302]`) | EXISTING | `src/config/types.rs:1463-1526`, `src/health_check.rs:85-92`, `:3242-3277`. Alloy's export sets `http_path` to the manifest's `health.path` (typically `/readyz`) and `healthy_status_codes: [200]`. |
| Edge admin `POST/PUT/GET/DELETE /api-specs` | EXISTING | `src/admin/mod.rs:3673-3716`, `docs/api_specs.md`. Not available in file mode. **Alloy never calls it.** `ferrum-alloy openapi export` produces the artifact that operators or Nexus publish. CI's `edge-config` job submits the exported agent-tool fixture to it (database mode, SQLite) to prove Edge accepts what the export writes (§7). |
| `x-ferrum-mcp` on `POST /api-specs`: OpenAPI operations as MCP tools through a generated `mcp_gateway` | EXISTING in supported Edge `1.x` (`v1.7.0` and `v1.6.0`; historical since v0.9.9, Edge #5930) | `docs/api_specs.md` ("`x-ferrum-mcp` (optional)"), `docs/plugins/mcp_gateway.md` ("OpenAPI bridge"); `src/admin/api_specs/extractor.rs` (`X_FERRUM_MCP_KEYS`, `X_FERRUM_MCP_OPERATION_KEYS`, `mcp_operation_selected`, `extract_mcp_bridge_operations`, `auto_inject_mcp_gateway`), `src/plugins/mcp_openapi_bridge.rs` (`ANNOTATION_KEYS`, `default_annotations`, `MAX_BRIDGE_OPERATIONS` = 256), mirrored in pinned `vocabularies/mcp-openapi-bridge.json` (`contracts-edge-1.7.0`). Alloy writes it (`ferrum-alloy openapi export`) and checks it against these rules (`ferrum_alloy_edge::agents`, verified by `tests/pairing.rs`); see [agent-tools.md](agent-tools.md). |
| G01 authenticated diagnostic lookup: `GET /diagnostics/v1/refs/{ref}` on the admin listener, `diagnostics:read` scope plus an `ns` claim | EXISTING in supported Edge `1.x` (`v1.7.0` and `v1.6.0`; historical since v0.9.9, Edge #5767, #5845, #5846, #5868) | `src/admin/mod.rs`, `docs/admin_api.md` “Diagnostic References”, `openapi.yaml` `DiagnosticRefLookup`, and `src/diagnostic_ref.rs`. Schema and ten selected fixtures vendored byte-exact from `contracts-edge-1.7.0` (byte-identical to earlier v1 freezes). Alloy calls it only with explicit `--edge-admin-url`, environment credential, and a separate trusted `--edge-observation`; binding and the limited confirmation path are defined in ADR 0009. `200` may have null detail; `401`/`403` refuse credentials/scope/namespace; `404` collapses malformed/unknown/expired/evicted/wrong-namespace/wrong-replica/disabled references (an owner hint is not an automatic routing instruction); `429` rate limits. No redirects or automatic retries, verified HTTPS or direct literal-loopback HTTP, no environment proxies, 2s connect/5s whole-request and 64 KiB body bounds. Only a bound authenticated record with known vocabulary can confirm its own recorded facts; service reports and timing findings remain unverified. |
| Alloy `/livez`, `/readyz` (application and management listeners) | EXISTING (Alloy) | Status only, `no-store` |
| Alloy management `/health`, `/metrics`, `/openapi.json` | EXISTING (Alloy) | Configured bearer token always required; tokenless detailed routes deny; loopback bind by default |

## 7. Configuration schema Alloy generates

The unchanged resource shape of `ferrum-alloy edge export`, statically rechecked item by item against v0.9.20/v0.9.21, v0.9.19/v0.9.20 and v0.9.17/v0.9.19 (see the v0.9.21, v0.9.20 and v0.9.19 re-audits) and earlier against v0.9.15/v0.9.14 ([Historical re-audits](#historical-re-audits)), originated with fields that exist in the `deny_unknown_fields` resources of both Edge v0.9.9 (`src/config/types.rs`: `Proxy` 2776, `Upstream` 1910, `PluginConfig` 3247, `GatewayConfig` 3398) and v0.9.8 (`Proxy` 2646, `Upstream` 1843, `PluginConfig` 3101, `GatewayConfig` 3252), and GitForgeOps's `kind`/`spec` wrapper (`src/config/strict.rs:321-332`). v0.9.9 adds two `Proxy` fields that export deliberately leaves at their defaults (v0.9.9 re-audit item 6): `allow_path_parameters` (`false`) and `websocket_permessage_deflate` (`strip`). Manifest paths cannot contain `;`, `%`, `\`, or `.`/`..` segments, so no generated `listen_path` needs the opt-in.

Ferrum Edge `1.x` (`v1.7.0` and `v1.6.0`) validates resource IDs in `src/config/types.rs`: IDs are 1–254 bytes, start with an ASCII alphanumeric, and then contain only ASCII alphanumerics, `.`, `_`, or `-`. Manifest validation applies that limit to each generated ID selected by the manifest: `-upstream` for health checks, `-correlation-id` for the correlation plugin, and `-otel-tracing` for OTLP tracing.

| Generated item | Status | Validation |
|---|---|---|
| Proxy: `listen_path`, `backend_scheme` (never `backend_protocol`), `strip_listen_path`, `backend_path`, `backend_*_timeout_ms`, `upstream_id`, `backend_host` and `backend_port` (written when there is no health check, so no upstream), `plugins`, `labels`, `backend_tls_*` | EXISTING | CI: `ferrum-edge validate -m file` is required for every configured release in `edge_support.tested` (currently `v1.7.0` and `v1.6.0`; earlier releases' validations are historical) for `contracts/fixtures/manifests/plain-http.edge.yaml`, `minimal.edge.yaml`, and the e2e TLS config. The e2e stack serves traffic with it. |
| Upstream with `health_checks.active` and backend TLS on the upstream | EXISTING | same |
| `correlation_id` plugin config (`header_name`, `echo_downstream`) | EXISTING | same |
| `otel_tracing` plugin config (`endpoint`, `service_name`, `trace_context_trust: untrusted`, `include_url_path: false`, optional `root_sampling`/`root_sampling_ratio`; without an endpoint `service_name`, `trace_context_trust: untrusted`, `generate_trace_id: false`, `include_url_path: false`, Edge's propagation-only mode, validated in CI as `minimal.edge.yaml`) | EXISTING | same; keys checked against `ALLOWED_CONFIG_KEYS`. `endpoint` is `https://`, or `http://` only to a loopback IP literal: Edge `1.x` drops any other cleartext exporter without `allow_plaintext` (Edge #6659), which the export never writes. |
| End-to-end stack only (`gen-e2e-edge-config`, not `edge export`): proxy `retry` (`max_retries`, `retryable_status_codes`, `retryable_methods`, `retry_on_connect_failure`); Edge environment `FERRUM_POOL_WARMUP_ENABLED`, `FERRUM_POOL_HTTP2_CONNECTIONS_PER_HOST`, and `FERRUM_DIAGNOSTIC_REFS=errors`, and `FERRUM_TLS_CA_BUNDLE_PATH` so the OTLP exporter trusts the Collector's demo certificate | EXISTING | `ferrum-edge validate` and real traffic in the `edge-e2e` job on every configured release in `edge_support.tested` |
| Service manifest `ferrum.service_manifest` v1 | **EXISTING**/implemented shared v1 | Alloy-defined; Foundry #540 and Nexus #519 have merged, qualified authenticated previews as of 2026-10-04. GitForgeOps qualifies Alloy-generated resource trees, not a manifest JSON preview. Freeze and adoption status are in the [owner/adoption record](shared-contract-qualification.md). |
| Service manifest `[agents]` (`enabled`, `endpoint_path`, `namespace`), read by `openapi export` | Included in shared schema (`contracts-edge-1.7.0`) | Alloy's own parser accepts manifests with or without it and vendors `schemas/service-manifest/v1.schema.json` in `contracts/ferrum-contracts/PIN`. |
| OpenAPI document-level `x-ferrum-mcp` (`enabled`, `endpoint.path`, `namespace`, `include.operations`) and per-operation `x-ferrum-mcp` (`expose`, `name`, `title`, `description`, `annotations` with `readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`) | EXISTING in supported Edge `1.x` (`v1.7.0` and `v1.6.0`) | CI: `edge-config` submits `contracts/fixtures/openapi/orders-api.openapi.json` to the real `POST /api-specs` on every configured release in `edge_support.tested`. Each generates an `mcp_gateway` with exactly the declared tools, endpoint, and namespace. |

## 8. Alloy-owned telemetry (produced by this repository)

| Item | Status | Meaning |
|---|---|---|
| Alloy SERVER span, scope `ferrum-alloy-telemetry` | EXISTING | Parent = the accepted remote parent (behind supported Edge `1.x`, the Edge attempt CLIENT span), otherwise a new root. |
| `alloy.trace.parent` | EXISTING | `accepted_remote`, `root`, `rerooted_untrusted`, `rerooted_invalid`, or `ignored_by_policy` |
| `alloy.peer.trust` | EXISTING | `verified_identity`, `network_boundary`, or `untrusted` |
| `alloy.request_id` | EXISTING | Validated request id |
| `alloy.server.preparation_ms`, `alloy.server.time_to_headers_ms`, `alloy.server.body_duration_ms`, `alloy.server.duration_ms` | EXISTING | See [measurement-semantics.md](measurement-semantics.md) |
| `alloy.response.body.outcome`, `alloy.response.body.bytes`, `alloy.response.upgraded` | EXISTING | Body finalization |
| `alloy.admission.wait_ms` | EXISTING | Admission wait when enabled |
| Operation spans with `alloy.operation.duration_ms`, `alloy.operation.kind`, `alloy.db.pool_wait_ms` | EXISTING | Explicitly instrumented operations |
| Diagnostic report `ferrum.diagnostic_report` v1 | EXISTING/implemented shared v1; vendored and pinned from signed `contracts-edge-1.7.0`, whose provenance records Alloy `v0.1.0` (`availability: released`) while keeping `81cbb410` in `coordinated_release` | Alloy's Finding remains a superset of Anvil's `DiagnosticFinding`. Alloy validates the pinned fixtures; Anvil #312 adds a merged, qualified, bounded read-only importer with canonical fixtures and an actual hosted Alloy golden. Reported provenance/confidence remain unverified claims. Freeze and adoption status are in the [owner/adoption record](shared-contract-qualification.md). |

## 9. Cross-repository dependencies

Released producer contracts and qualified consumer slices are distinguished below. Qualification history, the shared v1 freeze and the adoption history are recorded in the [owner/adoption record](shared-contract-qualification.md) and the [implementation ledger](implementation-status.md#cross-repository-dependencies).

1. **Edge**: per-attempt timing, connection-setup and reuse evidence, and the G01 authenticated diagnostic reference. They supply per-attempt observations and the bound G01 record; timing attribution remains unverified. v0.9.9 exports per-attempt CLIENT spans with attempt numbers and pool connection timings, and the G01 reference (off by default); v0.9.8 has none of them. Alloy interprets the attempt spans' durations and connection fields as defined in `measurement-semantics.md` and the catalog; they are unverified evidence, and Edge exports no retry backoff duration. It records a G01 reference a client observed (§3) and, with explicit client observation and admin access, resolves it under ADR 0009. Confirmation applies only to the bound record's facts; no timing attribution is promoted.
2. **Edge**: stripping every client-supplied `x-consumer-*` header, not only the two exact names. Supported Ferrum Edge `1.x` releases (`v1.7.0` and `v1.6.0`) retain this behavior (originally Edge #5880; historical pre-1.0 `v0.9.8` was unsupported).
3. **Anvil**: #312 is merged and qualified for read-only diagnostic preview, including `gateway_telemetry` / `service_telemetry` claims, strict native bounds, redaction and exact golden timestamp text. Import does not authenticate evidence or run Anvil diagnosis; assessment remains unverified/unknown.
4. **Foundry / Nexus / GitForgeOps**: Foundry #540 provides an authenticated manifest preview; diagnostic presentation remains future work. Nexus #519 provided an authenticated, redacted manifest preview and MCP subset support, first released in Nexus v0.4.0 (2026-10-06) and present in v1.0.0. GitForgeOps #461 validates two real CLI-generated resource trees through its consumer loader, assembler and released gateway validator; that is resource consumption, not direct manifest JSON adoption, production apply or human release acceptance. Their qualification, owner and freeze status, and how Alloy #27 closed (completed, 2026-10-06) are in the [owner/adoption record](shared-contract-qualification.md).
   **ferrum-contracts**: the shared `service-manifest` v1 schema (EXISTING/implemented, vendored from `contracts-edge-1.7.0` for the `gateway.otel_endpoint` parity test) has a closed top level and retains the optional `[agents]` section. Current status is canonical `x-contract`; copied historical PROPOSED report descriptions outside `$id`/`x-contract` remain unchanged for exact schema pairing.
   **Nexus**: with `routes` enforcement, publishes OpenAPI documents through `POST /api-specs`, adding `x-ferrum-proxy` and a root server base; its documentation-only mode creates the proxy without submitting the document to Edge's spec importer, and publishes no tools. It strips the document's own root `x-ferrum-*` extensions, including the exported `x-ferrum-mcp`. Agent tools require `routes` enforcement with approved access requests: Nexus then removes `x-ferrum-validate`, embeds a routes-only `openapi_validator` plugin under `x-ferrum-plugins`, and writes an `x-ferrum-mcp` built from its operation picker, not from the exported selection (see [agent tools](agent-tools.md#publishing-through-ferrum-nexus)), because Edge refuses a document with both root `x-ferrum-validate` and `x-ferrum-mcp` enabled (it accepts the pair when either is disabled, such as `x-ferrum-mcp: false`). [#519](https://github.com/ferrum-edge/ferrum-nexus/pull/519) merged MCP subset support and closed [#446](https://github.com/ferrum-edge/ferrum-nexus/issues/446) on 2026-10-04; manifest preview alone does not publish tools.
5. **Website**: the Alloy page ([immutable website source](https://github.com/ferrum-edge/ferrumedge/blob/47d8abf8e8bda470ba76e38e33dff4c83ddb3839/alloy.html), inspected 2026-11-27) presented Alloy `v0.1.0` with its historical Edge `v0.9.20`/`v0.9.19` window; updating the website for later Alloy releases (the `v1.7.0` window is Edge `v1.7.0`/`v1.6.0`, 1.0+ support floor) is separate website work. Earlier snapshots (`7dd3c54cedbb9724804bd5a1e03d3c254a0eba6c`, `0b796393b63e12a9fd643430446620dc23f140a8`) remain historical.

## Historical re-audits

Item-by-item source re-audits for unsupported pre-1.0 releases, moved here unchanged from the revisions section. The current 1.0+ source steps are in the [v1.7.0, v1.6.0, v1.5.0, v1.4.0, v1.3.0, v1.2.1, v1.2.0, v1.1.1, v1.1.0 and v1.0.1 re-audits](#revisions-inspected); earlier `0.9.x` re-audits are retained for historical reference.

**v0.9.19 static re-audit (2026-11-03).** Compared the published tags
`v0.9.17..v0.9.19` item by item (v0.9.18 was tagged but never published, so
there is no `contracts-edge-0.9.18`). Edge references are from the named tag.
This is source evidence, not execution of Alloy's new head; hosted CI
qualified the `contracts-edge-0.9.19` adoption on `main` at `322a5f1`.

1. **Changed files.** All five core files changed: `src/config/types.rs`
   (+845/-), `src/plugins/otel_tracing.rs` (+580/-),
   `src/proxy/headers.rs` (+163/-), `src/plugins/correlation_id.rs`
   (+123/-) and `src/retry.rs` (8 lines), so every entry they back was
   re-read under items 2 to 9, together with `src/plugins/mod.rs` and
   `docs/plugin_execution_order.md`.
2. **`X-Gateway-Error`: same nine tokens, broader `connection_failure`.** The
   nine tokens and 19 `ErrorClass` values are unchanged. `connection_failure`
   now also arrives with `504` (connect timeout, Edge #6770) or `503` (a
   pooled-transport DestinationRule `maxConnections` refusal before dialing,
   Edge #6771), not only `502`. Alloy's version-neutral catalog explanation
   now includes a connect timeout and the gateway's own per-destination
   connection limit (the request did not reach the service), and the
   `alloy.r007` does-not-prove list adds that the backend refused or failed
   the connection. Alloy infers nothing from the status code alone. The PIN
   and all 16 selected files match `contracts-edge-0.9.19` byte-exact; only
   the two gateway vocabularies changed, and the diagnostic-ref v1 schema,
   diagnostic-report schema and all 12 vendored fixtures are byte-identical.
3. **`src/proxy/headers.rs`: no contract change.** The backend-response strip
   set and the overwritten request headers are unchanged. The changes are
   internal: trailer folding, credential-trailer stripping, and plugin
   header-map case folding (Edge #6932).
4. **`src/plugins/otel_tracing.rs`: no change to what Alloy reads.** Span
   kinds, the attempt CLIENT span shape, `gateway.*` attribute names,
   `parse_traceparent`, and `trace_context_trust` are unchanged; the backend
   still receives the attempt CLIENT span as its parent and the client the
   SERVER span. New: a single SERVER span owner when `workload_metrics`
   tracing also runs (Edge #6836; Alloy's export never adds it); `tracestate`
   validated against the W3C grammar with an 8 KiB cap, an invalid value
   dropped while `traceparent` is still honoured (moot under the exported
   `untrusted`); `traceparent` also echoed on a successful WebSocket upgrade
   or extended CONNECT response; and new `compression` and `allow_plaintext`
   keys. An `http://` exporter endpoint to a host that is not a loopback IP
   literal is dropped ("Optional plugin omitted") unless `allow_plaintext:
   true` (Edge #6659), which v0.9.17's `ALLOWED_CONFIG_KEYS` refuses, so
   manifest validation now refuses such a `gateway.otel_endpoint` (item 6).
5. **`src/plugins/correlation_id.rs`: grammar unchanged.** The request-id
   grammar and 256-byte limit are unchanged. The new `inbound_policy`
   defaults to `preserve`, so the exported `header_name: x-request-id` with
   `echo_downstream` behaves as before; `header_name` now also refuses
   `x-real-ip` and folded gateway-assertion names (Edge #6876).
6. **`src/config/types.rs` and allowed keys.** Every field the export writes
   is still accepted with the same meaning, and the `Proxy`, `Upstream`,
   `PluginConfig` and `GatewayConfig` field sets are unchanged. New admission
   rules (key-auth key length, consumer credential uniqueness, proxy-scoped
   `openapi_validator`, `expected_proxy_ids` on admin plugin-config PUT and
   DELETE, Edge #6744) do not affect the export or CI: CI only GETs
   `/plugins/config`, and Alloy only calls `POST /api-specs`. The only export
   consequence is the `otel_tracing` endpoint refusal under item 4: an
   `http://` `gateway.otel_endpoint` must name a loopback IP literal
   (`127.0.0.0/8` or `[::1]`; `localhost` is refused, as in Edge), and
   `https://` works on both supported releases. The
   `contracts/fixtures/manifests/orders-api.toml` fixture and its
   `.edge.yaml` snapshot moved to `https://otel-collector:4318`.
7. **Plugin ordering and rejection phases.** All 17
   `catalog::EDGE_PRE_UPSTREAM_PHASES` are still emitted. New
   `query_trigger_admission` (HTTP 400) refuses an unencoded `;` on a matched
   chain with a query-reading execution trigger before plugin hooks; it is
   added to `catalog::EDGE_PRE_UPSTREAM_PHASES`. New `gateway_closed_h3_upload`
   (HTTP 503) is deliberately not mapped: it does not say whether an upstream
   attempt began. The new client-abort phases in
   `src/proxy/client_abort_scope.rs` (Edge #6780, #6781),
   `client_disconnect_before_response` (499),
   `protocol_error_before_response` (400), and
   `gateway_close_client_trust_withdrawn`,
   `gateway_close_authorization_lifetime`, `gateway_close_shutdown` and
   `connection_closed_before_response` (444), can fire while Edge awaits
   backend response headers, so they are deliberately not pre-upstream; rule
   `alloy.r001` ignores unknown phases. `route_not_found` now also appears in
   global `stdout_logging` transaction summaries (Edge #6863).
8. **Reserved `x-consumer-*` handling and new identity headers.**
   `is_consumer_assertion_header` is unchanged. New gateway-owned
   `x-ferrum-peer-spiffe-id` goes to the backend only with
   `spiffe_identity.forward_identity=true`, and client copies are stripped.
   Alloy does not treat it as consumer identity (pairing test) and reserves
   it from request-ID configuration (`RESERVED_ID_HEADERS`).
   `x-ferrum-source-principal`, `x-ferrum-source-namespace`,
   `x-ferrum-source-service-account` and `x-ferrum-request-principal` go only
   on mesh ext-authz check requests, never to the backend; Alloy does not
   consume them.
9. **Previously unavailable entries.** v0.9.19 produces no entry marked
   UNAVAILABLE.

**v0.9.15 static re-audit (2026-10-08).** Compared the published tags
`v0.9.14..v0.9.15` after checking the intervening `v0.9.13..v0.9.14` step
in [Historical re-audits](#historical-re-audits). Edge references are from the named tag. This is source evidence, not
execution of Alloy's new head.

1. **Changed files.** The checklist's five core files change in
   `src/config/types.rs`, `src/plugins/otel_tracing.rs`, and
   `src/proxy/headers.rs`; `src/retry.rs` and
   `src/plugins/correlation_id.rs` are unchanged. The change in `config/types.rs`
   adds helper methods for composition validation and proxy associations, not
   fields to Edge export. Re-read changed entries and all broader plugin,
   admission, and header behavior under items 3 to 9.
2. **`src/retry.rs`: no vocabulary change.** The eight `X-Gateway-Error`
   tokens and their mappings are unchanged. The `contracts-edge-0.9.15`
   gateway-errors vocabulary confirms the same eight tokens and records that
   `route_protocol_admission` maps to no token. Alloy's edge contract,
   diagnostics catalog, and `alloy.r007` remain paired; no new
   `does_not_prove` claim is needed. Version-neutral meanings remain unchanged.
   The PIN and all 16 selected files match the canonical tag; the two gateway
   vocabularies were copied byte-for-byte and their hashes recalculated.
3. **`src/proxy/headers.rs`: gateway-owned headers and overwrites.** Edge now
   treats exact `X-Authenticated-Identity` as a gateway assertion in addition
   to the `x-consumer-*` namespace, with case-insensitive and underscore-folded
   matching. It also confines client `Connection` nominations at ingress so
   nominations cannot remove later gateway assertions or plugin headers; the
   backend boundary still strips nominated hop-by-hop fields. The set of
   gateway request headers overwritten from forwarding metadata is unchanged.
   Alloy does not read `X-Authenticated-Identity` as a Consumer identity and
   reserves the name from request-ID configuration. (Since
   GHSA-hh7p-48xw-gwqg, the Edge policy (feature `edge`) hands it to handlers
   as `GatewayContext.authenticated_identity` from a verified gateway with
   `accept_consumer_identity` on, and removes it from every other request it
   processes; see §2.)
4. **`src/plugins/otel_tracing.rs`: no telemetry contract change.** The new
   Lightstep secret-reference validation and resolution do not change span
   kinds, `gateway.*` attributes, `traceparent` parsing, or timing fields.
5. **`src/plugins/correlation_id.rs`: unchanged.** The accepted request-ID
   grammar and exported correlation configuration are unchanged.
6. **`src/config/types.rs` and allowed keys.** Edge export fields and the
   `otel_tracing` allowed configuration keys are unchanged; the config changes
   add internal helper methods only.
7. **Plugin ordering and rejection phases.** Edge #6090 adds
   `route_protocol_admission` before plugins and upstream dispatch when the
   selected protocol cannot run the route's auth/admission policy. It belongs
   in `catalog::EDGE_PRE_UPSTREAM_PHASES`; Alloy now records it as likely
   admission evidence with regression coverage. No `X-Gateway-Error` token is
   assigned to this phase.
8. **Reserved `x-consumer-*` handling and external identity.** The entire
   `x-consumer-*` namespace remains gateway-owned. Edge #6088 adds
   `X-Authenticated-Identity` for external auth without a mapped Consumer; it
   is not emitted with `X-Consumer-Username` and is not proof of a mapped
   Consumer. No Alloy probe or diagnosis rule reads it, and it never fills
   `consumer_username` (current handoff: §2). The telemetry layer
   rejects it as a request-ID header so it cannot be repurposed as correlation
   data.
9. **Previously unavailable entries.** No new Alloy-consumed header,
   diagnostic endpoint, span attribute, timing field, or evidence authority
   appeared. The new Edge identity header remains outside Alloy's trusted
   consumer identity contract.

**v0.9.14 static re-audit (2026-10-08).** Compared the published tags
`v0.9.13..v0.9.14` after checking the intervening `v0.9.12..v0.9.13` step
below. Edge references are from the named tag. This is source evidence, not
execution of Alloy's new head.

1. **Changed files.** The checklist's five core files change only in
   `src/plugins/otel_tracing.rs` (+5), `src/plugins/correlation_id.rs` (+4),
   and `src/retry.rs` (+64/-4). The broader plugin changes in `src/plugins/mod.rs`
   are reviewed under items 7 and 8. `src/config/types.rs`,
   `src/proxy/headers.rs`, and `docs/plugin_execution_order.md` are byte-identical.
2. **`src/retry.rs`: no vocabulary change.** Edge #6028/#6042 classify typed
   backend HTTP/2 resets and buffered read errors more accurately, including
   `ProtocolError` for backend resets with a reason other than `NO_ERROR`.
   `HTTP_OBSERVABILITY_ERROR_CLASSES` remains the same eight tokens; the
   `contracts-edge-0.9.14` gateway-errors vocabulary confirms no `ErrorClass`
   value or token was added. `contract::GATEWAY_ERROR_TOKENS`,
   `catalog::EDGE_GATEWAY_ERROR_TOKENS`, and rule `alloy.r007` remain paired;
   no new `does_not_prove` claim is required. Existing explanations remain
   version-neutral. The PIN and all 16 adopted files were already updated in
   this PR and match the canonical `contracts-edge-0.9.14` tag.
3. **`src/proxy/headers.rs`: unchanged.** Backend-response stripping and
   Edge-owned request-header overwrites are unchanged.
4. **`src/plugins/otel_tracing.rs`: declarations only.** The change declares
   `traceparent` and `tracestate` among request headers the plugin may modify;
   span kinds, attributes, meanings, trace-context parsing, and timing
   boundaries are unchanged. No timing field was added.
5. **`src/plugins/correlation_id.rs`: declarations only.** The change reports
   the configured request-id header as mutable. Its accepted grammar and
   exported configuration are unchanged.
6. **`src/config/types.rs` and allowed keys: unchanged.** Edge export's fields,
   bounds, and `otel_tracing` allowed configuration keys did not change.
7. **Plugin ordering and rejection phases.** `docs/plugin_execution_order.md`
   is unchanged. No `rejection_phase` value was added in v0.9.14, and no new
   phase belongs in `catalog::EDGE_PRE_UPSTREAM_PHASES`.
8. **Reserved `x-consumer-*` names.** The namespace stripping behavior is
   unchanged. The `src/plugins/mod.rs` changes make built-in plugin trust depend
   on concrete registered types, but do not change which consumer assertion
   headers Edge strips.
9. **Previously unavailable entries.** No new Alloy-consumed header,
   diagnostic endpoint, span attribute, timing field, or evidence authority
   appeared. The HTTP/2 classification changes do not add an exported contract.

**v0.9.13 static re-audit (2026-10-08).** Compared the published tags
`v0.9.12..v0.9.13`; this records the intervening step omitted from the v0.9.13
adoption. Edge references are from the named tag. This is source evidence, not
execution of Alloy's new head.

1. **Changed files.** Among the checklist surfaces, `src/plugins/mod.rs`
   (+60/-3), `src/plugins/mesh_route_dispatch.rs` (+166/-2),
   `src/plugins/otel_tracing.rs` (+5), and `src/plugins/correlation_id.rs`
   (+4) change. `src/retry.rs`, `src/config/types.rs`,
   `src/proxy/headers.rs`, and `docs/plugin_execution_order.md` are unchanged.
2. **`src/retry.rs`: unchanged vocabulary.** The eight `X-Gateway-Error`
   tokens and class mapping are unchanged. No token was added, so the Alloy
   constants, `alloy.r007` explanations and `does_not_prove` limits remain
   paired with the pinned vocabulary.
3. **`src/proxy/headers.rs`: unchanged.** Backend-response stripping and
   gateway-owned request-header overwrites are unchanged.
4. **`src/plugins/otel_tracing.rs`: declarations only.** `traceparent` and
   `tracestate` are declared as mutable request headers; span kinds, attributes,
   trace-context parsing, and timing boundaries are unchanged.
5. **`src/plugins/correlation_id.rs`: declarations only.** The configured
   request-id header is declared mutable; its accepted grammar and exported
   configuration are unchanged.
6. **`src/config/types.rs` and allowed keys: unchanged.** No generated Edge
   configuration field or `otel_tracing` allowed key changed.
7. **Plugin ordering and rejection phases.** Plugin execution order is
   unchanged. Edge #6024 introduces `route_request_timeout_early_upload`, a
   request deadline rejection before an upstream attempt. Alloy's R001 rule
   already treats catalogued pre-upstream phases as gateway admission evidence;
   `catalog::EDGE_PRE_UPSTREAM_PHASES` now includes this value, with a regression
   check that it produces the pre-upstream finding.
8. **Reserved `x-consumer-*` names.** The gateway-owned namespace behavior is
   unchanged. The new early route-total preview operates on request inputs and
   does not alter reserved-header stripping.
9. **Previously unavailable entries.** The early upload deadline adds the
   rejection phase above, but no new header, telemetry attribute, diagnostic
   endpoint, or authority. Other Alloy-consumed unavailable entries remain
   unavailable.

**v0.9.12 static re-audit (2026-10-05).** Compared the actual published
`v0.9.11..v0.9.12` source archives and the [immutable release diff](https://github.com/ferrum-edge/ferrum-edge/compare/c764084b3b51c3f7ffde268c039688d35e49c553...0d917701b63ef38210c49df830f48cf0457cbc7d).
This is source and byte-integrity evidence, not execution of Alloy's new head.

1. **Changed files.** Edge #6012 adds the opt-in admin `deployment-v1` snapshot,
   dependency-fenced partial mutations and explicit durable/live/recovery
   acknowledgements. Admin handlers, database stores and OpenAPI documentation
   change; Alloy's data-plane, telemetry and file-mode config sources do not.
2. **`src/retry.rs`.** Byte-identical to v0.9.11. Re-read all eight coarse tokens,
   class mapping and rejection tokens. Canonical gateway-errors changes only
   release/source provenance. `GATEWAY_ERROR_TOKENS`, the complete catalog and
   `PINNED_GATEWAY_ERROR_MEANINGS` remain paired; version-neutral explanations
   and every `does_not_prove` limit stay unchanged.
3. **`src/proxy/headers.rs`.** Byte-identical. Rechecked the reserved assertion
   namespace and the three gateway-owned diagnostic response headers. Backend
   copies remain stripped; transport identity remains Alloy's trust authority.
4. **`src/plugins/otel_tracing.rs` and `attempt_spans.rs`.** Both byte-identical.
   SERVER/CLIENT parentage, client echo, attributes, allowed keys and body/attempt
   completion boundaries are unchanged. No timing or backoff measurement is added.
5. **`src/plugins/correlation_id.rs`.** Byte-identical. Request-id grammar and
   exported `x-request-id` configuration are unchanged.
6. **`src/config/types.rs` and health probes.** Byte-identical. Existing resource
   fields, ID/path bounds, backend TLS and active-health settings remain. Alloy
   emits no new field; YAML payloads are unchanged outside release/source comments.
7. **Plugin ordering and MCP.** `src/plugins/mod.rs`,
   `docs/plugin_execution_order.md`, the API-spec extractor and MCP bridge are
   byte-identical. `docs/api_specs.md` only adds the deployment-recovery section;
   the exported `x-ferrum-mcp` shape and rejection-phase catalog are unchanged.
8. **Gateway vocabulary and G01.** Reviewed every canonical header's meaning and
   availability. Only admin ETag/If-Match descriptions gain the deployment profile;
   the three released gateway diagnostic headers and reference grammar are unchanged.
   `src/diagnostic_ref.rs` is byte-identical; its canonical schema changes only
   `x-contract` provenance, and all ten lookup fixtures are byte-identical.
9. **Previously unavailable items and authority.** No new Alloy-consumed route,
   attempt or diagnostics-request header, signed context, reference on a span,
   retry-backoff duration or schema URL appears. Alloy does not call
   `GET /deployment-snapshot` or its conditional mutation routes, retain their
   secret-complete evidence, or vendor their schemas/fixtures. G01 lookup,
   namespace authorization, secret privacy and confirmation limits remain intact.

All 16 adopted files were downloaded from the immutable canonical commit;
their Git blob IDs match its complete published tree and SHA-256 values are
recorded in PIN. The report schema and all 12 diagnostic fixtures are unchanged;
the report's `coordinated_release.contracts_tag` still records the original
`contracts-edge-0.9.11` freeze at owner 81cbb, separately from this adoption pin.
The [v0.9.12 canonical release](https://github.com/ferrum-edge/ferrum-contracts/releases/tag/contracts-edge-0.9.12)
was published at 13:58:38 UTC on 2026-10-05 after its sole main PUSH
[Validate contracts run 37320780987](https://github.com/ferrum-edge/ferrum-contracts/actions/runs/37320780987)
succeeded; that repository has no release workflow. Tagged pending-publication
wording remains immutable historical text. Root's upstream Edge distribution
verification is recorded in [compatibility.md](compatibility.md); neither upstream
qualification nor the old bot head's passing Edge jobs qualifies this new Alloy head.

**v0.9.11 static re-audit (2026-10-04, historical).** Compared the actual published tags
`v0.9.10..v0.9.11`, with v0.9.11 resolved to the full source SHA above. This is
source evidence; the new Alloy pairing still requires hosted CI on its exact commit.

1. **Changed files.** The release changes transport/auth-lifetime internals, TLS
   source admission and admin backup/verification/egress APIs. Existing Alloy
   generated fields, MCP extension keys, gateway assertions and telemetry names
   remain present. No new contract is assumed by Alloy.
2. **`src/retry.rs`.** The eight gateway tokens, their meanings and class-to-token
   table are unchanged. New internal hyper classification and authorization-expiry
   handling add no vocabulary value. Canonical gateway-errors changes only release
   provenance; local tokens and version-neutral diagnostic explanations remain paired.
3. **`src/proxy/headers.rs`.** Changes reserve map capacity and compare unchanged
   repeated values before parsing names. Gateway-owned request/response strip sets,
   including `x-consumer-*` and diagnostic headers, retain their contracts.
4. **`src/plugins/otel_tracing.rs` and `attempt_spans.rs`.** Exporter atomic calls
   change from `fetch_update` to `try_update`; attributes, allowed config keys and
   boundaries are unchanged. Attempt-span source is byte-identical. No timing field
   or backoff measurement is added; unknown remains unknown.
5. **`src/plugins/correlation_id.rs`.** Byte-identical; request-id grammar and the
   exported `x-request-id` configuration are unchanged.
6. **`src/config/types.rs`.** Existing resource fields/ID bounds remain. TLS admission
   now rejects explicit source selectors inconsistent with cert/key/CA material kind
   (Edge #5959). Alloy's fixtures use ordinary file paths, not conflicting selectors;
   no generated field or fixture payload changes. Full real-validator CI stays required.
7. **Plugin ordering and MCP.** `docs/plugin_execution_order.md`, the API-spec
   documentation, `src/admin/api_specs/extractor.rs` and `mcp_openapi_bridge.rs`
   are byte-identical. Plugin trait changes are lint annotations; rejection phases
   and the exported MCP shape are unchanged. Agent-tool admission CI is retained.
8. **Reserved headers and G01.** Reserved namespace handling and reference grammar
   remain. `src/diagnostic_ref.rs`, the diagnostic-ref schema and all ten lookup
   fixtures are byte-identical. The canonical header vocabulary adds admin-only
   ETag/If-Match entries, not a new Alloy diagnostic or identity header.
9. **Previously unavailable items.** No route/attempt/diagnostic-request header,
   signed context, diagnostic reference on a span, retry-backoff measurement or
   schema URL is introduced. New admin snapshot/verification/egress surfaces are
   outside Alloy's explicit G01 lookup and grant no new confirmation authority.

At that time, canonical gateway vocabularies were copied from `contracts-edge-0.9.15`, never
edited locally. The report's `x-contract` records EXISTING/implemented at owner
81cbb with unreleased availability (freeze-time metadata; Alloy has since been
released as `v0.1.0`); every historical PROPOSED description outside
`$id`/`x-contract` remains exactly paired. Tagged pending-publication text is the
source's pre-publication record, superseded by the actual GitHub release.

**v0.9.10 re-audit (2026-10-01).** The checklist in [compatibility.md](compatibility.md#re-audit-checklist), run against `v0.9.9..v0.9.10`. The only source changes are Edge #5954 in MCP prompt-shield and MCP gateway handling. Edge references are `v0.9.10` file:line unless marked.

1. **Changed files.** `src/plugins/otel_tracing.rs`, `src/plugins/correlation_id.rs`, `src/config/types.rs`, `src/proxy/headers.rs`, `src/retry.rs`, `src/plugins/mod.rs`, and the configuration/export and plugin-ordering sources named by the checklist are unchanged. The #5954 changes are in `src/plugins/ai_prompt_shield.rs`, `src/plugins/mcp_gateway.rs`, and `src/plugins/utils/mcp_jsonrpc.rs`; they refuse non-UTF-8 charsets and fail closed when MCP JSON-RPC bodies cannot be safely inspected. Alloy's consumed header, identity, request-id, tracing, telemetry, error-token, generated configuration, and exported `x-ferrum-mcp` extension-shape contracts are unaffected; Edge applies stricter runtime checks to MCP requests.
2. **`src/retry.rs`: no vocabulary change.** The `X-Gateway-Error` tokens and class mapping are unchanged. v0.9.10 adds no tokens, so `contract::GATEWAY_ERROR_TOKENS`, `catalog::EDGE_GATEWAY_ERROR_TOKENS`, and rule `alloy.r007` need no change. The vendored gateway vocabularies are byte-identical in the adopted `contracts-edge-0.9.9-r2` pin; no vocabulary semantics changed.
3. **`src/proxy/headers.rs`: unchanged.** Backend response stripping and gateway-owned request-header handling are unchanged.
4. **`src/plugins/otel_tracing.rs`: unchanged.** Span kinds, `gateway.*` attributes, `traceparent` parsing, and tracing configuration are unchanged; no timing field was added.
5. **`src/plugins/correlation_id.rs`: unchanged.** The accepted request-id grammar and configuration are unchanged.
6. **`src/config/types.rs` and `otel_tracing` allowed keys: unchanged.** The new MCP request checks add no exported configuration field.
7. **Plugin execution ordering and rejection phases: unchanged.** No `rejection_phase` value or Alloy catalog entry changed.
8. **Reserved `x-consumer-*` handling: unchanged.** The gateway-owned request namespace behavior is unchanged.
9. **Previously unavailable entries: unchanged.** The MCP hardening adds no header, telemetry attribute, endpoint consumed by Alloy, or other Alloy-consumed contract.

The preceding **v0.9.9 re-audit (2026-10-01)** compared `v0.9.8..v0.9.9`; its historical results follow. References in that entry describe the release behavior at that time, not current support status. The contract descriptions in §1–§9 retain their historical source offsets; the current v0.9.12 comparison above rechecks the surfaces Alloy consumes. Older release comparisons explain compatibility with earlier telemetry or behavior.

1. **Changed files.** All five listed files changed: `src/config/types.rs` (+293), `src/proxy/headers.rs` (+107), `src/plugins/otel_tracing.rs` (+48, plus the new `src/plugins/otel_tracing/attempt_spans.rs`), `src/plugins/correlation_id.rs` (+11), and `src/retry.rs` (+1/-1). Every entry backed by them was re-read (items 2 to 6).
2. **`src/retry.rs`: no vocabulary change.** The only change makes `rustls_error_from_chain` `pub(crate)` (`:1002`). The eight `X-Gateway-Error` tokens (`:212-223`, `HTTP_OBSERVABILITY_ERROR_CLASSES` `:235-244`) and the class mapping (`x_gateway_error_token_for_class`, `:310`) are unchanged. The contracts pin moved to `contracts-edge-0.9.9`. Its `gateway-errors.json` changes only provenance and drops the main-branch note, with identical token meanings, so `catalog::EDGE_GATEWAY_ERROR_TOKENS` and `PINNED_GATEWAY_ERROR_MEANINGS` stand. Its `gateway-headers.json` lists `X-Ferrum-Diagnostic-Ref` as a released gateway diagnostic header, which Alloy mirrors as `contract::DIAGNOSTIC_REF` (item 9). The diagnostic-report schema and Finding fixtures are byte-identical.
3. **`src/proxy/headers.rs`.**
   - `X-Ferrum-Diagnostic-Ref` joins `GATEWAY_OWNED_DIAGNOSTIC_RESPONSE_HEADERS` (`:842-856`), so a backend copy is stripped at every backend response boundary, as `X-Gateway-Error` already is (§3).
   - The whole `x-consumer-*` request namespace is gateway-owned (Edge #5880). Matching is ASCII case-insensitive and treats `_` as `-` (`is_consumer_assertion_header`, `:129-143`). Client copies are dropped at ingress, before any plugin (`src/plugins/mod.rs:6553-6556`, `:6600-6609`), and from the raw merge base (`strip_reserved_gateway_assertion_headers`, `:618-628`). This closes the §1 `x-consumer-*` gap and §9 item 2 for v0.9.9 only; v0.9.8 still strips just the two names. Alloy needs no change: it trusts only `x-consumer-username` and `x-consumer-custom-id`, only from a verified identity, and no Alloy test assumed other names were stripped.
   - The request headers Edge overwrites (forwarding headers, `X-Forwarded-For`) are unchanged.
4. **`src/plugins/otel_tracing.rs` and `attempt_spans.rs`.**
   - Span kinds: with an exporting instance and a sampled request, every backend attempt on an instrumented dispatch path exports one CLIENT span, a child of the Edge SERVER span (Edge #5864, #5867, #5875). Those paths are the HTTP/1.1 and HTTP/2 backend loop, the native gRPC loop, the HTTP/3 paths and bridges, and WebSocket upgrades. The backend receives that span as its `traceparent` parent (`BackendAttemptTrace::begin`, `attempt_spans.rs:252-300`), so the service's SERVER span nests under the attempt. Uninstrumented paths keep the SERVER span's `traceparent` and export no attempt span.
   - The `traceparent` echoed to the client still names the SERVER span (`after_proxy`, `otel_tracing.rs:1043-1050`).
   - A request dropped mid-attempt exports the attempt in flight with `error.type = cancelled` once the backend had it (`attempt_spans.rs:404-411`), so a client disconnect alone does not leave a service span under an unexported parent. An attempt span can still go missing: Edge drops it, with a rate-limited warning, when its export buffer is full (`export_with`, `attempt_spans.rs:88-112`), and an export lost on the way to the collector has the same effect. A service span under a missing attempt span is not linked to the gateway request; rule `alloy.r004` lists the unexported attempt span as a possible explanation.
   - `traceparent` parsing (`parse_traceparent`, `:710`; v0.9.8 `:675`), the SERVER span's `gateway.*` attributes (`:2466-2467` onward), the resource attributes (`:2688`), and `ALLOWED_CONFIG_KEYS` (`:78`) are unchanged.
   - Alloy imports each attempt as an `edge.backend.attempt` event that carries its span link and attempt number, and links a service span to the gateway request through at most one attempt (§4). It also interprets the attempt span's duration (`edge.backend.attempt.duration`) and the five connection attributes (`attempt_spans.rs:712-731`), each scoped to its attempt, as defined in `measurement-semantics.md` and the catalog. Rule `alloy.r003` compares each attempt with the service request under it. The `edge-e2e` job saw this shape on v0.9.9 (run 36829511173: Alloy SERVER span → Edge CLIENT span with `gateway.backend.attempt=1` → Edge SERVER span, and one attempt span for each of the two retry attempts).
5. **`src/plugins/correlation_id.rs`: request-id grammar unchanged.** `is_valid_correlation_id` (`:218-223`) and the 256-byte limit (`:268`) are the same, so `ferrum-alloy-telemetry`'s mirror stands. New: `header_name` may not name an `x-consumer-*` header (`:175-180`). Export configures `x-request-id`.
6. **`src/config/types.rs`.**
   - `Proxy` (`:2776`; v0.9.8 `:2646`) gains `allow_path_parameters` (`:2850`, default `false`) and `websocket_permessage_deflate` (`:3189`, default `strip`).
   - `Upstream` (`:1910`), `PluginConfig` (`:3247`), `GatewayConfig` (`:3398`), and `RetryConfig` (`:2398`) gain no fields.
   - Admission refuses a literal `listen_path` that contains `;` unless the proxy opts in (`listen_path_requires_path_parameters`, `:3928`; checked at `:4316` and `:8268`). It also refuses empty segments and dot segments with a `;` parameter (`src/policy_path.rs` rules 5, 9, and 10; GHSA-fcqw-793q-wg5x, GHSA-5mrg-vq2h-6j3w).
   - **Decision:** `edge export` emits neither new field. Both defaults are what an Alloy service wants: `;` path parameters stay refused before routing, and WebSocket compression stays stripped. Both supported releases accept the generated fields, and unsupported v0.9.8's `deny_unknown_fields` would reject either new field. Instead, manifest validation now refuses `;`, `%`, `\`, and `.`/`..` segments in `api.public_path`, so export cannot produce a `listen_path` that a supported release refuses. The same check applies to `api.service_base_path` and `health.path`, where it is stricter than Edge requires. The `edge-config` job validates the generated fixture on both supported releases.
7. **`rejection_phase`.** `docs/plugin_execution_order.md` names the same phases, so `catalog::EDGE_PRE_UPSTREAM_PHASES` is unchanged. v0.9.9's diagnostic-reference labels (`src/diagnostic_ref.rs:200-255`) add three phases, none a pre-upstream transaction-log value Alloy reads:
   - `h1_framing_unverified` (`src/proxy/mod.rs:32110`) and `client_trust_withdrawn` (`:32182`) are recorded only in the diagnostic reference;
   - `websocket_permessage_deflate` (`:16275`) refuses a backend's answer after the attempt.
8. **`src/plugins/mod.rs` reserved names.** The whole `x-consumer-*` namespace in v0.9.9 (item 3); `x-geo-country` and `x-path-param-*` are unchanged (`:6553-6556`).
9. **UNAVAILABLE entries.**
   - Now produced by v0.9.9: the diagnostic reference (§3, §6) and per-attempt CLIENT spans with pool connection timings (§4). Alloy relies on neither for a timing or a confidence: it records a reference a client observed but does not resolve it (the reference is off by default), and attempt spans are used only for linkage.
   - Still unavailable: a route id header, an attempt header to the backend, a diagnostics-request header, a signed gateway context, and `schema_url` (no matches in `src/` at v0.9.9).

The remaining EXISTING entries in `src/proxy/mod.rs`, `src/plugins/mod.rs`, `src/health_check.rs`, and `src/admin/mod.rs` were spot-checked at v0.9.9: the functions and strings they cite are present. The e2e and `edge-config` jobs cover them on both releases.
