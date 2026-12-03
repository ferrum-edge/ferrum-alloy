# Changelog

## [Unreleased]

- The Edge rule parity check (`ci/edge_parity.py`) accepts Edge `main`'s
  forwarded-client rule (ferrum-edge/ferrum-edge#7547, listed for Edge
  v1.0.0): when Edge resolves its direct peer as the client (an all-trusted
  chain, a malformed entry at the deciding boundary, or a non-UTF-8 field
  line there), it forwards only that peer instead of appending it to the
  inbound chain. `forwarded-for.json` records that chain for Edge `main` and
  v1.0.0 on, and the chain v0.9.21 and v0.9.20 forward in each case's
  `edge_0_9` object, which `--release` selects; Alloy resolves the same
  client from both, so `GatewayContext::client_address` is unchanged. The
  recorded non-UTF-8 divergence is now limited to Edge 0.9: Edge `main`
  forwards only its peer there, and Alloy agrees. Refs #355.

- **Security:** `curve25519-dalek` (via `jsonwebtoken`'s `ed25519-dalek`) is
  bumped from 5.0.0 to 5.1.0 in `Cargo.lock` for RUSTSEC-2026-0620 (the
  AVX-512 backend could produce incorrect scalar multiplication results on
  attacker-chosen points). Alloy does not select the AVX-512 backend; the
  bump clears the advisory for builds that enable it.

- On Unix, warn (at `AlloyApp` startup, on `ferrum-alloy check`, on
  `diagnose --token-file`, and on TLS reloads that swap in a new key) when a
  secret file or TLS private key is writable by its group or everyone, or owned
  by a user other than the effective user and root. Computed from the opened
  file handle for read secrets (metadata-only on Unix for offline `check` TLS
  keys; skipped off Unix), with control-character escaping and path-reflected
  secret redaction. New public API: `files::read_secret_file_bounded`,
  `files::SecretFile`, `files::secret_file_permission_warning`,
  `ConfigSources::warnings`.
- Support TLS termination and hot reloading on the management listener
  (`management.tls`, feature `tls`, with reload metrics labelled
  `listener="management"`), and allow diagnostic retrieval off loopback on
  Alloy-served management listeners (`AlloyParts::serve` / `serve_on`) only
  when both `management.token` and loaded `management.tls` are present (ADR
  0008). `AlloyParts::check_management_listener` continues to treat custom
  management listeners as plain TCP, refuses off-loopback diagnostic retrieval,
  and warns when a non-loopback custom listener is checked without Alloy TLS.
- Pin Ferrum Edge v0.9.21 at `f9915358c8032214f4034a17c28cdf72d14006c3`
  (Cosign-verified multi-arch index), with v0.9.20 as the previous supported
  release; v0.9.19 leaves the window. Adopt `contracts-edge-0.9.21` at
  `92d8da5be93ea1ece9f47729b1f7aa10ae8a7c3f` (SSH-signed tag object
  `3e7e10ef6d4aefa9874319326943ec2186b29981`) for the same 28 files. No
  `X-Gateway-Error` token, token meaning or header entry changed, so Alloy's
  token lists, catalog explanations and `alloy.r007` are unchanged; the
  canonical `orders-api.json` service-manifest fixture now uses an
  `https://` OTLP endpoint, which Alloy accepts. Rule `alloy.r001` now treats
  Edge v0.9.21's `grpc_post_required` and `request_body_refused_before_*`
  transaction-log phases as pre-upstream, and `openapi export` refuses a
  document whose Path Item declares the OpenAPI 3.2 `query` or
  `additionalOperations` fields, which Edge v0.9.21 refuses for the whole
  document. The item-by-item `v0.9.20..v0.9.21` source re-audit is recorded in
  `docs/edge-contract-inventory.md`.
- **Security:** `url` is bumped from 2.5.8 to 2.5.9 in `Cargo.lock` (with
  its `form_urlencoded` dependency bumped from 1.2.2 to 1.2.3 in `Cargo.lock`
  and `fuzz/Cargo.lock`) for RUSTSEC-2026-0592 (`Url::origin()` recursed on
  nested `blob:` URLs without a depth limit and could overflow the stack).
  `cargo deny check` passes again.

## [0.1.0] - 2026-11-21

First release, distributed from Git only as the tag `v0.1.0` (nothing is
published to a registry; see [docs/release.md](docs/release.md)). Release
notes: [docs/releases/v0.1.0.md](docs/releases/v0.1.0.md).

- The generated starter keeps the items it creates in memory (at most 1000,
  then `507` Problem Details; names are at most 100 bytes), so `GET /items/{id}`, and with
  `--with openapi` the read-only `get_item` agent tool, returns an item the
  sample created (#323). The OpenAPI starter documents the `200` response,
  the generated README shows a successful call and the `404` for an unknown
  id, directly and through Edge (including how to publish the document with
  `POST /api-specs`), and a generated test fetches a created item.
- **Breaking (#319):** manifest validation holds `gateway.otel_endpoint` to
  Ferrum Edge main's OTLP endpoint rules (`validate_endpoint_for_provider`
  without `allow_plaintext`), so Alloy no longer exports an endpoint for
  which Edge omits `otel_tracing`, and with it the strip of caller trace
  context. The endpoint must parse as an `http(s)` URL with a host, a valid
  non-zero port, and no user information, and must not contain control or
  whitespace characters or a backslash, which Alloy refuses beyond Edge's
  rules: in the authority or path the URL parser reads a backslash as `/`,
  so the spelling and the parsed URL would disagree, and Alloy refuses it in
  a query or fragment too, where Edge would keep it literally. An `http://` endpoint must spell its host as
  Edge's canonical loopback literal, `127.d.d.d` or `[::1]`: expanded or
  shortened forms (`[0:0:0:0:0:0:0:1]`, `127.1`), trailing bytes after `]`,
  and non-numeric or out-of-range ports are refused. The authority now ends
  at `?` or `#` as well as `/`, so `http://127.0.0.1#frag` and an `@` in a
  query are accepted, as in Edge. `api.service_base_path` is bounded by
  the `backend_path` the export writes (without its trailing `/`), so a
  2049-byte value is accepted, as in Edge and the ferrum-contracts schema.
  The service-manifest fixtures of the pinned `contracts-edge-0.9.20` are
  vendored and checked against `ServiceManifest::validate`;
  `valid/orders-api.json` is recorded as refused for its cleartext
  `otel_endpoint` until ferrum-contracts#82 corrects it.
- The Prometheus latency histograms render every series from one read of
  its buckets (#316). The count is the total of the buckets, with a new
  bucket for observations past the last finite bound, so in one exposition
  the cumulative buckets never decrease and `+Inf` always equals `_count`,
  even while requests are being recorded. Recording no longer updates a
  separate count.
- **Security (GHSA-h75r-8j4h-fxcx), breaking:** `AlloyConfig::check` refuses
  `edge.accept_consumer_identity = true` and a non-empty
  `edge.trusted_proxies` without the `edge` feature, in every `edge.mode`,
  `standalone` included. Without the feature no Edge policy layer is
  installed, so these settings were silently ignored. `AlloyApp` startup
  checks against the features it was compiled with, and `ferrum-alloy check`
  against its `--features` list (every feature when omitted), so pass the
  deployed application's list. `ferrum-alloy check` also reports
  `edge-integration` as enabled for a non-empty `edge.trusted_proxies`.
- `ferrum-alloy check` and `AlloyConfig::check` refuse every
  `cors.allowed_origins`, `cors.allowed_methods`, and `cors.allowed_headers`
  entry that startup cannot parse as a header value, method, or header name
  (#321), and `cors.allowed_methods = ["*"]` or `cors.allowed_headers =
  ["*"]` together with `cors.allow_credentials`, which `tower-http` refuses
  by panicking while the router is built. Startup applies the same rules, so it
  also refuses a malformed origin listed next to `*` instead of hiding it
  behind the wildcard. Diagnostics name entries by index and no longer quote
  them.
- **Breaking (#315):** the `x-ferrum-mcp` endpoint checks in `openapi
  export` use a port of Edge's request-path canonicalizer
  (`canonicalize_policy_path`), so Alloy no longer accepts a document Edge
  refuses. Operation paths decode every `pchar` escape as Edge does, not
  only unreserved ones (`/m%40p` is `/m@p`, `/a%3Bb` is `/a;b`); each
  literal run is decoded on its own, so one run Edge cannot decode (an
  encoded separator, a literal backslash) no longer turns the whole path
  into a raw comparison, and such a run applies the `%`-suffix rule as in
  Edge. `/mcp%3B` is now accepted next to an endpoint at `/mcp`, as Edge
  accepts it. An `x-ferrum-mcp.endpoint.path` that is not absolute or not
  already a canonical request path (a percent-escape, an empty or
  parameter-only segment, a dot segment with or without `;`, a backslash)
  is refused, as Edge's `mcp_gateway` refuses it.
- A weekly, non-required **Edge main drift** workflow
  (`.github/workflows/edge-main-drift.yml`) runs the steps of CI's "Generated
  Edge configuration validates" job against unreleased Ferrum Edge `main`
  (ferrum-edge/ferrum-contracts#76): `ferrum-edge validate` on the plain-HTTP
  and minimal fixtures, the trace-context strip through the minimal fixture,
  and `POST /api-specs` with the exported agent-tool document. The Edge image
  is the `latest` tag of `ghcr.io/ferrum-edge/ferrum-edge`, resolved to a
  digest whose keyless Cosign signature from Edge's Main Latest Image workflow
  is verified; the Edge commit is the signed image's revision label. A
  failure, or a check that could not run, opens or updates the one issue
  labelled `edge-main-drift` whose body carries the workflow's marker, and
  only a clean run closes it, with the repository's own `GITHUB_TOKEN`; only
  that job can write issues. `ci/tests/test_edge_main_drift.py` keeps the copied steps equal to
  `ci.yml`'s.
- **Security (GHSA-hh7p-48xw-gwqg), breaking:** the Edge policy removes
  every gateway-asserted request header in the pinned `gateway-headers`
  vocabulary, not just `x-consumer-username` and `x-consumer-custom-id`: the
  whole `x-consumer-*` namespace, `X-Authenticated-Identity`,
  `X-Geo-Country`, `X-Ferrum-Hops`, `x-ferrum-peer-spiffe-id`, the mesh
  ext-authz principals, and the `x-path-param-*` route captures Edge
  writes, in any letter case and with `_` read as `-`.
  Before, a direct caller of a `standalone` or `gateway_preferred` service
  (or of an exempt path under `gateway_required`) could hand handlers a
  forged `X-Authenticated-Identity` or `X-Consumer-Role`. They are kept
  only from a verified gateway identity with `edge.accept_consumer_identity
  = true`; a service that read `X-Geo-Country` from a verified gateway with
  handoff off must turn handoff on. `GatewayContext` gains
  `authenticated_identity` (Edge's external-auth identity when no Consumer
  is mapped) and is now `#[non_exhaustive]`. A pairing test fails when a
  re-vendored vocabulary adds an assertion header Alloy does not strip.
- **Security, breaking (#307):** `ferrum-alloy edge export` attaches Edge's
  `otel_tracing` plugin with `trace_context_trust: untrusted` to every
  proxy, not only when `gateway.otel_endpoint` is set. Only that plugin
  stops Edge from relaying a caller's `traceparent`/`tracestate`, which a
  service trusting Edge accepted as a trusted parent (so callers could
  force sampling and pick trace ids). Without an endpoint the plugin runs
  propagation-only with `generate_trace_id: false`: it exports nothing and
  the service receives no trace context. The `-otel-tracing` resource id
  is now always generated, so `gateway.proxy_id` is limited to 241
  characters (239 with `correlation_id`); export of a longer id fails
  validation. CI validates a new `minimal.edge.yaml` fixture on both
  supported Edge releases.
- **Breaking (#308):** `GatewayContext.client_address` is the client Edge
  resolved from `X-Forwarded-For`, instead of always the last hop, which
  behind a load balancer was the balancer for every request. Alloy repeats
  Edge's resolution with the new `edge.trusted_proxies` (Edge's
  `FERRUM_TRUSTED_PROXIES`, default empty): walking right to left, the
  first address outside the list is the client, and a malformed entry
  there or a chain of trusted addresses only yields Edge's peer. Entries
  are parsed one by one and IPv4-mapped rules and addresses are treated as
  Edge's `CidrSet` treats them. A caller-padded chain cannot move that
  boundary, as a fixed hop count could. The new `GatewayContext.edge_peer_address` keeps the last hop.
  With Edge behind load balancers, copy Edge's `FERRUM_TRUSTED_PROXIES`
  into `edge.trusted_proxies`; leave it empty when Edge uses
  `FERRUM_REAL_IP_HEADER`, whose choice the chain cannot show. With no
  proxy in front, nothing changes. `/0` entries are refused.
- **Breaking (#306):** `ferrum-alloy openapi export --manifest` makes
  operation paths relative to `api.public_path` when
  `strip_public_path = false` too, removing
  `{service_base_path}{public_path}` (Edge forwards the whole public path
  then), so `/internal/public/items` exports as `/items` instead of a key
  that Edge and clients resolved to `/public/internal/public/items`. A path
  outside the forwarded prefix, in either mode (such as `/items` beside a
  `/internal/` base path), can never be reached through Edge and now fails
  the export with exit 3 instead of being written unchanged, and so does a
  slash-suffixed root route such as `/internal/public/`, because Edge
  composes the key `/` as the public path without the slash. To upgrade,
  remove such paths from the document or fix the manifest.
- **Breaking (#309):** service manifest validation enforces Ferrum Edge's
  upper bounds, so `edge export` no longer writes configuration Edge
  refuses to load: `timeouts.*` and `health.timeout_ms` at most 86400000,
  `health.interval_seconds` at most 3600, `api.public_path` at most 500
  bytes, `health.path` at most 2048 bytes, `api.service_base_path` at most
  2048 bytes without its trailing `/` (the exported `backend_path`; #319), and
  `upstream.host` at most 255 bytes without control or whitespace
  characters. The limits are `manifest::EDGE_MAX_*`.
- **Breaking (#312):** `openapi export` refuses `x-ferrum-mcp` values Edge
  refuses or shadows: `limits` above Edge's ceilings (16 MiB for the body
  and structured-content limits, 64 KiB for `max_error_excerpt_bytes`),
  `forward_request_headers` with more than 32 names, an invalid header
  name, or a name Edge's bridge reserves (hop-by-hop, `Host`,
  `Authorization`, `Cookie`, `mcp-*`, `x-forwarded-*`, `x-ferrum-*`,
  `x-consumer-*`, and others), and operation paths that can fall inside
  the MCP endpoint's subtree, including operations that are not tools,
  since Edge's `mcp_gateway` answers every request there. As in Edge's
  admission (ferrum-edge #7410), the comparison is ASCII case-insensitive
  (`/MCP/status` under `/mcp`), canonical (`/%6d%63p`), made under every
  effective server base, and treats a path parameter as any value
  (`/{name}/status` under `/mcp`). An `mcp_gateway` embedded in
  `x-ferrum-plugins` with a different `endpoint.path` is refused too. `forward_request_headers`
  may still name an application credential header such as `X-Api-Key`,
  which Edge's bridge does not reserve; listing it forwards the MCP
  caller's value.

- **Breaking:** manifest paths (`api.public_path`, `api.service_base_path`,
  `health.path` and `agents.endpoint_path`) refuse `~` and `*` again, as
  the shared `service-manifest` v1 schema always has
  (ferrum-edge/ferrum-contracts#58). This corrects #210, which admitted
  both through its RFC 3986 `pchar` allow-list and said paths such as
  `/items~draft` "stay accepted"; under v1 they never were. A manifest
  with `/items~draft` or `/v1/*` now fails validation with
  `api.public_path must be a literal absolute path` (or the matching
  field's message). To upgrade, rename such a path to letters, digits and
  `- . _ ! $ & ' ( ) + , = : @` (for example `/items-draft`), and update
  the Edge `listen_path` and clients to match.
- **Security:** `rustix` is bumped from 1.1.5 to 1.1.6 in `Cargo.lock` and
  `fuzz/Cargo.lock` for RUSTSEC-2026-0486 (unsound: its xattr functions
  marked unwritten bytes as initialized when given a zero-length buffer).
  `cargo deny check` passes again.
- `deny.toml`'s RUSTSEC-2026-0387 exception (`crypto-bigint` 0.5.5 via
  jsonwebtoken's `rust_crypto` backend) is owner-accepted as of
  2026-11-14 and now expires 2026-12-26, aligned with RUSTSEC-2023-0071.
  Only public-key verification and throwaway test keys reach the crate.
  It is revisited when jsonwebtoken adopts `p256`/`p384` 0.14 (#294).
- A CPython 3.14 bytecode cache for the advisory-expiry tests, committed by
  mistake with the change above, is removed. `.gitignore` now excludes
  `__pycache__/` and `*.pyc`, and a test in `ci/tests` fails if any Python
  bytecode is tracked.
- `examples/bench` no longer enables `opentelemetry_sdk`'s unused
  `testing` feature, which compiled the SDK's metrics and logs code into
  `alloy-bench` (#297). The 2026-10-31 budgets were measured on the
  earlier binary; the gate is diagnostic only, so it was not recalibrated.
- The benchmark regression gate no longer holds `otel-sampled` `stream`
  `h1-mtls` to a p99 latency limit on AMD EPYC 7763 (owner decision,
  2026-11-15). On shared runners that ratio is bimodal per repetition,
  near 1.2 or near 1.38; the calibration only saw the low mode, so its
  limit of 1.2983 failed gate runs 41829418237 and 43685432885 at random.
  The cell's throughput and p50 limits, and every other budget, are
  unchanged. `derivation.json` records the dropped limit and why, and
  `committed_budgets_parse_and_match_their_index` now fails unless each
  budget file's limits equal its derivation's gated metrics and coverage.
- `examples/bench` no longer requests axum's `json` feature, which it has
  not used since #262 (#297). `ferrum-alloy` enables it anyway, so the
  benchmark binary is unchanged.
- The benchmark regression gate no longer runs weekly on `main` (#291). The
  owner closed #15 as not planned on 2026-11-04 (budgets need an isolated
  benchmark host, and none is planned), so shared-runner results are
  diagnostic only; the gate still runs on manual dispatch and as the
  pull-request smoke. `docs/benchmarks.md`, `docs/implementation-status.md`
  and `docs/release.md` no longer say #15 closes when a gate run passes.
- The management listener's connection counters now reach `/metrics`,
  labelled `listener="management"` next to the application listener's
  `listener="app"` (#290). Before, the listener counted into a
  `ServerStats` nothing read, so connections refused at its fixed limit of
  64, or closed by its header, idle and stall timeouts, were invisible.
  **API change:** `ServerStats::render_prometheus` is now an associated
  function taking every listener at once,
  `ServerStats::render_prometheus(&[("app", &stats)])`, and writes each
  metric family's `# HELP`/`# TYPE` lines once; concatenating two
  single-listener renderings would have repeated them.
- **Behavior change:** with `otlp.enabled = true`, an `otlp.timeout_ms`
  above 24 hours (`86400000`) is refused by startup
  (`OtlpConfig::validate`) and by `ferrum-alloy check`, like every other
  timeout, so a units typo cannot silently negate the export timeout
  (#289). The bound is public as
  `ferrum_alloy_telemetry::otel::MAX_OTLP_TIMEOUT_MS`.
- **Behavior change:** the authenticated Edge-record finding
  `alloy.edge.bound_diagnostic_record` now reports rule id `alloy.r009`
  (version 1) instead of `alloy.r008`, which it shared by accident with
  `alloy.response.body_incomplete` (`alloy.r008`, version 2) (#287). A
  consumer that groups, suppresses or version-gates findings by `rule_id`
  no longer conflates the two. Finding codes are unchanged.
- Fix: `ferrum-alloy check` (and `AlloyConfig::check`) now refuses the
  enabled `[otlp]` settings that made startup fail with an OpenTelemetry
  configuration error (#289): a zero `timeout_ms`, `scheduled_delay_ms`,
  `max_queue_spans`, `max_queue_bytes`, `max_export_batch` or
  `max_request_bytes`, `max_export_batch` above `max_queue_spans`, and an
  `endpoint` that is not an `http(s)` URL, carries credentials or exceeds
  2048 bytes. The endpoint rule is shared as
  `ferrum_alloy_telemetry::otlp_endpoint::validate`, available without the
  `otel` feature.
- Rules `alloy.r003` (now version 4) and `alloy.r007` (now version 4) no
  longer deny capabilities Alloy has (#288). Without a timed gateway backend
  attempt span, `alloy.gateway.multiple_service_attempts` says the report has
  no such span, not that Alloy does not interpret per-attempt timing, and
  `alloy.gateway.unattributed_interval` asks for connection reuse and connect
  timing from the request's attempt span instead of calling them unread.
  `alloy.edge.diagnostic_ref` says diagnosis rules do not resolve the
  reference and points to `ferrum-alloy diagnose --edge-admin-url`, instead
  of saying Alloy does not resolve it. Wording only; no classification,
  confidence or evidence changes.
- **Behavior change:** JWT verification and the management token check
  refuse a request with more than one `Authorization` header instead of
  reading the first, as diagnostic retrieval's
  `DiagnosticsRequest::bearer_token` already did (#278). JWT answers `401`
  with `WWW-Authenticate: Bearer error="invalid_request"` (RFC 6750,
  section 3.1) without verifying any copy; management answers its usual
  `401`. A client that sent duplicate headers and relied on the first one
  must send exactly one. Ferrum Edge refuses such requests at ingress, so
  traffic through Edge is unaffected. `Authorization: Bearer ` with an empty
  credential now counts as no token in JWT verification, whose challenge
  then carries no error code, instead of `invalid_token`.
- Every `Cache-Control` reader now splits directives the way the telemetry
  cache check has since #236: commas inside quoted strings do not separate
  directives, and an unterminated quoted string is malformed (#279). The
  splitter is public as `ferrum_alloy_telemetry::cache::CacheControl`.
  **Behavior changes:** the JWKS key-set lifetime no longer reads a
  `max-age` inside a quoted value (for example `ext="a, max-age=1",
  max-age=600` now gives 600 s, still bounded by `jwks_min_refresh_interval_ms`
  and `jwks_max_age_ms`), and a malformed `Cache-Control` counts as
  `max-age=0`, so the keys are revalidated as early as the refresh interval
  allows. Response compression matches `no-store` as a directive name, not a
  substring, so `Cache-Control: private, ext="no-store"` is now compressed;
  a malformed `Cache-Control` is not compressed.
- **Behavior change:** `ferrum-alloy diagnose --url` sends a credential over
  plain `http` only to a canonical literal loopback address, the rule
  `diagnose --edge-admin-url` already applied (#279). Spellings that the URL
  parser normalizes to a loopback address, such as `http://127.1`,
  `http://2130706433` or `http://[0:0:0:0:0:0:0:1]`, are refused with a
  credential; write `http://127.0.0.1` or `http://[::1]`.
- Fix: a JWKS refresh that returns `200` with no usable key (for example
  `{"keys":[]}` or only `use: enc` keys) is now an outage like any failed
  refresh. It keeps the cached keys until they age out instead of replacing
  them with an empty set that answered every token with `503`.
- Fix: an accept-loop panic on one listener no longer drains the other
  listener's connections while it is still in `shutdown.readiness_grace_ms`;
  each listener drains its own connections once it stops accepting.
- Fix: `Lifecycle::is_draining` is `true` once `Lifecycle::shutdown_token`
  is cancelled by any caller, not only through `trigger_shutdown`.
- Adopt `contracts-edge-0.9.20` at `39da322083044c2e92617209e62983c92387f0ad`
  (SSH-signed tag object `82b277b495e73cfadfacb6f3123de02a984658e4`) and pin
  Ferrum Edge v0.9.20 at `e4a606a00352674daaef08636e3e359e6c48ba18`, with
  v0.9.19 as the previous supported release; v0.9.17 leaves the window. Only
  the two gateway vocabularies changed, and no `X-Gateway-Error` token, token
  meaning or header entry changed, so Alloy's token lists, catalog
  explanations and `alloy.r007` are unchanged. The item-by-item
  `v0.9.19..v0.9.20` source re-audit found no change to anything Alloy reads
  or exports.
- Adopt `contracts-edge-0.9.19` at `d96b0292a0f87647f7552f25e0e5ce1b4ae30f8b`
  and pin Ferrum Edge v0.9.19 at `510ce7121c3d9754110d330a30a3bd9b7a7b278e`,
  with v0.9.17 as the previous supported release; v0.9.15 leaves the window
  (`contracts-edge-0.9.18` does not exist: Edge v0.9.18 was never published).
  Only the two gateway vocabularies changed. `connection_failure` can now
  arrive with `504` (connect timeout) or `503` (the gateway's own
  per-destination connection limit), so its catalog explanation is broadened
  and `alloy.r007` no longer lets it imply that the backend refused the
  connection. The new pre-upstream `query_trigger_admission` rejection phase
  is admission evidence; `gateway_closed_h3_upload` and the client-abort
  phases are not mapped. The gateway-owned `x-ferrum-peer-spiffe-id` is not
  consumer identity and is reserved from request-ID configuration.
  **Behavior change:** `ferrum-alloy edge export` refuses an `http://`
  `gateway.otel_endpoint` unless its host is a loopback IP literal
  (`localhost` included in the refusal), because v0.9.19 drops such a
  cleartext exporter and v0.9.17 refuses its `allow_plaintext` opt-in; use
  `https://`. The end-to-end stack now sends Edge's spans to the Collector
  over TLS.
- Regression budgets are committed (#15, #16). The calibration of `main`
  at `2d0b8a8` (run 41250532573) was accepted for AMD EPYC 7763, the only
  runner CPU model with at least five of its eighteen runs: limits on 540
  of 576 cell metrics, a median throughput margin of about 7.5%, and all
  nine positive controls caught. An earlier accepted calibration of
  `bea5e73` was superseded because #269 lowered Alloy's measured cost
  before its budgets were committed. `examples/bench/budgets/` holds the
  budgets and their derivation, `examples/bench/results/` the raw
  calibration results and the hosted formatter profiles. The regression
  gate now runs weekly on `main`. On the same runs, Alloy's JSON layer
  beats the tracing-subscriber formatter it replaced by more than measured
  noise in 14 of 24 cells (by 16% to 52% in `small` and `large`), and is
  within noise in `cancel`, HTTP/2 `stream`, and `stream` over `h1-tls`;
  `docs/benchmarks.md` records both.
- `AlloyApp` applies its middleware as one composed stack per router
  instead of one `Router::layer` call per layer. Each call boxed every
  route again, and axum clones a boxed route, with every box under it, on
  every request. The default stack made 88 allocations per small HTTP/1.1
  request, against 15 for plain hyper; it now makes 48, and every
  measured Alloy scenario makes 40 fewer. In-process service time for the
  default stack falls from about 5.0 to 4.0 µs per request. Layer order
  and behavior are unchanged. A bench test bounds the allocations the
  defaults add per request, and `docs/benchmarks.md` records the
  measurements.
- The benchmark client disables h2's local error-reset limit. Sustained
  `cancel` load over HTTP/2 made late DATA on forgotten streams exhaust
  its default of 1,024 resets, so the client ended its own connections:
  the first full matrix on `main` failed validation with client errors in
  46 of 1,080 runs, all `cancel` over `h2c`, `h2-tls`, or `h2-mtls`. A
  wire-level test covers the production handshake, and the regression
  gate's pull-request smoke matrix now runs `cancel`.
- Benchmark policy (#15, #16, owner decision of 2026-10-31): regression
  budgets come from a measured noise model of shared GitHub-hosted
  runners instead of a dedicated host. The new `Benchmark regression gate`
  workflow (`.github/workflows/bench-gate.yml`, `examples/bench/hosted/gate.py`)
  calibrates on `main` with eighteen independent unchanged-code full-matrix
  runs, derives per-cell limits on the ratios to `plain` for each runner
  CPU model with at least five runs, drops every limit that one of the
  model's runs exceeds when held out, and publishes a model's limits only
  when at least half of its cell metrics keep one and a synthetic
  regression on each of its runners fails them. Its `gate` mode checks a
  fresh full matrix on up to five runners against their CPU models'
  committed budgets; pull requests run the pipeline on a tiny matrix.
  `alloy-bench` gains `--inject-service-ns N`, a busy-wait per request in
  every scenario but `plain` for that check, and records it as
  `injected_service_ns`.
- Distribution decision (#24): Alloy stays Git-only. No crate is
  published to crates.io or any other registry, `publish = false` stays,
  and the PolyForm Noncommercial license is unchanged. `docs/release.md`
  records the decision, marks the release checklist's registry-only
  items, and moves crate names, trademark, registry and license policy,
  homepage, and publisher to deferred registry decisions, with crate-name
  availability, related-name, and Swagger UI license evidence refreshed
  on 2026-10-29.
- Hosted benchmark qualification (#15, #16) exports to a real
  OpenTelemetry Collector: the pinned demo image
  (`otel/opentelemetry-collector-contrib:0.161.0`, by digest) runs beside
  the benchmark with `examples/bench/hosted/collector.yaml`. A new
  `collector` stage runs `plain`, `alloy`, and `otel-collector` for five
  interleaved repetitions, and the full matrix's `otel-collector` cells
  use the same Collector. The stage fails unless the Collector stays
  healthy and unrestarted, and its receiver accepted at least every span
  the exporter reported exported, with none refused or failed. Its raw
  metrics and logs are retained, and so are its cgroup CPU and peak
  memory when the runner exposes them (`null` otherwise). The weekly
  collection step's limit rises from 15 to 20 minutes, and the workflow
  also runs on pull requests that change `examples/bench/hosted/`.
- `docs/benchmarks.md` records the 2026-10-29 infrastructure
  qualification: no existing resource provides the isolated GitHub-hosted
  environment that the dedicated baseline needs, so that acceptance, the
  regression budgets and gate, and further logging optimization are
  deferred explicitly. The benchmark policy is unchanged.
- `cargo deny` now denies duplicate crate versions instead of warning.
  The older version lines of the 19 crates duplicated today are listed in
  `deny.toml` under `[bans] skip`, each with the dependency split that
  causes it (the RustCrypto digest 0.10/0.11 and rand 0.8/0.9/0.10
  generations, syn 2/3, and splits in base64, hashbrown, tower-http,
  io-lifetimes and windows-sys); the newest line of each stays unskipped.
  A dependency update that adds a duplicate, including a further version
  line of an allowlisted crate, fails the `Dependency policy` check until
  it is reviewed. Crates reached only through dev-dependencies are
  checked too (#197).
- Documented as a known gap: on Windows, `diagnose --write-report` files
  inherit their directory's ACL rather than being owner-only, since an
  explicit DACL would need unsafe Win32 calls or a wrapper dependency, and
  the permissions of secret files (`--token-file`, `FERRUM_ALLOY_*_FILE`,
  the TLS private key) are not checked on any platform (#197).
- Benchmark harness (`examples/bench`), host-independent gaps from #197
  toward #15 and #16:
  - OpenTelemetry result lines add `otel.spans_queued_at_start`,
    `otel.spans_queued_at_end`, and `otel.spans_queued_bytes_at_end`, the
    exporter queue at the window's edges, read before shutdown, so spans
    still queued are no longer missing from the accounting. Other
    scenarios still have `otel: null`. The hosted qualification validator
    requires the new fields for OTEL rows.
  - `matrix` runs each repetition in a seeded SplitMix64 shuffle, the one
    of up to 64 that repeats the fewest neighbor pairs from earlier
    repetitions, instead of rotating the previous order by one cell. The order is reproducible, and
    `--dry-run` prints the method and seed.
  - The `small` handler serves a static JSON body instead of building and
    serializing a `serde_json::Value` per request. The bytes and content
    type are unchanged, but `small` results from before and after this
    change measure different handlers.
  - New `alloy-bench compare` reports each cell's throughput and latency
    ratios to `plain` (median and range), pairing only error-free lines of
    the same `run_id`, repetition, and allocation mode. `--budget FILE`
    checks those ratios against per-cell limits and exits nonzero when one
    is exceeded. No budgets are defined yet.

- **Breaking:** `ferrum-alloy edge export` refuses a manifest with
  `auth.mode = "gateway"` (exit 3) instead of warning and writing
  configuration that authenticates nobody. Export cannot generate Edge
  authentication yet. The refusal comes before any output, so no stdout
  document, file, or GitForgeOps directory is written, and `--force` leaves
  an existing file untouched. In the library, `export::resources` returns
  `Result<EdgeResources, ExportError>` and `export_warnings` is removed. To
  export, set `auth.mode` to `"service"` when the service verifies
  credentials itself, or to `"none"` and configure Edge authentication by
  hand (#197).
- Minimal readiness (`/readyz` and the management readiness probe) reads
  the draining flag again after waiting for a readiness refresh, as
  detailed health already did. A probe that was waiting when shutdown
  began answered `200 ready` (or `not_ready`) instead of
  `503 {"status":"draining"}` (#252).
- The `http-client` starter logs a failed upstream call by a fixed failure
  kind (`error.kind`: `timeout`, `connect`, `redirect`, `builder`, `body`,
  `decode` or `request`) instead of reqwest's error text, which can include
  the request URL, so a path or query in `UPSTREAM_URL` stays out of server
  logs. Callers still get a generic `502` problem. Generated projects now
  depend on `reqwest` directly for the error type, and `reqwest` is a
  reserved project name. Projects generated earlier keep the old handler in
  `src/upstream.rs` and need the same change.
- `deny.toml` adds a time-boxed exception (pending owner acceptance, expires
  2026-11-30) for RUSTSEC-2026-0387 in `crypto-bigint` 0.5.5. It comes in
  through jsonwebtoken's `rust_crypto` backend (`p256`/`p384` 0.13), and
  there is no patched 0.5.x. Alloy only uses it to verify signatures with
  public keys; only tests sign, with throwaway keys. `cargo deny check`
  passes again.
- `ci/check_advisory_expiry.py` enforces the `[expires:YYYY-MM-DD]` deadline
  on every `deny.toml` advisory ignore, which cargo-deny itself ignores. It
  runs, with its tests, before cargo-deny in the CI dependency-policy job and
  the weekly advisories workflow, and fails on a missing, malformed, or past
  deadline.
- `openapi export` with `strip_public_path` rewrites Path Item `$ref`s
  directly under `paths` to the stripped key, and refuses the export
  (exit 3, naming the reference) when any other `$ref`, `$dynamicRef`
  or `operationRef` still names a stripped `#/paths/` key, instead of
  writing a document whose local references no longer resolve (#224,
  decision (a) there).
- Stripped-path reference checking reuses the path-rename index and decodes
  each reference once, avoiding a scan of every renamed key for each
  reference in an OpenAPI export or `--check`.
- Agent-tool preparation refuses distinct operations that share one
  nonempty `operationId`, in both the manifest-stamped and
  hand-written-extension flows. Exposure is granted by operationId, so
  a duplicate let a second operation (including a state-changing one
  with its own tool name) inherit the first operation's grant (#216).
  The same operation aliased through several Path Items stays allowed.
- The shared-cache safety check splits `Cache-Control` on commas only
  outside quoted strings (with quoted-pair handling). Splitting inside
  `ext="x, private, y"` invented a bare `private` directive and admitted
  request-specific headers onto a response shared caches may store; an
  unterminated quoted string now withholds them instead (#217).
- `request_id.header` now also refuses caching and security-policy response
  headers (`cache-control`, `expires`, `etag`, `last-modified`, `vary`,
  `age`, `pragma`, `www-authenticate`, `strict-transport-security`,
  `content-security-policy`, `x-content-type-options`, `x-frame-options`,
  `referrer-policy`, the `cross-origin-*-policy` trio, `server-timing`).
  Naming one let the request-id echo
  replace the application's header after the cache-safety decision had
  read its original value, dropping a `private`/`no-store` prohibition
  (#215).
- `ClassifiedPeer` is bound to the classifier that produced it
  (`ClassifiedPeer::new`, `trust_for`): the telemetry layer and Edge
  policy reuse a cached per-connection classification only when their
  own classifier computed it, instead of accepting any transport-cached
  result. A separately configured stricter Edge policy no longer
  inherits a broader server classifier's trust to pass
  `gateway_required` (#214). Transport code that inserted
  `ClassifiedPeer(Arc<PeerTrust>)` now passes its classifier handle.

- `diagnose --otlp` keeps an operation linked to its server when ordinary
  spans of the same service instance (with no Alloy measurement, under
  Alloy's or the application's instrumentation scope) sit between them: the importer
  records the nearest observed ancestor as `lineage.parent_span_id`, and
  diagnosis follows it, so `alloy.service.operation_dominates` no longer
  disappears behind a wrapper span (#219).
- `ferrum-alloy openapi export` bounds its work by the document: an
  operation reached through several Path Item `$ref` aliases is parsed and
  checked once (its problems name the first path), `$ref` chains are
  followed once however many references share them, referenced Path Items
  are de-duplicated with a set, a request body shared by many operations
  is checked once, and the MCP endpoint overlap check compares the public
  path once. Problems echo shortened paths, keys, endpoints, and
  references, and at most 100 are listed plus a count. The written
  document is streamed into a 64 MiB budget instead of an unbounded string
  and copy, and `--check` compares parsed JSON without rendering.
- Fixes from the 2026-10-15 audit:
  - `OtelPipeline::force_flush()` and `shutdown()` return the exporter's
    own flush or shutdown failure instead of `Ok(())` (#220).
  - Request ids `.` and `..` are refused (and replaced like other invalid
    ids): as URL dot segments they could not address a retained diagnostic
    report, and `diagnose --url --request-id` refuses them too (#221).
  - `ferrum-alloy check --features` resolves features as Cargo does: `full`
    means every integration, and `openapi-ui`/`jwt` bring `openapi`/
    `http-client` (#222).
  - The PostgreSQL starter and `examples/postgres-api` acquire their
    connection inside the operation span, so `alloy.db.pool_wait_ms` is
    recorded (#223).
  - The Edge end-to-end runner bounds every request, connect through body,
    and each readiness probe by the remaining 90 s budget (#225).
  - `version`, `edge export --help`, and new starters no longer call the
    implemented `ferrum.service_manifest` v1 and its `[agents]` section
    PROPOSED (#226).
  - `yaml::to_string` emits valid YAML for sequences nested in sequences
    (#227).
  - Getting started names v0.9.17 as the demo's contract baseline (#228).
- Follow-ups from independent review of #202, #204, #209, and #212:
  the request-body stall sampler reads the waiting count and its epoch as
  one atomic word, so a request that starts waiting just as the previous
  waiter leaves can no longer inherit its stall history and be closed
  early (#202); a readiness caller returns the refresh it waited for even
  if it is already older than the TTL, so a zero TTL no longer refreshes
  in a loop (#204); a panic in a listener's accept loop now drains and
  force-closes that listener's connections, upgrades, and HTTP/2 stream
  tasks before the panic reaches the supervisor (#204); Alloy logs
  `shutdown complete` before draining the non-blocking log queue,
  `TelemetryGuard::shutdown` reports a log queue that did not drain and
  shares one budget between span export and logging (new
  `shutdown_export`/`shutdown_logging`), log-queue shutdown never blocks
  past its timeout (`LogWorkerGuard::shutdown_timeout`), nor does span
  export shutdown when an exporter's destructor blocks, and the logging
  helpers document the drain call (#209); the contract docs list the
  ninth `X-Gateway-Error` token, `loop_detected`, and record the hosted
  qualification of the v0.9.17/v0.9.15 pairing (#212).
- CI hardening from the #197 audit: `cargo-deny` pinned to 0.20.2, checkouts
  no longer persist credentials, a weekly `Advisories` workflow re-checks
  `main`'s lockfiles, the per-feature job and the MSRV job now build the
  tests, a `Rustdoc` job fails on documentation warnings, macOS and Windows
  runners are pinned (`macos-26`, `windows-2025`), and the unused workspace
  `time` dependency is removed.
- `SECURITY.md` vulnerability-reporting policy and supported-version statement
  (landed earlier; recorded here).
- Documentation refresh: the supported Ferrum Edge window is stated as
  v0.9.17/v0.9.15 throughout the living docs and crate tours, the umbrella
  crate tour names the battery modules, and the README CLI table lists
  `ferrum-alloy version`. Historical audit, ADR, and changelog text is
  unchanged.
- Diagnostic report parsing bounds its output as well as its input:
  oversized echoed `schema`/`schema_version` values are omitted in errors,
  validation errors and warnings are capped at 100 plus a suppression
  marker, and `Limits::max_depth` above the JSON parser's 128 limit is
  clamped instead of silently ineffective. A `edge_record` fuzz target
  now covers `parse_observation`/`bind_record` (#197).
- Long unknown keys and oversized diagnostic issue text are omitted in
  full instead of retaining prefixes that could bypass exact credential
  redaction in human or JSON CLI output. Short keys remain complete, and
  unknown fields remain preserved in the report.
- OTLP import bounds long span names, attribute keys and string values
  with full-value digests instead of source prefixes, so `diagnose --otlp`
  cannot retain a partial reflected credential before output redaction.
  Text up to 512 bytes and the instance-identity domain rules are unchanged.
- CLI and Edge export hardening: atomic CLI writes create the temporary
  file with its final mode (replaced private files are never briefly
  world-readable), `--alloy-git` is URL-parsed and credentialed URLs
  are refused instead of being baked into the generated `Cargo.toml`,
  template substitution no longer re-expands operator values, Windows
  device names are refused as project names, printed follow-up commands
  shell-quote their paths for the platform shell, manifest paths use an
  RFC 3986 allowlist, and YAML keys YAML would type as bool/null/number
  are quoted in any letter case (#197).
- **Breaking:** manifest literal paths must now be plain ASCII
  RFC 3986 `pchar` paths. Paths previously accepted with non-ASCII
  bytes or characters such as `|` are refused; Edge itself admits some
  of them, so this is Alloy's narrower canonical subset for generated
  configuration, not an Edge limit.
- JSON logging gained an opt-in bounded non-blocking writer:
  `logging.non_blocking_queue_lines` (`FERRUM_ALLOY_LOG_NON_BLOCKING_QUEUE_LINES`)
  sends lines through a dedicated writer thread so a slow stdout
  consumer cannot block request threads; lines past the queue are
  dropped and counted by `ferrum_alloy_telemetry::json::dropped_log_lines`.
  The default stays synchronous and lossless. Span-field rendering now
  reuses a per-thread scratch instead of allocating per `record` call
  (#197).
- OTLP export requests are now chunked by estimated bytes
  (`max_request_bytes`) as well as by span count, so a batch of large
  spans no longer sails past the exporter's request-body cap by span
  size alone and gets rejected whole. The estimate is the queue
  budget's (resource and instrumentation-scope encoding are not in
  it), so staying within the cap is best-effort, not guaranteed; a
  single span larger than the budget is sent alone.
  `OtelPipeline::queued_spans()` and `queued_bytes()` expose the
  export queue depth (#197).
- **Breaking:** Alloy's server now classifies each connection's peer
  once and passes the result to the telemetry layer as the new
  `ClassifiedPeer` extension, instead of classifying on every request;
  a custom `TrustClassifier` is therefore invoked once per connection
  with extensions holding only `PeerInfo` and must decide from the
  transport identity alone. Applications serving the router themselves
  keep per-request classification.
  Matched route templates are interned, so each distinct template is
  allocated once process-wide instead of per request (#197).
- Readiness refreshes now run in a detached task, so a probe client that
  disconnects cannot cancel the refresh and starve the cache (with a
  probe timeout shorter than a slow check, readiness could never become
  ready). A failed `AlloyApp::prepare()` keeps the explicit
  configuration, so a retry reports the same error instead of silently
  loading a file or the environment. A listener task that ends on its
  own now begins shutdown instead of leaving the process reporting
  ready, and a panicked TLS reload task is now logged (reloads stop;
  serving continues on the previous material) instead of stopping
  silently. `server.request_timeout_ms` documentation now
  states that admission wait is not counted (#197).
- **Breaking:** new `server.body_read_stall_timeout_ms` (default
  `60000`, `FERRUM_ALLOY_BODY_READ_STALL_TIMEOUT_MS`): a connection
  whose handler is waiting to read a request body and receives no body
  data for the timeout is closed and counted in
  `ferrum_alloy_body_read_stall_timeouts_total`, mirroring the write
  stall timeout. Previously only the headers deadline bounded a
  trickling upload, and with `server.request_timeout_ms = 0` nothing
  did, so uploads that pause longer than a minute mid-body now
  disconnect; raise the value for such workloads. A sender that keeps
  sending, however slowly, is never cut, and time a handler spends
  before it starts reading does not count (#197).
- Request-path overhead reduced with identical output: histograms now
  record into a single bucket (integer bucket assignment) and sum to
  cumulative counts only when rendered, the metrics series and route
  label are resolved once per request instead of twice, label escaping
  borrows unless escaping is needed, request/trace/span ids are
  hex-encoded from a table without formatting calls, and shared-cache
  classification compares `Cache-Control` directives in place instead
  of allocating lowercased copies (#197).
- **Breaking:** `trust.networks` rejects IPv4-mapped IPv6 CIDRs, which
  could never match a canonicalized peer address; use the IPv4 network
  (the same rule rate-limit exempt networks already applied). A
  non-loopback `management.bind` now also warns in `check` output that
  the management listener has no TLS and its token crosses the network
  in cleartext (#197).
- Updated `rustls` in the lockfile to 0.23.46, clearing
  RUSTSEC-2026-0346 through RUSTSEC-2026-0349 (ECH fallback data
  exposure and certificate-decompression allocation bounds);
  `cargo deny check` passes again.
- `ferrum-alloy diagnose` redacts the service diagnostics credential
  (`FERRUM_ALLOY_DIAGNOSTICS_TOKEN` or `--token-file`) from every output,
  as it already did the Edge admin credential. Previously only the Edge
  credential was redacted, so a service reflecting the credential it was
  sent into its report leaked it to the terminal and to `--write-report`
  files (#197).
- **Breaking:** `auth.jwt.jwks_url` accepts plain `http` only to the literal
  loopback addresses `127.0.0.1` and `[::1]`; `http://localhost` is refused by
  `check` and `JwtVerifier::new`, because the resolver decides where a DNS name
  connects (#181). Use `http://127.0.0.1:<port>`. An `http` JWKS is fetched
  directly, never through an environment proxy (`HTTP_PROXY`). `ferrum-alloy diagnose --url`
  likewise sends its credential over plain `http` only to a literal loopback
  address, no longer to `localhost`.
- **Breaking:** `postgres::connect` rejects `database.url` query
  parameters SQLx does not recognize, naming the parameter and never its
  value. SQLx previously logged each one with its value (libpq's
  `sslpassword` is a secret) and silently ignored it, so a typo such as
  `sslmod=verify-full` quietly dropped the requested verification (#197).
- **Breaking:** `postgres::connect` raises `sslmode=prefer` (also the default
  when neither the URL nor `PGSSLMODE` sets one) to `require` for a host that is
  not local (a Unix socket or a literal loopback address; `localhost` and
  other DNS names are not), so a remote
  database never silently falls back to plaintext (#182). An explicit
  `sslmode=disable` or `allow` to a remote host is kept and logs a warning.
- **Breaking:** operation spans are now created at the wrapped
  future's first poll instead of when `Operation::run` is called, so a
  stored-then-awaited operation's span interval starts when its work
  starts and a future dropped unpolled exports no span. The span's
  parent is the span current at first poll, not at construction: a
  future built under one span and first polled under another (or in an
  uninstrumented spawned task, where it becomes a root) changes
  parentage; instrument deferred or spawned futures with their
  intended parent. Rejected trace context now also strips the
  `baggage` header before application code runs. `alloy.db.pool_wait`
  documentation now states that repeated acquires record repeated
  values and the last value present is used, never a sum, and the
  detailed-health `latency_ms`, `age_ms`, and `uptime_seconds` fields
  are defined in `docs/measurement-semantics.md` (#197).
- `ferrum-alloy openapi export` without `--input` reads at most 16 MiB of the
  project binary's standard output, the `--input` limit. When a binary prints
  more, the export closes the pipe, kills the process it spawned (on Windows
  Cargo, not necessarily its child), and fails with exit 3 instead of
  buffering without bound (#183).
- **Breaking:** JWT verification accepts only plain JWTs. Tokens whose
  header carries `crit`, `enc`, `zip`, or `cty`, an explicit `typ` other
  than `JWT` or `at+jwt`, or an `iss` array instead of the single issuer
  string are now rejected with `401` (RFC 7515 §4.2, RFC 7519 §4.1.1,
  RFC 8725 §3.11). An `Authorize` denial detail is sanitized like other
  framework problem details before it reaches the client (#197).
- `config::Secret` holds its value in `Zeroizing<String>`: the value is
  zeroized when a `Secret` or any clone of it is dropped, and `Secret`
  implements `ZeroizeOnDrop`. `FERRUM_ALLOY_*_FILE` secret files and the TLS
  private key are read with the new `files::read_sensitive_file_bounded`,
  whose buffer is zeroizing and fully reserved before the read, so no
  reallocation or refused read leaves a plaintext copy. `zeroize` is now a non-optional
  dependency of `ferrum-alloy` (#184).
- **Breaking:** configuration validation now rejects tuning values that
  could only disable or negate a protection: `server.tls.handshake_timeout_ms`
  of `0` (which failed every TLS handshake at runtime), connection timeouts
  above 24 hours, `server.max_header_bytes` above 16 MiB, oversized body,
  header-count, and HTTP/2 stream limits, zero `http_client` timeouts and
  `database.acquire_timeout_ms`, invalid
  `http_client.propagate_trace_context_to` host rules, and out-of-range
  `auth.jwt.jwks_timeout_ms`, `jwks_max_bytes`, and `leeway_seconds`
  (mirrored in `JwtVerifier::new` and `AlloyClient::new`). Credentialed
  `auth.jwt.jwks_url` values are redacted in `redacted_toml()` and never
  printed by `JwtSettings`' `Debug` (#197).

- Complete the 2026-10 audit fixes after independent review of #177 (#166,
  #167, #171, #172). The parser-free JWKS URL check (CLI `check`) also refuses
  Punycode (`xn--`) and empty host labels, so it never accepts a URL the
  verifier rejects. The OTLP export worker owns terminal span accounting: when
  it ends, including by unwinding from an exporter panic after a timed-out
  shutdown, every span still queued is counted as a `shutdown` loss exactly
  once. Imported instance identities that start with `digest:` are digested
  too, so a literal identity never equals another identity's digest.
  Diagnostic reports preserve and warn about unknown members of observation
  `boundaries`, `interval`, `scope` and `span`. The catalog defines
  `alloy.server.preparation` and describes the header-phase anchor the importer
  uses.

- Adopt `contracts-edge-0.9.17` at `f7ba1a9b9885900d1e110f76d38e37a02eda13c8` and pin Ferrum Edge v0.9.17 at `669c574c1d1e88e84dccb26a8159939e6694644d`, with v0.9.15 as the previous supported release. Recognize the `loop_detected` `X-Gateway-Error` token and diagnostic-ref rejection phase; its diagnosis describes the received `X-Ferrum-Hops` count reaching the limit and does not claim a traversal or routing loop.
- Fix the 2026-10 audit batch (#164–#175, #178). `server.max_connections` and
  `server.max_in_flight_requests` above Tokio's `Semaphore::MAX_PERMITS` fail
  validation instead of panicking. The `auth.jwt.jwks_url` HTTPS/exact-loopback
  policy is applied to the parsed URL the verifier fetches, by both `check` and
  `JwtVerifier::new`, so lookalike loopback hosts, malformed URLs, and
  backslash-ambiguous forms such as `http://idp.example\@localhost/` are
  refused consistently. Panicking readiness callbacks fail their check with a
  sanitized message, and the management router has the same panic boundary as
  the application router. OTLP queue admission charges span status
  descriptions; a timed-out shutdown no longer counts spans the worker still
  owns as shutdown losses. `timeout_ms` is documented as a per-request timeout.
  Alloy SERVER spans export `alloy.server.preparation_ms`, which the OTLP
  importer uses to anchor the header phase at middleware entry. Diagnostic
  reports preserve and warn about unknown fields in `collection`, producers
  and `subject`; overlong OTLP instance identities become a bounded digest
  instead of colliding truncations; Alloy SERVER spans without response
  headers keep their total duration and outcome on import.
  `fill_default_annotations` fills locally referenced Path Items. Benchmark,
  qualification and compatibility docs describe the current state.

- Adopt `contracts-edge-0.9.15` at `6fb64c5dc2e014204c17609fc717d976f3b4589e` and pin Ferrum Edge v0.9.15 at `25b37395ff61bfea0f3ffd189d9011c4984fa755`. Track its `route_protocol_admission` rejection phase and reserve `X-Authenticated-Identity` from request-ID configuration.
- Adopt `contracts-edge-0.9.14` at `ddbdd845733b7046c4393ac951011dafb774db33` and pin Ferrum Edge v0.9.14 at `9bd4d5f9caa4ebe8f0ea13e76d8a6e2172eaca7d`.
- Name Ferrum Edge LLC as the copyright holder and commercial licensor in `LICENSE` (Required Notice) and `LICENSE-COMMERCIAL.md`.
- Adopt canonical `contracts-edge-0.9.13` (gateway vocabularies re-pinned to Edge v0.9.13 provenance; content otherwise unchanged).
- Fix diagnostics retention review findings (#153, item 2). Admission could
  freeze once every retained tenant held one record: records now expire after
  `diagnostics.max_age_ms` (default 15 minutes, `0` disables, otherwise 1 s to
  1 day; `FERRUM_ALLOY_DIAGNOSTICS_MAX_AGE_MS`), measured on the monotonic
  clock and removed oldest first before each admission, lookup and metrics
  scrape as `evicted_total{reason="age"}`, and an expired id gets the same
  `404` as an evicted one. A tenant holding nothing takes the oldest record of
  the tenant holding the most records while one holds two or more, by count
  even under byte pressure, and otherwise the record of the least recently
  active tenant once it is 1 second old (`diagnostics::TAKEOVER_AGE`), so
  admission never freezes, by count or by bytes, even with expiry disabled.
  One admission takes over at most two or three sole records. Reports note
  when a lookup resolved through a correlation alias, including an evicted
  local id that now names another request, and how many earlier attempts are
  no longer retained while a later one is. The `diagnostics.max_age_ms`
  validation message uses the same `within a..=b` wording as its neighbours.
  Every index shares one tenant allocation, matching the byte accounting. A
  poisoned store starts again empty (`ferrum_alloy_diagnostics_resets_total`),
  and admission gives up instead of looping if its indexes ever disagree. ADR
  0008 no longer implies a time window that did not exist.

- Document scraping the management `/metrics` endpoint with Prometheus and a
  bearer `credentials_file`, and fix Edge-version wording left stale after the
  v0.9.12 pin: the canonical vocabulary source is `contracts-edge-0.9.12`, and
  ADR 0007 marks its v0.9.9/v0.9.10 support statements as historical (#153).

- Complete the Edge v0.9.12 pin with published `contracts-edge-0.9.12` at
  `31f0a21d707795be293d15837c2f77c3d84219d8`, preserving the same 16-file scope
  and verifying its bytes against the canonical Git tree. Refresh gateway
  provenance, admin-only ETag/If-Match descriptions and diagnostic-ref provenance;
  keep gateway meanings, report schema, all diagnostic fixture payloads and the
  original v0.9.11 shared-freeze metadata unchanged. Preserve strict pairing,
  schema and fixture assertions. Re-audit published Edge `0d917701` and refresh
  the v0.9.12/v0.9.11 documentation without adopting deployment APIs or changing
  Alloy trust, telemetry, lifecycle or publishing status. The preceding bot
  head's four failed pairing jobs require fresh whole-head hosted qualification.

- Simplify the test-only benchmark health harness (#142): remove the fatal
  post-deadline H2 reuse probe, the observers, evidence capture and
  source-text tests built around it, and the health-diagnostic workflow; keep
  the bounded cancellation budget, allocator test isolation, error source
  chains and coordinator checks. The warmed cancellation regression now uses
  the matrices' 5-second window and requires all 32 measured cancellations;
  its 200 ms window could close before a slow runner completed any. Hosted
  benchmark qualification now runs weekly and on dispatch, not on pull
  requests.
- Adopt published `contracts-edge-0.9.11` at
  `390edbd5b2485af0988e02f7827fde778d76ae0a`: vendor all 16 adopted files
  byte-exact and pin every SHA-256. Record root's accepted unchanged report and
  manifest shared v1 freeze at qualified owner `81cbb410`; keep owner availability
  unreleased, historical PROPOSED descriptions and full schema parity.
  Preserve immutable consumer qualification slices and their authority limits;
  new coordinated adoption gates and #27/#28 disposition remain with root.
- Pin verified Edge v0.9.11 (`c764084b3b51c3f7ffde268c039688d35e49c553`),
  default multi-arch index
  `sha256:2476b502855940e28157858fc24008545cb3baeb3084c9610e1d4505cbe0d36e`.
  Roll the existing latest-plus-previous support window to v0.9.11/v0.9.10,
  update paired CLI assertions and only the known generated YAML headers, and
  statically re-audit existing config/MCP contracts. Fresh hosted adoption CI
  remains required; no Alloy crate publication or performance acceptance is granted.
- Correct website and shared-contract adoption references using immutable current
  sources; retain historical website and released r2 claims and pending freeze.
- Refresh the authoritative implementation ledger for #28 with current issue
  states, immutable consumer heads and hosted evidence. Record merged Anvil,
  Foundry, Nexus #519 and GitForgeOps qualification as of 2026-10-04. Record
  Nexus's final `77fdb767` head, all 11 passing checks, merge and completed merge
  push CI; earlier failed/cancelled heads remain historical failed evidence.
  Propose the owner diagnostic-report/service-manifest v1 qualification and
  coordinated freeze for root review as the next canonical release step, pending
  a matching qualified owner commit and canonical documentation/metadata with
  hosted CI. Retain released r2 annotations, pins and schema parity. Document #140's
  shared hosted benchmark preparation separately from #15/#16's external
  dedicated acceptance and #24's owner publishing decisions. Correct stale
  rule coverage, manifest agents, test-count and changelog claims; retain the
  v0.9.10/v0.9.9 Edge window, PROPOSED schemas and unpublished status.
- Anchor all CLI output writes to retained capability directory handles.
  Project and GitForgeOps trees reject internal directory links and retain
  every acquired directory across files; Edge, OpenAPI and diagnostic file
  output retain their parent through exclusive creation or temporary writing
  and replacement. Directory substitution cannot redirect writes through a
  newly planted link. Operator-selected ancestors above the named root remain
  trusted. Add command-level substitution barriers and public CLI controls;
  qualify cap-std/cap-fs-ext 4.0.3 and their published dependency checksums.
  Leave uncertain temporary entries untouched after a failed atomic write;
  preserve I/O exit codes and write context for output-parent failures.
  Addresses the remaining directory race in GHSA-68jq-pr65-chjv / #134;
  unpublished Alloy behavior, with Edge pairing and G01 contracts unchanged.
- Require a configured management bearer token for detailed health, metrics,
  and management OpenAPI/UI even on loopback. Tokenless defaults expose only
  minimal liveness/readiness probes and separately authorized diagnostics.
- Reserve diagnostic count/byte evictions before commit; reject as `fair_share`
  without losing any previous records when the candidate cannot fit admissible
  capacity. Reclaim another tenant's oldest record only if its remaining holding
  still covers the candidate tenant's projected holding; remove the global
  fallback and preserve sole records. Add variable-size, donor, replacement,
  exact-limit, mixed-pressure and concurrent/index regressions (#136).
- Compact depleted diagnostic alias owner tables geometrically, tracking
  allocation capacity across deletion tombstones. Aggregate owner-table
  capacity stays within four slots per live owner, hence per retained record,
  with constant table rounding/control overhead. Charge that owner allowance
  in the byte estimate; keep configured limits and admission policy unchanged.
  Add grow/drain/pair-refresh capacity regressions against the former index
  and variable-length owner/alias stress with bounded compaction scans
  (PR #138 / #136 / #137). The byte estimate remains distinct from process
  memory; individual rebuilds scan one alias allocation under the store lock.
- Give each frontend request immutable locally generated diagnostic ownership.
  Remote request ids and accepted traces remain correlation hints, preserving
  HTTP response ids and trace propagation; matching remote pairs and preclaims
  cannot join another local request or exhaust its 16-attempt cap. Unique local
  lookups stay tenant-scoped; reused external aliases return uniform `404` and
  expire with retained records. Gateway retries have separate reports linked
  by their real traces. Add real trusted-transport and within-request backend
  retry regressions to the existing hosted OS matrix (#137). Shared report
  schema/provenance, Edge pins and G01 are unchanged. These corrections address
  accepted residuals of GHSA-5hmr-6xjc-cpm9 and GHSA-7976-x2f2-r8fc; advisory
  disposition was then pending independent review and hosted CI. These
  changes predate the first release (`publish = false`, MSRV 1.94); no patched
  semver is asserted.
- Shut down all remaining accepted TCP connections at the drain budget through
  owned `socket2` duplicate handles, including TLS, unawaited `OnUpgrade`, and
  unpolled upgrades. Retain permits/counts until application drop, with a bounded
  final wait. Each accepted connection retains one additional socket handle;
  no per-packet overhead is added. Add real-socket regressions to the existing
  Linux/macOS/Windows hosted test matrix. These source changes predate the
  first release; nothing was published.

- Enforce `diagnose --url`'s timeout across the complete service request,
  including response headers and the full body, so a peer cannot extend the
  deadline by periodically sending bytes.
- Add authenticated Edge diagnostic-reference lookup to `diagnose` through
  `--edge-admin-url`, an explicit trusted `--edge-observation` client capture,
  and the environment-only `FERRUM_ALLOY_EDGE_DIAGNOSTICS_TOKEN` credential
  (`diagnostics:read` plus namespace). Validate and bind the released G01 record
  before allowing its new record finding above `likely`; service reports,
  serialized authentication flags, and offline rereads remain unverified.
  Requests use verified TLS or direct literal-loopback HTTP, no redirects or
  environment proxies, bounded time/body, and redacted credentials. Vendor the
  ten released diagnostic-ref fixtures and pin `contracts-edge-0.9.9-r2`.
- Fix HTTP/1.1 responses being cut by `server.idle_timeout_ms` while the
  client was still downloading them. Hyper lets go of a response body as soon
  as it has taken the last chunk, so the rest of a large response could wait
  in Hyper's write buffer with no request counted in flight, and a pause of
  one idle timeout in the client's reading, or in the network, closed the
  connection and truncated the response. An HTTP/1.1 connection whose transport
  cannot take a write is no longer idle; HTTP/2 control writes, including blocked
  PING and SETTINGS acknowledgements, do not defer idle closure;
  `server.write_stall_timeout_ms` still disconnects a client that stops
  reading, now also once its response body has ended. Once the transport has
  accepted the complete response, an idle close can still occur while the
  client reads buffered bytes; that close does not truncate the response.
- Protect CLI output files from symlink redirection with exclusive creation or
  same-directory atomic replacement, and reject pre-existing symlink
  components at or beneath generated output roots, including roots written with
  trailing slashes or `/.`. The directory-handle follow-up above closes the
  check-to-open substitution gap. Ancestors above the named root remain trusted
  path context (see [security notes](docs/security.md#known-gaps)).
- Keep an upgraded (WebSocket) connection's slot with its socket: it now
  counts against `server.max_connections` and in
  `ferrum_alloy_active_connections` until the application drops it, so
  upgraded sessions can no longer outnumber the connection limit. Shutdown
  drains upgraded connections too: still open at `shutdown.drain_timeout_ms`,
  every read and write on them fails and up to 16 tasks waiting on them are
  woken, they are counted in `ferrum_alloy_force_closed_connections_total`,
  and serving waits up to one more second for the application to drop them.
  An upgraded connection held without reading or writing is now shut down
  through its independently owned TCP handle; accounting and descriptors
  remain until the application drops it. Services with many
  long-lived sessions may need a larger `max_connections`.
  Addresses GHSA-p9fc-ggvj-g423.
- Close HTTP/2 connections whose peer withholds `WINDOW_UPDATE` while Hyper
  holds part of a response chunk beyond the flow-control window and the body
  waits for the application: each response chunk handed to Hyper now counts
  as waiting until Hyper takes it for writing or drops it with a reset
  stream, so `server.write_stall_timeout_ms` applies, and a cancelled stream
  leaves nothing counted that could cut a quiet stream on the same
  connection. Addresses GHSA-8cm5-mjvm-778g.
- **Changed default:** `telemetry.request_id.accept_incoming`
  (`RequestIdConfig::accept_incoming`) now defaults to `trusted_peers`, like
  `trace_context.accept_incoming`, instead of `any`. A request id sent by a
  peer the trust classifier does not trust is replaced by a generated one,
  which handlers see and responses echo, so a caller can no longer choose the
  id its request is logged, traced, and retained for diagnostics under. Set
  `any` to keep every caller's id; configuration validation now warns about
  it. **Upgrading behind Ferrum Edge:** Edge's correlation ids are kept only
  when Edge is a trusted peer. List it in `[trust]` (`trust.identities`,
  preferred, or `trust.networks`); retries group by id only when Edge is a
  trusted peer. Setting `accept_incoming = "any"` keeps Edge's ids but files
  them as `untrusted_caller`, bound to their own traces, so Edge's untraced
  retries are split and later attempts are refused as
  `request_id_conflict`, and those records rank below any `trusted_peer` or
  `generated` records under the same id. Otherwise Alloy logs, traces, and
  retains Edge's requests under generated ids that differ from the id Edge
  echoes to its client, and retrieval by that id finds nothing.
- Diagnostic evidence retention is shared fairly between tenants: under the
  count or byte bound, a tenant evicts another tenant's oldest record only
  while that tenant holds more than it, and otherwise its own. One tenant's
  traffic can still evict another tenant's records down to an equal share,
  as a newly active tenant does, but no further. The store no longer keeps
  the slots of records evicted out of order. Its fixed per-record byte
  estimate rises from about 330 to about 770 bytes on 64-bit targets, so a
  `diagnostics.max_bytes` sized for a number of small records now holds
  about half as many (roughly 2.0–2.3 times fewer); a record with the longest
  tenant, id, and route is charged about 2 KiB.
- Retained diagnostic evidence separates generated, transport-supplied,
  and direct caller request ids and prefers generated ids in lookup. Records
  under a tenant, origin, and id must share trace identity and provenance;
  conflicts are skipped, counted, and noted in reports. Matching attempts
  remain capped at 16, with oldest-attempt eviction and tenant fair sharing.
  Reports carry `request_id_origin` on each `alloy.response` event.
- Harden the diagnostics reader against hostile reports and OTLP files.
  `parse_offline` now discards supplied findings after checking their count
  and shape, so `ParsedReport.report.findings` is always empty and findings
  come only from `analyze` (behavior change for library callers; the warning
  now says the findings were discarded). The pre-validation string-length
  walk formats a location only for an error, so long keys above a wide array
  no longer multiply its work. Parser error locations escape control
  characters and Unicode line separators in keys. OTLP `max_spans` now
  counts every span entry read, valid or not. `render_text` writes control characters other than tab and
  Unicode line separators inside report, finding, and warning values as
  escape sequences (`\n`, `\u{1b}`, `\u{2028}`, ...), so a value cannot
  forge lines or terminal controls in human-readable output, including for
  library callers. Addresses
  GHSA-wf6p-cw5w-h579, GHSA-65px-xjrq-gq7m, GHSA-7cjx-8mc3-p2gx, and
  GHSA-h3m2-gxq9-62h7.
- Reject service manifest proxy IDs when a generated upstream or plugin ID
  would exceed Ferrum Edge's 254-character resource ID limit.
- Correct `alloy.response.body.bytes`: it counts the data-frame payload bytes
  handed to Hyper after the response's inner layers ran, so with compression
  enabled it reports the compressed frame payload. It excludes HTTP framing and
  TLS overhead and is not proof the client received it.
- Correct the documented `x-ferrum-mcp` validation scope: a disabled
  document-level extension still checks top-level closed keys, the `enabled`
  boolean type, and per-operation metadata, while `endpoint`, `namespace`,
  `include`, `exclude`, `limits`, and `forward_request_headers` are validated
  only when it is enabled. Add adjacent disabled/enabled tests.
- Pin Ferrum Edge v0.9.10 and keep v0.9.9 as the previous supported release.
  Re-audit Edge #5954: MCP request charset checks and fail-closed handling for
  uninspectable or over-nested JSON-RPC batches do not change contracts Alloy
  consumes. The `X-Gateway-Error` vocabulary remains the same eight tokens,
  and the ferrum-contracts pin remains `contracts-edge-0.9.9`.
- Document the central ferrum-contracts store, vendor and pin the diagnostic-ref v1 schema, and correct the shared `[agents]` schema status.
- Interpret Ferrum Edge v0.9.9 backend attempt spans for per-attempt timing,
  connection setup, and connection reuse; preserve the v0.9.8 multiple-attempt
  behavior when attempt spans are absent. Rule `alloy.r003` (now version 3)
  compares each attempt with the service request under it, reports a service
  that outlasted its attempt as conflicting evidence, and treats an attempt
  span without both timestamps as unavailable. A buffered attempt is compared
  only when it carries `gateway.backend.connection.reused`, because Edge's
  HTTP/3 bridge to an HTTP/1.1 or HTTP/2 backend can end a buffered attempt at
  its response head.
- Rules `alloy.r001` (now version 3) and `alloy.r004` (now version 4): bumped
  for the attempt-span linkage added in #111, which changed their wording for
  every input and their output on Edge v0.9.9 input.
- Retry backoff is not attributed: Edge v0.9.9 states only that backoff falls
  between attempt spans and exports no backoff duration, so Alloy derives
  none from the gap between them. This is deferred until Edge measures it.
