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
use ferrum_alloy_telemetry::Metrics;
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

/// Renders the request metrics as they are once a render slot is free,
/// yielding to the runtime's other tasks between batches. All of the work
/// happens in this future, so when the client disconnects or the listener
/// closes the connection at the drain budget, dropping it stops the render
/// and frees its slot.
async fn render_metrics(metrics: &Metrics, renders: &Semaphore) -> String {
    // The semaphore is never closed, so this always gets a permit.
    let _permit = renders.acquire().await;
    let mut text = String::new();
    let mut snapshot = metrics.prometheus_snapshot();
    while snapshot.render_batch(&mut text) {
        tokio::task::yield_now().await;
    }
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
                    let mut text = render_metrics(&state.lifecycle.metrics(), &renders).await;
                    let app: &ServerStats = &state.app_stats;
                    let management: &ServerStats = &state.management_stats;
                    text.push_str(&ServerStats::render_prometheus(&[
                        ("app", app),
                        ("management", management),
                    ]));
                    if let Some(limiter) = &state.rate_limiter {
                        text.push_str(&limiter.render_prometheus());
                    }
                    #[cfg(feature = "diagnostics")]
                    if let Some(retrieval) = &state.diagnostics {
                        text.push_str(&retrieval.store.render_prometheus());
                    }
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
#[allow(clippy::unwrap_used)]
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

    /// A registry with `routes` series, recorded through the public layer.
    async fn recorded(routes: usize) -> Arc<Metrics> {
        use tower::{Layer as _, ServiceExt as _};

        let metrics = Arc::new(Metrics::default());
        let layer = ferrum_alloy_telemetry::TelemetryLayer::new(Default::default())
            .unwrap()
            .with_metrics(Arc::clone(&metrics));
        let mut router = Router::new();
        for n in 0..routes {
            router = router.route(&format!("/r{n}"), get(|| async { "ok" }));
        }
        let router = router.layer(ferrum_alloy_telemetry::RecordRouteLayer);
        let service = layer.layer(router);
        for n in 0..routes {
            let request = axum::extract::Request::get(format!("/r{n}"))
                .body(axum::body::Body::empty())
                .unwrap();
            let response = service.clone().oneshot(request).await.unwrap();
            drop(response);
        }
        assert_eq!(metrics.series_len(), routes);
        metrics
    }

    /// On one runtime thread, another task runs many times during a large
    /// scrape, whose text is that of a synchronous render.
    #[tokio::test]
    async fn a_large_scrape_yields_and_renders_the_same_text() {
        let metrics = recorded(500).await;
        let renders = Semaphore::new(1);
        let turns = std::cell::Cell::new(0);
        let other = async {
            loop {
                turns.set(turns.get() + 1);
                tokio::task::yield_now().await;
            }
        };
        let text = tokio::select! {
            text = render_metrics(&metrics, &renders) => text,
            () = other => unreachable!(),
        };
        assert_eq!(text, metrics.render_prometheus());
        assert!(turns.get() >= 30, "{}", turns.get());
        assert_eq!(renders.available_permits(), 1);
    }

    /// Scrapes beyond the bound wait and then see current values; a dropped
    /// scrape, waiting or rendering, frees what it held.
    #[tokio::test]
    async fn renders_are_bounded_and_stop_when_dropped() {
        use futures_util::poll;

        let metrics = recorded(100).await;
        let renders = Semaphore::new(MAX_CONCURRENT_RENDERS);
        let mut running: Vec<_> = (0..MAX_CONCURRENT_RENDERS)
            .map(|_| Box::pin(render_metrics(&metrics, &renders)))
            .collect();
        for render in &mut running {
            assert!(poll!(render).is_pending());
        }
        assert_eq!(renders.available_permits(), 0);
        let mut abandoned = Box::pin(render_metrics(&metrics, &renders));
        let mut waiting = Box::pin(render_metrics(&metrics, &renders));
        for _ in 0..100 {
            assert!(poll!(&mut abandoned).is_pending());
            assert!(poll!(&mut waiting).is_pending(), "no slot is free");
        }
        drop(abandoned);
        // The client of one running scrape goes away.
        running.pop();
        metrics
            .duplicate_instrumentation
            .fetch_add(7, std::sync::atomic::Ordering::Relaxed);
        let text = waiting.await;
        assert_eq!(text, metrics.render_prometheus());
        drop(running);
        assert_eq!(renders.available_permits(), MAX_CONCURRENT_RENDERS);
    }
}
