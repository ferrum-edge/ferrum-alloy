//! Known observation names and their lifecycle boundaries.
//!
//! This catalog mirrors `docs/measurement-semantics.md`. Rules only interpret
//! names listed here; an unknown name is preserved and reported but never used
//! as evidence.

/// A catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct CatalogEntry {
    /// Observation name.
    pub name: &'static str,
    /// Start boundary.
    pub start: &'static str,
    /// End boundary.
    pub end: &'static str,
    /// One-line meaning, including what the measurement does not cover.
    pub meaning: &'static str,
}

/// Alloy: middleware entry until the service produced response headers.
pub const ALLOY_TIME_TO_HEADERS: &str = "alloy.server.time_to_headers";
/// Alloy: middleware entry until the request span was created (exported as
/// the `alloy.server.preparation_ms` span attribute; anchors the header phase).
pub const ALLOY_SERVER_PREPARATION: &str = "alloy.server.preparation";
/// Alloy: response headers produced until the body ended, failed, or was dropped.
pub const ALLOY_BODY_DURATION: &str = "alloy.server.body_duration";
/// Alloy: middleware entry until body finalization.
pub const ALLOY_SERVER_DURATION: &str = "alloy.server.duration";
/// Alloy: an explicitly instrumented application operation.
pub const ALLOY_OPERATION_DURATION: &str = "alloy.operation.duration";
/// Alloy: time waiting for a database pool connection.
pub const ALLOY_DB_POOL_WAIT: &str = "alloy.db.pool_wait";
/// Alloy: time waiting for an admission permit.
pub const ALLOY_ADMISSION_WAIT: &str = "alloy.admission.wait";
/// Edge: request received until the transaction summary (body completion for streamed responses).
pub const EDGE_REQUEST_TOTAL: &str = "edge.request.total";
/// Edge: first backend dispatch until response headers, across all attempts and backoff.
pub const EDGE_BACKEND_TIME_TO_HEADERS: &str = "edge.backend.time_to_headers";
/// Edge: backend exchange including the full body (buffered responses only).
pub const EDGE_BACKEND_TOTAL: &str = "edge.backend.total";
/// Edge: time spent executing plugins.
pub const EDGE_PLUGIN_EXECUTION: &str = "edge.plugin_execution";
/// Edge event: the gateway rejected the request (with `phase` when known).
pub const EDGE_REQUEST_REJECTED: &str = "edge.request.rejected";
/// Edge event: the gateway classified a failure (`error_class`, `token`).
pub const EDGE_GATEWAY_ERROR: &str = "edge.gateway_error";
/// Edge event: the final response status the gateway returned.
pub const EDGE_RESPONSE: &str = "edge.response";
/// Edge event: one backend attempt, from a Ferrum Edge v0.9.9 `otel_tracing`
/// CLIENT span. It links the service span it parents to the gateway request
/// and carries its attempt number and any emitted retry or connection status.
pub const EDGE_BACKEND_ATTEMPT: &str = "edge.backend.attempt";
/// Edge: elapsed time of one v0.9.9 backend-attempt CLIENT span. It is
/// `unavailable` when the span lacks a timestamp or ends before it starts.
pub const EDGE_BACKEND_ATTEMPT_DURATION: &str = "edge.backend.attempt.duration";
/// Edge: connection setup completed by one backend attempt.
pub const EDGE_BACKEND_CONNECTION_SETUP: &str = "edge.backend.connection.setup";
/// Edge: DNS phase of a connection established by one backend attempt.
pub const EDGE_BACKEND_CONNECTION_DNS: &str = "edge.backend.connection.dns";
/// Edge: TCP phase of a connection established by one backend attempt.
pub const EDGE_BACKEND_CONNECTION_TCP_CONNECT: &str = "edge.backend.connection.tcp_connect";
/// Edge: TLS phase of a connection established by one backend attempt.
pub const EDGE_BACKEND_CONNECTION_TLS_HANDSHAKE: &str = "edge.backend.connection.tls_handshake";
/// Edge event: whether one backend attempt reused a pooled connection.
pub const EDGE_BACKEND_CONNECTION_REUSED: &str = "edge.backend.connection_reused";
/// Alloy event: the service received and answered a request.
pub const ALLOY_RESPONSE: &str = "alloy.response";

/// Observation attribute naming the nearest ancestor of an Alloy span that
/// yielded observations of its own, set by the OTLP importer only when the
/// span's own parent is an ordinary span of the same service instance (one
/// with no Alloy measurement, such as a `tracing` span around a handler
/// step, under any instrumentation scope) that the report therefore does
/// not contain. Diagnosis follows it in place of the
/// parent id when linking an operation to its server. It is lineage only:
/// the skipped spans are never measurements, and `span.parent_span_id`
/// still names the real parent.
pub const LINEAGE_PARENT_SPAN_ID: &str = "lineage.parent_span_id";
/// Client event: a response header value the client observed (e.g. `X-Gateway-Error`).
pub const CLIENT_RESPONSE_HEADER: &str = "client.response_header";

/// The `header` of a [`CLIENT_RESPONSE_HEADER`] event that records a Ferrum
/// Edge diagnostic reference (`X-Ferrum-Diagnostic-Ref`, Edge v0.9.9
/// `src/diagnostic_ref.rs`), compared case-insensitively. Edge stamps it on
/// the error responses the gateway authors when `FERRUM_DIAGNOSTIC_REFS` is
/// `errors` or `all` (the default is `off`); v0.9.8 never sends it. It is an
/// opaque identifier, not a measurement, and Edge exports it on no span.
pub const EDGE_DIAGNOSTIC_REF_HEADER: &str = "x-ferrum-diagnostic-ref";

/// The grammar of every reference Ferrum Edge v0.9.9 mints, as the pinned
/// `contracts-edge-0.9.9` `vocabularies/gateway-headers.json` states it:
/// `fd1_` and 32 lowercase hex digits, or, with
/// `FERRUM_DIAGNOSTIC_REF_REPLICA_TAG=true`, `fd2_`, an 8-digit lowercase hex
/// replica id, `_`, and 32 lowercase hex digits. [`is_edge_diagnostic_ref`]
/// implements it.
pub const EDGE_DIAGNOSTIC_REF_PATTERN: &str = "^(fd1_[0-9a-f]{32}|fd2_[0-9a-f]{8}_[0-9a-f]{32})$";

/// Whether `value` is a reference Ferrum Edge mints
/// ([`EDGE_DIAGNOSTIC_REF_PATTERN`]). A value that is not is never
/// interpreted and never belongs in a lookup URL.
pub fn is_edge_diagnostic_ref(value: &str) -> bool {
    if let Some(random) = value.strip_prefix("fd1_") {
        return is_lower_hex(random, 32);
    }
    edge_diagnostic_ref_replica(value).is_some()
}

/// The replica id a replica-tagged (`fd2_`) reference names, when `value` is
/// one. Only the gateway process with that replica id resolves it.
pub fn edge_diagnostic_ref_replica(value: &str) -> Option<&str> {
    let (replica, random) = value.strip_prefix("fd2_")?.split_once('_')?;
    if is_lower_hex(replica, 8) && is_lower_hex(random, 32) {
        Some(replica)
    } else {
        None
    }
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Every catalog entry.
pub const ENTRIES: &[CatalogEntry] = &[
    CatalogEntry {
        name: ALLOY_TIME_TO_HEADERS,
        start: "alloy.middleware_entry",
        end: "alloy.response_headers_produced",
        meaning: "Alloy telemetry middleware entry until the inner service returned response headers to Hyper. Excludes accept, TLS handshake, and request-head parsing before the service was called. Its interval starts at middleware entry (the server span start minus alloy.server.preparation_ms, or the span start when that attribute is absent) and ends at that anchor plus this duration, never at the span end, which is body finalization.",
    },
    CatalogEntry {
        name: ALLOY_SERVER_PREPARATION,
        start: "alloy.middleware_entry",
        end: "alloy.request_span_created",
        meaning: "Alloy telemetry middleware entry until the request span was created, after request classification, header and trace-context preparation. Exported only as the span attribute alloy.server.preparation_ms, which moves the header-phase anchor from the span start back to middleware entry. Local monotonic time; not a network or service-handler measurement.",
    },
    CatalogEntry {
        name: ALLOY_BODY_DURATION,
        start: "alloy.response_headers_produced",
        end: "alloy.response_body_finalized",
        meaning: "Response headers produced until the body yielded its last frame to Hyper, failed, or was dropped. Not proof that the client received the bytes.",
    },
    CatalogEntry {
        name: ALLOY_SERVER_DURATION,
        start: "alloy.middleware_entry",
        end: "alloy.response_body_finalized",
        meaning: "Whole service-observed request lifetime inside Alloy middleware.",
    },
    CatalogEntry {
        name: ALLOY_OPERATION_DURATION,
        start: "alloy.operation_start",
        end: "alloy.operation_end",
        meaning: "Application-observed duration of an explicitly instrumented operation. For database calls this is client-observed call time, not database server execution time.",
    },
    CatalogEntry {
        name: ALLOY_DB_POOL_WAIT,
        start: "alloy.pool_acquire_start",
        end: "alloy.pool_acquire_end",
        meaning: "Time waiting to acquire a pooled database connection. Repeated acquires in one operation record repeated values; the last value present is used, never a sum.",
    },
    CatalogEntry {
        name: ALLOY_ADMISSION_WAIT,
        start: "alloy.admission_start",
        end: "alloy.admission_granted",
        meaning: "Time waiting for an Alloy admission permit when the admission limiter is enabled.",
    },
    CatalogEntry {
        name: EDGE_REQUEST_TOTAL,
        start: "edge.request_received",
        end: "edge.transaction_summary",
        meaning: "Ferrum Edge latency_total_ms: handler entry until the transaction summary; refreshed at body completion for streamed responses.",
    },
    CatalogEntry {
        name: EDGE_BACKEND_TIME_TO_HEADERS,
        start: "edge.backend_dispatch_start",
        end: "edge.backend_response_headers",
        meaning: "Ferrum Edge latency_backend_ttfb_ms: spans every retry attempt and backoff; for buffered responses it equals the full backend exchange including the body.",
    },
    CatalogEntry {
        name: EDGE_BACKEND_TOTAL,
        start: "edge.backend_dispatch_start",
        end: "edge.backend_body_buffered",
        meaning: "Ferrum Edge latency_backend_total_ms: only reported for buffered responses.",
    },
    CatalogEntry {
        name: EDGE_PLUGIN_EXECUTION,
        start: "edge.plugin_phases",
        end: "edge.plugin_phases",
        meaning: "Ferrum Edge latency_plugin_execution_ms: cumulative plugin execution time.",
    },
    CatalogEntry {
        name: EDGE_BACKEND_ATTEMPT_DURATION,
        start: "edge.backend_attempt_dispatch",
        end: "edge.backend_attempt_completion",
        meaning: "Ferrum Edge v0.9.9 CLIENT span duration for one backend attempt, from its dispatch until its outcome is known: the response head when the response streams, the complete response when it is buffered, including any connection setup the attempt performed. Exception: on Edge's HTTP/3 frontend bridge to an HTTP/1.1 or HTTP/2 backend, a buffered attempt usually ends at its response head; Edge names no frontend protocol, so a buffered attempt counts as including the body only when it carries the `gateway.backend.connection.reused` attribute, which only the direct HTTP/2 and gRPC pools (never that bridge) do. Retries are separate sibling spans and retry backoff falls between them; this is not the request across attempts and backoff.",
    },
    CatalogEntry {
        name: EDGE_BACKEND_CONNECTION_SETUP,
        start: "edge.backend_connection_setup_start",
        end: "edge.backend_connection_established",
        meaning: "Ferrum Edge gateway.backend.connection.setup_ms: total connection setup performed by this attempt. Absent when setup was not observed or the connection was reused; a reused connection has no setup phase.",
    },
    CatalogEntry {
        name: EDGE_BACKEND_CONNECTION_DNS,
        start: "edge.backend_dns_resolution_start",
        end: "edge.backend_dns_resolution_end",
        meaning: "Ferrum Edge gateway.backend.connection.dns_ms: DNS phase observed while this attempt established a connection.",
    },
    CatalogEntry {
        name: EDGE_BACKEND_CONNECTION_TCP_CONNECT,
        start: "edge.backend_tcp_connect_start",
        end: "edge.backend_tcp_connect_end",
        meaning: "Ferrum Edge gateway.backend.connection.tcp_connect_ms: TCP phase observed while this attempt established a connection.",
    },
    CatalogEntry {
        name: EDGE_BACKEND_CONNECTION_TLS_HANDSHAKE,
        start: "edge.backend_tls_handshake_start",
        end: "edge.backend_tls_handshake_end",
        meaning: "Ferrum Edge gateway.backend.connection.tls_handshake_ms: TLS handshake observed while this attempt established a connection.",
    },
];

/// Event names rules understand.
pub const EVENTS: &[&str] = &[
    EDGE_REQUEST_REJECTED,
    EDGE_GATEWAY_ERROR,
    EDGE_RESPONSE,
    EDGE_BACKEND_ATTEMPT,
    EDGE_BACKEND_CONNECTION_REUSED,
    ALLOY_RESPONSE,
    CLIENT_RESPONSE_HEADER,
];

/// Evidence keys of the authenticated, response-bound Edge record finding
/// (`alloy.r009`, ADR 0009). These are classifications and identity checks,
/// not measurements. Creation/expiry times only bind a response window;
/// duration buckets are never converted into numeric durations. Raw records
/// and operator configuration are not report observations.
pub const EDGE_RECORD_EVIDENCE_KEYS: &[&str] = &[
    "edge.record.ref",
    "edge.record.status",
    "edge.record.gateway_error",
    "edge.record.protocol",
    "edge.record.created_at",
    "edge.record.detail.backend_dispatch",
    "edge.record.detail.error_class",
    "edge.record.detail.body_error_class",
    "edge.record.detail.route_timeout_phase",
];

/// Looks up a measurement entry.
pub fn entry(name: &str) -> Option<&'static CatalogEntry> {
    ENTRIES.iter().find(|entry| entry.name == name)
}

/// Returns `true` when `name` is a known measurement or event.
pub fn is_known(name: &str) -> bool {
    entry(name).is_some() || EVENTS.contains(&name)
}

/// Ferrum Edge `rejection_phase` values that run before any upstream attempt
/// (Edge `docs/plugin_execution_order.md`; the HTTP/3-only
/// `route_request_timeout_h3_upload` is not mapped). `h1_framing_unverified` and
/// `client_trust_withdrawn` are recorded only in Edge's diagnostic reference,
/// v0.9.19's `gateway_closed_h3_upload` is not mapped because it does not say
/// whether an upstream attempt began, and
/// `websocket_permessage_deflate` rejects a backend's answer after the upstream attempt.
/// v0.9.19's client-abort phases (`client_disconnect_before_response`,
/// `protocol_error_before_response`, `connection_closed_before_response` and
/// the `gateway_close_*` phases) can fire while Edge awaits backend response
/// headers, so they are not pre-upstream either. v0.9.21 logs a non-`POST`
/// gRPC or gRPC-Web refusal before any plugin as `grpc_post_required`, and an
/// HTTP/1.1 or HTTP/2 request body refused while it is buffered (`413`, `408`,
/// `503`) by the collector before `authenticate`, `authorize`, `before_proxy`
/// or dispatch as `request_body_refused_before_*` (Edge #7163); both are
/// pre-upstream. Its gateway-internal exits `invalid_backend_path`,
/// `websocket_upgrade_unavailable` and `mesh_transport_dispatch_required`
/// (Edge #7156, #7157) are not mapped, because not every site that logs them
/// is shown to precede every upstream attempt. v1.2.0 answers `503` with
/// `no_upstream_target` when a proxy's `upstream_id` resolves to no target,
/// before the circuit breaker, admission and any dial (Edge #7778). Its
/// `request_body_refused_during_dispatch` is not mapped, because it names an
/// upload refused after dispatch began.
pub const EDGE_PRE_UPSTREAM_PHASES: &[&str] = &[
    "allowed_methods",
    "on_request_received",
    "authenticate",
    "authorize",
    "before_proxy",
    "on_backend_path_resolved",
    "on_final_request_body",
    "finalized_request_egress",
    "circuit_breaker_open",
    "max_forwards",
    "grpc_deadline_preflight",
    "route_request_timeout_early_upload",
    "route_protocol_admission",
    "query_trigger_admission",
    "grpc_post_required",
    "request_body_refused_before_authenticate",
    "request_body_refused_before_authorize",
    "request_body_refused_before_before_proxy",
    "request_body_refused_before_dispatch",
    "no_upstream_target",
    "backend_max_connections",
    "websocket_connection_limit",
    "adaptive_concurrency",
];

/// The closed `X-Gateway-Error` token vocabulary of the supported Ferrum Edge
/// releases (`src/retry.rs`), each token with Alloy's user-facing explanation,
/// which rule `alloy.r007` renders into findings. There are nine tokens since
/// v0.9.17, which added `loop_detected`; v0.9.8 added `request_timeout`.
///
/// A header names no Edge version, so each explanation holds for every
/// supported release and is never narrower than an earlier release's meaning:
/// in v0.9.7, `backend_timeout` also covered route deadlines that expired
/// before any backend held the request. The release-specific meanings in the
/// pinned `contracts/ferrum-contracts/vocabularies/gateway-errors.json` are
/// narrower and use Edge-internal terms, so they are never rendered. The
/// pairing tests in `ferrum-alloy-edge` check that both token sets agree.
pub const EDGE_GATEWAY_ERROR_TOKENS: &[(&str, &str)] = &[
    (
        "connection_failure",
        "The gateway could not hand the request to the configured backend: DNS, TCP connect (refused or timed out), TLS or pool failure, a connected backend that does not serve the needed HTTP version, refused the request unprocessed or closed the connection before the request was sent, or the gateway's own connection limit, pending-request limit or egress policy. The service did not process that attempt.",
    ),
    (
        "backend_timeout",
        "A gateway backend or route deadline elapsed.",
    ),
    (
        "backend_error",
        "The backend exchange failed, or the gateway refused locally after dispatch was considered.",
    ),
    (
        "circuit_breaker_open",
        "The gateway's circuit breaker for this backend was open.",
    ),
    (
        "overload",
        "The gateway shed load, was draining, or hit an output ceiling.",
    ),
    (
        "config_stale",
        "The gateway data plane's configuration fence was stale.",
    ),
    (
        "concurrency_limit",
        "An adaptive or static gateway concurrency limit rejected the request.",
    ),
    (
        "request_timeout",
        "A gateway route's total request deadline expired before any backend held the request.",
    ),
    (
        "loop_detected",
        "The gateway refused the request before routing because the X-Ferrum-Hops count it received had reached its hop limit; no backend was contacted.",
    ),
];
