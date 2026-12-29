# Getting started

From `v1.1.0`, Ferrum Alloy is published to crates.io (`cargo add ferrum-alloy`); `v1.0.0` itself is on Git only. You can also depend on it by release tag or git revision, or by path from a checkout. Pin a commit for reproducible builds. Rust 1.94 or newer is required.

```toml
[dependencies]
# A release tag (1.0.0+) ...
ferrum-alloy = { git = "https://github.com/ferrum-edge/ferrum-alloy", tag = "v1.5.0" }
# ... or a commit.
# ferrum-alloy = { git = "https://github.com/ferrum-edge/ferrum-alloy", rev = "<commit>" }
# Alloy does not re-export Axum or Tokio. Handlers and `main` use them directly.
axum = "0.8"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Alloy 1.x is built on Axum 0.8, so keep `axum` on the `0.8` line. Cargo resolves `axum = "0.8"` and Alloy's own Axum dependency to the same 0.8 release; another 0.x minor line, such as 0.7, is a separate crate whose `Router` `AlloyApp::router` does not accept. The `ferrum-alloy new` starter and `examples/minimal` declare the same three dependencies.

## Path 1: a new service

### With the CLI

```bash
cargo install --locked --git https://github.com/ferrum-edge/ferrum-alloy --tag v1.5.0 ferrum-alloy-cli
ferrum-alloy new orders-api --with openapi --alloy-tag v1.5.0
cd orders-api
cargo test
cargo run
```

The generated project contains:

- ordinary Axum handlers (`src/lib.rs`);
- `alloy.toml`;
- a service manifest for gateway configuration (`ferrum-service.toml`);
- handler tests;
- a README;
- a GitHub Actions workflow.

`--with` takes a comma-separated list of `openapi`, `otel`, `edge`, `tls`, `postgres`, `jwt`, and `http-client`, which become Cargo features of the dependency. Some also add code:

| Option | Adds |
|---|---|
| `openapi` | An `openapi` binary, a parity test, and one read-only operation offered to AI agents ([AI-agent tools](agent-tools.md)) |
| `postgres` | `src/db.rs` (`POST /notes`, `GET /notes/{id}`) over a pool built from `[database]`, the `postgres` readiness check, `migrations/`, a `migrate` subcommand, tests, and a PostgreSQL service container in the generated CI |
| `jwt` | `src/auth.rs` (`GET /me`) with a verifier built from `[auth.jwt]` and an `Authorize` scope policy, and tests that sign tokens with a local key and serve its JWKS on loopback |
| `http-client` | `src/upstream.rs` (`GET /upstream`, calling `UPSTREAM_URL`) with the client built from `[http_client]`: explicit timeouts, no redirects, and an empty trace-propagation allow-list, and a test against a local server |

Options combine. CI generates a plain project, one each with `openapi`, `postgres`, `jwt`, and `http-client`, and one with all four, builds them, runs their tests (the database tests against a PostgreSQL service container), and runs `clippy -D warnings` and `rustfmt --check` on them. CI does not generate projects with `otel`, `edge`, or `tls`, which only add Cargo features; the workspace CI checks those features on the library.

The `postgres` starter never migrates implicitly. `cargo run -- migrate` applies the embedded migrations and exits; run it once per release, before the new version serves traffic. `database.migrate_on_startup = true` migrates at every start instead, which is for local development only. Queries are checked at runtime, so building needs neither a database nor `.sqlx/` offline metadata. Only the tests that need a database do: they are ignored unless you set `TEST_DATABASE_URL` and pass `--include-ignored`, which the generated CI workflow does against a PostgreSQL service container.

For a busy service, uncomment `database.ping_after_idle_ms = 1000` in the `postgres` starter's `alloy.toml`: it spares the pool one database round trip per acquire ([what it costs](configuration.md#database-feature-postgres)). Alloy 1.2.0 and older reject the key.

The `jwt` starter's `alloy.toml` sets the JWKS lifetime explicitly, using the defaults: `jwks_max_age_ms = 300000` (a shorter `Cache-Control: max-age` wins), `jwks_max_stale_ms = 300000`, and `jwks_min_refresh_interval_ms = 60000`. Replace the example issuer, audience, and JWKS URL, or set `FERRUM_ALLOY_JWT_ISSUER`, `FERRUM_ALLOY_JWT_AUDIENCES`, and `FERRUM_ALLOY_JWT_JWKS_URL`.

The generated `Cargo.toml` follows the `main` branch by default. Use `--alloy-branch <name>` to select a branch, `--alloy-tag <name>` to select a tag, or `--alloy-rev <commit>` to select a 7–40 character hexadecimal commit ID. These options are mutually exclusive. Pin a commit for reproducible builds. Use `--alloy-path <checkout>/crates/ferrum-alloy` to use a local checkout.

The project goes to `./<name>`. Use `--path` for another directory; the crate keeps its name, and the parent directory must exist:

```bash
mkdir -p services
ferrum-alloy new orders-api --with openapi --path services/orders-api
```

`ferrum-alloy new` refuses non-empty or symlinked targets, validates the name (which cannot be that of a dependency or module the generated code uses, such as `serde-json`, or `auth` with `--with jwt`), never overwrites files, and downloads nothing. Cargo fetches dependencies when you build.

### By hand

```rust
use axum::{Router, routing::get};
use ferrum_alloy::AlloyApp;

async fn hello() -> &'static str {
    "Hello from Ferrum Alloy"
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let router = Router::new().route("/hello", get(hello));

    AlloyApp::new("hello-api").router(router).run().await?;

    Ok(())
}
```

This is `examples/minimal`. With no configuration it provides:

| Surface | Default |
|---|---|
| Application listener | `127.0.0.1:8080`. Bind `0.0.0.0:8080` explicitly in containers (`FERRUM_ALLOY_BIND`). |
| `/livez`, `/readyz` on the application listener | Status only |
| Management listener | `127.0.0.1:9090`: `/livez` and `/readyz` are open. `/health` and `/metrics` answer `401`, also on loopback, until you set `management.token`, for example through `FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE` (see [security](security.md#management-surface)). |
| Errors | RFC 9457 Problem Details for unmatched routes, 405, oversized bodies, timeouts, overload, and panics |
| Limits | 2 MiB bodies, 100 headers / 64 KiB request head, 10 s head read, 30 s to response headers, 10 000 connections |
| Telemetry | JSON logs with request ids and trace ids; one access event per request; Prometheus metrics (behind `management.token`) |
| Shutdown | SIGTERM/SIGINT: readiness reports `draining`, accepting stops, in-flight requests and streams get 30 s, then telemetry flushes |
| Off | CORS, compression, public OpenAPI, the OpenAPI documentation UI, OTLP export, TLS, gateway trust |

Handlers stay plain Axum: `State<T>`, `FromRef`, `Json<T>`, `Path<T>`, `Query<T>`, `Extension<T>`, layers, and services all work. Supply state with `Router::with_state` before passing the router. For Problem Details on extractor failures, use `ferrum_alloy::extract::{Json, Path, Query, ValidJson}`. Raw axum extractors keep axum's own plain-text rejections.

### Configuration and resources

```rust
let mut app = AlloyApp::new("orders-api")
    .version(env!("CARGO_PKG_VERSION"))
    .config_file("alloy.toml");
// Validates config and initializes telemetry.
let database = app.prepare()?.database.clone();
let pool = ferrum_alloy::postgres::connect(&database, "orders-api")?;
// `[database]` startup keys are applied by the application, not by Alloy.
if database.migrate_on_startup {
    ferrum_alloy::postgres::migrate(&pool, &MIGRATOR).await?;
}
if database.readiness_check {
    app = app.readiness_check("postgres", ferrum_alloy::postgres::readiness(pool.clone()));
}
app.router(routes(pool))
    .run()
    .await?;
```

`MIGRATOR` is the application's `sqlx::migrate!()` migrator. Alloy parses `database.migrate_on_startup` and `database.readiness_check` but leaves them to the application, as above (see [configuration.md](configuration.md#database-feature-postgres)).

See [configuration.md](configuration.md) for precedence, every key, and every `FERRUM_ALLOY_*` variable. To validate without starting:

```bash
ferrum-alloy check --config alloy.toml --features postgres
```

### The escape hatch

`AlloyApp::into_parts()` returns the composed `axum::Router`, the management router, the `Lifecycle` handle, the validated config, and a `TelemetryGuard`. Serve the router however you like, but keep the parts alive: dropping the guard flushes and stops trace export.

```rust
let parts = AlloyApp::new("svc").router(router).into_parts()?;
let listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
axum::serve(listener, parts.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>()).await?;
```

Alloy's own server (`AlloyParts::serve`) adds header limits, connection limits, TLS identity, and bounded draining. `axum::serve` does not provide those.

## Path 2: an existing Axum application

Add only the telemetry crate and keep your runtime, subscriber, state, middleware, and server. This is `examples/existing-axum`. The code below also uses `tower::Layer`, so your application needs a direct `tower` dependency; Axum's own does not count.

```toml
[dependencies]
ferrum-alloy-telemetry = { git = "https://github.com/ferrum-edge/ferrum-alloy", tag = "v1.5.0" }
tower = "0.5"
# You already have these.
axum = "0.8"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use ferrum_alloy_telemetry::{RecordRouteLayer, TelemetryConfig, TelemetryLayer};
use tower::Layer;

let router = Router::new()
    .route("/hello/{name}", get(visit))
    .with_state(state)
    .layer(my_middleware)
    .layer(RecordRouteLayer); // records the route template after matching

let telemetry = TelemetryLayer::new(TelemetryConfig::default())?;
let metrics = telemetry.metrics(); // render with metrics.render_prometheus()
let app = Router::new().fallback_service(telemetry.layer(router)); // outermost

axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
```

Handlers can take `ferrum_alloy_telemetry::RequestContext` (correlation request id, immutable local diagnostic id via `diagnostic_id()`, trace id, span id, trust, trace decision). Tests that call handlers without the telemetry layer build one with `RequestContext::new(trace_id, span_id, sampled)`, an untrusted root context, rather than a struct literal: new fields may be added. Nothing installs a global subscriber. To export traces, compose `ferrum_alloy_telemetry::otel::OtelPipeline::layer()` into your own subscriber (feature `otel`).

To trust a gateway's trace context, pass a classifier:

```rust
let mut trust = TrustedPeersConfig::default();
trust.identities = vec!["spiffe://example.org/ns/edge/sa/gateway".into()];
let peers = TrustedPeers::new(&trust)?;
let telemetry = TelemetryLayer::new(config)?.with_classifier(Arc::new(peers));
```

If you terminate TLS yourself, insert `PeerInfo` with `TlsPeer::from_verified_leaf(leaf_der)` (feature `x509`) for certificates your TLS stack verified.

## Behind Ferrum Edge

1. Generate the gateway configuration from a service manifest, and review it:

   ```bash
   ferrum-alloy edge export --manifest ferrum-service.toml --output edge.yaml &&
     ferrum-edge validate -m file -c edge.yaml
   ```

   The export never overwrites an existing `edge.yaml` on its own: it fails (exit 3) and leaves the
   file unchanged, and `&&` then skips validating that old file. After changing the manifest, replace
   the file with `--force`:

   ```bash
   ferrum-alloy edge export --manifest ferrum-service.toml --output edge.yaml --force &&
     ferrum-edge validate -m file -c edge.yaml
   ```

   Edge resource IDs are limited to 254 characters. Manifest validation checks
   the proxy ID, the `-otel-tracing` ID generated for every proxy, and any
   `-upstream` or `-correlation-id` IDs selected by the health check and
   gateway plugin settings.

   `gateway.otel_endpoint` must use `https://` unless its host is a loopback IP
   literal (`127.0.0.0/8` or `[::1]`; `localhost` is refused): Ferrum Edge
   drops a cleartext OTLP exporter to any other host unless it sets
   `allow_plaintext`, which the export never writes. An `https://` endpoint
   works on all supported releases. Without an endpoint, the export still
   attaches Edge's `otel_tracing` plugin, exporting nothing, because only
   that plugin stops Edge from relaying a caller's `traceparent` and
   `tracestate` to the service, which trusts Edge's identity.

   Or write a GitForgeOps tree with `--format gitforgeops --output DIR`. Nothing is applied to a gateway.
   `DIR` must be absent or empty, also with `--force`: write a changed manifest's tree to a new directory,
   or remove the old tree first.
   Each resource is written to `resources/<namespace>/<kind>/<id>.yaml`. When that file name would exceed
   255 bytes (a derived ID such as `<proxy_id>-otel-tracing` can be 254 characters), it is shortened to the
   ID's leading part and a digest of the whole ID; the resource keeps its full ID.
   GitForgeOps keeps endpoints and secrets in its credential broker, never in the repository: it refuses to
   `plan` or `apply` a literal at a plugin-config field that the shared `plugin-config-sensitivity`
   vocabulary classifies as an endpoint or secret, and its broker never generates an endpoint. So when the
   manifest sets `gateway.otel_endpoint`, the tree's `otel_tracing` plugin has
   `endpoint: "${gh-env-secret:alloc=require}"`, and the command prints the broker slot to seed with that
   endpoint, for example
   `seed GitForgeOps broker slot retail/catalog-otel-tracing/@plugin/otel_tracing/config/endpoint with gateway.otel_endpoint from ferrum-service.toml`.
   Seed it as GitForgeOps's
   [credential broker](https://github.com/ferrum-edge/ferrum-edge-git-forge-ops/blob/v1.0.1/docs/credential-broker.md)
   describes before running `gitforgeops plan`. The Edge file-mode export keeps the literal endpoint.

   Export does not generate Edge authentication yet, so it refuses
   `auth.mode = "gateway"` and writes nothing. Use `"service"` when the
   service verifies credentials itself, or `"none"` and configure Edge
   authentication by hand.

   `ferrum-alloy openapi export` runs the `openapi` binary of the project in the current directory.
   `--project` names another directory and `--bin` another binary; `--input` reads the document from a
   file and runs nothing. The other paths stay relative to the current directory. Each run replaces the
   output file without asking, except with `--check`, which only compares it:

   ```bash
   ferrum-alloy openapi export --project services/orders-api \
     --manifest services/orders-api/ferrum-service.toml --output services/orders-api/openapi.json
   ```

   When exporting OpenAPI with `--manifest`, the document server URL uses the manifest's
   `api.public_path`, and every operation path is made relative to it. The export removes the
   prefix the exported proxy puts in front of each forwarded path: `api.service_base_path`
   (without its trailing `/`) when `api.strip_public_path` is enabled, and
   `api.service_base_path` followed by `api.public_path`, each without its trailing `/`, when it is
   disabled, because Edge then forwards the whole public path. With `public_path = "/public"`, `service_base_path =
   "/internal/"` and stripping disabled, the service's `/internal/public/items` is exported as
   `/items`. An operation path outside that prefix can never be reached through Edge, so it fails
   the export (exit 3) and is named in the error. Edge composes the root key `/` as the public
   path itself, so of the bare prefix and the prefix with a trailing slash
   (`/internal/public` and `/internal/public/` above) only one can be exported as `/`; the other
   fails the export too. It is the bare one, except with stripping disabled and a `public_path`
   that ends in `/`. Edge then forwards that path with its `/`, and answers 404 for it without
   the `/`:

   | `public_path` | `service_base_path` | `strip_public_path` | Exported as `/` | Refused |
   |---|---|---|---|---|
   | `/public` | `/internal/` | `false` | `/internal/public` | `/internal/public/` |
   | `/public/` | `/internal/` | `false` | `/internal/public/` | `/internal/public` |
   | `/` | `/internal/` | `false` | `/internal/` | `/internal` |
   | any | `/internal/` | `true` | `/internal` | `/internal/` |

   To export the bare route of a `public_path` such as `/public/`, remove its trailing `/`.
   An agent tool for the root route of such a path needs Ferrum Edge v1.2.0 or newer: older `1.x`
   releases, outside the support window, read its key `/` as `/public`.

   Path Item and operation `servers` replace the root `servers`, so they would send clients
   around the public path. An override that restates the document's root `servers` (or `/` when
   the document has none), ignoring descriptions and a trailing `/`, is removed, so the
   operation inherits the public path; this includes Path Items reached through a local `$ref`.
   Any other override fails the export and `--check` (exit 3) and is named in the error; remove
   it, or move its prefix into the operation's path. A Path Item `$ref` that is not a local
   `#/...` pointer cannot be checked and fails the export too; inline that Path Item.

   To let AI agents call selected operations through Edge's OpenAPI to MCP bridge (supported Edge
   `1.x` releases), declare them with `ferrum_alloy::agents::AgentTool` and enable `[agents]` in the
   manifest. The export then writes the `x-ferrum-mcp` extension and refuses metadata Edge
   would reject. Read [AI-agent tools](agent-tools.md) for what is safe to expose first.

2. Give Edge a client certificate with a SPIFFE URI SAN (`upstream.gateway_client_cert_path` in the manifest), and configure Alloy:

   ```toml
   [server.tls]
   cert_path = "/certs/alloy.pem"
   key_path = "/certs/alloy.key"
   client_ca_path = "/certs/ca.pem"
   client_auth = "optional"

   [trust]
   identities = ["spiffe://example.org/ns/edge/sa/gateway"]

   [edge]
   mode = "gateway_required"
   accept_consumer_identity = true
   ```

   Build with `features = ["tls", "edge"]`, and add `"otel"` for trace export. Handlers can take `Option<ferrum_alloy::edge::GatewayContext>` for Edge's authenticated consumer.

3. `examples/edge-observability` runs Edge v1.5.0 (the contract baseline; set `EDGE_IMAGE` to another release in [compatibility.json](compatibility.json) when testing multiple supported releases), Alloy, and an OpenTelemetry Collector together (Edge exports to the Collector over TLS; see [compatibility](compatibility.md#topology-tested-end-to-end)):

   ```bash
   docker compose -f examples/edge-observability/compose.yaml up -d --build
   cargo run -p example-edge-observability --bin edge-e2e -- \
     --compose examples/edge-observability/compose.yaml --out target/e2e
   ferrum-alloy diagnose --otlp target/e2e/traces.jsonl --list-traces
   ```

## Diagnosing a request

```bash
ferrum-alloy diagnose --otlp traces.jsonl --trace-id <id>
ferrum-alloy diagnose --input report.json --format json
```

Diagnosis is deterministic. It explains only the supplied evidence, and input is never treated as authenticated. See [measurement-semantics.md](measurement-semantics.md) for what each timing means.

An OTLP import takes each span's service from its resource `service.name`, as Alloy's own export sets it; an empty name counts as none, and the span's own `service.name` attribute is used instead. For a Ferrum Edge span, that name is the gateway's. The report names a service only when the trace has exactly one; a trace across several services keeps the name on each observation. A span record that repeats an earlier one exactly, as a collector retry can write, is ignored and counted in a collection note; span ids must be unique within a trace, so two different records with the same span id fail the import (`ConflictingSpans`), even when one comes from Ferrum Edge and the other from Alloy.

The report an import builds must pass the same checks as `diagnose --input` (by default at most 5,000 observations, 4 MiB, and intervals within 24 hours). This applies with or without `--write-report`, on purpose: rules only run on reports the parser accepts. A trace that fails these checks exits with code 3 and a message saying which limit it exceeded; evidence is never dropped to make it fit. `--write-report` writes pretty-printed JSON, or compact JSON when only the compact form fits the size limit. It writes nothing when `diagnose --input` would reject the report, and it replaces the file atomically through a temporary file in the same directory. A symbolic link at the target path is replaced by the new file rather than written through, and the target's permissions are not carried over. On Unix, a new report is private to its owner; replacing a regular file preserves only its permission bits. Owner, group, ACLs, and extended attributes are not preserved.

### From a running service (feature `diagnostics`)

A service can keep recent evidence in memory and serve one request's report to an authorized caller ([ADR 0008](adr/0008-tenant-scoped-diagnostic-retrieval.md)). The application attributes each request to a tenant and supplies the authorizer that decides which tenant a caller may read:

```rust
use ferrum_alloy::diagnostics::{DiagnosticsAccess, DiagnosticsRequest, TenantTag};

async fn orders(tenant: TenantTag) -> &'static str {
    tenant.set("acme"); // after authenticating the caller
    "ok"
}

async fn authorize(request: DiagnosticsRequest) -> DiagnosticsAccess {
    // Verify a tenant-scoped credential; a header that names a tenant proves nothing.
    match request.bearer_token() {
        Some(token) if verified_for_acme(token) => DiagnosticsAccess::tenant("acme"),
        _ => DiagnosticsAccess::Deny,
    }
}

// AlloyApp::new("orders").router(router).diagnostics_authorizer(authorize)
```

Then, with the credential in the environment or a file:

```bash
FERRUM_ALLOY_DIAGNOSTICS_TOKEN=... ferrum-alloy diagnose --url http://127.0.0.1:9090 --request-id <id>
ferrum-alloy diagnose --url https://ops.example/orders --request-id <id> --token-file token.txt
```

Over `https`, the command trusts only the platform trust store, and it has no option for a CA file. A management certificate issued by a private CA is accepted once that CA is trusted where the platform looks:

- macOS: the keychain trust settings, for example the CA added to the login keychain and marked trusted.
- Windows: the certificate store, with the CA imported into **Trusted Root Certification Authorities** for the current user, or for the local machine to cover every user.
- Linux and other Unix systems except Apple platforms and Android: the system CA bundle and certificate directories. When `SSL_CERT_FILE` is set, or `SSL_CERT_DIR` lists at least one non-empty path, only the certificates those name are used instead (`SSL_CERT_FILE=ca.pem ferrum-alloy diagnose --url https://...`). An empty `SSL_CERT_DIR` alone is ignored.

`SSL_CERT_FILE` and `SSL_CERT_DIR` are not read on macOS or Windows.

When the certificate is not accepted, the error names the cause after the URL, as it does for a refused connection or a timeout. Certificate errors use fixed descriptions, for example:

- `invalid peer certificate: UnknownIssuer (...)` when no chain to a trusted root can be built: either the issuing CA, such as a private CA, is not trusted on this machine, or the server did not send an intermediate certificate that links its certificate to a trusted root (serve the full chain on the management listener);
- `NotTrusted (...)` on macOS when the server also sends that CA's root, and on Windows when no chain to a trusted root can be built (`[CERT_E_CHAINING]`, as for a private CA's leaf sent without its issuer);
- `NotValidForName` for a certificate that does not cover the URL's host.

Names and other text from the server's certificate are never printed. A platform verifier's own message is never printed either, because it can quote the certificate. Errors the verifier maps to a named error, such as `Expired` or `InvalidPurpose`, show that name. Alloy also names the chain trust statuses that the verifier leaves unmapped, as `NotTrusted` (macOS `errSecNotTrusted`; Windows `CERT_E_CHAINING`, `CERT_E_UNTRUSTEDTESTROOT`; the verifier itself maps `CERT_E_UNTRUSTEDROOT` to `UnknownIssuer`). Any other rejection, which neither the verifier nor Alloy names, reads `rejected by the platform verifier`, followed by its numeric status when it gives one: a macOS `OSStatus` code (`with code -67999`) or a Windows `HRESULT` (`with status 0x800B0110`), both documented by their vendors.

Use `RequestContext::diagnostic_id()` or the `alloy.diagnostic_id` server-span field for an independent local lookup. An accepted gateway id remains a convenience alias only while it names one retained local request; reuse makes that alias ambiguous, even for matching remote traces. Separate gateway retries have separate reports linked by their actual trace ids. Reports keep the actual correlation id in `subject.request_id` and the local lookup id in collection notes; Alloy adds no diagnostic-id response header.

Every refusal is the same `404`: a denied caller, another tenant's request, an ambiguous alias, and an unknown, evicted or expired id look alike. While retrieval is installed, the management listener must bind to loopback, or, to serve other hosts directly, have `management.tls` and `management.token` with Alloy serving it (`run`, `serve` or `serve_on`). Alternatively, reach a loopback listener through a TLS-terminating proxy on the same host. Retention is bounded by `[diagnostics]` (see [configuration](configuration.md#diagnostics-feature-diagnostics)), and a live report is never treated as verified.

### From an authenticated Edge diagnostic reference

Capture the actual client response with a trusted client or recording system.
Supply its facts separately from any service report, as `client-observation.json`:

```json
{
  "reference": "fd1_3f9c2a7e5b1d4c8a9e0f6b2d7c4a1e5f",
  "namespace": "ferrum",
  "status": 502,
  "gateway_error": "connection_failure",
  "protocol": "http2",
  "request_started_at": "2026-09-27T10:15:00Z",
  "response_received_at": "2026-09-27T10:15:05Z"
}
```

`gateway_error` must be present: use null when no `X-Gateway-Error` was observed.
The times bound the request that produced the response, not the later lookup;
the window must be at most 300 seconds. Read an Edge admin JWT with
`diagnostics:read` and the namespace's `ns` claim into
`FERRUM_ALLOY_EDGE_DIAGNOSTICS_TOKEN` through your secret manager, then run:

```sh
ferrum-alloy diagnose --edge-admin-url https://edge-admin.example \
  --edge-observation client-observation.json --format json
```

You can also add `--input report.json`, `--otlp traces.jsonl`, or the service's
`--url` and `--request-id`. Those reports remain unverified and are not linked
to this capture just by being supplied together. The Edge credential is distinct
from the service credential; it cannot come from an argument or token file.
The CLI follows no redirects, bypasses environment proxies, verifies HTTPS,
and allows plaintext only directly to a canonical literal loopback IP (never
DNS localhost). A request is bounded to 2s connect, 5s total, and a 64 KiB body;
`--timeout-ms` can shorten the time bounds. A matching record with recognized
vocabulary can confirm only the gateway's recorded response facts and cited
classifications. Unknown tokens are refused; extensible labels cap confidence.
It does not prove root cause or service timing. Exporting and rereading a report
offline loses confirmation. See [ADR 0009](adr/0009-authenticated-edge-diagnostic-lookup.md)
for the trust assumptions and limits.

## Feature matrix

| Feature | Adds | Main dependencies |
|---|---|---|
| (none) | App builder, config, problems, health, limits, server, telemetry, metrics | axum, hyper, hyper-util, tokio, tower-http (catch-panic), tracing-subscriber, zeroize |
| `otel` | OTLP/HTTP trace export with a bounded processor | opentelemetry 0.33, opentelemetry-otlp, tracing-opentelemetry 0.34, reqwest (blocking), rustls |
| `tls` | rustls listener, client-certificate identity | rustls (ring), tokio-rustls, x509-parser |
| `edge` | Ferrum Edge trust modes, consumer identity handoff | ferrum-alloy-edge |
| `postgres` | SQLx pool, readiness, measured acquisition, migrations | sqlx 0.9 (postgres, rustls/ring) |
| `openapi` | Serve the utoipa document registered with `AlloyApp::openapi` ([example](configuration.md#openapi-feature-openapi)); re-exports utoipa and utoipa-axum | utoipa 6, utoipa-axum 0.3 |
| `openapi-ui` | A documentation UI for that document, under the same access policy (implies `openapi`; off until `openapi.ui = true`) | Swagger UI 5.33.0, embedded (Apache-2.0) |
| `jwt` | JWT/JWKS verification and an authorization hook (implies `http-client`) | jsonwebtoken 12 (rust_crypto), ring |
| `http-client` | Instrumented outbound client | reqwest 0.13 (rustls/ring), rustls-platform-verifier |
| `compression` | gzip/br, never for SSE, `Set-Cookie`, or `no-store` responses | tower-http |
| `cors` | Explicit allowlist CORS | tower-http |
| `diagnostics` | Tenant-scoped retrieval of one request's evidence on the management listener, behind an application-supplied authorizer | ferrum-alloy-diagnostics |
| `full` | All of the above | — |
