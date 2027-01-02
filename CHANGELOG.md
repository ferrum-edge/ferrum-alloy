# Changelog

All notable changes to Ferrum Alloy are recorded here. From `1.0.0` onward,
releases follow [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html)
under the [stability policy](docs/release.md#stability-policy).

## [Unreleased]

### Upgrade notes

- **A route of yours at `<openapi.ui_path>/THIRD-PARTY-NOTICES.txt`** (by default
  `/docs/THIRD-PARTY-NOTICES.txt`). With the `openapi-ui` feature, `openapi.ui`
  and `openapi.public`, Alloy now serves this path itself, so startup fails with
  `AlloyError::ShadowedRoute` if one of your routes matches it. Move the route, or
  set another `openapi.ui_path`.
- **License checks.** The license expression of `ferrum-alloy` now names every
  license in the bundled Swagger UI. An allow list such as `cargo deny`'s may need
  `BSD-2-Clause`, `ISC`, `0BSD`, `Unlicense` and `CC-BY-SA-4.0` for this crate.
  `CC-BY-SA-4.0` is the license of the Entypo+ icons, which `1.7.0` and earlier
  contain too.

### Changed

- **License:** Ferrum Alloy is now licensed under the Apache License 2.0
  instead of PolyForm Noncommercial 1.0.0, so commercial use no longer needs a
  separate license. `LICENSE-COMMERCIAL.md` is removed. The crates declare
  `Apache-2.0`; `ferrum-alloy` declares
  `Apache-2.0 AND MIT AND BSD-3-Clause AND BSD-2-Clause AND ISC AND 0BSD AND Unlicense AND CC-BY-SA-4.0`
  for its bundled Swagger UI, which keeps its own terms. Releases up to and
  including `1.7.0` were published under PolyForm Noncommercial 1.0.0.

### Fixed

- **Third-party notices of the bundled Swagger UI.** The upstream license file
  names some packages in the Swagger UI 5.33.0 bundle without their full notices
  and omits others. `ferrum-alloy` now packages
  `assets/swagger-ui/THIRD-PARTY-NOTICES.txt` with the full notice of every
  package found in the bundle and the stylesheet, and of the icons and RFC
  grammars copied into them. With `openapi-ui`, it is
  compiled in and served at `<openapi.ui_path>/THIRD-PARTY-NOTICES.txt`, under
  the UI's access policy. The crate's license expression gains `BSD-2-Clause`,
  `ISC`, `0BSD`, `Unlicense` and `CC-BY-SA-4.0`.
  Releases up to and including `1.7.0` have the incomplete notices; if you
  distribute a binary built with `openapi-ui` from one of them, ship this file
  with it.

## [1.7.0] - 2026-12-31

Minor release of Ferrum Alloy on the 1.x line, distributed as the annotated
Git tag `v1.7.0` and on crates.io (the five library and CLI crates). Release
notes: [docs/releases/v1.7.0.md](docs/releases/v1.7.0.md).

- **Ferrum Edge support window.** Alloy `1.7.0` supports Ferrum Edge `v1.7.0`
  (`4b510626b22ca87b3625f7d3db5a550a617899a8`, the new contract baseline) and
  `v1.6.0` (`2c97e5870c91b6bef1e553496b6722a6fdb5f832`, the previous release),
  with the `contracts-edge-1.7.0` pin. `v1.5.0` leaves the window, and Ferrum
  Edge `0.x` stays unsupported.
- **MSRV** is unchanged at Rust 1.94. No public API, CLI option, configuration
  key or wire contract is removed or deprecated in this release.

### Upgrade notes

`1.7.0` accepts every setting and document that `1.6.0` accepted. There are no
new settings. The first two notes are for services, the others for gateways.

- **A `DiagnosticsAuthorizer` that blocks its thread.** If it needs more than 5 seconds from the call to its answer, the
  diagnostics request is now refused with `404`, also when the answer is a grant. Move blocking work to
  `tokio::task::spawn_blocking`. Services without the `diagnostics` feature are not affected.
- **Clients that compare cut problem text.** A `detail`, or a `field` or `message` of a validation error, that Alloy cuts
  is now a few bytes shorter. Compare the `type`, which is stable, instead of the text.
- **Ferrum Edge `v1.5.0` is outside the support window.** Upgrade the gateway to `v1.7.0` or `v1.6.0`. Generated Edge
  configuration names `v1.7.0` in its header comment; the generated resources are unchanged.
- **Ferrum Edge `v1.7.0` fixes a vulnerability.** In `v1.6.0` and earlier, one AI request can use up the memory of a
  gateway that has a route with `ai_semantic_cache`, or with `ai_semantic_firewall` and request inspection
  ([GHSA-7qw3-mh9h-85g8](https://github.com/ferrum-edge/ferrum-edge/security/advisories/GHSA-7qw3-mh9h-85g8)). Upgrade
  such a gateway to `v1.7.0`. `ferrum-alloy edge export` writes neither plugin.
- **The AI plugins of Ferrum Edge `v1.7.0` read more text.** They can refuse AI requests and answers that `v1.6.0` let
  through, and `ai_semantic_firewall` sends more text to its embedding provider. If your gateway uses AI plugins, read the
  [Edge upgrade guide](https://github.com/ferrum-edge/ferrum-edge/blob/v1.7.0/docs/upgrade_guide.md#upgrading-to-170)
  before you upgrade it. `edge export` writes no AI plugin.
- **From Ferrum Edge `v1.5.0` or earlier**, the gateway notes of [Alloy `1.6.0`](#160---2026-12-30) apply too: refused
  configuration, removed request trailers and, from `v1.4.0` or earlier, a database migration.

### Changed

- Moved the Ferrum Edge support window to `v1.7.0` and `v1.6.0` (above). The demo stack, the generated configuration
  headers and `contract::EDGE_RELEASE` follow the new baseline. A static re-audit of `v1.6.0..v1.7.0` found that only AI
  plugins changed, and nothing that Alloy relies on ([inventory](docs/edge-contract-inventory.md#revisions-inspected)).
- Adopted `contracts-edge-1.7.0` across the same 35 pinned files. Only the three Edge vocabularies changed, in their Edge
  provenance and version numbers, and the two gateway vocabularies in their `main_branch_delta`.

### Fixed

- **Late answers of a diagnostics authorizer.** A `DiagnosticsAuthorizer` that blocked its thread, in the call or while
  its future was polled, could take longer than the documented 5 seconds and still grant access to a tenant's evidence.
  The 5 seconds now run from the call to the answer, and a later answer gets the uniform `404` and counts as
  `ferrum_alloy_diagnostics_authorizer_failures_total{reason="timeout"}`. Alloy cannot interrupt an authorizer that
  blocks its thread. If yours does blocking work, move it to `tokio::task::spawn_blocking`
  ([security](docs/security.md#diagnostic-retrieval)). A panic while the authorizer's future is dropped now denies and
  is counted too, like any other panic of the authorizer.
- **Length of sanitized problem text.** `detail`, and the `field` and `message` of validation errors, could be up to 259
  bytes when a long text was cut, because the ellipsis was added after the documented 256. They now have at most 256
  bytes, so a cut text keeps slightly less of the input. A client that compares the exact cut text must be updated.

## [1.6.0] - 2026-12-30

Minor release of Ferrum Alloy on the 1.x line, distributed as the annotated
Git tag `v1.6.0` and on crates.io (the five library and CLI crates). Release
notes: [docs/releases/v1.6.0.md](docs/releases/v1.6.0.md).

- **Ferrum Edge support window.** Alloy `1.6.0` supports Ferrum Edge `v1.6.0`
  (`2c97e5870c91b6bef1e553496b6722a6fdb5f832`, the new contract baseline) and
  `v1.5.0` (`bb0ac8d7ef7b4730503da236ac2ec4ede0a83366`, the previous release),
  with the `contracts-edge-1.6.0` pin. `v1.4.0` leaves the window, and Ferrum
  Edge `0.x` stays unsupported.
- **MSRV** is unchanged at Rust 1.94. No public API, CLI option, configuration
  key or wire contract is removed or deprecated in this release.

### Upgrade notes

`1.6.0` accepts every setting and document that `1.5.0` accepted. There are no
new settings.

- **Ferrum Edge `v1.4.0` is outside the support window.** Upgrade the gateway to `v1.6.0` or `v1.5.0`. Generated Edge
  configuration names `v1.6.0` in its header comment; the generated resources are unchanged.
- **Ferrum Edge `v1.6.0` refuses configuration that `v1.5.0` accepted.** This covers some mesh policies, Istio resources,
  HTTPRoutes, FIPS settings and AI plugins. What `ferrum-alloy edge export` writes is not affected. If your gateway also
  has other configuration, check it before you upgrade the gateway
  ([Edge upgrade guide](https://github.com/ferrum-edge/ferrum-edge/blob/v1.6.0/docs/upgrade_guide.md#upgrading-to-160)).
- **Request trailers behind Ferrum Edge `v1.6.0`.** Edge removes every request trailer whose name starts with
  `x-forwarded-`, in any case and also with `_` instead of `-`; `v1.5.0` removed only three of these names. A gRPC-Web
  request that Edge's `grpc_web` plugin translates is refused if it has such a trailer, and does not reach your service.
  Alloy reads no request trailer. Rename such a trailer before you upgrade the gateway if a handler reads it or a
  gRPC-Web client sends it. Request headers are not affected.
- **From Ferrum Edge `v1.4.0`, back up the gateway's database first.** The upgrade runs the migration of `v1.5.0`, and
  `v1.4.0` refuses to start on the migrated database. `v1.6.0` has no migration of its own, and gateways in `file` mode
  have no database.

### Changed

- Moved the Ferrum Edge support window to `v1.6.0` and `v1.5.0` (above). The demo stack, the generated configuration
  headers and `contract::EDGE_RELEASE` follow the new baseline. A static re-audit of `v1.5.0..v1.6.0` found no change to
  any `X-Gateway-Error` token or meaning, error class, gateway header name, span attribute, request-ID grammar,
  rejection phase or exported field ([inventory](docs/edge-contract-inventory.md#revisions-inspected)).
- Adopted `contracts-edge-1.6.0` across the same 35 pinned files. Only the three Edge vocabularies changed, in their Edge
  provenance and version numbers, and the two gateway vocabularies in their `main_branch_delta` and one note each: on
  request trailers (above), and that the error values are unchanged.

### Fixed

- Documentation. `docs/configuration.md` now has a reference of every metric on
  `/metrics` with its type, labels and label values, names the clients that use `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`
  and `NO_PROXY`, lists the `OTEL_SPAN_*_COUNT_LIMIT` variables that the
  OpenTelemetry SDK reads, says which limits refuse zero, and shows how to
  register an OpenAPI document. `docs/security.md` lists every Problem Details
  type with its status and cause. The getting-started guide says that `/health`
  and `/metrics` need `management.token`, and how to regenerate `edge.yaml` and
  to use `new --path` and `openapi export --project`.
- The [stability policy](docs/release.md#stability-policy) now names the proxy
  and span limit variables, because it covers every documented variable.
- The `# HELP` text of `ferrum_alloy_telemetry_spans_lost_total` no longer says
  that every span was lost before export: a failed export and a stopped export
  worker count too. The metric itself is unchanged.

## [1.5.0] - 2026-12-29

Minor release of Ferrum Alloy on the 1.x line, distributed as the annotated
Git tag `v1.5.0` and on crates.io (the five library and CLI crates). Release
notes: [docs/releases/v1.5.0.md](docs/releases/v1.5.0.md).

- **Ferrum Edge support window.** Alloy `1.5.0` supports Ferrum Edge `v1.5.0`
  (`bb0ac8d7ef7b4730503da236ac2ec4ede0a83366`, the new contract baseline) and
  `v1.4.0` (`51db83be5d135b3d0351914a5555d52622a98865`, the previous release),
  with the `contracts-edge-1.5.0` pin. `v1.3.0` leaves the window, and Ferrum
  Edge `0.x` stays unsupported.
- **MSRV** is unchanged at Rust 1.94. No public API, CLI option, configuration
  key or wire contract is removed or deprecated in this release.

### Upgrade notes

`1.5.0` accepts every setting and document that `1.4.0` accepted. There are no
new settings.

- **Ferrum Edge `v1.3.0` is outside the support window.** Upgrade the gateway to `v1.5.0` or `v1.4.0`. Generated Edge
  configuration names `v1.5.0` in its header comment; the generated resources are unchanged.
- **Ferrum Edge `v1.5.0` changes its database.** If your gateway uses one, back it up before you upgrade the gateway:
  `v1.4.0` refuses to start on the migrated database
  ([Edge upgrade guide](https://github.com/ferrum-edge/ferrum-edge/blob/v1.5.0/docs/upgrade_guide.md#upgrading-to-150)).
  Gateways in `file` mode have no database.

### Changed

- Moved the Ferrum Edge support window to `v1.5.0` and `v1.4.0` (above). The demo stack, the generated configuration
  headers and `contract::EDGE_RELEASE` follow the new baseline. A static re-audit of `v1.4.0..v1.5.0` found no change to
  any `X-Gateway-Error` token or meaning, error class, gateway header, span attribute, request-ID grammar, rejection
  phase or exported field ([inventory](docs/edge-contract-inventory.md#revisions-inspected)).
- Adopted `contracts-edge-1.5.0` across the same 35 pinned files. Only the three Edge vocabularies changed, in their Edge
  provenance and version numbers, and the two gateway vocabularies in their `main_branch_delta`.

### Fixed

- **CLI messages and control characters.** Usage errors, and the human-readable output of `check`,
  `openapi export --check`, and `new`, no longer repeat control and Unicode format characters of an
  argument or path; they show `?` instead, and usage errors keep their colors. A line break in an
  argument or path is written as `\n` or `\r` in the CLI's messages on stdout and stderr. `new`,
  `edge export`, and `openapi export` leave out a command to copy when its path has such characters,
  because the shown form would name another path. Exit codes, JSON output, and printed documents are
  unchanged.

### Security

- `libsqlite3-sys` in `Cargo.lock` moves from `0.37.0` to `0.40.0` (RUSTSEC-2026-0459). It is an entry
  of sqlx's unused SQLite driver: no Alloy feature compiles it, so no build was affected.

## [1.4.0] - 2026-12-26

Minor release of Ferrum Alloy on the 1.x line, distributed as the annotated
Git tag `v1.4.0` and on crates.io (the five library and CLI crates). Release
notes: [docs/releases/v1.4.0.md](docs/releases/v1.4.0.md).

- **Ferrum Edge support window.** Alloy `1.4.0` supports Ferrum Edge `v1.4.0`
  (`51db83be5d135b3d0351914a5555d52622a98865`, the new contract baseline) and
  `v1.3.0` (`31b54427a73511f4702121b35bbc8f4b194f2718`, the previous release),
  with the `contracts-edge-1.4.0` pin. `v1.2.1` leaves the window, and Ferrum
  Edge `0.x` stays unsupported.
- **MSRV** is unchanged at Rust 1.94. No public API, CLI option, configuration
  key or wire contract is removed or deprecated in this release.

### Upgrade notes

`1.4.0` refuses these settings and documents, which `1.3.0` accepted. There are
no new settings.

- **Health and OpenAPI paths that no request can match are refused.** `health.liveness_path`, `health.readiness_path` and
  `openapi.path` may not contain `?`, `#` or another character that a request path cannot carry, such as `<` or a control
  character, and may be at most 65,534 bytes long. `1.3.0` accepted such paths but never served them: with `?` or `#`,
  the request got `404`; with the other characters or a longer path, the HTTP parser refused it. Remove the query or
  fragment, percent-encode the character, or shorten the path. (#429)
- **Diagnostic reports with a major version not spelled `1`, or with attempt 0, are refused.** Write the major of
  `schema_version` as `1`, not `01`. `scope.attempt` starts at 1; leave it out when unknown. (#436)
- **A service manifest `schema_version` with a sign, such as `+1.0`, is refused.** Write `1.0`. (#431)
- **Ferrum Edge `v1.2.1` is outside the support window.** Upgrade the gateway to `v1.4.0` or `v1.3.0`. Generated Edge
  configuration names `v1.4.0` in its header comment; the generated resources are unchanged.

### Added

- `Metrics::prometheus_snapshot` and `metrics::PrometheusSnapshot` in `ferrum-alloy-telemetry` render the Prometheus text
  in bounded batches, so an async caller can yield between them. (#438)

### Changed

- Moved the Ferrum Edge support window to `v1.4.0` and `v1.3.0` (above). The demo stack, the generated configuration
  headers and `contract::EDGE_RELEASE` follow the new baseline. A static re-audit of `v1.3.0..v1.4.0` found no change to
  any `X-Gateway-Error` token or meaning, gateway header, span attribute, request-ID grammar, rejection phase or exported
  field ([inventory](docs/edge-contract-inventory.md#revisions-inspected)). Edge `v1.4.0` reports three kinds of failure
  under another existing error class; Alloy's explanations hold for both supported releases.
- Adopted `contracts-edge-1.4.0` across the same 35 pinned files. Only the three Edge vocabularies changed: the meanings
  of three error classes, notes, Edge provenance and version numbers.
- With `--format json`, `check`, `diagnose` and `version` print one JSON document on stdout for every failure too. A
  failure without a result prints `{"errors": [...]}`. For rejected arguments, that document names the option or kind of
  problem, the reason and any valid choices, never the rejected text or the path or URL given. Exit codes are
  unchanged. (#434)
- `/metrics` formats large registries in steps that yield to other requests, and renders at most two scrapes at once;
  further ones wait. (#438)
- Requests past the metric series cap, and route templates past the interner cap, no longer take a global write lock.
  (#427)
- An evidence store whose records have all expired is emptied in one step. The records are freed outside its lock,
  except when another thread is still freeing earlier ones. (#430)
- `ferrum-alloy diagnose --otlp` builds only the selected trace's spans, and none for `--list-traces`. (#432)
- `ferrum-alloy diagnose` no longer copies findings or walks JSON output when no credential is configured. (#440)
- The Edge policy classifies each header name once when stripping gateway-written headers, and not at all for verified
  handoff. (#439)

### Fixed

- `check --format json` reports an unknown `--features` name as JSON with `valid: false`. (#434)
- `ServiceManifest` serialized as JSON leaves out absent options instead of writing `null`, which its own v1 schema
  refuses. `null` is still read. Absent options are now left out by every serde format, so a positional format that does
  not describe itself cannot round-trip a manifest that omits one; the contract is JSON. (#431)
- `ferrum-alloy new` refuses names whose project could not compile: its dependencies (`serde-json`, `http-body-util`, and
  `url` with `http-client`) and modules its starters import (`auth`, `header`, `db`, `postgres`, `upstream`, each only
  with the starter that uses it). (#428)
- Documentation: the existing-application guide lists `tower` (#437), the configuration guide says that an explicit
  `AlloyConfig` skips builder overrides (#433), and the service manifest rustdoc no longer calls Alloy Git-only (#435).

## [1.3.0] - 2026-12-24

Minor release of Ferrum Alloy on the 1.x line, distributed as the annotated
Git tag `v1.3.0` and on crates.io (the five library and CLI crates). Release
notes: [docs/releases/v1.3.0.md](docs/releases/v1.3.0.md).

- **Ferrum Edge support window.** Alloy `1.3.0` supports Ferrum Edge `v1.3.0`
  (`31b54427a73511f4702121b35bbc8f4b194f2718`, the new contract baseline) and
  `v1.2.1` (`39f4422d16d24aac8e246648900b9c58b72f1d1d`, the previous release),
  with the `contracts-edge-1.3.0` pin. `v1.2.0` and `v1.1.1` leave the window,
  and Ferrum Edge `0.x` stays unsupported.
- **MSRV** is unchanged at Rust 1.94. No public API, CLI option, configuration
  key or wire contract is removed or deprecated in this release.

### Upgrade notes

These requests, connections and documents are refused or read differently than
in `1.2.0`. A configuration file that `1.2.0` accepts still loads, and every
new setting is off by default.

- **An HTTP/2 request body cut short with `NO_ERROR` fails the read.** When a
  client resets the stream with that code before the end of the body, `1.2.0`
  with Hyper 1.13.0 or older reported the end of the body. Hyper 1.13.1, now
  required, reports an error. `Json` answers `400`, and a handler that reads
  the body itself gets the error. Complete bodies are read as before. A client
  that relied on the old behaviour must end its stream. A service that stays
  on Alloy `1.2.0` gets the same change with `cargo update -p hyper`.
- **`database.url` with a loopback host and another machine's address needs
  TLS.** SQLx connects to `hostaddr` in the URL or, without one, to
  `PGHOSTADDR` in the environment, not to the host. `1.2.0` looked only at the
  host, took such a server for local and did not require TLS. Now an unset
  `sslmode` or `sslmode=prefer` is raised to `require`, as for any other remote
  server, and `disable` or `allow` logs the plaintext warning. If the server
  has no TLS, add it, or set `sslmode=disable` explicitly.
- **`hostaddr` and `PGHOSTADDR` win over a socket that nobody named.** With a
  URL without a host, such as `postgres:///orders?hostaddr=192.0.2.10`, `1.2.0`
  with SQLx 0.9.1 opened a PostgreSQL socket it found in one of the usual
  directories. Alloy now connects to the address, and the TLS rule above
  applies. To use the socket, name its directory in the URL
  (`?host=/var/run/postgresql`) or in `PGHOST`.
- **Only if your lockfile holds SQLx 0.9.0:** Alloy now requires 0.9.1, which
  reads these differently.
  - `hostaddr` in the URL no longer replaces the host name. `verify-full` checks
    the certificate against the host name instead of the address, and the
    password file is searched for the host name. A URL with a DNS host name, a
    loopback `hostaddr` and no `sslmode` no longer counts as local, so it needs
    TLS on the server or an explicit `sslmode=disable`.
  - `PGHOSTADDR` now also applies to a URL that names a host; 0.9.0 ignored it
    there. A value that is not an IP address is now ignored; 0.9.0 used it as
    the host. Remove the variable, or set it to the address you mean.
  - A migrations folder with a `.sql` file that is not named
    `<version>_<description>.sql` is refused, and `sqlx::migrate!` no longer
    compiles. 0.9.0 skipped the file. Move such scripts to another folder, and
    leave applied migrations as they are.
- **Only if your lockfile holds Hyper older than 1.13.0:** the update also
  brings the fixes of Hyper 1.12.0 and 1.13.0
  ([changelog](https://github.com/hyperium/hyper/blob/v1.13.1/CHANGELOG.md)).
  Two can be seen by HTTP/1.1 clients. A `Connection: close` line now closes the
  connection even if a later line says `keep-alive`. A response sent in one
  piece that is shorter than the `Content-Length` the handler set now closes the
  connection, where the client could wait for the rest. Set the right length,
  or none.
- **The checks on `servers` cover every document with agent tools
  (`x-ferrum-mcp`).** `agents::lint` and `ferrum-alloy openapi export` skipped
  them in an export without a manifest, and for `servers` lists that no
  operation uses, and wrote documents that Ferrum Edge refuses. They now
  refuse, in every list, a server URL over 2,048 bytes, as written or once its
  variables are replaced; more than 16 MiB for all server URLs together; and a
  variable default with `{`, `}`, `?` or `#`. The export, also with `--check`,
  exits with 3 and names the place. Shorten the URL, or write the final value
  as the default.
- **`diagnostics.max_bytes` holds slightly fewer records.** The store counts
  about 90 bytes more per record, so a store at its limit keeps about 6% fewer
  small records. Raise the value if you need the old number.
- **Set the new keys only once every instance and the CLI run `1.3.0`.** Older
  releases refuse `database.ping_after_idle_ms`,
  `auth.jwt.max_remembered_tokens` and their environment variables as unknown.
  Remove them before you roll back.
- **Ferrum Edge `v1.2.0` and `v1.1.1` are outside the support window.** Upgrade
  the gateway to `v1.3.0` or `v1.2.1`. Generated Edge configuration names
  `v1.3.0` in its header comment; the generated resources are unchanged.
- **Finding rules have new versions:** `alloy.r001` is 4, `alloy.r007` is 6 and
  `alloy.r009` is 2. Update anything that compares `rule_version`.

### Added

- **`database.ping_after_idle_ms`**
  (`FERRUM_ALLOY_DATABASE_PING_AFTER_IDLE_MS`): ping a pooled PostgreSQL
  connection when it is handed out only if the pool reports it idle for at
  least this long, which saves a busy service one database round trip per
  acquire. The default, `0`, pings on every acquire as before. `1000` is
  recommended; a dead connection handed out without a ping then fails the query
  that picks it up (see
  [configuration](docs/configuration.md#database-feature-postgres)). The
  `alloy.toml` that `ferrum-alloy new --with postgres` writes suggests it,
  commented out.
- **`auth.jwt.max_remembered_tokens`**
  (`FERRUM_ALLOY_JWT_MAX_REMEMBERED_TOKENS`) lets JWT verification (`jwt`)
  remember verified tokens, so that a token in repeated use needs no signature
  check on every request. **It is off by default (`0`)**: every request is
  verified in full, as before, and nothing is retained. `1024` is the
  recommended value to turn it on, 16,384 the most.
  - An accepted token can be remembered once it is used again, by its SHA-256
    digest and only for the key set that verified it. Key-set freshness and
    refreshes, `exp`, `nbf` and the authorizer still apply to every request.
  - In benchmarks on hosted CI runners, an endpoint that does almost nothing
    else used 81% to 82% less service CPU per request for one repeated RS256
    token, 92% less for ES256 and 68% to 73% less for EdDSA. With tokens that
    were never found again, it used up to about 1.4% more than with the setting
    off.
  - The claims of remembered tokens stay in process memory until another
    token takes their place or the key set is refreshed. Leave it off if that
    is not acceptable, or if your application installs its own `jsonwebtoken`
    `CryptoProvider` whose verifier may change its answer for the same key and
    token ([security](docs/security.md#jwt--jwks-feature-jwt)).

### Changed

- Moved the Ferrum Edge support window to `v1.3.0` and `v1.2.1` (above). The
  demo stack, the generated configuration headers and `contract::EDGE_RELEASE`
  follow the new baseline. A static re-audit of `v1.2.0..v1.3.0` found no change
  to any `X-Gateway-Error` token or meaning, gateway header, span attribute,
  request-ID grammar, rejection phase or exported field
  ([inventory](docs/edge-contract-inventory.md#revisions-inspected)).
- Edge `v1.3.0` uses two error classes in more cases, and Alloy's explanations
  hold for both supported releases: a backend HTTP/2 reset with `NO_ERROR` that
  cuts a response short is `protocol_error` (`v1.2.1` passed the shortened
  response on as complete), and a new HTTP/1.1 connection that the backend
  closes before the request is sent is `connection_pool_error` with the token
  `connection_failure`, where `v1.2.1` could report `connection_closed` or
  `connection_reset` with `backend_error`.
- Adopted `contracts-edge-1.3.0` across the same 35 pinned files. Only the
  three Edge vocabularies changed: the meanings of these two classes, notes,
  Edge provenance and version numbers.
- `ferrum-alloy openapi export` exports the root route of an `api.public_path`
  that ends in `/` with `api.strip_public_path = false` as the key `/`; it
  refused it before. With `public_path = "/api/"` and `service_base_path =
  "/internal/"` that is `/internal/api/`. The route without the trailing `/`
  (`/internal/api`) is still refused, because Ferrum Edge answers 404 for `/api`,
  and the error names the path to serve instead. An agent tool for the exported
  route needs Ferrum Edge v1.2.0 or newer; older `1.x` releases, outside the
  support window, read its key `/` as `/api`.
- `postgres::readiness` acquires again and retries its `SELECT 1` when a reused
  connection returns a connection error, so a dead connection alone no longer
  reports a reachable database not ready. An error on a connection opened for
  the check is final. In a pool that `postgres::connect` did not build, the
  check cannot tell the two apart and retries at most as often as the pool had
  idle connections when it started. This applies whatever
  `ping_after_idle_ms` is. `health.check_timeout_ms` still
  bounds the whole check.
- **Fewer allocations per request.** In the benchmark's small `GET` over a
  kept-alive connection, `AlloyApp`'s defaults make 13 fewer heap allocations
  per HTTP/1.1 request (48 to 35, 15 of them without Alloy) and 14 fewer over
  h2c. Its limit and normalization layers no longer box their futures, an empty
  request body is no longer wrapped, and the request id, route label and span
  name are shared instead of copied. The public services in `limits` and
  `normalize` keep their boxed future types, and the body limit still counts
  every body that has not ended, whatever length it reports. Measurements:
  [docs/benchmarks.md](docs/benchmarks.md#request-allocations-2026-12-22).
- **JSON logs scan for characters to escape a word at a time.** Field
  names, values, targets, and span names are checked eight bytes at once
  instead of one. The log lines are unchanged.
- The `postgres` feature requires SQLx 0.9.1. SQLx 0.9.0 fails a query that
  finds a notification on a connection where `LISTEN` was run, and a nonzero
  `ping_after_idle_ms` would expose that more often.
- CI, releases and the demo image build with Rust 1.100.1 (was 1.98.1).
- `jwt` now depends on `ring` directly, which it already used through
  `http-client`.
- `ferrum-alloy-edge` no longer depends on `ferrum-alloy-diagnostics`, which
  only its tests use. Its public API is unchanged.

### Fixed

- An HTTP/2 request body that the client cuts short by resetting the stream with
  `NO_ERROR` now fails the read, whatever `Content-Length` declared, instead of
  looking like a complete body. Alloy requires Hyper 1.13.1 for it.
- `postgres::connect` decides whether a server is local by the address SQLx
  connects to as well as by the host (#416), and no longer opens a local Unix
  socket in place of the address that `hostaddr` or `PGHOSTADDR` names. A socket
  that the URL or `PGHOST` names still wins.
- `agents::lint` and `ferrum-alloy openapi export` apply the checks on `servers`
  to every document that enables `x-ferrum-mcp`.
- A handler future that panics is dropped before the panic response is sent. In
  a build with `diagnostics` alone, the report of a `HEAD` request to such a
  handler lacked its cancelled operation, and a permit or a pooled connection
  could be held for slightly longer than the request.
- Diagnostic findings: the `connection_failure` explanation (`alloy.r007`) no
  longer says that the gateway got no connection, since Ferrum Edge also sends
  the token when a connected backend refuses the request unprocessed or closes
  the connection before the request is sent. Rules `alloy.r001` and
  `alloy.r009` have new versions because Alloy `v1.2.0` recognized more
  rejection phases and error classes under the old ones.
- `ferrum-alloy openapi export` names the public path with its trailing `/` when
  it refuses a root route under a `public_path` such as `/api/`, and so does
  `agents::lint` when that route is inside the MCP endpoint, as the supported
  Ferrum Edge releases compose it.
- GitHub release pages: relative links in the release notes now point to the
  files at the release tag.

## [1.2.0] - 2026-12-22

Minor release of Ferrum Alloy on the 1.x line, distributed as the annotated
Git tag `v1.2.0` and on crates.io (the five library and CLI crates). Release
notes: [docs/releases/v1.2.0.md](docs/releases/v1.2.0.md).

- **Ferrum Edge support window.** Alloy `1.2.0` supports Ferrum Edge `v1.2.0`
  (`409d89d65fa3df52f014e669d43735337dbd9865`, the new contract baseline) and
  `v1.1.1` (`ff9cd8e0fc4a1456505d378d922773e9b3fbdb13`, the previous release),
  with the `contracts-edge-1.2.0` pin. `v1.1.0` and `v1.0.1` leave the window,
  and Ferrum Edge `0.x` stays unsupported.
- **MSRV** is unchanged at Rust 1.94. No public API, CLI option, configuration
  key or wire contract is removed or deprecated in this release.

### Upgrade notes

Dependency updates in this release (`http` 1.6.0, `ipnet` 2.12.3, `rustls`
0.23.48) and the #392 check refuse or read differently some configurations
that `1.1.x` accepted. Each refused value was invalid or unused: it is now
reported by `ferrum-alloy check` and fails `AlloyApp::prepare()` (or loading
the configuration) with the key named, instead of being silently ignored.
Fix the value before upgrading. The workspace now requires these versions
(`http` 1.6.0, `ipnet` 2.12.3, `rustls` 0.23.48), so an application's
lockfile cannot keep the old behaviour by holding an older one (#404).

- **`cors.allowed_origins` entries must be ASCII.** `http` 1.6.0 refuses
  every non-ASCII character in a header value built from a string, so an
  entry such as `https://café.example` (also through
  `FERRUM_ALLOY_CORS_ALLOWED_ORIGINS`) fails with `cors.allowed_origins[N] is
  not ASCII`. `1.1.x` accepted it, but it never matched: browsers send an
  internationalized host in `Origin` in its punycode form. Write it that way
  (`https://xn--caf-dma.example`).
- **CIDR entries take no leading-zero IPv4 octets and no IPv6 `::` that
  stands for no group.** `ipnet` 2.12.3 refuses `010.0.0.0/8`, an embedded
  `::ffff:010.0.0.1/128`, and an IPv6 network with eight groups besides `::`
  (`1:2:3:4::5:6:7:8/128`) in `trust.networks`
  (`FERRUM_ALLOY_TRUSTED_NETWORKS`),
  `management.rate_limit.exempt_networks`
  (`FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_EXEMPT_NETWORKS`) and
  `edge.trusted_proxies`. The configuration fails to load with `invalid IP
  address syntax` and the key. `1.1.x` read a leading-zero octet as decimal
  (`010` as 10), which other tools read as octal. Drop the leading zeros
  (`10.0.0.0/8`) and write IPv6 in standard form. Ferrum Edge's
  `FERRUM_TRUSTED_PROXIES` already refuses both forms, so an
  `edge.trusted_proxies` written that way could not equal Edge's list.
- **Non-ASCII OTLP header values are dropped.** The OpenTelemetry
  exporter builds the headers from `OTEL_EXPORTER_OTLP_TRACES_HEADERS` and
  `OTEL_EXPORTER_OTLP_HEADERS` with `HeaderValue::from_str` and skips any it
  cannot build, so with `http` 1.6.0 a value that is not ASCII after
  percent-decoding (for example `x-tenant=caf%C3%A9`) is no longer sent.
  Startup still succeeds, and a collector that requires the header rejects
  the exports. Alloy does not read these variables itself; keep their
  values ASCII.
- **A set `logging.filter` is validated in every telemetry mode.** Since
  #392, `check` and `prepare()` refuse a `logging.filter` that `EnvFilter`
  cannot parse. Under `TelemetryInit::ApplicationOwned`, and under
  `TelemetryInit::Auto` when a subscriber is already installed, Alloy
  installs no filter, so `1.1.x` started with such a value and ignored it;
  those services now fail `prepare()` with a configuration error naming
  `logging.filter`. Fix the directives or remove the key. The check stays in
  every mode so that `ferrum-alloy check`, which cannot know the mode, and
  startup refuse the same configurations.
- **Outbound TLS offers P-384 first.** `rustls` 0.23.48 reorders the `ring`
  provider's key-exchange groups to `secp384r1`, `x25519`, `secp256r1` (was
  `x25519`, `secp256r1`, `secp384r1`). Alloy's TLS clients (the
  `http_client` feature, JWKS fetches, OTLP export, PostgreSQL connections
  through sqlx, and the CLI's live and Edge lookups)
  now send a P-384 key share first, so a server that follows the client's
  order negotiates P-384 instead of X25519, and one that insists on X25519
  answers with a HelloRetryRequest (one extra round trip). The TLS
  listeners follow the client's order, as before. No configuration changes.
- **`openapi export --manifest` refuses more documents**, also with `--check`.
  Each refusal exits with 3 and names the place. `1.1.x` accepted these
  documents. The first group applies to every export with a manifest:
  - A Path Item or operation `servers` override that is not the root `servers`
    again. Remove the override, or move its prefix into the operation's path.
  - A Path Item `$ref` that is not a local `#/...` pointer. Copy that Path Item
    into the document.
  - The root route of an `api.public_path` that ends in `/` with
    `api.strip_public_path = false`. Remove the trailing `/`, or serve the
    operation below that path.

  The second group applies to documents that publish agent tools
  (`x-ferrum-mcp`), and `agents::lint` reports it too:
  - A server URL over 2,048 bytes, as written or once its variables are
    replaced (Edge has this limit from `v1.2.0`), or more than 16 MiB for all
    server URLs together. Shorten the URL or its variable defaults.
  - A server variable default with `{`, `}`, `?` or `#`. Write the final value.
  - An operation under a `paths` key that does not start with `/`. Correct the
    key.
  - An operation beside a Path Item `$ref` that reuses an `operationId`,
    understates what it does, or lies inside the MCP endpoint. Fields beside a
    `$ref` were ignored. Fix the operation.
  - A document that needs more than 131,072 comparisons, or 32 MiB of compared
    text, to check its operations against the MCP endpoint. Reduce the
    operations or the `servers` entries.
- **`ferrum-alloy new` refuses the project names `deps`, `examples` and
  `incremental`, and `openapi` with `--with openapi`.** Cargo cannot build a
  project with these names. Choose another name.
- Not changed: request ids and `tracestate` values are validated as ASCII
  before Alloy echoes or forwards them, and the CLI's Edge diagnostics
  credential was already limited to ASCII token characters, so `http`
  1.6.0's stricter header values change neither.

### Changed

- `database.migrate_on_startup` and `database.readiness_check` are documented
  as settings the application applies. Alloy parses and validates them but
  never acted on them, while `docs/configuration.md` described them as
  Alloy behaviour, and the `migrate_on_startup` warning said migrations run.
  The configuration reference, the field docs and the getting-started
  snippet now show the two-line pattern the `--with postgres` starter uses.
  The warning now says the key asks the application to migrate.
  `examples/postgres-api` applies both keys through
  `apply_database_settings` (#393).
- Moved the Ferrum Edge support window to `v1.2.0` (the contract baseline) and
  `v1.1.1` (previous). The demo stack, the generated configuration headers and
  `contract::EDGE_RELEASE` follow the new baseline. A static re-audit of
  `v1.1.0..v1.1.1` and `v1.1.1..v1.2.0` found no change to an
  `X-Gateway-Error` token name, a gateway header name, a span attribute, the
  request-ID grammar or an exported field. The changes it found are the
  entries below
  ([inventory](docs/edge-contract-inventory.md#revisions-inspected)).
- Diagnosis knows the two error classes Edge `v1.2.0` adds,
  `request_header_too_large` and `backend_protocol_mismatch`
  (`edge_record::ERROR_CLASSES`). A looked-up record that carries one is
  interpreted instead of being cited as unknown.
- The explanation of `X-Gateway-Error: connection_failure` also names the
  gateway's own pending-request limit and egress policy, because Edge `v1.2.0`
  sends the token for these refusals too (`v1.1.1` sent `backend_error`). The
  finding still does not prove that the backend refused the connection. Rule
  `alloy.r007` is now version 5.
- The rejection phase `no_upstream_target`, new in Edge `v1.2.0`, counts as a
  rejection before any upstream attempt (rule `alloy.r001`).
- Adopted `contracts-edge-1.2.0` across the same 35 pinned files. The
  `gateway-errors` vocabulary adds the two error classes and the wider
  `connection_failure` meaning, and describes six existing classes in more
  detail; the other changes are Edge provenance and descriptive text.
- Dependency updates: `http` 1.6.0, `ipnet` 2.12.3, `rustls` 0.23.48, `serde`
  1.0.230 and `serde_json` 1.0.157.

### Fixed

- `ferrum-alloy check`, `AlloyConfig::check` and `AlloyConfig::validate`
  refuse a `telemetry.request_id.header` that is reserved (for example
  `authorization`) or not a header name, and a `logging.filter` that
  `EnvFilter` cannot parse. They reported such configurations as valid, and
  the service then failed at startup; for `logging.filter`, only when Alloy
  installed the subscriber, so services that own theirs now fail too (see
  Upgrade notes, #404). Both values are now checked with the
  constructors startup uses, so `AlloyApp::prepare()` also fails with a
  configuration error naming the key, instead of `into_parts()` / `run()`
  failing later with `AlloyError::Internal`. An unset `logging.filter` is not
  checked, because it falls back to `RUST_LOG` at startup (#392).
- `docs/security.md` no longer implies that every gateway-asserted header
  kept from a verified gateway carries Edge's value (#388). Edge owns
  `x-ferrum-peer-spiffe-id` only on routes whose `spiffe_identity` sets
  `forward_identity: true`, and sends the four ext-authz principals
  (`x-ferrum-source-*`, `x-ferrum-request-principal`) only on check requests,
  never to a backend; on other requests those values come from the client.
  The `GATEWAY_ASSERTION_HEADERS` doc comment says the same. Behaviour is
  unchanged: an Alloy ext-authz provider still receives Edge's principals.
- `ferrum-alloy openapi export --manifest` and `agents::lint` replace each
  server variable of an `x-ferrum-mcp` document once, by its default as
  written, as Ferrum Edge does. A default that named another variable was
  expanded again, and the length of the result had no limit. Such a default
  (any with `{`, `}`, `?` or `#`) now fails with exit 3 and is named, as does
  a server URL over 2,048 bytes as written or once its variables are replaced,
  Edge `v1.2.0`'s limit, and more than 16 MiB for all of them together.
- The same checks read a `servers` list once however many Path Item `$ref`
  aliases share it, compare a shared `operationId` once, and stop with exit 3
  when comparing every operation with the MCP endpoint under every server base
  takes more than 131,072 comparisons or 32 MiB of compared text.
- Only keys under `paths` that start with `/` are treated as paths. An
  operation under another key (`x-note`, or a path missing its `/`) was
  checked, counted and selected as a tool; it is now refused by name when the
  document publishes tools, because Edge refuses such a document, and its
  annotations are no longer filled in. Other extension data under `paths` is
  unchanged.
- `ferrum-alloy openapi export` and `agents::prepare` / `lint` / `stamp` read
  operations and `servers` declared beside a Path Item `$ref`, as Ferrum Edge
  does: each such field replaces the referenced Path Item's field of that
  name, at every hop of a `$ref` chain. They were ignored, so the export and
  `--check` accepted a document in which such an operation reused an
  `operationId`, understated what it does or lay inside the MCP endpoint, and
  an exposed one was missing from the stamped `include` and got no default
  annotations. A referenced operation that is replaced at every path is no
  longer stamped (#407).
- The four library crates set `[package.metadata.docs.rs]` with
  `all-features = true`, so docs.rs documents the optional integrations
  (`jwt`, `postgres`, `http_client`, `tls`, `diagnostics`, `agents`, the
  `edge` re-export, telemetry's `otel`, and feature-gated items in the other
  modules). The `1.1.0` pages were built with default features, which for
  `ferrum-alloy` means none. This takes effect from the next published
  version (#394).
- `ferrum-alloy openapi export --manifest` refuses both root routes when
  `api.public_path` ends in `/` (for example `/api/`) and
  `api.strip_public_path = false`. Edge routes only `/api/` and below and
  answers 404 for `/api`, yet the export accepted `GET /api` as the key `/`
  and, for `GET /api/`, advised serving the operation at `/api`, the route
  the generated proxy never forwards. No key composes `/api/` on every
  supported Edge release (`v1.2.0` does, `v1.1.1` does not), so both now
  fail with exit 3 and advice to remove the trailing `/` from the public path
  or to serve the operation below it. Nested operations are unchanged (#389).
- `ferrum-alloy edge export --format gitforgeops` writes the whole tree for a
  proxy ID of up to 241 characters. Edge accepts derived resource IDs of 254
  characters, but `<id>.yaml` then exceeds the 255-byte file-name limit of
  Linux and macOS, so the command wrote the proxy and failed on the
  `otel_tracing` plugin, leaving a partial tree that assembled into an
  invalid configuration. A file name over 255 bytes is now shortened
  deterministically to the ID's leading part and a digest of the whole ID;
  the resource keeps its full ID, so references are unchanged, and the
  broker slot instruction names the shortened file. Every path is planned
  and checked for clashes before anything is written. Names that fit are
  unchanged (#385).
- `ferrum-alloy openapi export --manifest` exports a Path Item `$ref` alias
  whose rewritten target is spelled like another original key. With
  `service_base_path = "/api/"` and stripping on, `/api/api/items` becomes
  `/api/items`, and the export refused the correctly rewritten alias
  `#/paths/~1api~1items` as a stale reference to the original `/api/items`.
  Only the references the export rewrote are exempt from that check, so other
  references to a renamed key still fail with exit 3 (#391).
- `ferrum-alloy openapi export --manifest` no longer leaves Path Item or
  operation `servers` that bypass the generated proxy. The export sets the
  root `servers` to `api.public_path`, but an override replaces the root, so
  an operation with `servers: [{"url": "/"}]` was published at `/items`
  instead of `/orders/items` and missed the route, in export and `--check`
  alike. An override that restates the document's root `servers` (or the
  default `/`), ignoring descriptions and a trailing `/`, is now removed,
  including on Path Items reached through a local `$ref`; any other override,
  and a Path Item `$ref` that is not a local `#/...` pointer (which export
  cannot check), fails the export and `--check` with exit 3 and names the
  path (#384).
- `ferrum-alloy new` refuses project names Cargo cannot load, before
  creating anything. The main binary takes the project name, and Cargo
  refuses a binary named `deps`, `examples` or `incremental` (its build
  directory names, like the already-refused `build`), and a project named
  `openapi` with `--with openapi`, whose `src/bin/openapi.rs` is a second
  binary with that name. These names were written successfully and then
  failed at `cargo test`; they now exit 3 with the reason (#390).

### Security

- **Scheduled fuzzing restores only its own corpus artifacts.** When the
  Actions cache misses, `fuzz-scheduled.yml` takes the `fuzz-corpus-<target>`
  artifact only from a scheduled or dispatched run of that workflow in this
  repository whose commit is on the default branch, and unpacks it only when it
  holds nothing but plain files (`ci/fuzz_corpus.py`). CI integrity
  only: the job holds no secrets and no write permission.

## [1.1.0] - 2026-12-07

Minor release of Ferrum Alloy on the 1.x line, distributed as the annotated
Git tag `v1.1.0` and, for the first time, on crates.io (the five library and
CLI crates; `v1.0.0` stayed Git-only). Release notes:
[docs/releases/v1.1.0.md](docs/releases/v1.1.0.md).

- **Ferrum Edge support window.** Alloy `1.1.0` supports Ferrum Edge `v1.1.0`
  (`2835498fa6b0f270ea3e1110553fed55e2fc3c0c`, the new contract baseline) and
  `v1.0.1` (`a2974b9f1594de32fec3722612f899946486a8ab`, the previous release),
  with the `contracts-edge-1.1.0` pin. Ferrum Edge `0.x` stays unsupported.
- **MSRV** is unchanged at Rust 1.94. No public API, CLI, configuration key or
  wire contract is removed or deprecated in this release.

### Added

- crates.io publishing (owner decision 2026-12-05, recorded in
  `docs/release.md`, superseding the Git-only decision for releases after
  `v1.0.0`). `ferrum-alloy`, `ferrum-alloy-telemetry`, `ferrum-alloy-edge`,
  `ferrum-alloy-diagnostics` and `ferrum-alloy-cli` are `publish = true`; a new
  `crates-io` job in `.github/workflows/release.yml` publishes them after the
  GitHub Release with the organization secret `CARGO_REGISTRY_TOKEN`. A
  secretless `crates-package` job first builds each crate from its package
  (the GitHub Release waits for it) and `crates-attest` attests the `.crate`
  archives; `crates-io` then uploads with `--no-verify`, only archives
  byte-identical to the attested ones. `ci/publish_crates.py` checks the tag
  version, skips a version already on crates.io only when its checksum
  matches (failing on a yanked or foreign one), so a re-run resumes, and waits
  until every version is in the index. `ferrum-alloy` now declares
  `PolyForm-Noncommercial-1.0.0 AND Apache-2.0 AND MIT AND BSD-3-Clause` for
  its bundled Swagger UI, `deny.toml` allows the PolyForm license for the five
  published crates, and the `Package dry run` CI job packages them with
  verification and a lockfile.
- Automated GitHub Release workflow (`.github/workflows/release.yml`) triggered
  on `push: tags: ['v*']` that validates the version tag against `Cargo.toml`,
  workspace crates, `Cargo.lock`, and `origin/main` reachability, generates a
  reproducible `ferrum-alloy-<tag>.cdx.json` (CycloneDX SBOM from `Cargo.lock`
  via pinned Trivy) and `SHA256SUMS`, publishes a GitHub build provenance
  attestation for the SBOM, and idempotently publishes the GitHub Release using
  `docs/releases/<tag>.md` (when present as a non-empty regular file, or
  GitHub's generated release notes).
- `ferrum_alloy_edge::export::gitforgeops_broker_slots`, `BrokerSlot`, and
  `GITFORGEOPS_REQUIRED_PLACEHOLDER`: the GitForgeOps credential-broker slots
  a generated tree requires.
- `ferrum_alloy_diagnostics::parse_fetched` (also `parse::parse_fetched`):
  parses a report just fetched from a running service. It checks and
  downgrades exactly as `parse_offline` does; only the provenance note and
  the verification warning name the source. The two notes are public as
  `parse::OFFLINE_LIVE_EXPORT_NOTE` and `parse::FETCHED_LIVE_EXPORT_NOTE`.
- Release notes record `docs/releases/v1.1.0.md`.

### Changed

- Bumped workspace and internal crate versions to `1.1.0` (`Cargo.toml`,
  `Cargo.lock`, `fuzz/Cargo.lock`).
- Moved the Ferrum Edge support window to `v1.1.0` (baseline) and `v1.0.1`
  (previous) in `docs/compatibility.json` (`edge` and `edge_support.tested`,
  CI's Edge matrix), `docs/compatibility.md`,
  `examples/edge-observability/Dockerfile`,
  `contract::{EDGE_RELEASE, EDGE_SOURCE_COMMIT}`, the CLI `version` test, and
  the manifest export snapshot headers. A static re-audit of
  `v1.0.1..v1.1.0` found no change to any `X-Gateway-Error` token or meaning,
  gateway header, span attribute, rejection phase, `x-ferrum-mcp` admission
  rule or exported field Alloy relies on. Edge's single-slash `backend_path`
  join (ferrum-edge/ferrum-edge#7567) does not change exported
  configurations, because `edge export` never writes a trailing `/`
  ([inventory](docs/edge-contract-inventory.md#revisions-inspected)).
- Adopted `contracts-edge-1.1.0` across the same 35 pinned files in
  `contracts/ferrum-contracts/PIN`, and moved the local diagnostic-report
  schema's `contracts_tag`/`contracts_commit` and the pairing test's pinned
  tag and commit with it. Only the `gateway-errors`, `gateway-headers` and
  `mcp-openapi-bridge` vocabularies change, in their Edge provenance,
  `edge_release`, `main_branch_delta` and note text, and in the
  `X-Gateway-Upstream-Status` `edge_behavior` text, which now also names
  strict locality keeping an unhealthy local target (the
  `contract::GATEWAY_UPSTREAM_STATUS` documentation says the same; Alloy
  still does not interpret the header). No token, token meaning, header
  name or role, schema or fixture changes.

### Fixed

- `ferrum-alloy diagnose --url` no longer labels the live report it just
  fetched as "read from an offline file". The report is still treated as
  unverified; its collection note now reads "fetched from the service; the
  live-export claim was not verified". A saved report read
  with `--input` keeps the offline-file note. A report saved with
  `--write-report` never needs more room than it did with the old note. If
  redacting the credential would lengthen the fetched note past the
  offline one, the saved copy leaves the note out (#363).
- `ferrum-alloy edge export --format gitforgeops` writes the `otel_tracing`
  plugin's `endpoint` as the broker placeholder
  `${gh-env-secret:alloc=require}` instead of the literal
  `gateway.otel_endpoint`, and prints the GitForgeOps broker slot to seed with
  it. GitForgeOps blocks `plan` and `apply` on a committed literal at that
  field (the shared sensitivity vocabulary classifies it as an
  `EndpointUrl`), so a tree for a manifest with an OTLP endpoint validated but
  could never be applied without hand edits. Trees without an endpoint, and
  the Edge file-mode export, are unchanged (#366).
- `OTEL_EXPORTER_OTLP_TRACES_COMPRESSION` or `OTEL_EXPORTER_OTLP_COMPRESSION`
  set to `gzip` or `zstd` now fails startup of Alloy's OTLP pipeline, with an
  error that names the variable, when the exporter's codec is not compiled in,
  as `docs/configuration.md` documents; another unsupported value fails
  startup too, without being echoed. Previously the exporter skipped such a
  value without a visible warning, falling back to the general variable when
  the skipped value was the traces one and otherwise to uncompressed export.
  Alloy's own features never compile a codec in; an application that enables
  `opentelemetry-otlp`'s `gzip-http` or `zstd-http` feature keeps compressed
  exports as before. `none` and unset or empty variables are still accepted,
  and the traces variable still takes precedence over the general one. This
  corrects behavior that contradicted the documentation
  ([stability policy](docs/release.md#stability-policy)). Affected: services
  that start Alloy's OTLP pipeline when the deciding variable (the traces
  variable if it is set and non-empty, otherwise the general one) requests a
  codec that is not compiled in, or holds any other value, including one that
  is not valid UTF-8. To adapt:
  - `OTEL_EXPORTER_OTLP_TRACES_COMPRESSION=none` selects uncompressed export
    whatever the general variable says, which keeps the behavior of
    deployments that exported uncompressed before.
  - Unsetting the traces variable defers to the general one. That keeps the
    behavior of a build with a codec compiled in that paired a rejected traces
    value with a working general one: for example traces `zstd`, or an
    unknown value, with general `gzip` in a `gzip-http` build exported gzip.
    If the general value is rejected too, startup still fails.
  - Unsetting the general variable, when the traces variable is unset or
    empty, selects uncompressed export.
  - To compress, enable the codec feature (#361).
- `ferrum-alloy diagnose --url` now prints the cause of a failed fetch after
  reqwest's message, which names only the URL: an untrusted certificate
  (`invalid peer certificate: UnknownIssuer`), a refused connection, or a
  timeout ([#365](https://github.com/ferrum-edge/ferrum-alloy/issues/365)).
  Certificate errors use fixed descriptions, so names and other text from
  the server's certificate are never printed. A private root that the server
  sends is reported on macOS as `NotTrusted`, and Windows chain trust
  failures (`CERT_E_CHAINING`, for a private CA's leaf sent without its
  issuer) as `NotTrusted` with the status name. `UnknownIssuer` names both
  of its causes: an untrusted issuer, or an intermediate the server did not
  send. Platform verifier rejections that are not mapped to a named error
  show only a numeric status when the verifier gives one, because their
  messages can quote the certificate. Control characters in a cause
  are escaped.
  The getting-started guide now says, next to the `https` example, that the
  command trusts only the platform trust store and how to trust a private
  management CA on each platform. `--edge-admin-url` keeps its generic
  transport error.
- The README quick start and the "By hand" path in `docs/getting-started.md`
  now list every dependency the snippet needs: `axum = "0.8"` and `tokio` with
  `macros` and `rt-multi-thread`, next to `ferrum-alloy`. Alloy does not
  re-export Axum or Tokio, so the documented snippet did not compile with the
  `ferrum-alloy` dependency alone (#362).
- `docs/agent-tools.md` now says that the exported `x-ferrum-mcp` selection
  governs a direct Edge import only. Ferrum Nexus strips it, with any
  embedded `x-ferrum-plugins`, from the document it submits to the gateway
  (its catalog renders the uploaded revision and keeps those extensions),
  and publishes the
  operations the provider selects in its publish form, whose picker
  preselects every `GET` and prefills tool names and descriptions from the
  OpenAPI operation, not from the `x-ferrum-mcp` marks.
  A new "Publishing through Ferrum Nexus" section says how to carry the
  service's selection over. The `--with openapi` starter README says the
  same (#367).
- `docs/configuration.md` now gives the real close time for
  `body_read_stall_timeout_ms` and `write_stall_timeout_ms`. A stall is still
  usually detected and counted about one to one and a half times the value
  after progress stops; detection then starts a graceful shutdown with a close
  grace period of `header_read_timeout_ms`, capped at one second, and a
  connection still open when that deadline passes is dropped. The page said
  a stalled connection closes within one and a half times the value and
  mentioned the grace period for HTTP/2 only; it applies on HTTP/1.1 too
  (#364).

### Security

- Configuration syntax errors for integers outside the supported range that
  previously included the supplied value now use the same redacted
  `invalid type (value redacted), expected ...` form as schema errors and
  keep the parser's file, line, and column, at startup and in
  `ferrum-alloy check`. Range errors that never included the value are
  unchanged.
- `ferrum-alloy check --show-effective` displays an `otlp.endpoint` or
  `auth.jwt.jwks_url` as `<redacted>` when its text before `://` is not a
  URL scheme or when it contains a backslash, whitespace, or a control
  character. Other endpoints keep the existing userinfo and query
  redaction.

## [1.0.0] - 2026-12-04

First stable release of Ferrum Alloy, distributed from Git only as the
annotated tag `v1.0.0` (nothing is published to a registry; see
[docs/release.md](docs/release.md)). Release notes:
[docs/releases/v1.0.0.md](docs/releases/v1.0.0.md).

From `1.0.0` onward:

- **Semantic versioning** applies across the public Rust API of the library
  crates, the `ferrum-alloy` CLI and its exit codes, configuration (including
  documented `RUST_LOG` and `OTEL_*` variables), generated project layouts and
  `ferrum-service.toml`, the owned `ferrum.diagnostic_report` v1 and
  `ferrum.service_manifest` v1 wire contracts, and built-in endpoints and
  metrics.
- **Ferrum Edge 1.0+ support floor.** Alloy `1.0.0` is pinned to published
  Ferrum Edge `v1.0.1` (`a2974b9f1594de32fec3722612f899946486a8ab`) and
  `contracts-edge-1.0.1` (`fe3d0661d5262fb920fe44c481b73f1bd1c5df7d`). Ferrum
  Edge `0.x` releases are unsupported from Alloy `1.0.0`.
- **Forward-only starter migrations.** Generated PostgreSQL starter migrations
  are forward-only from `1.0.0`.

### Breaking changes (from v0.1.0)

- **Public Rust API hardening (#343):**
  - Extensible public structs, enums, and structured error variants across
    `ferrum-alloy`, `ferrum-alloy-telemetry`, `ferrum-alloy-edge`, and
    `ferrum-alloy-diagnostics` are marked `#[non_exhaustive]` (including
    `ServiceManifest`, `FieldError`, `ValidationErrors`, `CheckError`,
    `CheckResult`, `GatewayContext`, `PeerTrust`, `GatewayVerification`, and
    diagnostics model structs/enums). *Migration:* add wildcard (`..` / `_`)
    arms when matching public enums, parse `ServiceManifest` via
    `ServiceManifest::from_toml` (or serde deserialization), and construct
    other structs via their provided constructors, builders, or
    `Default::default()` + field updates rather than struct literals.
  - Removed `AlloyClient::inner()`. *Migration:* send outbound requests via
    `AlloyClient::request` / `AlloyClient::execute`, or build a separate
    `reqwest::Client` when Alloy instrumentation and propagation are not
    wanted.
  - Made `config::read_file` and `config::env_table` crate-private.
    *Migration:* use `config::load_from` to load typed configuration from a
    TOML file and environment variables.
  - Replaced `impl<E: std::error::Error> From<E> for CheckError` with
    `CheckError::from_error` and implemented `std::error::Error` for
    `CheckError`. *Migration:* replace `.map_err(CheckError::from)` or `?`
    conversions with `.map_err(CheckError::from_error)`.
- **JWT validation tightening (#344):** upgraded `jsonwebtoken` to `12.0.0`
  (`rsa 0.10`, `p256`/`p384` `0.14`); a present non-string `sub` claim is now
  rejected with `401 Unauthorized` (omitted `sub` remains accepted) and RSA
  keys shorter than 1,024 bits are refused. *Migration:* ensure issuers emit
  string `sub` claims (or omit `sub`) and use RSA keys of at least 1,024 bits.
- **Service manifest `gateway.otel_endpoint` validation (#345):**
  `ServiceManifest::validate` now refuses uppercase `http://`/`https://`
  schemes and any `@` before the first `/` in `gateway.otel_endpoint` (even in
  a query or fragment when no `/` follows the authority, such as
  `https://otel.example.com?contact=ops@example.com`), matching
  `ferrum.service_manifest` v1. *Migration:* use lowercase `http://` or
  `https://` schemes, remove any userinfo `@` from the authority, and include
  an explicit `/` path before any query or fragment containing `@` (for
  example `https://otel.example.com/?contact=ops@example.com`).
- **OpenAPI 3.2 Path Item rejection in `ferrum-alloy openapi export`:**
  `openapi export` now refuses any OpenAPI document (with or without
  `x-ferrum-mcp`) whose Path Items declared directly under `paths` or
  `components.pathItems` include the OpenAPI 3.2 `query` or
  `additionalOperations` fields (when validator or MCP generation is enabled,
  Ferrum Edge's generators also inspect resolved `$ref` targets and reject the
  whole document with `422 UnsupportedOperationField`). *Migration:* rewrite
  affected operations using supported OpenAPI Path Item methods (`get`, `put`,
  `post`, `delete`, `options`, `head`, `patch`, or `trace`).
- **Ferrum Edge 1.0+ support floor:** Ferrum Edge `0.x` releases are removed
  from `docs/compatibility.json` and pre-1.0 Edge `0.9` parity branches are
  retired. *Migration:* when pairing Alloy `1.0.0` with Ferrum Edge, upgrade
  Ferrum Edge to a supported `1.x` release listed in `docs/compatibility.json`
  (`v1.0.1` at release).

### Added

- Support TLS termination and hot reloading on the management listener
  (`management.tls`, feature `tls`, with reload metrics labelled
  `listener="management"`), and allow diagnostic retrieval off loopback on
  Alloy-served management listeners (`AlloyParts::serve` / `serve_on`) only
  when both `management.token` and loaded `management.tls` are present (ADR
  0008). `AlloyParts::check_management_listener` continues to treat custom
  management listeners as plain TCP, refuses off-loopback diagnostic retrieval,
  and warns when a non-loopback custom listener is checked without Alloy TLS.
- On Unix, warn (at `AlloyApp` startup, on `ferrum-alloy check`, on
  `diagnose --token-file`, and on TLS reloads that swap in a new key) when a
  secret file or TLS private key is writable by its group or everyone, or owned
  by a user other than the effective user and root. New public API:
  `files::read_secret_file_bounded`, `files::SecretFile`,
  `files::secret_file_permission_warning`, and `ConfigSources::warnings`.
- Carry operation, pool-wait, and admission evidence in live diagnostic
  reports.
- Live Edge rule parity suite (`ci/edge_parity.py`) verifying Alloy's copies
  of Edge's canonical policy-path (`policy_path.rs`) and `X-Forwarded-For`
  client resolution (`GatewayContext::client_address`) rules against the
  pinned Ferrum Edge container image.
- Vendored `vocabularies/mcp-openapi-bridge.json`,
  `schemas/vocabulary-mcp-openapi-bridge/v1.schema.json`, and its fixtures from
  `contracts-edge-1.0.1`, paired with an automated unit test verifying every
  copied `x-ferrum-mcp` constant in `crates/ferrum-alloy-edge/src/agents.rs`.
- Release notes record `docs/releases/v1.0.0.md`.

### Changed

- Bumped workspace and internal crate versions to `1.0.0`.
- Pinned Ferrum Edge `v1.0.1` (`a2974b9f1594de32fec3722612f899946486a8ab`,
  multi-arch index `ferrumedge/ferrum-edge@sha256:c86003cf66cf4906e9c9753f6570525c9b5a477b32eeebdf313a1821e9bce631`)
  as the 1.0-only support floor in `docs/compatibility.json`,
  `docs/compatibility.md`, `examples/edge-observability/Dockerfile`,
  `contract::{EDGE_RELEASE, EDGE_SOURCE_COMMIT}`, and manifest export
  snapshots. Adopted signed tag `contracts-edge-1.0.1`
  (`fe3d0661d5262fb920fe44c481b73f1bd1c5df7d`, tag object
  `a834ad82cc4c5e987eba122f542e9d3aee90d1b8`) across 35 pinned contract files.
- Updated `ci/edge_parity.py`, `forwarded-for.json`, and
  `policy::edge_parity_tests` to enforce Ferrum Edge `1.0+` peer-only
  `X-Forwarded-For` forwarding (ferrum-edge/ferrum-edge#7547) with zero
  recorded divergences; pre-1.0 Edge release labels are refused.
- Rule `alloy.r001` recognizes Edge's `grpc_post_required` and
  `request_body_refused_before_*` transaction-log phases as pre-upstream.
- Fixed the generated `--with jwt` starter integration test template to
  explicitly generate a P-256 key pair (`PKCS_ECDSA_P256_SHA256`) for ES256
  signing, preserving compatibility with `rcgen 0.14.11+` (which changed
  `KeyPair::generate()`'s default curve to P-384).
- Dependency and advisory hygiene: `pin-project-lite` bumped to `0.2.19` in
  both workspace and `fuzz/` lockfiles (replacing yanked `0.2.18`),
  `curve25519-dalek` bumped to `5.1.0` (RUSTSEC-2026-0620), and `url` bumped
  to `2.5.9` (`form_urlencoded` `1.2.3`, RUSTSEC-2026-0592); `deny.toml`
  carries zero advisory ignores.

### Removed

- Retired pre-1.0 Ferrum Edge `0.9` parity branches (`edge_0_9` and
  `edge_0_9_until` in `forwarded-for.json`, `ci/edge_parity.py`,
  `ci/tests/test_edge_parity.py`, and `policy::edge_parity_tests`) and dropped
  `0.9` Edge releases from `docs/compatibility.json`.
- Removed historical pre-1.0 release notes (`docs/releases/v0.1.0.md`) and
  historical `0.1.0` changelog entries for the `1.0.0` launch; the immutable
  `v0.1.0` Git tag remains in repository history.
