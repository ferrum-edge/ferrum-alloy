//! The management listener: health, metrics, and published documents.
//!
//! It binds to loopback by default. Detailed health, metrics, and the
//! OpenAPI document require `Authorization: Bearer <management.token>` even
//! on loopback. Without a token, only the minimal probes are accessible
//! (diagnostics has its own authorizer). Configuration validation refuses a
//! non-loopback management bind without a token, and `AlloyParts::serve_on`
//! refuses a management listener actually bound off loopback without one.
//! Probe and detailed responses are `no-store`.
//!
//! Requests are rate-limited before any handler or token check runs: per
//! client, and except for the probes, which have a budget of their own, per
//! listener (see [`crate::rate_limit`]).
//!
//! With the `openapi-ui` feature and `openapi.ui`, the documentation UI is
//! served beside the OpenAPI document and requires the same token.
//!
//! With the `diagnostics` feature and an installed authorizer, it also serves
//! `GET /diagnostics/v1/requests/{request_id}`, which the authorizer rather
//! than the management token guards (see `crate::diagnostics`).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue, WWW_AUTHENTICATE};
use tokio::sync::Semaphore;
use tower_http::catch_panic::CatchPanicLayer;

use crate::config::Secret;
use crate::health::{self, Readiness};
use crate::lifecycle::Lifecycle;
use crate::problem::{Problem, ProblemKind};
use crate::rate_limit::{self, RateLimiter};
use crate::server::ServerStats;

/// Liveness probe path of the management listener.
const LIVENESS_PATH: &str = "/livez";

/// Readiness probe path of the management listener.
const READINESS_PATH: &str = "/readyz";

/// Detailed health path of the management listener.
const HEALTH_PATH: &str = "/health";

/// Metrics path of the management listener.
const METRICS_PATH: &str = "/metrics";

/// Probe paths, rate-limited separately from the rest of the listener.
pub(crate) const PROBE_PATHS: [&str; 2] = [LIVENESS_PATH, READINESS_PATH];

/// Paths the management listener always serves, whatever the configuration.
pub(crate) const FIXED_PATHS: [&str; 4] =
    [LIVENESS_PATH, READINESS_PATH, HEALTH_PATH, METRICS_PATH];

#[derive(Clone)]
pub(crate) struct ManagementState {
    pub(crate) readiness: Arc<Readiness>,
    pub(crate) lifecycle: Lifecycle,
    pub(crate) token: Option<Secret>,
    pub(crate) service: String,
    pub(crate) version: Option<String>,
    pub(crate) app_stats: Arc<ServerStats>,
    /// Connection counters of the management listener Alloy serves this
    /// router on; they stay zero when the router is served elsewhere.
    pub(crate) management_stats: Arc<ServerStats>,
    pub(crate) openapi: Option<Bytes>,
    #[cfg(feature = "openapi-ui")]
    pub(crate) openapi_ui: Option<crate::openapi_ui::DocsUi>,
    pub(crate) rate_limiter: Option<Arc<RateLimiter>>,
    #[cfg(feature = "diagnostics")]
    pub(crate) diagnostics: Option<crate::diagnostics::Retrieval>,
}

/// Scrapes that may render at the same time; further ones wait their turn.
const MAX_CONCURRENT_RENDERS: usize = 2;

/// Renders the whole exposition once a render slot is free. Every family is
/// sampled before the first yield, so a request that finishes while the text
/// is formatted is in none of them; only the request metrics, which grow
/// with the series, are formatted in batches between yields.
///
/// The slot is held until the text is complete and released before the
/// response is sent, so a slow client never holds one. All of the work
/// happens in this future: when the client disconnects or the listener
/// closes the connection at the drain budget, dropping it stops the render
/// and frees its slot.
async fn render_scrape(state: &ManagementState, renders: &Semaphore) -> String {
    // The semaphore is never closed, so this always gets a permit.
    let _permit = renders.acquire().await;
    let mut requests = state.lifecycle.metrics().prometheus_snapshot();
    let app: &ServerStats = &state.app_stats;
    let management: &ServerStats = &state.management_stats;
    let mut rest = ServerStats::render_prometheus(&[("app", app), ("management", management)]);
    if let Some(limiter) = &state.rate_limiter {
        rest.push_str(&limiter.render_prometheus());
    }
    #[cfg(feature = "diagnostics")]
    if let Some(retrieval) = &state.diagnostics {
        rest.push_str(&retrieval.store.render_prometheus());
    }
    let mut text = String::new();
    while requests.render_batch(&mut text) {
        tokio::task::yield_now().await;
    }
    text.push_str(&rest);
    text
}

/// Constant-time comparison of equal-length byte strings. Length differences
/// return early; token length is not treated as secret.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Applies the rule that validation applies to `management.bind` to `addr`,
/// the address a management listener is actually bound to: off loopback, a
/// token is required. `token` says whether one is configured.
pub(crate) fn check_listener(addr: SocketAddr, token: bool) -> Result<(), String> {
    if token || addr.ip().is_loopback() {
        return Ok(());
    }
    Err(format!(
        "the management listener is bound to {addr}, which is not loopback; set management.token (FERRUM_ALLOY_MANAGEMENT_TOKEN) or bind it to loopback"
    ))
}

pub(crate) fn authorized(headers: &HeaderMap, token: Option<&Secret>) -> bool {
    let Some(token) = token else {
        // Loopback is shared with local processes and same-netns sidecars.
        // Binding there does not authenticate an operator.
        return false;
    };
    // Several `Authorization` headers are refused, whatever their values.
    crate::bearer::sole(headers)
        .ok()
        .flatten()
        .is_some_and(|presented| constant_time_eq(presented.as_bytes(), token.expose().as_bytes()))
}

fn unauthorized() -> Response {
    no_store(
        Problem::new(ProblemKind::Unauthorized)
            .with_detail("A valid management bearer token is required.")
            .with_header(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"))
            .into_response(),
    )
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub(crate) fn router(state: ManagementState, openapi_path: &str) -> Router {
    let renders = Arc::new(Semaphore::new(MAX_CONCURRENT_RENDERS));
    router_with(state, openapi_path, renders)
}

/// [`router`], with the slots that bound concurrent scrapes.
fn router_with(state: ManagementState, openapi_path: &str, renders: Arc<Semaphore>) -> Router {
    let mut router = Router::new()
        .route(LIVENESS_PATH, get(|| async { health::liveness() }))
        .route(
            READINESS_PATH,
            get(|State(state): State<ManagementState>| async move {
                health::readiness(&state.readiness, &state.lifecycle).await
            }),
        )
        .route(
            HEALTH_PATH,
            get(
                |State(state): State<ManagementState>, headers: HeaderMap| async move {
                    if !authorized(&headers, state.token.as_ref()) {
                        return unauthorized();
                    }
                    health::detailed(
                        &state.readiness,
                        &state.lifecycle,
                        &state.service,
                        state.version.as_deref(),
                    )
                    .await
                },
            ),
        )
        .route(
            METRICS_PATH,
            get(
                move |State(state): State<ManagementState>, headers: HeaderMap| async move {
                    if !authorized(&headers, state.token.as_ref()) {
                        return unauthorized();
                    }
                    let text = render_scrape(&state, &renders).await;
                    no_store(
                        (
                            StatusCode::OK,
                            [(
                                CONTENT_TYPE,
                                HeaderValue::from_static(
                                    "text/plain; version=0.0.4; charset=utf-8",
                                ),
                            )],
                            text,
                        )
                            .into_response(),
                    )
                },
            ),
        );
    if state.openapi.is_some() {
        router = router.route(
            openapi_path,
            get(
                |State(state): State<ManagementState>, headers: HeaderMap| async move {
                    if !authorized(&headers, state.token.as_ref()) {
                        return unauthorized();
                    }
                    openapi_response(state.openapi)
                },
            ),
        );
    }
    #[cfg(feature = "openapi-ui")]
    if let Some(ui) = &state.openapi_ui {
        let guard = middleware::from_fn_with_state(state.token.clone(), require_token);
        router = router.merge(ui.routes::<ManagementState>().route_layer(guard));
    }
    #[cfg(feature = "diagnostics")]
    if let Some(retrieval) = state.diagnostics.clone() {
        use axum::extract::rejection::PathRejection;
        use axum::extract::{Path, Request};
        let handler = move |request_id: Result<Path<String>, PathRejection>, request: Request| {
            let retrieval = retrieval.clone();
            async move { retrieval.retrieve(request_id, request).await }
        };
        router = router.route(crate::diagnostics::ROUTE, get(handler));
    }
    let limiter = state.rate_limiter.clone();
    // Same sanitized panic boundary as the application router: a panicking
    // handler (for example a readiness callback) becomes a generic 500,
    // never an unwind carrying the panic message to the client.
    let router = router
        .method_not_allowed_fallback(crate::normalize::method_not_allowed_fallback)
        .fallback(|| async { Problem::new(ProblemKind::RouteNotFound).into_response() })
        .with_state(state)
        .layer(CatchPanicLayer::custom(crate::normalize::panic_response));
    let Some(limiter) = limiter else {
        return router;
    };
    // Outermost, so it also covers the fallback and `405` responses.
    let layer = middleware::from_fn_with_state(limiter, rate_limit::enforce);
    router.layer(layer)
}

/// Admits requests that carry the management token, as the OpenAPI
/// document's handler does.
#[cfg(feature = "openapi-ui")]
async fn require_token(
    State(token): State<Option<Secret>>,
    request: axum::extract::Request,
    next: middleware::Next,
) -> Response {
    if !authorized(request.headers(), token.as_ref()) {
        return unauthorized();
    }
    next.run(request).await
}

/// Serves the OpenAPI document. `Bytes` is reference-counted, so a request
/// shares the registered document instead of copying it.
pub(crate) fn openapi_response(document: Option<Bytes>) -> Response {
    match document {
        Some(bytes) => no_store(
            (
                StatusCode::OK,
                [(CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                bytes,
            )
                .into_response(),
        ),
        None => Problem::new(ProblemKind::RouteNotFound).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use http::header::AUTHORIZATION;

    use super::*;

    #[test]
    fn bearer_tokens_are_compared_exactly() {
        let token = Secret::new("0123456789abcdef0123456789abcdef");
        let mut headers = HeaderMap::new();
        assert!(!authorized(&headers, Some(&token)));
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Bearer 0123456789abcdef0123456789abcdee"),
        );
        assert!(!authorized(&headers, Some(&token)));
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Basic 0123456789abcdef0123456789abcdef"),
        );
        assert!(
            !authorized(&headers, Some(&token)),
            "only the bearer scheme"
        );
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("bearer 0123456789abcdef0123456789abcdef"),
        );
        assert!(
            authorized(&headers, Some(&token)),
            "auth schemes are case-insensitive (RFC 9110)"
        );
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Bearer 0123456789abcdef0123456789abcdef"),
        );
        assert!(authorized(&headers, Some(&token)));
        assert!(!authorized(&HeaderMap::new(), None));
        assert!(!authorized(&headers, None));
    }

    /// Several `Authorization` headers are refused, whatever their values,
    /// like diagnostic retrieval and JWT verification: another component
    /// could act on a different copy than the one checked here.
    #[test]
    fn several_authorization_headers_are_refused() {
        let token = Secret::new("0123456789abcdef0123456789abcdef");
        let valid = "Bearer 0123456789abcdef0123456789abcdef";
        let headers = |values: &[&'static str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append(AUTHORIZATION, HeaderValue::from_static(value));
            }
            headers
        };
        assert!(authorized(&headers(&[valid]), Some(&token)));
        assert!(authorized(
            &headers(&["Bearer   0123456789abcdef0123456789abcdef  "]),
            Some(&token)
        ));
        assert!(!authorized(
            &headers(&[valid, "Bearer wrong"]),
            Some(&token)
        ));
        assert!(!authorized(
            &headers(&["Bearer wrong", valid]),
            Some(&token)
        ));
        assert!(!authorized(&headers(&[valid, valid]), Some(&token)));
        assert!(!authorized(&headers(&["Basic abc", valid]), Some(&token)));
        assert!(!authorized(&headers(&["Bearer"]), Some(&token)));
        assert!(!authorized(&headers(&["Bearer  "]), Some(&token)));
    }
}

/// `/metrics` through the whole management router.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod scrape_tests {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use axum::body::Body;
    use axum::extract::Request;
    use ferrum_alloy_telemetry::{Metrics, RecordRouteLayer, TelemetryLayer};
    #[cfg(feature = "diagnostics")]
    use futures_util::FutureExt as _;
    use futures_util::poll;
    use http::header::AUTHORIZATION;
    use tower::{Layer as _, ServiceExt as _};

    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    struct Fixture {
        state: ManagementState,
        renders: Arc<Semaphore>,
        management: Router,
        #[cfg(feature = "diagnostics")]
        store: Arc<crate::diagnostics::EvidenceStore>,
    }

    fn fixture() -> Fixture {
        let metrics = Arc::new(Metrics::default());
        #[cfg(feature = "diagnostics")]
        let store = Arc::new(crate::diagnostics::EvidenceStore::new(&Default::default()));
        let checks = Default::default();
        let readiness = Readiness::new(checks, Duration::from_secs(5), Duration::from_secs(2));
        let state = ManagementState {
            readiness: Arc::new(readiness),
            lifecycle: Lifecycle::new(metrics),
            token: Some(Secret::new(TOKEN)),
            service: "scrape".into(),
            version: None,
            app_stats: Arc::default(),
            management_stats: Arc::default(),
            openapi: None,
            #[cfg(feature = "openapi-ui")]
            openapi_ui: None,
            rate_limiter: Some(Arc::new(RateLimiter::new(&Default::default()))),
            #[cfg(feature = "diagnostics")]
            diagnostics: Some(crate::diagnostics::Retrieval {
                authorizer: Arc::new(|_: crate::diagnostics::DiagnosticsRequest| async {
                    crate::diagnostics::DiagnosticsAccess::Deny
                }),
                store: Arc::clone(&store),
                service: "scrape".into(),
            }),
        };
        let renders = Arc::new(Semaphore::new(MAX_CONCURRENT_RENDERS));
        Fixture {
            management: router_with(state.clone(), "/openapi.json", Arc::clone(&renders)),
            state,
            renders,
            #[cfg(feature = "diagnostics")]
            store,
        }
    }

    impl Fixture {
        /// An unpolled scrape with the management token.
        fn scrape(&self) -> impl Future<Output = Response> + Send + use<> {
            let request = Request::get(METRICS_PATH)
                .header(AUTHORIZATION, format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .unwrap();
            let management = self.management.clone();
            async move { management.oneshot(request).await.unwrap() }
        }

        /// The exposition as a handler that never yields renders it: the
        /// families one after the other, in their documented order.
        fn synchronous(&self) -> String {
            let mut text = self.state.lifecycle.metrics().render_prometheus();
            text.push_str(&ServerStats::render_prometheus(&[
                ("app", &self.state.app_stats),
                ("management", &self.state.management_stats),
            ]));
            let limiter = self.state.rate_limiter.as_ref().unwrap();
            text.push_str(&limiter.render_prometheus());
            #[cfg(feature = "diagnostics")]
            text.push_str(&self.store.render_prometheus());
            text
        }

        /// Answers one request per path on an instrumented application.
        async fn request(&self, paths: impl Iterator<Item = String>) -> Vec<Response> {
            let layer = TelemetryLayer::new(Default::default())
                .unwrap()
                .with_metrics(self.state.lifecycle.metrics());
            #[cfg(feature = "diagnostics")]
            let layer = layer.with_evidence_sink(self.store.clone());
            let paths: Vec<String> = paths.collect();
            let mut router = Router::new();
            for path in &paths {
                #[cfg(feature = "diagnostics")]
                let handler = get(|tenant: crate::diagnostics::TenantTag| async move {
                    tenant.set("acme");
                    "ok"
                });
                #[cfg(not(feature = "diagnostics"))]
                let handler = get(|| async { "ok" });
                router = router.route(path, handler);
            }
            let service = layer.layer(router.layer(RecordRouteLayer));
            let mut responses = Vec::new();
            for path in &paths {
                let request = Request::get(path).body(Body::empty()).unwrap();
                let response = service.clone().oneshot(request).await.unwrap();
                responses.push(response.map(Body::new));
            }
            responses
        }
    }

    async fn text(response: Response) -> String {
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX);
        String::from_utf8(body.await.unwrap().to_vec()).unwrap()
    }

    /// The value of an exact series, or `None` when it is not rendered.
    fn value(text: &str, series: &str) -> Option<u64> {
        text.lines()
            .find_map(|line| line.strip_prefix(series)?.strip_prefix(' ')?.parse().ok())
    }

    /// On one runtime thread, another task runs many times during a large
    /// scrape, whose text is that of a handler that never yields.
    #[tokio::test]
    async fn a_large_scrape_yields_and_renders_the_same_text() {
        let fixture = fixture();
        drop(fixture.request((0..500).map(|n| format!("/r{n}"))).await);
        let turns = std::cell::Cell::new(0);
        let other = async {
            loop {
                turns.set(turns.get() + 1);
                tokio::task::yield_now().await;
            }
        };
        let response = tokio::select! {
            response = fixture.scrape() => response,
            () = other => unreachable!(),
        };
        assert!(turns.get() >= 30, "{}", turns.get());
        assert_eq!(text(response).await, fixture.synchronous());
    }

    /// On one runtime thread, whatever finishes while a scrape yields is in
    /// none of its families, and in all of them at the next scrape.
    #[tokio::test]
    async fn a_request_finishing_during_a_yield_is_in_no_family() {
        let fixture = fixture();
        let open = fixture.request(std::iter::once("/open".to_owned())).await;
        let duration = "http_server_request_duration_seconds_count{http_request_method=\"GET\",http_route=\"/open\",http_response_status_code=\"200\"}";
        let families = |text: &str| {
            [
                value(text, "http_server_active_requests"),
                value(text, duration),
                value(
                    text,
                    "ferrum_alloy_response_body_outcomes_total{outcome=\"cancelled\"}",
                ),
                value(text, "ferrum_alloy_active_connections{listener=\"app\"}"),
                #[cfg(feature = "diagnostics")]
                value(text, "ferrum_alloy_diagnostics_stored_total"),
                #[cfg(feature = "diagnostics")]
                value(text, "ferrum_alloy_diagnostics_records"),
            ]
        };
        let before = fixture.synchronous();
        let mut scrape = Box::pin(fixture.scrape());
        assert!(poll!(&mut scrape).is_pending(), "the scrape has yielded");
        // The request finishes and a connection opens.
        drop(open);
        let connections = &fixture.state.app_stats.active_connections;
        connections.fetch_add(1, Ordering::Relaxed);
        let during = text(scrape.await).await;
        assert_eq!(families(&during), families(&before));
        assert_eq!(value(&during, duration), None);
        let after = text(fixture.scrape().await).await;
        let mut expected = vec![Some(0), Some(1), Some(1), Some(1)];
        if cfg!(feature = "diagnostics") {
            expected.extend([Some(1), Some(1)]);
        }
        assert_eq!(families(&after).to_vec(), expected);
    }

    /// A slot covers the whole exposition: two scrapes held up in the
    /// diagnostic families keep theirs, and a third one waits.
    #[cfg(feature = "diagnostics")]
    #[tokio::test]
    async fn at_most_two_scrapes_render_with_diagnostics() {
        let fixture = fixture();
        drop(fixture.request((0..40).map(|n| format!("/r{n}"))).await);
        let blocked = fixture.store.hold();
        let threads: Vec<_> = (0..MAX_CONCURRENT_RENDERS)
            .map(|_| {
                let scrape = fixture.scrape();
                std::thread::spawn(move || {
                    let mut runtime = tokio::runtime::Builder::new_current_thread();
                    runtime
                        .build()
                        .unwrap()
                        .block_on(async { text(scrape.await).await })
                })
            })
            .collect();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while fixture.renders.available_permits() > 0 {
            assert!(std::time::Instant::now() < deadline, "scrapes never began");
            std::thread::sleep(Duration::from_millis(1));
        }
        // Long enough for a render that does not cover the diagnostics to
        // have given its slot back.
        std::thread::sleep(Duration::from_millis(300));
        let held = fixture.renders.available_permits();
        let mut third = Box::pin(fixture.scrape());
        // Polled only while no slot is free: it would block on the store.
        let waits = held == 0 && (0..100).all(|_| third.as_mut().now_or_never().is_none());
        drop(blocked);
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(held, 0, "a slot was given back before the diagnostics");
        assert!(waits, "a third scrape did not wait");
        assert_eq!(text(third.await).await, fixture.synchronous());
        assert_eq!(fixture.renders.available_permits(), MAX_CONCURRENT_RENDERS);
    }

    /// Dropped scrapes, rendering or waiting, give back what they held, and
    /// a finished one does so although its body has not been read.
    #[tokio::test]
    async fn dropped_and_unread_scrapes_hold_no_slot() {
        let fixture = fixture();
        drop(fixture.request((0..100).map(|n| format!("/r{n}"))).await);
        let mut running: Vec<_> = (0..MAX_CONCURRENT_RENDERS)
            .map(|_| Box::pin(fixture.scrape()))
            .collect();
        for scrape in &mut running {
            assert!(poll!(scrape).is_pending());
        }
        assert_eq!(fixture.renders.available_permits(), 0);
        let mut abandoned = Box::pin(fixture.scrape());
        let mut waiting = Box::pin(fixture.scrape());
        for _ in 0..100 {
            assert!(poll!(&mut abandoned).is_pending());
            assert!(poll!(&mut waiting).is_pending(), "no slot is free");
        }
        drop(abandoned);
        running.pop();
        let unread = waiting.await;
        assert_eq!(fixture.renders.available_permits(), 1);
        drop(running);
        assert_eq!(fixture.renders.available_permits(), MAX_CONCURRENT_RENDERS);
        assert_eq!(text(unread).await, fixture.synchronous());
    }

    /// A refused scrape takes no slot: it is answered while none is free.
    #[tokio::test]
    async fn an_unauthorized_scrape_does_not_wait() {
        let fixture = fixture();
        let _slots = fixture.renders.acquire_many(2).await.unwrap();
        let request = Request::get(METRICS_PATH).body(Body::empty()).unwrap();
        let answer = fixture.management.clone().oneshot(request).await.unwrap();
        assert_eq!(answer.status(), StatusCode::UNAUTHORIZED);
    }
}
